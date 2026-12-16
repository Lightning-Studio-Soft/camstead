//! Wyze cameras at home (ADR 0082) against the fake Wyze cloud and fake
//! TUTK cameras on loopback (`camstead_wyze::fake::camera`): the keys from
//! the device list, IOTC (plain and CC51) and DTLS, Wyze's challenge in
//! each status, the resolution by model, live video and sound with no yes
//! and nothing asked of Wyze's stream service, talk heard at the camera,
//! then the camera gone: nothing through the cloud until the owner allows
//! it, and then the cloud's live view; nothing secret in the log.

use std::net::SocketAddr;
use std::time::Duration;

use camstead_core::api::StreamId;
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverFactory};
use camstead_media::{Source, SourceConfig};
use camstead_tutk::codec;
use camstead_tutk::fake::Stats;
use camstead_wyze::WyzeFactory;
use camstead_wyze::fake::camera::FakeCamera;
use camstead_wyze::fake::{self, FakeDevice, FakeTutk, FakeWyze, Options as FakeOptions};
use camstead_wyze::local::{FRAME_2K, FRAME_360P, FRAME_1080P};
use serde_json::{Value, json};

const UID: &str = "FAKEWYZEUID000000001";
const ENR: &str = "Fake-Wyze-ENR-not-real-0000000001";

fn req(code: Option<&str>, channel: Option<u8>) -> ConnectRequest {
    ConnectRequest {
        host: String::new(),
        username: fake::EMAIL.into(),
        password: fake::PASSWORD.into(),
        options: json!({ "channel": channel, "makerCode": code, "makerKey": { "keyId": fake::KEY_ID, "apiKey": fake::API_KEY } }),
    }
}

/// A fake cloud whose `mac` device is at home on loopback, its fake
/// camera, and a factory that reaches cameras on that camera's port.
async fn setup(model: &str, mac: &str, cc51: bool, status: u8, audio: (u8, u32)) -> (FakeWyze, FakeCamera, WyzeFactory) {
    let cam = FakeCamera::start(
        "127.0.0.1:0".parse::<SocketAddr>().unwrap(),
        UID,
        ENR,
        mac,
        cc51,
        true,
        audio,
        status,
    )
    .await
    .unwrap();
    let mut opts = FakeOptions::default();
    opts.devices.retain(|d| d.kind == "Camera" && d.mac != mac);
    opts.devices
        .push(FakeDevice::new(mac, "At Home", model, "Camera").with_tutk(FakeTutk {
            uid: UID.into(),
            enr: ENR.into(),
            ip: "127.0.0.1".into(),
            dtls: true,
        }));
    opts.mfa = fake::Mfa::None;
    let cloud = FakeWyze::start(opts).await;
    let mut o = cloud.driver_options();
    o.tutk_port = cam.camera.addr().port();
    o.timing.linger = Duration::from_millis(300);
    o.timing.retry_after = Duration::from_millis(300);
    o.list_fresh = Duration::from_millis(100);
    (cloud, cam, WyzeFactory::new(o))
}

async fn add(f: &WyzeFactory) -> (std::sync::Arc<dyn CameraDriver>, camstead_core::driver::DriverInfo) {
    let listing = match f.connect(&req(None, None)).await.err().unwrap() {
        DriverError::ChooseChannel(d) => *d,
        other => panic!("{other:?}"),
    };
    let ch = listing.channels.iter().find(|c| c.name == "At Home").unwrap();
    assert!(ch.capabilities.local_video, "the listing says it plays at home");
    f.connect(&req(None, Some(ch.channel))).await.unwrap()
}

fn source(cam: &dyn CameraDriver, stream: StreamId) -> Source {
    let src = cam.stream_source(stream);
    let s = Source::new(SourceConfig {
        label: format!("wyze/{}", stream.as_str()),
        url: src.url,
        username: src.username,
        password: src.password,
    });
    s.set_frame_source(stream, cam.frame_source());
    s
}

async fn until(what: &str, mut f: impl FnMut() -> bool, secs: u64) {
    for _ in 0..secs * 20 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}");
}

