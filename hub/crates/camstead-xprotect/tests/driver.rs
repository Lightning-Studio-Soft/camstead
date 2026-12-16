//! The XProtect driver against the fake API Gateway (ADR 0098): the probe
//! without a login, a wrong password and a wrong Windows password each
//! sent once, a Windows user's token by NTLM, the cameras as channels (a
//! disabled one refused), live video and sound over WebRTC (main and sub,
//! one session for a camera with one stream), an older server's video-only
//! sessions, a session's token renewed and the session ended after its
//! viewer, a live JPEG, events as detections with a resumed session, and
//! nothing of the login in what a camera keeps.

use std::time::Duration;

use camstead_core::api::{Detection, StreamId};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory};
use camstead_core::frames::{FrameCodec, MediaUnit};
use camstead_xprotect::api::Timing;
use camstead_xprotect::events::{MOTION_STARTED, MOTION_STOPPED};
use camstead_xprotect::fake::{
    FakeXprotect, Options as FakeOptions, PASSWORD, PERSON_STARTED, PERSON_STOPPED, RECORDING_STARTED, USER, VEHICLE_DETECTED,
    WINDOWS_PASSWORD, WINDOWS_USER,
};
use camstead_xprotect::{Options, XprotectFactory};
use futures::StreamExt;
use serde_json::json;
use std::sync::Arc;

fn req(host: &str, user: &str, password: &str, channel: Option<u8>) -> ConnectRequest {
    ConnectRequest {
        host: host.into(),
        username: user.into(),
        password: password.into(),
        options: json!({ "channel": channel }),
    }
}

fn factory() -> XprotectFactory {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    XprotectFactory::new(Options {
        timing: Timing {
            cameras_fresh: Duration::from_millis(200),
            renew_before: Duration::from_secs(4),
            pulse: Duration::from_millis(500),
            ..Timing::default()
        },
        session: camstead_cloudkeys::session::Timing {
            linger: Duration::from_millis(200),
            ..camstead_cloudkeys::session::Timing::default()
        },
        ..Options::default()
    })
}

/// Reads `want` pictures (and the sound that comes with them).
async fn play(cam: &Arc<dyn CameraDriver>, stream: StreamId, want: usize) -> (usize, usize) {
    let source = cam.frame_source().expect("a frame source");
    let link = cam.stream_source(stream);
    assert!(link.password.is_empty() && link.username.is_empty(), "no login in the link");
    let mut units = source.open(stream, &link).await.unwrap();
    let (mut video, mut sound) = (0, 0);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    while video < want {
        let u = tokio::time::timeout_at(deadline, units.next())
            .await
            .expect("pictures in time")
            .expect("open")
            .expect("a unit");
        match u {
            MediaUnit::Video { codec, .. } => {
                assert_eq!(codec, FrameCodec::H264);
                video += 1;
            }
            MediaUnit::Audio { .. } => sound += 1,
        }
    }
    (video, sound)
}

async fn until(what: &str, secs: u64, mut ok: impl FnMut() -> bool) {
    for _ in 0..secs * 20 {
        if ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}");
}

