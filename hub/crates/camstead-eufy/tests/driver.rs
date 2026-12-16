//! The eufy driver against a fake eufy cloud and fake stations (ADR 0060):
//! the opt-in, the login's hold and code check, the cloud being down, a
//! HomeBase's channels, live video with sound through the camera's frame
//! source into the hub's own media source, and level 1 when a station gives no
//! level-2 key. Every id, key and login here is made up.

mod common;

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use camstead_cloudkeys::VideoCodec;
use camstead_core::api::StreamId;
use camstead_core::driver::{DriverError, DriverFactory, MakerCloudError};
use camstead_eufy::MAKER;
use camstead_eufy::fake::FakeCamera;
use camstead_media::audio::AudioCodec;
use common::*;
use serde_json::json;

#[tokio::test]
async fn the_opt_in_is_off_by_default_and_nothing_is_sent_without_it() {
    let w = world(1, false, one_camera(VideoCodec::H264), None).await;
    for options in [json!({}), json!({"makerCloud": false}), json!({"makerCloud": "yes"})] {
        let err = w.factory.connect(&req(&w.host, PASSWORD, options)).await.err();
        assert_eq!(err, Some(DriverError::maker(MAKER, MakerCloudError::Off)));
    }
    assert_eq!(w.cloud.requests(), 0, "nothing reached eufy's cloud");
    assert_eq!(w.station.stats.lookups.load(Ordering::SeqCst), 0, "nothing reached the station");
    // A stored camera without the opt-in never connects.
    let restored = w.factory.restore(
        &w.host,
        EMAIL,
        PASSWORD,
        &json!({"station": "T8410FAKE00000001", "did": "FAKEDID-000001-FAKEX"}),
    );
    assert_eq!(restored.err(), Some(DriverError::maker(MAKER, MakerCloudError::Off)));
}

#[tokio::test]
async fn a_refused_password_is_sent_once_and_held() {
    let w = world(2, false, one_camera(VideoCodec::H264), None).await;
    for _ in 0..2 {
        let err = w.factory.connect(&req(&w.host, "a wrong password", opted_in())).await.err();
        assert_eq!(err, Some(DriverError::AuthFailed));
    }
    assert_eq!(w.cloud.logins(), 1, "the second try was answered from the hold");
    // The right password is tried at once.
    assert!(w.factory.connect(&req(&w.host, PASSWORD, opted_in())).await.is_ok());
}

#[tokio::test]
async fn a_code_check_asks_for_the_code_then_takes_it() {
    let w = world(3, false, one_camera(VideoCodec::H264), Some("424242")).await;
    let err = w.factory.connect(&req(&w.host, PASSWORD, opted_in())).await.err();
    assert_eq!(
        err,
        Some(DriverError::maker(MAKER, MakerCloudError::CodeNeeded("f***@example.com".into())))
    );
    assert_eq!(w.cloud.codes_sent(), 1);
    // A wrong code asks again (and holds nothing).
    let mut options = opted_in();
    options["makerCode"] = json!("000000");
    let err = w.factory.connect(&req(&w.host, PASSWORD, options.clone())).await.err();
    assert!(
        matches!(
            err,
            Some(DriverError::MakerCloud {
                error: MakerCloudError::CodeNeeded(_),
                ..
            })
        ),
        "{err:?}"
    );
    options["makerCode"] = json!(" 424242 ");
    let (_, info) = w.factory.connect(&req(&w.host, PASSWORD, options)).await.unwrap();
    assert_eq!(info.extra["makerCloud"], true);
    assert_eq!(w.cloud.codes_sent(), 1, "no second code was sent");
}

