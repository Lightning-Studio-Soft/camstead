//! What the driver's tests share: the fake cloud and camera, a request,
//! and playing a stream the way the hub does.
#![allow(dead_code)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use camstead_cloudkeys::VideoCodec;
use camstead_core::api::StreamId;
use camstead_core::driver::{CameraDriver, ConnectRequest};
use camstead_media::audio::AudioCodec as EngineAudio;
use camstead_media::{Source, SourceConfig, SourceState};
use camstead_xiaomi::fake::{CameraConfig, FakeAccount, FakeCamera, FakeCloud, Sound, device};
use camstead_xiaomi::{Endpoints, XiaomiFactory};
use serde_json::json;

pub const USER: &str = "qa-xiaomi@example.com";
pub const PASSWORD: &str = "fake-mi-password-1";

pub struct World {
    pub cloud: FakeCloud,
    pub camera: FakeCamera,
    pub factory: XiaomiFactory,
}

pub async fn world(codec: VideoCodec, sound: Sound, tcp: bool, code: Option<&str>) -> World {
    let localhost: SocketAddr = "127.0.0.1:0".parse().unwrap();
    // The camera is in the account's German region: the search goes past China's.
    let dev = device("100000001", "chuangmi.camera.fake01", "127.0.0.1", "de");
    let private = dev.private;
    let cloud = FakeCloud::start(
        localhost,
        vec![FakeAccount {
            user: USER.into(),
            password: PASSWORD.into(),
            code: code.map(str::to_string),
        }],
        vec![dev],
    )
    .await
    .unwrap();
    let camera = FakeCamera::start(
        localhost,
        CameraConfig {
            codec,
            sound,
            tcp,
            private,
            sign_secret: cloud.state.sign_secret.clone(),
        },
    )
    .await
    .unwrap();
    let mut ep = Endpoints::at(&cloud.url, camera.addr.port());
    ep.timeout = Duration::from_secs(2);
    World {
        factory: XiaomiFactory::with_endpoints(ep),
        cloud,
        camera,
    }
}

pub fn request(password: &str, options: serde_json::Value) -> ConnectRequest {
    ConnectRequest {
        host: "127.0.0.1".into(),
        username: USER.into(),
        password: password.into(),
        options,
    }
}

pub fn opted_in() -> serde_json::Value {
    json!({"makerCloud": true})
}

pub async fn wait_state(source: &Source, secs: u64, f: impl Fn(&SourceState) -> bool) -> SourceState {
    let mut rx = source.state();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
    loop {
        let now = rx.borrow_and_update().clone();
        if f(&now) || tokio::time::timeout_at(deadline, rx.changed()).await.is_err() {
            return now;
        }
    }
}

/// The camera's `stream` as the hub sets it up: its link, and its own frame
/// source (ADR 0059).
pub fn source_of(driver: &Arc<dyn CameraDriver>, stream: StreamId) -> Source {
    let s = driver.stream_source(stream);
    assert_eq!(s.url, format!("xiaomi://{}/{}", driver.host(), stream.as_str()));
    let source = Source::new(SourceConfig {
        label: format!("xiaomi/{}", stream.as_str()),
        url: s.url,
        username: s.username,
        password: s.password,
    });
    source.set_frame_source(stream, driver.frame_source());
    source
}

/// Plays `stream` the way the hub does and checks frames, keyframes and sound.
pub async fn plays(driver: &Arc<dyn CameraDriver>, stream: StreamId, codec: camstead_media::VideoCodec, sound: Option<(EngineAudio, u32)>) {
    let source = source_of(driver, stream);
    let (_, mut frames) = source.subscribe();
    source.start();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    let (mut got, mut keyframes) = (0, 0);
    while got < 25 {
        let f = tokio::time::timeout_at(deadline, frames.recv())
            .await
            .expect("frames in time")
            .unwrap();
        assert_eq!(f.codec, codec);
        got += 1;
        keyframes += usize::from(f.keyframe);
    }
    assert!(keyframes >= 2, "{keyframes} keyframes");
    let params = source.params().unwrap();
    assert_eq!((params.width, params.height), (320, 180));
    match sound {
        Some((c, rate)) => {
            let a = source.audio_config().expect("sound");
            assert_eq!((a.codec, a.sample_rate), (c, rate));
        }
        None => assert!(source.audio_config().is_none()),
    }
    source.stop();
}
