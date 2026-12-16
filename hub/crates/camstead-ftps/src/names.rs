//! What a camera's upload is, from its file name (Reolink:
//! `<Camera name>_<channel>_<YYYYMMDDhhmmss>.<mp4|jpg>`, the time in the
//! camera's own clock; other cameras: any name with a 14-digit timestamp,
//! else no time) and, for clips, the MP4's own length.

use chrono::NaiveDateTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadKind {
    /// A video clip (`.mp4`).
    Clip,
    /// A snapshot (`.jpg`, `.jpeg`).
    Picture,
    /// Anything else (ignored).
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadName {
    pub kind: UploadKind,
    /// When the camera says it was taken (its local time; no zone).
    pub taken_at: Option<NaiveDateTime>,
    /// The channel of an NVR-style name.
    pub channel: Option<u8>,
}

/// Reads an uploaded file's name (any directories before it are ignored).
pub fn parse(path: &str) -> UploadName {
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let (stem, ext) = file.rsplit_once('.').unwrap_or((file, ""));
    let kind = match ext.to_ascii_lowercase().as_str() {
        "mp4" => UploadKind::Clip,
        "jpg" | "jpeg" => UploadKind::Picture,
        _ => UploadKind::Other,
    };
    let parts: Vec<&str> = stem.split('_').collect();
    let at = parts.iter().rposition(|p| p.len() == 14 && p.bytes().all(|b| b.is_ascii_digit()));
    let taken_at = at.and_then(|i| NaiveDateTime::parse_from_str(parts[i], "%Y%m%d%H%M%S").ok());
    let channel = at
        .and_then(|i| i.checked_sub(1))
        .map(|i| parts[i])
        .filter(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|p| p.parse().ok());
    UploadName { kind, taken_at, channel }
}

/// The complete boxes in `data`, in order: (kind, body, where it ends).
/// Stops at the first box that doesn't fit (a cut upload).
fn boxes(data: &[u8]) -> impl Iterator<Item = (&[u8], &[u8], usize)> {
    let mut at = 0usize;
    std::iter::from_fn(move || {
        if at + 8 > data.len() {
            return None;
        }
        let size = u32::from_be_bytes(data[at..at + 4].try_into().ok()?) as usize;
        let kind = &data[at + 4..at + 8];
        let (head, size) = match size {
            1 if at + 16 <= data.len() => (16, u64::from_be_bytes(data[at + 8..at + 16].try_into().ok()?) as usize),
            0 => (8, data.len() - at),
            n => (8, n),
        };
        if size < head || at.checked_add(size)? > data.len() {
            return None;
        }
        let body = &data[at + head..at + size];
        at += size;
        Some((kind, body, at))
    })
}

fn find<'a>(data: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(data).find(|(k, _, _)| k == kind).map(|(_, b, _)| b)
}

fn u32_at(body: &[u8], at: usize) -> Option<u32> {
    body.get(at..at + 4).map(|b| u32::from_be_bytes(b.try_into().unwrap_or_default()))
}

/// Longest plausible clip length accepted from untrusted MP4 headers (6 h).
pub const MAX_DURATION_MS: u64 = 6 * 3600 * 1000;

/// An MP4's length in ms: its `moov/mvhd`, or, for a fragmented MP4 (a
/// camera's FTP upload, whose `mvhd` says 0), the video track's samples in
/// its complete fragments. 0 when neither can be read; clamped to
/// [`MAX_DURATION_MS`].
pub fn mp4_duration_ms(bytes: &[u8]) -> u64 {
    let ms = match mvhd_ms(bytes) {
        0 => fragments_ms(bytes),
        ms => ms,
    };
    ms.min(MAX_DURATION_MS)
}

/// Where the last complete fragment (a `moof` and the `mdat` after it) ends:
/// an upload cut short and kept to there still plays. `None` without one.
pub fn complete_fragments_end(bytes: &[u8]) -> Option<usize> {
    let mut last = None;
    let mut after_moof = false;
    for (kind, _, end) in boxes(bytes) {
        if kind == b"mdat" && after_moof {
            last = Some(end);
        }
        after_moof = kind == b"moof";
    }
    last
}