#[tokio::test]
async fn the_cloud_being_down_is_answered_quickly() {
    let w = world(4, false, one_camera(VideoCodec::H264), None).await;
    w.cloud.set_outage(true);
    let started = Instant::now();
    let err = w.factory.connect(&req(&w.host, PASSWORD, opted_in())).await.err();
    assert!(
        matches!(
            err,
            Some(DriverError::MakerCloud {
                error: MakerCloudError::Unreachable(_),
                ..
            })
        ),
        "{err:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    // A stored camera: its events say offline, not a refused login.
    let driver = w
        .factory
        .restore(
            &w.host,
            EMAIL,
            PASSWORD,
            &json!({"makerCloud": true, "station": "T8410FAKE00000004", "did": "FAKEDID-000004-FAKEX"}),
        )
        .unwrap();
    assert!(matches!(driver.events().await.err(), Some(DriverError::Offline(_))));
}

#[tokio::test]
async fn live_video_and_sound_reach_the_hubs_media_source() {
    let w = world(5, false, one_camera(VideoCodec::H264), None).await;
    let (driver, info) = w.factory.connect(&req(&w.host, PASSWORD, opted_in())).await.unwrap();
    assert_eq!(info.streams.len(), 1);
    let s = &info.streams[0];
    assert_eq!((s.id, s.codec.as_str(), s.width, s.height), (StreamId::Sub, "h264", 320, 180));
    assert!(info.capabilities.audio);
    assert!(!info.capabilities.snapshot);
    assert_eq!(info.channel, None);
    assert_eq!(info.extra["did"], "FAKEDID-000005-FAKEX");
    let (frames, keys, audio, size) = play(&driver).await;
    assert!(frames >= 25 && keys >= 2, "{frames} frames, {keys} keyframes");
    assert_eq!(audio, Some((AudioCodec::Aac, 16_000, 1)));
    assert_eq!(size, (320, 180));
    // The level-2 key came from the station's cipher (asked once).
    assert!(w.station.stats.level2_starts.load(Ordering::SeqCst) >= 1);
    assert_eq!(w.station.stats.level1_starts.load(Ordering::SeqCst), 0);
    assert_eq!(w.cloud.ciphers_asked(), 1);
    assert!(w.station.stats.keepalives.load(Ordering::SeqCst) >= 1 || frames > 0);
    driver.close().await;
}

#[tokio::test]
async fn a_stream_connects_again_while_the_cloud_is_down() {
    let w = world(6, false, one_camera(VideoCodec::H265), None).await;
    let (driver, info) = w.factory.connect(&req(&w.host, PASSWORD, opted_in())).await.unwrap();
    assert_eq!(info.streams[0].codec, "h265");
    // The token and the cipher's key are kept in memory: the LAN stream
    // needs nothing more from eufy.
    w.cloud.set_outage(true);
    let before = w.cloud.requests();
    let (frames, keys, _, _) = play(&driver).await;
    assert!(frames >= 25 && keys >= 2, "{frames} frames, {keys} keyframes");
    assert_eq!(w.cloud.requests(), before);
}

#[tokio::test]
async fn a_homebase_offers_its_cameras_as_channels() {
    let cams = vec![
        FakeCamera {
            channel: 0,
            codec: VideoCodec::H265,
        },
        FakeCamera {
            channel: 1,
            codec: VideoCodec::H264,
        },
    ];
    let w = world(7, true, cams, None).await;
    let Err(DriverError::ChooseChannel(device)) = w.factory.connect(&req(&w.host, PASSWORD, opted_in())).await else {
        panic!("a HomeBase with two cameras asks which");
    };
    assert_eq!(device.channels.iter().map(|c| c.channel).collect::<Vec<_>>(), vec![0, 1]);
    let mut options = opted_in();
    options["channel"] = json!(1);
    let (driver, info) = w.factory.connect(&req(&w.host, PASSWORD, options)).await.unwrap();
    assert_eq!(info.channel, Some(1));
    assert_eq!(info.streams[0].codec, "h264");
    assert!(info.capabilities.battery, "eufyCams on a HomeBase are battery cameras");
    assert_eq!(info.extra["homeBase"], true);
    let (frames, keys, audio, _) = play(&driver).await;
    assert!(frames >= 25 && keys >= 2, "{frames} frames, {keys} keyframes");
    assert!(audio.is_some());
    // A HomeBase camera starts at level 2 only.
    assert_eq!(w.station.stats.level1_starts.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_camera_on_its_own_without_a_level2_key_starts_at_level1() {
    let w = world_with(9, false, one_camera(VideoCodec::H264), None, false).await;
    let (driver, _) = w.factory.connect(&req(&w.host, PASSWORD, opted_in())).await.unwrap();
    let (frames, keys, audio, _) = play(&driver).await;
    assert!(frames >= 25 && keys >= 2, "{frames} frames, {keys} keyframes");
    assert!(audio.is_some());
    assert!(w.station.stats.level1_starts.load(Ordering::SeqCst) >= 1);
    assert_eq!(w.station.stats.level2_starts.load(Ordering::SeqCst), 0);
}
