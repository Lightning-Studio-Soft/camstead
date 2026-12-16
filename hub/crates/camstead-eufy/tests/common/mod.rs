//! What the eufy driver's tests share: a fake account with one fake
//! station, and playing a camera through the hub's media source. Every id,
//! key and login here is made up.

#![allow(dead_code)]

use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use camstead_cloudkeys::{LoginHold, VideoCodec};
use camstead_core::api::StreamId;
use camstead_core::driver::{CameraDriver, ConnectRequest};
use camstead_eufy::fake::{FakeAccount, FakeCamera, FakeCloud, FakeStation, StationConfig, cipher_list, device_records};
use camstead_eufy::session::Timing;
use camstead_eufy::{Endpoints, EufyFactory, crypto};
use camstead_media::audio::AudioCodec;
use camstead_media::{Source, SourceConfig};
use serde_json::{Value, json};

pub const EMAIL: &str = "fake.owner@example.com";
pub const PASSWORD: &str = "correct horse fake 42";

pub struct World {
    pub cloud: FakeCloud,
    pub station: FakeStation,
    pub factory: EufyFactory,
    pub host: String,
}

/// A fake account with one station: a camera on its own (encrypted video)
/// or a HomeBase with `cameras`. `n` keeps each test's P2P id its own.
pub async fn world(n: u32, home_base: bool, cameras: Vec<FakeCamera>, code: Option<&str>) -> World {
    world_with(n, home_base, cameras, code, true).await
}

/// [`world`]; `ciphers` false: the cloud has no key for the station's cipher.
pub async fn world_with(n: u32, home_base: bool, cameras: Vec<FakeCamera>, code: Option<&str>, ciphers: bool) -> World {
    let ip: IpAddr = "127.0.0.1".parse().unwrap();
    let cfg = StationConfig {
        ip,
        lookup_port: 0,
        sn: format!("T8410FAKE{n:08}"),
        did: format!("FAKEDID-{n:06}-FAKEX"),
        cipher_id: 7,
        ecc: crypto::new_ec_key(),
        cameras,
        home_base,
        encrypt_video: !home_base,
        reorder_every: Some(7),
    };
    let station = FakeStation::start(cfg.clone()).await.unwrap();
    let cloud = FakeCloud::start(
        0,
        vec![FakeAccount {
            email: EMAIL.into(),
            password: PASSWORD.into(),
            code: code.map(str::to_string),
        }],
        device_records(&cfg),
        if ciphers { cipher_list(&cfg) } else { Default::default() },
    )
    .await
    .unwrap();
    let factory = EufyFactory::with(
        Endpoints::local(&cloud.url(), station.lookup.port()),
        LoginHold::with_hold(Duration::from_secs(60)),
        Timing::default(),
    );
    World {
        cloud,
        station,
        factory,
        host: ip.to_string(),
    }
}

pub fn one_camera(codec: VideoCodec) -> Vec<FakeCamera> {
    vec![FakeCamera { channel: 0, codec }]
}

pub fn req(host: &str, password: &str, options: Value) -> ConnectRequest {
    ConnectRequest {
        host: host.into(),
        username: EMAIL.into(),
        password: password.into(),
        options,
    }
}

pub fn opted_in() -> Value {
    json!({"makerCloud": true})
}

/// Plays the camera's stream through the hub's media source: the frames
/// and keyframes it saw (25 at most), the sound's codec, rate and
/// channels, and the picture's size.
pub async fn play(driver: &Arc<dyn CameraDriver>) -> (usize, usize, Option<(AudioCodec, u32, u8)>, (u32, u32)) {
    let s = driver.stream_source(StreamId::Sub);
    assert!(s.url.starts_with("eufy://"), "{}", s.url);
    let source = Source::new(SourceConfig {
        label: "eufy/sub".into(),
        url: s.url,
        username: s.username,
        password: s.password,
    });
    // The camera's own frame source, as the hub sets it (ADR 0059).
    source.set_frame_source(StreamId::Sub, driver.frame_source());
    let (_, mut frames) = source.subscribe();
    source.start();
    let (mut got, mut keys) = (0, 0);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    while got < 25 {
        let Ok(Ok(f)) = tokio::time::timeout_at(deadline, frames.recv()).await else {
            break;
        };
        got += 1;
        keys += usize::from(f.keyframe);
    }
    let audio = source.audio_config().map(|a| (a.codec, a.sample_rate, a.channels));
    let size = source.params().map_or((0, 0), |p| (p.width, p.height));
    source.stop();
    (got, keys, audio, size)
}