fn mvhd_ms(bytes: &[u8]) -> u64 {
    let Some(mvhd) = find(bytes, b"moov").and_then(|moov| find(moov, b"mvhd")) else {
        return 0;
    };
    let read = |from: usize, n: usize| mvhd.get(from..from + n);
    let (timescale, duration) = match mvhd.first() {
        Some(0) => (
            read(12, 4).map(|b| u32::from_be_bytes(b.try_into().unwrap_or_default()) as u64),
            read(16, 4).map(|b| u32::from_be_bytes(b.try_into().unwrap_or_default()) as u64),
        ),
        Some(1) => (
            read(20, 4).map(|b| u32::from_be_bytes(b.try_into().unwrap_or_default()) as u64),
            read(24, 8).map(|b| u64::from_be_bytes(b.try_into().unwrap_or_default())),
        ),
        _ => (None, None),
    };
    match (timescale, duration) {
        (Some(t), Some(d)) if t > 0 && d != u64::MAX && d != u64::from(u32::MAX) => d.saturating_mul(1000) / t,
        _ => 0,
    }
}

/// A track of a fragmented MP4: its id, timescale, and default sample length.
struct Track {
    id: u32,
    timescale: u32,
    video: bool,
    default_duration: u32,
}

fn tracks(moov: &[u8]) -> Vec<Track> {
    let defaults: Vec<(u32, u32)> = find(moov, b"mvex")
        .map(|mvex| {
            boxes(mvex)
                .filter(|(k, _, _)| *k == b"trex")
                .filter_map(|(_, trex, _)| Some((u32_at(trex, 4)?, u32_at(trex, 12)?)))
                .collect()
        })
        .unwrap_or_default();
    boxes(moov)
        .filter(|(k, _, _)| *k == b"trak")
        .filter_map(|(_, trak, _)| {
            let tkhd = find(trak, b"tkhd")?;
            let id = u32_at(tkhd, if tkhd.first() == Some(&1) { 20 } else { 12 })?;
            let mdia = find(trak, b"mdia")?;
            let mdhd = find(mdia, b"mdhd")?;
            let timescale = u32_at(mdhd, if mdhd.first() == Some(&1) { 20 } else { 12 })?;
            let video = find(mdia, b"hdlr").and_then(|h| h.get(8..12)) == Some(b"vide");
            let default_duration = defaults.iter().find(|(t, _)| *t == id).map_or(0, |(_, d)| *d);
            Some(Track {
                id,
                timescale,
                video,
                default_duration,
            })
        })
        .collect()
}

