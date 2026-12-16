//! Streams that aren't RTSP (ADR 0059): a frame source's access units and
//! sound reach viewers and clips as RTSP's do, a refused login (or a camera
//! the source doesn't speak) is held for half an hour, and a camera's own
//! source wins over its link's scheme.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_core::api::StreamId;
use camstead_core::driver::StreamSource;
use camstead_core::frames::{FrameCodec, FrameError, FrameSource, MediaUnit, SoundCodec, SoundFormat};
use camstead_media::audio::AudioCodec;
use camstead_media::{EngineConfig, MediaEngine, Source, SourceConfig, SourceKey, SourceState, VideoCodec};
use futures::StreamExt;
use futures::stream::BoxStream;

const SPS: &[u8] = &[0x67, 0x42, 0xc0, 0x1e, 0xda, 0x02, 0x80, 0xbf, 0xe5, 0x84];
const PPS: &[u8] = &[0x68, 0xce, 0x3c, 0x80];
const IDR: &[u8] = &[0x65, 0x88, 0x84, 0x00, 0x33];
const P: &[u8] = &[0x41, 0x9a, 0x02, 0x1c];

fn annexb(nals: &[&[u8]], four: bool) -> Bytes {
    let mut out = Vec::new();
    for n in nals {
        out.extend_from_slice(if four { &[0, 0, 0, 1] } else { &[0, 0, 1] });
        out.extend_from_slice(n);
    }
    Bytes::from(out)
}

fn video(nals: &[&[u8]], ts90k: u64) -> MediaUnit {
    MediaUnit::Video {
        codec: FrameCodec::H264,
        data: annexb(nals, true),
        ts90k,
    }
}

fn pcma(ts90k: u64) -> MediaUnit {
    MediaUnit::Audio {
        format: SoundFormat::g711(SoundCodec::Pcma, 8000),
        data: Bytes::from(vec![0xd5u8; 320]),
        ts90k,
    }
}

/// A camera that sends what it's given, or fails every open with `fail`.
struct Scripted {
    opens: AtomicU32,
    fail: Option<FrameError>,
    units: Vec<MediaUnit>,
    /// The streams it was asked for.
    asked: Mutex<Vec<StreamId>>,
}

impl Scripted {
    fn new(fail: Option<FrameError>, units: Vec<MediaUnit>) -> Arc<Self> {
        Arc::new(Self {
            opens: AtomicU32::new(0),
            fail,
            units,
            asked: Mutex::new(Vec::new()),
        })
    }
}

#[async_trait]
impl FrameSource for Scripted {
    fn scheme(&self) -> &str {
        "fake"
    }

    async fn open(&self, stream: StreamId, source: &StreamSource) -> Result<BoxStream<'static, Result<MediaUnit, FrameError>>, FrameError> {
        self.opens.fetch_add(1, Ordering::SeqCst);
        self.asked.lock().unwrap().push(stream);
        assert_eq!(source.password, "cloud-pw", "the login reaches the source");
        if let Some(e) = &self.fail {
            return Err(e.clone());
        }
        let units: Vec<_> = self.units.iter().cloned().map(Ok).collect();
        Ok(futures::stream::iter(units).chain(futures::stream::pending()).boxed())
    }
}

fn config() -> SourceConfig {
    SourceConfig {
        label: "tapo/sub".into(),
        url: "fake://127.0.0.1:8800/stream".into(),
        username: "admin".into(),
        password: "cloud-pw".into(),
    }
}

fn source(frames: Arc<Scripted>) -> Source {
    let s = Source::new(config());
    s.set_frame_source(StreamId::Sub, Some(frames));
    s
}

#[tokio::test]
async fn pictures_and_sound_arrive_as_from_rtsp() {
    // 90 kHz stamps from some point of the camera's clock; the sound's
    // stamps are a little off the sample grid, as a camera's rounding makes them.
    let base = 8_589_934_000u64;
    let mut units = vec![
        // Parameter sets before the keyframe, as Tapo sends them; then a
        // picture without them, a 3-byte start code, a trailing zero.
        video(&[SPS, PPS, IDR], base),
        pcma(base),
        video(&[P], base + 3600),
        pcma(base + 3590),
        MediaUnit::Video {
            codec: FrameCodec::H264,
            data: annexb(&[P, &[0x00]], false),
            ts90k: base + 7200,
        },
    ];
    for i in 2..8u64 {
        units.push(pcma(base + i * 3600));
    }
    let frames = Scripted::new(None, units);
    let s = source(Arc::clone(&frames));
    let (_, mut rx) = s.subscribe();
    let mut clips = s.subscribe_aac();
    s.start();
    let mut got = Vec::new();
    while got.len() < 3 {
        got.push(tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.unwrap().unwrap());
    }
    assert!(got[0].keyframe && !got[1].keyframe && !got[2].keyframe);
    assert_eq!(got.iter().map(|f| f.ts90k).collect::<Vec<_>>(), [0, 3600, 7200]);
    assert!(got[0].data.starts_with(&[0, 0, 0, 1, 0x67]), "parameter sets lead the keyframe");
    assert_eq!(
        &got[2].data[..],
        &[0, 0, 0, 1, 0x41, 0x9a, 0x02, 0x1c],
        "start code made four bytes, the zero gone"
    );
    assert!(got.iter().all(|f| f.codec == VideoCodec::H264 && f.session == got[0].session));
    assert_eq!(s.codec(), Some(VideoCodec::H264));
    assert!(matches!(*s.state().borrow(), SourceState::Streaming));
    let sound = s.audio_config().expect("sound");
    assert_eq!((sound.codec, sound.sample_rate, sound.channels), (AudioCodec::Pcma, 8000, 1));

    // 2560 samples of A-law: two 1024-sample frames for clips, on the
    // pictures' clock, without a gap for the stamp one tick off.
    let first = tokio::time::timeout(Duration::from_secs(5), clips.recv()).await.unwrap().unwrap();
    let second = tokio::time::timeout(Duration::from_secs(5), clips.recv()).await.unwrap().unwrap();
    assert_eq!((first.ts, second.ts), (0, 1024));
    assert_eq!(second.ts90k, 1024 * 90_000 / 8000);
    assert_eq!(first.session, got[0].session, "sound and pictures share the connection");
    assert!(first.data.iter().all(|b| *b == 0xd5));
    assert_eq!(frames.opens.load(Ordering::SeqCst), 1);
    s.stop();
}