#[tokio::test]
async fn wrong_logins_are_sent_once() {
    let fake = FakeXprotect::start(FakeOptions::default()).await;
    let f = factory();
    for _ in 0..3 {
        assert_eq!(
            f.connect(&req(&fake.host(), USER, "wrong", None)).await.err(),
            Some(DriverError::AuthFailed)
        );
        assert_eq!(
            f.connect(&req(&fake.host(), WINDOWS_USER, "wrong", None)).await.err(),
            Some(DriverError::AuthFailed)
        );
    }
    let s = fake.stats();
    assert_eq!((s.refused, s.windows_refused, s.challenges), (1, 1, 1));
    assert_eq!(f.held(), 2);
    // Not an XProtect: nothing sent.
    assert!(matches!(
        f.connect(&req("127.0.0.1:9", USER, PASSWORD, None)).await.err(),
        Some(DriverError::Offline(_))
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn its_cameras_are_channels_and_play_with_sound() {
    let fake = FakeXprotect::start(FakeOptions::default()).await;
    let f = factory();
    let Err(DriverError::ChooseChannel(device)) = f.connect(&req(&fake.host(), USER, PASSWORD, None)).await else {
        panic!("no channels");
    };
    let names: Vec<(&str, bool)> = device.channels.iter().map(|c| (c.name.as_str(), c.online)).collect();
    assert_eq!(names, [("Back yard", false), ("Driveway", true), ("Front door", true)]);
    assert!(matches!(
        f.connect(&req(&fake.host(), USER, PASSWORD, Some(0))).await.err(),
        Some(DriverError::Unsupported(_))
    ));
    let (cam, info) = f.connect(&req(&fake.host(), USER, PASSWORD, Some(2))).await.unwrap();
    assert_eq!((info.name.as_str(), info.channel), ("Front door", Some(2)));
    assert_eq!(info.model.as_deref(), Some("AXIS P3245-LVE"));
    assert_eq!(
        info.streams.iter().map(|s| (s.id, s.codec.as_str(), s.width)).collect::<Vec<_>>(),
        [(StreamId::Main, "h264", 320), (StreamId::Sub, "h264", 320)]
    );
    assert!(info.capabilities.audio && info.capabilities.snapshot);
    let extra = info.extra.to_string();
    assert!(!extra.contains(PASSWORD) && !extra.contains("fake-token"), "{extra}");
    assert_eq!(info.extra["form"], "device");
    assert_eq!(info.extra["camera"], fake.camera(0).id);
    // The add looked at both streams, then let them go.
    assert_eq!(fake.stats().device_sessions, 2);
    // Main and sub: a session each, with sound.
    let (video, sound) = play(&cam, StreamId::Main, 20).await;
    assert!(video >= 20 && sound > 0, "{video} pictures, {sound} sound");
    let (video, _) = play(&cam, StreamId::Sub, 10).await;
    assert!(video >= 10);
    assert_eq!(f.held(), 0);
    let s = fake.stats();
    assert!(s.answers >= 4 && s.candidates_in >= 4 && s.candidate_reads >= 4, "{s:?}");
    // A live picture.
    let jpeg = cam.snapshot(StreamId::Main).await.unwrap();
    assert!(jpeg.starts_with(&[0xff, 0xd8]));
    // Nobody watches: XProtect's sessions end with their media.
    until("the sessions ended", 30, || fake.stats().sessions_now == 0).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_stream_is_one_session_and_an_older_server_sends_video_only() {
    let fake = FakeXprotect::start(FakeOptions {
        device_id: false,
        ..FakeOptions::default()
    })
    .await;
    let f = factory();
    // The Front door's microphone is there, but the server is older.
    let (_, info) = f.connect(&req(&fake.host(), USER, PASSWORD, Some(2))).await.unwrap();
    assert!(!info.capabilities.audio);
    assert_eq!(info.extra["form"], "camera");
    // Driveway: one stream, so main and sub are one session.
    let (cam, info) = f.connect(&req(&fake.host(), USER, PASSWORD, Some(1))).await.unwrap();
    assert_eq!(info.name, "Driveway");
    assert!(info.extra["sub"].is_null() && !info.capabilities.audio);
    let started = fake.stats().sessions_started;
    let source = cam.frame_source().unwrap();
    let mut main = source.open(StreamId::Main, &cam.stream_source(StreamId::Main)).await.unwrap();
    let mut sub = source.open(StreamId::Sub, &cam.stream_source(StreamId::Sub)).await.unwrap();
    for _ in 0..5 {
        assert!(matches!(main.next().await, Some(Ok(MediaUnit::Video { .. }))));
        assert!(matches!(sub.next().await, Some(Ok(MediaUnit::Video { .. }))));
    }
    assert_eq!(fake.stats().sessions_started, started + 1, "one session for both");
    assert!(fake.stats().device_refused >= 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_windows_user_by_ntlm_and_a_sessions_token_renewed() {
    let fake = FakeXprotect::start(FakeOptions {
        tls: true,
        token_secs: 6,
        ..FakeOptions::default()
    })
    .await;
    let f = factory();
    let (cam, info) = f
        .connect(&req(&fake.host(), WINDOWS_USER, WINDOWS_PASSWORD, Some(1)))
        .await
        .unwrap();
    assert_eq!(info.name, "Driveway");
    assert_eq!(info.extra["tls"], true);
    assert_eq!(
        info.extra["pin"].as_str(),
        fake.fingerprint.as_deref(),
        "its own certificate, pinned"
    );
    assert!(!info.extra.to_string().contains(WINDOWS_PASSWORD));
    let s = fake.stats();
    assert!(s.windows_tokens >= 1 && s.tokens == 0 && s.windows_refused == 0, "{s:?}");
    // Watched past the token's life: the session's token renewed, and a
    // new token taken (the old one ran out).
    let source = cam.frame_source().unwrap();
    let mut units = source.open(StreamId::Main, &cam.stream_source(StreamId::Main)).await.unwrap();
    let until_at = tokio::time::Instant::now() + Duration::from_secs(9);
    let mut pictures = 0;
    while tokio::time::Instant::now() < until_at {
        if let Ok(Some(Ok(MediaUnit::Video { .. }))) = tokio::time::timeout(Duration::from_secs(2), units.next()).await {
            pictures += 1;
        }
    }
    assert!(pictures > 50, "{pictures}");
    let s = fake.stats();
    assert!(s.token_patches >= 1 && s.windows_tokens >= 2, "{s:?}");
    // Restored from what it keeps: the same server, the same login.
    let restored = f.restore(&fake.host(), WINDOWS_USER, WINDOWS_PASSWORD, &info.extra).unwrap();
    assert!(restored.snapshot(StreamId::Sub).await.is_ok());
}

async fn next(e: &mut futures::stream::BoxStream<'static, DriverEvent>) -> Vec<Detection> {
    match tokio::time::timeout(Duration::from_secs(5), e.next()).await {
        Ok(Some(DriverEvent::Detections(d))) => d.into_iter().collect(),
        other => panic!("{other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn events_are_detections_and_a_session_resumes() {
    let fake = FakeXprotect::start(FakeOptions::default()).await;
    let f = factory();
    let (cam, _) = f.connect(&req(&fake.host(), USER, PASSWORD, Some(2))).await.unwrap();
    let front = fake.camera(0).id;
    let driveway = fake.camera(1).id;
    let mut events = cam.events().await.unwrap();
    fake.event(&front, MOTION_STARTED);
    assert_eq!(next(&mut events).await, [Detection::Motion]);
    // Another camera's and a recording's events aren't this camera's news.
    fake.event(&driveway, PERSON_STARTED);
    fake.event(&front, RECORDING_STARTED);
    fake.event(&front, PERSON_STARTED);
    assert_eq!(next(&mut events).await, [Detection::Motion, Detection::Person]);
    fake.event(&front, MOTION_STOPPED);
    assert_eq!(next(&mut events).await, [Detection::Person]);
    fake.event(&front, PERSON_STOPPED);
    assert_eq!(next(&mut events).await, Vec::<Detection>::new());
    fake.event(&front, VEHICLE_DETECTED);
    assert_eq!(next(&mut events).await, [Detection::Vehicle]);
    assert_eq!(next(&mut events).await, Vec::<Detection>::new(), "a moment ends by itself");
    // The gateway restarts: the stream ends; the next one resumes and gets
    // what came in between.
    fake.drop_sockets();
    assert!(tokio::time::timeout(Duration::from_secs(5), events.next()).await.unwrap().is_none());
    fake.event(&front, MOTION_STARTED);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let mut events = cam.events().await.unwrap();
    let s = fake.stats();
    assert_eq!((s.subscriptions, s.resumed), (1, 1), "{s:?}");
    assert_eq!(next(&mut events).await, [Detection::Motion], "the missed event");
}
