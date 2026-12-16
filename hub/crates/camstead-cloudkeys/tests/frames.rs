//! A driver's feeds through the hub's own media source (ADR 0059, 0060): a
//! feed of test-pattern frames and a tone, opened by `camstead_media::Source`
//! through [`FeedFrames`] as the hub opens any camera's stream. And what the
//! engine does when the maker refuses the login, its servers are down, or
//! the camera isn't one the driver speaks.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_cloudkeys::sound::alaw;
use camstead_cloudkeys::testing::{FPS, pattern, tone};
use camstead_cloudkeys::{AudioCodec, AudioFormat, FeedError, FeedFrames, FeedOpener, Unit, UnitSource, VideoCodec};
use camstead_core::api::StreamId;
use camstead_core::frames::FrameSource;
use camstead_media::audio::AudioCodec as EngineAudio;
use camstead_media::{Source, SourceConfig, SourceState};

/// A camera that plays the pattern in real time, with a tone as G.711
/// (20 ms frames); AAC is left to the eufy tests.
struct Pattern {
    codec: VideoCodec,
    units: Vec<Bytes>,
    sound: Option<AudioFormat>,
    next_video: usize,
    video_ms: u64,
    audio_ms: u64,
    sample: u64,
    started: tokio::time::Instant,
}

#[async_trait]
impl UnitSource for Pattern {
    async fn next(&mut self) -> Result<Unit, FeedError> {
        let audio_due = self.sound.is_some() && self.audio_ms < self.video_ms;
        let at = if audio_due { self.audio_ms } else { self.video_ms };
        tokio::time::sleep_until(self.started + Duration::from_millis(at)).await;
        if audio_due {
            let format = self.sound.clone().expect("sound");
            let pcm = tone(format.sample_rate, 20, self.sample);
            self.sample += pcm.len() as u64;
            self.audio_ms += 20;
            return Ok(Unit::Audio {
                format,
                data: pcm.into_iter().map(alaw).collect::<Vec<u8>>().into(),
                ts_ms: 5000 + at,
            });
        }
        let data = self.units[self.next_video % self.units.len()].clone();
        self.next_video += 1;
        self.video_ms += u64::from(1000 / FPS);
        Ok(Unit::Video {
            codec: self.codec,
            keyframe: camstead_cloudkeys::feed::is_keyframe(self.codec, &data),
            data,
            ts_ms: 5000 + at,
        })
    }
}

enum Behaviour {
    Play(VideoCodec, Option<AudioFormat>),
    Fail(FeedError),
}

struct Opener {
    behaviour: Behaviour,
    opens: AtomicUsize,
    asked: Mutex<Vec<StreamId>>,
}

#[async_trait]
impl FeedOpener for Opener {
    async fn open(&self, stream: StreamId) -> Result<Box<dyn UnitSource>, FeedError> {
        self.opens.fetch_add(1, Ordering::SeqCst);
        self.asked.lock().unwrap().push(stream);
        let (codec, sound) = match &self.behaviour {
            Behaviour::Play(c, s) => (*c, s.clone()),
            Behaviour::Fail(e) => return Err(e.clone()),
        };
        Ok(Box::new(Pattern {
            codec,
            units: pattern(codec),
            sound,
            next_video: 0,
            video_ms: 0,
            audio_ms: 0,
            sample: 0,
            started: tokio::time::Instant::now(),
        }))
    }
}

fn opener(behaviour: Behaviour) -> Arc<Opener> {
    Arc::new(Opener {
        behaviour,
        opens: AtomicUsize::new(0),
        asked: Mutex::new(Vec::new()),
    })
}

/// The camera's `stream` as the hub sets it up: the driver's link, its
/// frame source.
fn source_for(opener: &Arc<Opener>, stream: StreamId) -> Source {
    let frames = FeedFrames::new("test", Arc::clone(opener) as Arc<dyn FeedOpener>);
    let link = frames.link("192.168.1.40", stream);
    assert_eq!(link.url, format!("test://192.168.1.40/{}", stream.as_str()));
    let source = Source::new(SourceConfig {
        label: format!("test/{}", stream.as_str()),
        url: link.url,
        username: link.username,
        password: link.password,
    });
    source.set_frame_source(stream, Some(frames as Arc<dyn FrameSource>));
    source
}

/// Waits for the source's state to match, for up to `secs`.
async fn wait_state(source: &Source, secs: u64, f: impl Fn(&SourceState) -> bool) -> SourceState {
    let mut rx = source.state();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
    loop {
        let now = rx.borrow_and_update().clone();
        if f(&now) {
            return now;
        }
        if tokio::time::timeout_at(deadline, rx.changed()).await.is_err() {
            return now;
        }
    }
}

