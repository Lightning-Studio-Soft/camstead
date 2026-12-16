//! Exports of continuous video (2026-10-17, `contracts/hub-api.md` →
//! "Exporting a span of continuous video"): one MP4 from a camera's
//! one-minute segments between two moments, joined without re-encoding
//! (`camstead_media::mp4::Joiner`: the segments are cut at keyframes, so
//! their fragments line up end to end, sound kept in step).
//!
//! - At most an hour, one stream; the segments overlapping the span are
//!   cut to it at keyframes. Holes (gaps, the other stream's minutes, a
//!   segment of another picture) are left out and counted in `skippedMs`.
//! - Written in the background to `exports/<id>.mp4` (the folder is
//!   emptied when the hub starts), kept an hour, or until deleted; at most
//!   four at once, one being prepared per device. Only its device, the
//!   owner or an admin reads or deletes it.
//! - Nothing is written when the copy would take the disk under Clip
//!   storage's keep-free rule.

use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path as FsPath, PathBuf};
use std::sync::{Arc, Mutex};

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use camstead_core::api::StreamId;
use camstead_core::clock::Clock;
use camstead_core::timeline::{Export, ExportRequest, ExportState};
use camstead_media::mp4::{InitInfo, JoinError, Joiner, parse_init};
use camstead_store::ClipRecord;
use chrono::{DateTime, Utc};
use tracing::{info, warn};

use crate::api::{Authed, Body, Via};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// How long a ready export is kept.
const KEEP_FOR: chrono::Duration = chrono::Duration::hours(1);
/// Exports kept at once (the oldest finished one goes first).
const MAX_KEPT: usize = 4;
/// Segments asked for at most (an hour of one-minute ones, with room).
const MAX_SEGMENTS: u32 = 200;

struct Item {
    export: Export,
    device: String,
}

pub struct Exports {
    dir: PathBuf,
    clock: Arc<dyn Clock>,
    items: Mutex<HashMap<String, Item>>,
}

impl Exports {
    /// Starts empty: what a previous run left is deleted.
    pub fn new(data_dir: &FsPath, clock: Arc<dyn Clock>) -> Arc<Self> {
        let dir = data_dir.join("exports");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        Arc::new(Self {
            dir,
            clock,
            items: Mutex::default(),
        })
    }

    fn path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.mp4"))
    }

    /// Expired exports go, with their files.
    fn prune(&self, items: &mut HashMap<String, Item>) {
        let now = self.clock.now();
        let gone: Vec<String> = items
            .iter()
            .filter(|(_, i)| i.export.expires_at.is_some_and(|t| t <= now))
            .map(|(id, _)| id.clone())
            .collect();
        for id in gone {
            items.remove(&id);
            let _ = std::fs::remove_file(self.path(&id));
        }
    }

    /// The export, if `auth` may see it.
    fn get(&self, id: &str, auth: &Authed) -> ApiResult<Export> {
        let mut items = self.items.lock().expect("poisoned");
        self.prune(&mut items);
        let item = items.get(id).ok_or_else(|| ApiError::not_found("export"))?;
        if item.device != auth.0.id && auth.manages().is_err() {
            return Err(ApiError::not_found("export"));
        }
        auth.history(&item.export.camera_id)?;
        Ok(item.export.clone())
    }

    fn remove(&self, id: &str) {
        self.items.lock().expect("poisoned").remove(id);
        let _ = std::fs::remove_file(self.path(id));
    }

    fn finished(&self, id: &str, result: Result<Built, String>) {
        let mut items = self.items.lock().expect("poisoned");
        let Some(item) = items.get_mut(id) else {
            // Deleted while it was written.
            let _ = std::fs::remove_file(self.path(id));
            return;
        };
        let e = &mut item.export;
        match result {
            Ok(b) => {
                e.state = ExportState::Ready;
                e.started_at = Some(b.started_at);
                e.duration_ms = b.duration_ms;
                e.size_bytes = b.bytes;
                e.segments = b.segments;
                e.skipped_ms = b.skipped_ms;
                e.audio = b.audio;
                e.expires_at = Some(self.clock.now() + KEEP_FOR);
                info!(export = %id, camera = %e.camera_id, ms = b.duration_ms, segments = b.segments, bytes = b.bytes, audio = b.audio, "export ready");
            }
            Err(code) => {
                warn!(export = %id, camera = %e.camera_id, %code, "export failed");
                e.state = ExportState::Failed;
                e.error = Some(code);
                e.expires_at = Some(self.clock.now() + KEEP_FOR);
                let _ = std::fs::remove_file(self.path(id));
            }
        }
    }
}