/// The video track's (else the first track's) sample lengths, over the
/// fragments whose `mdat` arrived whole.
fn fragments_ms(bytes: &[u8]) -> u64 {
    let Some(moov) = find(bytes, b"moov") else {
        return 0;
    };
    let tracks = tracks(moov);
    let Some(track) = tracks.iter().find(|t| t.video).or(tracks.first()) else {
        return 0;
    };
    if track.timescale == 0 {
        return 0;
    }
    let top: Vec<_> = boxes(bytes).collect();
    let mut total: u64 = 0;
    for (i, (kind, moof, _)) in top.iter().enumerate() {
        if *kind != b"moof" || top.get(i + 1).map(|b| b.0) != Some(b"mdat".as_slice()) {
            continue;
        }
        for (_, traf, _) in boxes(moof).filter(|(k, _, _)| *k == b"traf") {
            let Some(tfhd) = find(traf, b"tfhd") else { continue };
            let flags = u32_at(tfhd, 0).unwrap_or(0) & 0x00ff_ffff;
            if u32_at(tfhd, 4) != Some(track.id) {
                continue;
            }
            // tfhd: base data offset (8), sample description (4), then the
            // default sample duration.
            let at = 8 + if flags & 0x01 != 0 { 8 } else { 0 } + if flags & 0x02 != 0 { 4 } else { 0 };
            let default = if flags & 0x08 != 0 {
                u32_at(tfhd, at).unwrap_or(track.default_duration)
            } else {
                track.default_duration
            };
            for (_, trun, _) in boxes(traf).filter(|(k, _, _)| *k == b"trun") {
                let flags = u32_at(trun, 0).unwrap_or(0) & 0x00ff_ffff;
                let count = u32_at(trun, 4).unwrap_or(0) as usize;
                if flags & 0x100 == 0 {
                    total = total.saturating_add((count as u64).saturating_mul(u64::from(default)));
                    continue;
                }
                let mut at = 8 + if flags & 0x001 != 0 { 4 } else { 0 } + if flags & 0x004 != 0 { 4 } else { 0 };
                let entry = [0x100, 0x200, 0x400, 0x800].iter().filter(|f| flags & **f != 0).count() * 4;
                for _ in 0..count {
                    let Some(d) = u32_at(trun, at) else { break };
                    total = total.saturating_add(u64::from(d));
                    at = at.saturating_add(entry);
                }
            }
        }
    }
    total.saturating_mul(1000) / u64::from(track.timescale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reolink_names() {
        let n = parse("/2026/10/12/Porch_00_20261012153012.mp4");
        assert_eq!(n.kind, UploadKind::Clip);
        assert_eq!(n.taken_at.unwrap().to_string(), "2026-10-12 15:30:12");
        assert_eq!(n.channel, Some(0));
        let n = parse("Back_Yard_Cam_03_20261012000001.jpg");
        assert_eq!((n.kind, n.channel), (UploadKind::Picture, Some(3)));
        assert_eq!(n.taken_at.unwrap().to_string(), "2026-10-12 00:00:01");
    }

    #[test]
    fn other_names() {
        assert_eq!(
            parse("clip.MP4"),
            UploadName {
                kind: UploadKind::Clip,
                taken_at: None,
                channel: None
            }
        );
        assert_eq!(parse("notes.txt").kind, UploadKind::Other);
        assert_eq!(parse("x_20261399999999.jpg").taken_at, None, "not a real time");
        assert_eq!(parse("noext").kind, UploadKind::Other);
    }

    fn mp4(version: u8, timescale: u32, duration: u64) -> Vec<u8> {
        let mut mvhd = vec![version, 0, 0, 0];
        if version == 0 {
            mvhd.extend_from_slice(&[0; 8]);
            mvhd.extend_from_slice(&timescale.to_be_bytes());
            mvhd.extend_from_slice(&(duration as u32).to_be_bytes());
        } else {
            mvhd.extend_from_slice(&[0; 16]);
            mvhd.extend_from_slice(&timescale.to_be_bytes());
            mvhd.extend_from_slice(&duration.to_be_bytes());
        }
        mvhd.extend_from_slice(&[0; 80]);
        let boxed = |kind: &[u8], body: &[u8]| {
            let mut b = ((body.len() + 8) as u32).to_be_bytes().to_vec();
            b.extend_from_slice(kind);
            b.extend_from_slice(body);
            b
        };
        let moov = boxed(b"moov", &boxed(b"mvhd", &mvhd));
        [boxed(b"ftyp", b"isom\0\0\0\0isom"), moov, boxed(b"mdat", &[1, 2, 3])].concat()
    }

    #[test]
    fn mp4_lengths() {
        assert_eq!(mp4_duration_ms(&mp4(0, 1000, 14_700)), 14_700);
        assert_eq!(mp4_duration_ms(&mp4(1, 90_000, 2_700_000)), 30_000);
        assert_eq!(mp4_duration_ms(b"not an mp4 at all"), 0);
        let cut = mp4(0, 1000, 5000);
        assert_eq!(mp4_duration_ms(&cut[..30]), 0, "truncated");
    }
}

#[cfg(test)]
mod fragmented {
    use super::*;

    fn boxed(kind: &[u8], body: &[u8]) -> Vec<u8> {
        let mut b = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        b.extend_from_slice(kind);
        b.extend_from_slice(body);
        b
    }
    fn words(ws: &[u32]) -> Vec<u8> {
        ws.iter().flat_map(|w| w.to_be_bytes()).collect()
    }
    fn trak(id: u32, timescale: u32, handler: &[u8; 4]) -> Vec<u8> {
        let tkhd = boxed(b"tkhd", &words(&[0, 0, 0, id, 0]));
        let mdhd = boxed(b"mdhd", &words(&[0, 0, 0, timescale, 0]));
        let hdlr = boxed(b"hdlr", &[words(&[0, 0]), handler.to_vec(), words(&[0, 0, 0])].concat());
        boxed(b"trak", &[tkhd, boxed(b"mdia", &[mdhd, hdlr].concat())].concat())
    }
    /// A camera's FTP upload: `mvhd` 0, a video and an audio track.
    fn upload(fragments: &[Vec<u8>]) -> Vec<u8> {
        let mvhd = boxed(b"mvhd", &[words(&[0, 0, 0, 1000, 0]), vec![0; 80]].concat());
        let trex = |id, d| boxed(b"trex", &words(&[0, id, 1, d, 0, 0]));
        let mvex = boxed(b"mvex", &[trex(1, 9000), trex(2, 1024)].concat());
        let moov = boxed(b"moov", &[mvhd, trak(1, 90_000, b"vide"), trak(2, 16_000, b"soun"), mvex].concat());
        [vec![boxed(b"ftyp", b"mp42\0\0\0\0dash")], vec![moov], fragments.to_vec()]
            .concat()
            .concat()
    }

    #[test]
    fn a_fragmented_upload_is_as_long_as_its_video_samples() {
        // Fragment 1: durations per sample (0x100) and sizes (0x200), and an
        // audio run that doesn't count. Fragment 2: the tfhd's default.
        let video1 = boxed(
            b"traf",
            &[
                boxed(b"tfhd", &words(&[0, 1])),
                boxed(b"trun", &words(&[0x300, 3, 9000, 10, 9000, 10, 9000, 10])),
            ]
            .concat(),
        );
        let audio1 = boxed(
            b"traf",
            &[boxed(b"tfhd", &words(&[0, 2])), boxed(b"trun", &words(&[0, 50]))].concat(),
        );
        let video2 = boxed(
            b"traf",
            &[boxed(b"tfhd", &words(&[0x08, 1, 18_000])), boxed(b"trun", &words(&[0x001, 2, 0]))].concat(),
        );
        let f1 = [boxed(b"moof", &[video1, audio1].concat()), boxed(b"mdat", &[1; 40])].concat();
        let f2 = [boxed(b"moof", &video2), boxed(b"mdat", &[2; 40])].concat();
        let whole = upload(&[f1.clone(), f2.clone()]);
        // 3 × 9000 + 2 × 18000 at 90 kHz.
        assert_eq!(mp4_duration_ms(&whole), 700);
        assert_eq!(complete_fragments_end(&whole), Some(whole.len()));

        // Cut in the middle of a third fragment's mdat: the first two count,
        // and that's where a kept upload ends.
        let f3 = [
            boxed(
                b"moof",
                &boxed(
                    b"traf",
                    &[boxed(b"tfhd", &words(&[0, 1])), boxed(b"trun", &words(&[0, 5]))].concat(),
                ),
            ),
            boxed(b"mdat", &[3; 400]),
        ]
        .concat();
        let cut = [whole.clone(), f3[..f3.len() - 100].to_vec()].concat();
        assert_eq!(mp4_duration_ms(&cut), 700);
        assert_eq!(complete_fragments_end(&cut), Some(whole.len()));
        // Nothing but the header: no length, nothing to keep.
        assert_eq!(mp4_duration_ms(&upload(&[])), 0);
        assert_eq!(complete_fragments_end(&upload(&[])), None);

        // Crafted overflow in sample counts saturates and clamps cleanly.
        let huge = [
            boxed(
                b"moof",
                &boxed(
                    b"traf",
                    &[boxed(b"tfhd", &words(&[0x08, 1, u32::MAX])), boxed(b"trun", &words(&[0, u32::MAX]))].concat(),
                ),
            ),
            boxed(b"mdat", &[1; 8]),
        ]
        .concat();
        assert_eq!(mp4_duration_ms(&upload(&[huge])), MAX_DURATION_MS);
    }
}