#[tokio::test]
async fn the_engine_plays_a_feed_with_its_sound() {
    for (codec, sound, engine) in [
        (VideoCodec::H264, AudioFormat::g711(AudioCodec::Pcma, 8000, 1), EngineAudio::Pcma),
        (VideoCodec::H265, AudioFormat::g711(AudioCodec::Pcma, 16000, 1), EngineAudio::Pcma),
    ] {
        let o = opener(Behaviour::Play(codec, Some(sound.clone())));
        let source = source_for(&o, StreamId::Main);
        let (_, mut frames) = source.subscribe();
        let mut aac = source.subscribe_aac();
        source.start();
        let mut got = 0;
        let mut keyframes = 0;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while got < 25 {
            let f = tokio::time::timeout_at(deadline, frames.recv())
                .await
                .expect("frames in time")
                .unwrap();
            got += 1;
            keyframes += usize::from(f.keyframe);
            assert_eq!(
                f.codec,
                if codec == VideoCodec::H264 {
                    camstead_media::VideoCodec::H264
                } else {
                    camstead_media::VideoCodec::H265
                }
            );
        }
        assert!(keyframes >= 2, "{codec:?}: {keyframes} keyframes in 25 frames");
        let config = source.audio_config().expect("sound");
        assert_eq!((config.codec, config.sample_rate, config.channels), (engine, sound.sample_rate, 1));
        // The clips' copy of the sound comes through too.
        let a = tokio::time::timeout(Duration::from_secs(3), aac.recv())
            .await
            .expect("sound in time")
            .unwrap();
        assert_eq!(a.sample_rate, sound.sample_rate);
        let params = source.params().expect("parameters from the SPS");
        assert_eq!((params.width, params.height), (320, 180));
        assert_eq!(o.opens.load(Ordering::SeqCst), 1);
        assert_eq!(*o.asked.lock().unwrap(), [StreamId::Main], "the stream the engine started");
        source.stop();
    }
}

#[tokio::test]
async fn a_feed_without_sound_plays_video() {
    let source = source_for(&opener(Behaviour::Play(VideoCodec::H264, None)), StreamId::Sub);
    source.start();
    let state = wait_state(&source, 10, |s| *s == SourceState::Streaming).await;
    assert_eq!(state, SourceState::Streaming);
    assert!(source.audio_config().is_none());
    source.stop();
}

#[tokio::test(start_paused = true)]
async fn refusals_and_outages_reach_the_engine_as_its_own_errors() {
    // The maker refused the account: a refused login, which the engine
    // holds for 30 minutes.
    let o = opener(Behaviour::Fail(FeedError::Refused));
    let source = source_for(&o, StreamId::Sub);
    source.start();
    let state = wait_state(&source, 10, |s| matches!(s, SourceState::Retrying { .. })).await;
    let SourceState::Retrying { error, .. } = state else {
        panic!("{state:?}")
    };
    assert!(error.contains("login refused"), "{error}");
    tokio::time::sleep(Duration::from_secs(20 * 60)).await;
    assert_eq!(o.opens.load(Ordering::SeqCst), 1, "held");
    source.stop();

    // Its servers are down: the engine retries on its backoff.
    let o = opener(Behaviour::Fail(FeedError::CloudDown("timed out".into())));
    let source = source_for(&o, StreamId::Sub);
    source.start();
    let state = wait_state(&source, 10, |s| matches!(s, SourceState::Retrying { attempt: 2.., .. })).await;
    let SourceState::Retrying { error, .. } = state else {
        panic!("{state:?}")
    };
    assert!(error.contains("timed out") && !error.contains("login refused"), "{error}");
    assert!(o.opens.load(Ordering::SeqCst) >= 2);
    source.stop();

    // A camera the driver doesn't speak: a long wait, not a refusal.
    let o = opener(Behaviour::Fail(FeedError::Unsupported("TUTK cameras".into())));
    let source = source_for(&o, StreamId::Sub);
    source.start();
    let state = wait_state(&source, 10, |s| matches!(s, SourceState::Retrying { .. })).await;
    assert!(
        matches!(&state, SourceState::Retrying { error, .. } if error.starts_with("not supported") && error.contains("TUTK")),
        "{state:?}"
    );
    tokio::time::sleep(Duration::from_secs(20 * 60)).await;
    assert_eq!(o.opens.load(Ordering::SeqCst), 1, "held");
    source.stop();
}