/// What a finished export holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Built {
    pub started_at: DateTime<Utc>,
    pub duration_ms: u64,
    pub bytes: u64,
    pub segments: u32,
    pub skipped_ms: u64,
    pub audio: bool,
}

/// The first bytes of a file: its init segment (a few hundred bytes).
fn head(path: &FsPath) -> Option<Vec<u8>> {
    let mut buf = vec![0u8; 64 * 1024];
    let mut f = std::fs::File::open(path).ok()?;
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(_) => return None,
        }
    }
    buf.truncate(n);
    Some(buf)
}

/// Joins `rows` (one stream's segments, in order) cut to `[from, to)`
/// into `out`. Blocking file work.
pub(crate) fn build(clips: &FsPath, rows: &[ClipRecord], from: DateTime<Utc>, to: DateTime<Utc>, out: &FsPath) -> Result<Built, String> {
    let path = |c: &ClipRecord| clips.join(format!("{}.mp4", c.id));
    // The picture of the first readable segment; the sound of the first
    // one that has it.
    let inits: Vec<Option<InitInfo>> = rows
        .iter()
        .map(|c| head(&path(c)).and_then(|h| parse_init(&h)).map(|(_, i)| i))
        .collect();
    let init = inits.iter().flatten().next().cloned().ok_or("no_video")?;
    let audio = inits
        .iter()
        .flatten()
        .filter(|i| i.video == init.video)
        .find_map(|i| i.audio.clone());
    let part = out.with_extension("mp4.part");
    let file = std::fs::File::create(&part).map_err(|_| "disk_full")?;
    let mut joiner = Joiner::new(std::io::BufWriter::new(file), &init, audio).map_err(|_| "disk_full")?;
    let mut pieces: Vec<(i64, i64)> = Vec::new();
    for c in rows {
        let Ok(data) = std::fs::read(path(c)) else { continue };
        let start_ms = c.started_at.timestamp_millis();
        let a = ((from.timestamp_millis() - start_ms).max(0) as u64) * 90;
        let b = to.timestamp_millis() - start_ms;
        if b <= 0 {
            continue;
        }
        match joiner.add(&data, a, b as u64 * 90) {
            Ok(Some((offset, ticks))) => {
                let s = start_ms + (offset / 90) as i64;
                pieces.push((s, s + (ticks / 90) as i64));
            }
            Ok(None) | Err(JoinError::OtherVideo | JoinError::Unreadable) => {}
            Err(JoinError::Io(_)) => {
                let _ = std::fs::remove_file(&part);
                return Err("disk_full".into());
            }
        }
    }
    let (writer, joined) = joiner.finish().map_err(|_| "disk_full")?;
    drop(writer);
    let (Some(first), Some(_)) = (pieces.first(), pieces.last()) else {
        let _ = std::fs::remove_file(&part);
        return Err("no_video".into());
    };
    std::fs::rename(&part, out).map_err(|_| "disk_full")?;
    let skipped_ms = pieces.windows(2).map(|w| (w[1].0 - w[0].1).max(0) as u64).sum();
    Ok(Built {
        started_at: DateTime::from_timestamp_millis(first.0).unwrap_or(from),
        duration_ms: joined.duration_ticks / 90,
        bytes: joined.bytes,
        segments: pieces.len() as u32,
        skipped_ms,
        audio: joined.audio,
    })
}

/// The stream with the most video among `rows`.
fn busiest(rows: &[ClipRecord]) -> Option<StreamId> {
    let ms = |s: StreamId| rows.iter().filter(|c| c.segment == Some(s)).map(|c| c.duration_ms).sum::<u64>();
    [StreamId::Sub, StreamId::Main]
        .into_iter()
        .filter(|s| ms(*s) > 0)
        .max_by_key(|s| ms(*s))
}

// ---- the API -----------------------------------------------------------------------