#[tokio::test]
async fn h265_takes_the_same_path() {
    // VPS, SPS, PPS and an IDR_W_RADL picture (types 32, 33, 34, 19).
    let vps: &[u8] = &[0x40, 0x01, 0x0c, 0x01];
    let sps: &[u8] = &[0x42, 0x01, 0x01, 0x01];
    let pps: &[u8] = &[0x44, 0x01, 0xc1, 0x72];
    let idr: &[u8] = &[0x26, 0x01, 0xaf, 0x09];
    let frames = Scripted::new(
        None,
        vec![MediaUnit::Video {
            codec: FrameCodec::H265,
            data: annexb(&[vps, sps, pps, idr], true),
            ts90k: 0,
        }],
    );
    let s = source(frames);
    let (_, mut rx) = s.subscribe();
    s.start();
    let f = tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.unwrap().unwrap();
    assert!(f.keyframe);
    assert_eq!(f.codec, VideoCodec::H265);
    assert_eq!(s.codec(), Some(VideoCodec::H265));
    s.stop();
}

/// A refused login costs one try, then waits half an hour (cameras lock
/// the client out after a few); a network change in the first minute
/// doesn't shorten it.
#[tokio::test(start_paused = true)]
async fn a_refused_login_is_one_try_per_half_hour() {
    let frames = Scripted::new(Some(FrameError::Refused("the camera said no".into())), Vec::new());
    let s = source(Arc::clone(&frames));
    s.start();
    tokio::time::sleep(Duration::from_secs(30)).await;
    assert_eq!(frames.opens.load(Ordering::SeqCst), 1);
    match &*s.state().borrow() {
        SourceState::Retrying { error, .. } => assert!(error.contains("login refused"), "{error}"),
        other => panic!("{other:?}"),
    }
    s.retry_now();
    tokio::time::sleep(Duration::from_secs(25 * 60)).await;
    assert_eq!(frames.opens.load(Ordering::SeqCst), 1, "still holding");
    tokio::time::sleep(Duration::from_secs(5 * 60)).await;
    assert_eq!(frames.opens.load(Ordering::SeqCst), 2, "tried again after 30 minutes");
    s.stop();
}

/// A camera the source doesn't speak waits half an hour too; a camera or
/// a maker's server that didn't answer is tried again on the backoff.
#[tokio::test(start_paused = true)]
async fn unsupported_waits_long_and_down_retries_soon() {
    let frames = Scripted::new(Some(FrameError::Unsupported("TUTK cameras".into())), Vec::new());
    let s = source(Arc::clone(&frames));
    s.start();
    tokio::time::sleep(Duration::from_secs(20 * 60)).await;
    assert_eq!(frames.opens.load(Ordering::SeqCst), 1, "one try in 20 minutes");
    match &*s.state().borrow() {
        SourceState::Retrying { error, .. } => {
            assert!(error.starts_with("not supported") && !error.contains("login refused"), "{error}");
        }
        other => panic!("{other:?}"),
    }
    s.stop();

    let frames = Scripted::new(Some(FrameError::Failed("the maker's servers didn't answer".into())), Vec::new());
    let s = source(Arc::clone(&frames));
    s.start();
    tokio::time::sleep(Duration::from_secs(30)).await;
    assert!(
        frames.opens.load(Ordering::SeqCst) >= 4,
        "{} tries",
        frames.opens.load(Ordering::SeqCst)
    );
    s.stop();
}

/// A camera's own source (`CameraDriver::frame_source`, ADR 0060) wins
/// over the link's scheme, and is told which stream it opens.
#[tokio::test]
async fn a_cameras_own_source_wins_over_its_links_scheme() {
    let engine = MediaEngine::start(EngineConfig {
        host_ips: vec!["127.0.0.1".parse().unwrap()],
        ..Default::default()
    })
    .await
    .unwrap();
    let by_scheme = Scripted::new(None, vec![video(&[SPS, PPS, IDR], 0)]);
    engine.add_frame_source(Arc::clone(&by_scheme) as Arc<dyn FrameSource>);
    let own = Scripted::new(None, vec![video(&[SPS, PPS, IDR], 0)]);
    engine.set_source_with(
        SourceKey::new("cam-1", StreamId::Main),
        config(),
        true,
        None,
        Some(Arc::clone(&own) as Arc<dyn FrameSource>),
    );
    // Another camera's link of that scheme goes through the scheme's.
    engine.set_source_with(SourceKey::new("cam-2", StreamId::Sub), config(), true, None, None);
    for key in [SourceKey::new("cam-1", StreamId::Main), SourceKey::new("cam-2", StreamId::Sub)] {
        let s = engine.source(&key).unwrap();
        let mut state = s.state();
        tokio::time::timeout(Duration::from_secs(5), state.wait_for(|st| *st == SourceState::Streaming))
            .await
            .unwrap()
            .unwrap();
    }
    assert_eq!(*own.asked.lock().unwrap(), [StreamId::Main]);
    assert_eq!(*by_scheme.asked.lock().unwrap(), [StreamId::Sub]);
}