async fn plays(cam: &dyn CameraDriver, stream: StreamId, n: u64) -> Source {
    let s = source(cam, stream);
    let mut audio = s.subscribe_audio();
    s.acquire();
    s.start();
    until("frames", || s.frames_total() >= n, 20).await;
    let sound = tokio::time::timeout(Duration::from_secs(10), audio.recv()).await;
    assert!(matches!(sound, Ok(Ok(_))), "sound");
    s
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cam_v3_at_home_plays_talks_and_falls_back_only_when_allowed() {
    let (cloud, cam, f) = setup("WYZE_CAKP2JFUS", fake::CAM, false, 3, (codec::PCML, 16_000)).await;
    let (driver, info) = add(&f).await;
    let caps = &info.capabilities;
    assert!(caps.local_video && caps.talk, "{caps:?}");
    assert_eq!(caps.cloud_video.as_deref(), Some("wyze"), "the way through the cloud stays, off");
    assert_eq!(info.extra["local"], json!(true));
    assert!(
        !info.extra.to_string().contains(ENR) && !info.extra.to_string().contains(UID),
        "no key kept"
    );
    assert!(driver.single_stream(None));
    // Live video and sound with no yes, nothing asked of Wyze's live view.
    let main = plays(&*driver, StreamId::Main, 15).await;
    assert_eq!(cloud.stats().kvs_viewers, 0);
    assert!(cloud.stats().streams.is_empty(), "no get-streams");
    assert!(Stats::get(&cam.camera.stats.logins) >= 2, "the probe, then the stream");
    assert_eq!(Stats::get(&cam.seen.refused), 0);
    assert_eq!(cam.seen.frame_sizes.lock().unwrap().last(), Some(&FRAME_1080P));
    // Talk: a 600 Hz tone at 8 kHz, heard at 16 kHz in 16-bit PCM.
    let mut talk = driver.open_talk().await.unwrap();
    assert_eq!(talk.sample_rate(), 8000);
    for i in 0..50u32 {
        let pcm: Vec<i16> = (0..160u32)
            .map(|s| ((f64::from(i * 160 + s) / 8000.0 * 600.0 * std::f64::consts::TAU).sin() * 8000.0) as i16)
            .collect();
        talk.send_pcm(&pcm).await.unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    talk.close().await;
    until("the tone heard", || Stats::get(&cam.camera.stats.talk_frames) >= 45, 5).await;
    let hz = Stats::get(&cam.camera.stats.talk_hz);
    assert!((570..=630).contains(&hz), "heard {hz} Hz");
    assert_eq!(Stats::get(&cam.camera.stats.speakers), 1, "on the stream's own session");
    main.release();
    main.stop();
    // The sub stream asks for 360p.
    let sub = plays(&*driver, StreamId::Sub, 5).await;
    assert_eq!(cam.seen.frame_sizes.lock().unwrap().last(), Some(&FRAME_360P));
    sub.release();
    sub.stop();
    // Gone from home: no video, and nothing through the cloud while off.
    cam.camera.power.set_off(true);
    cam.camera.drop_sessions();
    let s = source(&*driver, StreamId::Main);
    s.acquire();
    s.start();
    tokio::time::sleep(Duration::from_secs(8)).await;
    assert_eq!(s.frames_total(), 0);
    assert_eq!(cloud.stats().kvs_viewers, 0, "Wyze's live view never asked while off");
    // The owner allows Wyze's cloud: the camera plays through it.
    driver.set_cloud_video(true);
    until("frames through the cloud", || s.frames_total() >= 10, 30).await;
    assert!(cloud.stats().kvs_viewers >= 1);
    s.release();
    s.stop();
    driver.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_2k_doorbell_on_cc51_and_the_older_doorbell_command() {
    // The Video Doorbell v2 is 2K, its firmware newer (CC51), challenge 6.
    let (cloud, cam, f) = setup("HL_DB2", fake::DOORBELL, true, 6, (codec::PCMU, 8000)).await;
    let (driver, info) = add(&f).await;
    assert!(info.capabilities.local_video && info.capabilities.talk);
    let s = plays(&*driver, StreamId::Main, 10).await;
    assert_eq!(cam.seen.frame_sizes.lock().unwrap().last(), Some(&FRAME_2K));
    assert_eq!(cloud.stats().kvs_viewers, 0);
    s.release();
    s.stop();
    driver.close().await;
    // The first doorbell: K10052, status 1.
    let (_cloud, cam, f) = setup("WYZEDB3", "FAKE0000DB13", false, 1, (codec::PCMA, 8000)).await;
    let (driver, _) = add(&f).await;
    let s = plays(&*driver, StreamId::Main, 5).await;
    assert_eq!(cam.seen.frame_sizes.lock().unwrap().last(), Some(&FRAME_1080P));
    assert!(Stats::get(&cam.seen.accepted) >= 1);
    s.release();
    s.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_camera_not_at_home_when_added_still_adds() {
    // The device list says it's at home, but nothing answers there.
    let (_cloud, cam, f) = setup("HL_CAM4", fake::CAM, false, 3, (codec::PCMA, 8000)).await;
    cam.camera.power.set_off(true);
    let (_driver, info) = add(&f).await;
    assert!(info.capabilities.local_video && !info.capabilities.talk);
    let _: Value = info.extra.clone();
}