/// `POST /v1/cameras/{id}/exports`.
pub async fn create_export(
    State(s): State<AppState>,
    auth: Authed,
    Path(camera_id): Path<String>,
    Body(req): Body<ExportRequest>,
) -> ApiResult<(StatusCode, Json<Export>)> {
    auth.history(&camera_id)?;
    req.validate().map_err(ApiError::bad_request)?;
    let camera = s.cameras.get(&camera_id)?;
    if let Some(st) = req.stream
        && !camera.streams.iter().any(|x| x.id == st)
    {
        return Err(ApiError::bad_request("the camera has no such stream"));
    }
    // A segment is about a minute long (a little more with long GOPs).
    let rows: Vec<ClipRecord> = s
        .store
        .segments_from(&camera_id, &(req.from - chrono::Duration::minutes(5)), MAX_SEGMENTS)?
        .into_iter()
        .filter(|c| c.started_at < req.to && c.started_at + chrono::Duration::milliseconds(c.duration_ms.max(1) as i64) > req.from)
        .collect();
    let stream = req.stream.or_else(|| busiest(&rows)).ok_or_else(no_video)?;
    let rows: Vec<ClipRecord> = rows.into_iter().filter(|c| c.segment == Some(stream)).collect();
    if rows.is_empty() {
        return Err(no_video());
    }
    // Room for the copy, under Clip storage's rule.
    let need: u64 = rows.iter().map(|c| c.size_bytes).sum();
    let (free, total) = crate::disk::space(&s.data_dir);
    let keep = u64::from(s.archive.disk_policy().keep_free_percent);
    if s.recorder.paused() || crate::disk::below(free.saturating_sub(need), total, keep) {
        return Err(ApiError::conflict("disk_full", "no room on the hub's disk for the copy"));
    }
    let exports = Arc::clone(&s.exports);
    let id = camstead_core::ids::new_id();
    {
        let mut items = exports.items.lock().expect("poisoned");
        exports.prune(&mut items);
        if items
            .values()
            .any(|i| i.device == auth.0.id && i.export.state == ExportState::Preparing)
        {
            return Err(ApiError::conflict("busy", "this phone is already preparing an export"));
        }
        while items.len() >= MAX_KEPT {
            let oldest = items
                .iter()
                .filter(|(_, i)| i.export.state != ExportState::Preparing)
                .min_by_key(|(_, i)| i.export.expires_at)
                .map(|(id, _)| id.clone());
            let Some(oldest) = oldest else {
                return Err(ApiError::conflict("busy", "the hub is preparing other exports"));
            };
            items.remove(&oldest);
            let _ = std::fs::remove_file(exports.path(&oldest));
        }
        items.insert(
            id.clone(),
            Item {
                export: Export {
                    id: id.clone(),
                    camera_id: camera_id.clone(),
                    state: ExportState::Preparing,
                    error: None,
                    from: req.from,
                    to: req.to,
                    stream,
                    started_at: None,
                    duration_ms: 0,
                    size_bytes: 0,
                    segments: rows.len() as u32,
                    skipped_ms: 0,
                    audio: false,
                    expires_at: None,
                },
                device: auth.0.id.clone(),
            },
        );
    }
    info!(export = %id, camera = %camera_id, segments = rows.len(), stream = stream.as_str(), "export: preparing");
    let clips = s.data_dir.join("clips");
    let out = exports.path(&id);
    let (from, to) = (req.from, req.to);
    let job = Arc::clone(&exports);
    let job_id = id.clone();
    tokio::spawn(async move {
        let result = tokio::task::spawn_blocking(move || build(&clips, &rows, from, to, &out))
            .await
            .unwrap_or_else(|_| Err("failed".into()));
        job.finished(&job_id, result);
    });
    let (cid, cname) = s.camera_subject(&camera_id);
    s.audit(
        crate::audit::Actor::Device(&auth.0),
        camstead_core::api::AuditAction::Watched,
        Some((&cid, &cname)),
        Some("export"),
    );
    Ok((StatusCode::CREATED, Json(exports.get(&id, &auth)?)))
}

fn no_video() -> ApiError {
    ApiError::conflict("no_video", "no continuous video in that span")
}

/// `GET /v1/exports/{id}`.
pub async fn get_export(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<Export>> {
    Ok(Json(s.exports.get(&id, &auth)?))
}

/// `GET /v1/exports/{id}/video` (`Range`).
pub async fn export_video(
    State(s): State<AppState>,
    auth: Authed,
    via: Via,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let export = s.exports.get(&id, &auth)?;
    if export.state != ExportState::Ready {
        return Err(ApiError::conflict("export_preparing", "the export isn't ready"));
    }
    s.video_allowed(via.0.as_deref(), &auth.0.id).await?;
    crate::api::serve_mp4(&s.exports.path(&id), &headers).await
}

/// `DELETE /v1/exports/{id}`.
pub async fn delete_export(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<StatusCode> {
    s.exports.get(&id, &auth)?;
    s.exports.remove(&id);
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use camstead_media::mp4::{
        AudioSample, AudioTrack, Fmp4Writer, Sample, VideoConfig, audio_samples, avcc_from_keyframe, duration_ticks,
    };

    const KEY: [u8; 24] = [
        0, 0, 0, 1, 0x67, 0x42, 0x00, 0x1e, 0xab, 0, 0, 0, 1, 0x68, 0xce, 0x38, 0x80, 0, 0, 0, 1, 0x65, 0x88, 0x84,
    ];

    /// A minute-like segment: `secs` GOPs of 1 s at 10 fps, with 16 kHz
    /// mono sound (whole frames up to each second's end).
    fn segment(secs: u64, sound: bool) -> Vec<u8> {
        let track = AudioTrack {
            codec: camstead_media::audio::AudioCodec::Aac,
            asc: vec![0x14, 0x08],
            sample_rate: 16_000,
            channels: 1,
        };
        let mut w = Fmp4Writer::with_audio(sound.then_some(track));
        let mut out = w.init_segment(&VideoConfig::Avc(avcc_from_keyframe(&KEY).unwrap()), 896, 512);
        let mut written = 0u64;
        for s in 0..secs {
            let mut gop = vec![Sample {
                annexb: KEY.to_vec(),
                keyframe: true,
                duration: 9000,
            }];
            gop.extend((0..9).map(|_| Sample {
                annexb: vec![0, 0, 0, 1, 0x41, 0x9a, 0x02],
                keyframe: false,
                duration: 9000,
            }));
            let mut audio = vec![];
            while sound && written + 1024 <= (s + 1) * 16_000 {
                audio.push(AudioSample {
                    data: Arc::from(&[0x21u8, 0x10][..]),
                    duration: 1024,
                });
                written += 1024;
            }
            out.extend(w.fragment_av(&gop, &audio));
        }
        out
    }

    fn row(id: &str, start: &str, ms: u64) -> ClipRecord {
        ClipRecord {
            id: id.into(),
            camera_id: "cam".into(),
            started_at: start.parse().unwrap(),
            duration_ms: ms,
            size_bytes: 0,
            kinds: vec![],
            kept: false,
            title: None,
            recording: false,
            thumbnail_event_id: None,
            manual: false,
            segment: Some(StreamId::Sub),
            timelapse: false,
        }
    }

    #[test]
    fn joins_minutes_cut_to_the_span_with_their_sound() {
        let dir = std::env::temp_dir().join(format!("camstead-export-{}", camstead_core::ids::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Three minutes, a 10 s hole before the third; the second without sound.
        let rows = [
            row("a", "2026-10-17T18:37:00Z", 60_000),
            row("b", "2026-10-17T18:38:00Z", 60_000),
            row("c", "2026-10-17T18:39:10Z", 60_000),
        ];
        std::fs::write(dir.join("a.mp4"), segment(60, true)).unwrap();
        std::fs::write(dir.join("b.mp4"), segment(60, false)).unwrap();
        std::fs::write(dir.join("c.mp4"), segment(60, true)).unwrap();
        // 18:37:30.5 to 18:39:40: half of a, all of b, 30 s of c.
        let from: DateTime<Utc> = "2026-10-17T18:37:30.500Z".parse().unwrap();
        let to: DateTime<Utc> = "2026-10-17T18:39:40Z".parse().unwrap();
        let out = dir.join("x.mp4");
        let b = build(&dir, &rows, from, to, &out).unwrap();
        // a from its keyframe at 30 s: 30 s; b: 60 s; c up to 30 s: 30 s.
        assert_eq!(b.started_at, "2026-10-17T18:37:30Z".parse::<DateTime<Utc>>().unwrap());
        assert_eq!(b.duration_ms, 120_000);
        assert_eq!((b.segments, b.skipped_ms), (3, 10_000));
        assert!(b.audio);
        let data = std::fs::read(&out).unwrap();
        assert_eq!(data.len() as u64, b.bytes);
        assert_eq!(duration_ticks(&data), 120 * 90_000);
        // Sound all along, never more than half a frame past the video: a's
        // from its first frame heard after 30 s (16 ms in), b's minute
        // silence, c's first 30 s: 468 + 938 + 468 frames, each part's
        // first frame where it was heard.
        assert_eq!(audio_samples(&data), 1874 * 1024);
        let sound = camstead_media::mp4::sound_samples(&data);
        assert_eq!(sound.first().map(|s| s.0), Some(256));
        assert_eq!(
            sound.iter().find(|s| s.0 >= 1_440_000).map(|s| s.0),
            Some(1_440_000),
            "c starts at 90 s exactly"
        );
        assert!(sound.last().is_some_and(|s| s.0 + 1024 <= 1_920_000 + 512));
        assert!(!dir.join("x.mp4.part").exists());
        // Nothing in the span.
        let late: DateTime<Utc> = "2026-10-17T19:00:00Z".parse().unwrap();
        assert_eq!(
            build(&dir, &rows, late, late + chrono::Duration::minutes(1), &out),
            Err("no_video".into())
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_busiest_stream_is_exported() {
        let mut rows = vec![row("a", "2026-10-17T18:37:00Z", 60_000), row("b", "2026-10-17T18:38:00Z", 10_000)];
        rows[1].segment = Some(StreamId::Main);
        assert_eq!(busiest(&rows), Some(StreamId::Sub));
        assert_eq!(busiest(&[]), None);
    }
}
