//! The Verkada driver against the fake Verkada API (`camstead_verkada::fake`):
//! a wrong key held, the organization's cameras a page at a time in the
//! order Verkada added them, only the key kept, no video before the owner
//! turns it on, then live HLS (fMP4 with an AAC tone) through the camera's
//! frame source with one streaming token for the organization, the main
//! and sub streams at Verkada's two resolutions, ended when nobody watches;
//! Verkada's HEVC when H.264 isn't served, AES-128 segments; tokens lapsing,
//! the key revoked and a new one given; motion and people polled; the rate
//! limit honoured; thumbnails.

use std::time::Duration;

use camstead_core::api::{Detection, DeviceKind, StreamId};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, KEEP_AS_PASSWORD};
use camstead_media::{Source, SourceConfig, VideoCodec};
use camstead_verkada::VerkadaFactory;
use camstead_verkada::fake::{API_KEY, FakeVerkada, ORG_ID, Options as FakeOptions, Stats};
use futures::StreamExt;
use serde_json::json;

fn factory(fake: &FakeVerkada) -> VerkadaFactory {
    let mut opts = fake.driver_options();
    opts.timing.linger = Duration::from_millis(300);
    opts.poll_every = Duration::from_millis(200);
    opts.recheck = Duration::from_millis(500);
    opts.cameras_fresh = Duration::from_millis(100);
    VerkadaFactory::new(opts)
}

fn req(key: &str, channel: Option<u8>) -> ConnectRequest {
    ConnectRequest {
        host: String::new(),
        username: ORG_ID.into(),
        password: key.into(),
        options: json!({ "channel": channel }),
    }
}

async fn until(what: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..600 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}");
}

async fn until_fake(fake: &FakeVerkada, what: &str, ok: impl Fn(&Stats) -> bool) {
    for _ in 0..600 {
        if ok(&fake.stats()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}: {:?}", fake.stats());
}

fn source_of(cam: &dyn CameraDriver, stream: StreamId) -> Source {
    let src = cam.stream_source(stream);
    assert_eq!(src.url, format!("verkada://{}/{}", cam.host(), stream.as_str()));
    let source = Source::new(SourceConfig {
        label: format!("lobby/{}", stream.as_str()),
        url: src.url,
        username: src.username,
        password: src.password,
    });
    source.set_frame_source(stream, cam.frame_source());
    source
}

async fn next_event(events: &mut futures::stream::BoxStream<'static, DriverEvent>, what: &str) -> DriverEvent {
    tokio::time::timeout(Duration::from_secs(8), events.next())
        .await
        .unwrap_or_else(|_| panic!("{what} in time"))
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_verkada_camera_from_its_key_to_live_video() {
    let fake = FakeVerkada::start(FakeOptions::default()).await;
    let f = factory(&fake);

    // A key Verkada refuses, then the same again: held, nothing sent.
    assert_eq!(f.connect(&req("not-a-key", None)).await.err().unwrap(), DriverError::AuthFailed);
    assert_eq!(fake.stats().refused_keys, 1);
    assert_eq!(f.connect(&req("not-a-key", None)).await.err().unwrap(), DriverError::AuthFailed);
    assert_eq!(fake.stats().token_requests, 1, "a refused key isn't tried again at once");
    // Not an organization's id.
    let bad = ConnectRequest {
        username: "not an id".into(),
        ..req(API_KEY, None)
    };
    assert!(matches!(f.connect(&bad).await.err().unwrap(), DriverError::InvalidSetting(_)));

    // The key: the organization's cameras, two to a page, in the order added.
    let Err(DriverError::ChooseChannel(device)) = f.connect(&req(API_KEY, None)).await else {
        panic!("a listing");
    };
    assert_eq!(fake.stats().device_pages, 2, "both pages read");
    assert_eq!(device.kind, DeviceKind::Account);
    let names: Vec<&str> = device.channels.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Lobby", "Loading Dock", "Front Desk"]);
    assert_eq!(device.channels[0].model.as_deref(), Some("Verkada CD52, HQ"));
    assert_eq!(device.channels[2].model.as_deref(), Some("Verkada CD42, Annex"));

    let (cam, info) = f.connect(&req(API_KEY, Some(0))).await.unwrap();
    assert_eq!(fake.stats().token_requests, 2, "the listing's token serves the add");
    assert_eq!(info.name, "Lobby");
    assert_eq!(info.capabilities.cloud_video.as_deref(), Some("verkada"));
    assert!(info.capabilities.detections.contains(&Detection::Person));
    assert_eq!(info.extra["camera"], json!(fake.options().cameras[0].id));
    assert_eq!(info.extra["region"], json!("us"));
    assert!(info.extra.get(KEEP_AS_PASSWORD).is_none(), "the key itself is what's kept");
    assert_eq!(info.serial.as_deref(), Some("FAKE-7C1E"));

    // A snapshot: Verkada's latest thumbnail, hi-res for main.
    assert!(cam.snapshot(StreamId::Main).await.unwrap().starts_with(&[0xff, 0xd8]));
    assert!(cam.snapshot(StreamId::Sub).await.unwrap().starts_with(&[0xff, 0xd8]));
    assert_eq!(fake.stats().thumbnails, 2);
    assert!(cam.snapshot(StreamId::Main).await.is_ok());
    assert_eq!(fake.stats().thumbnails, 2, "a thumbnail serves 30 s");

    // No video before the owner turns it on: nothing asked of Verkada.
    let source = source_of(cam.as_ref(), StreamId::Main);
    source.acquire();
    source.start();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(source.frames_total(), 0);
    assert_eq!((fake.stats().jwt_requests, fake.stats().playlists), (0, 0));
    source.release();
    source.stop();

    // Turned on: Verkada's live HLS, video and sound into the hub.
    cam.set_cloud_video(true);
    let main = source_of(cam.as_ref(), StreamId::Main);
    let mut aac = main.subscribe_aac();
    main.acquire();
    main.start();
    let (_, mut frames) = main.subscribe();
    let first = tokio::time::timeout(Duration::from_secs(30), frames.recv())
        .await
        .expect("a frame in time")
        .unwrap();
    assert!(first.keyframe);
    assert_eq!(first.codec, VideoCodec::H264, "H.264 asked first");
    until("30 frames", || main.frames_total() >= 30).await;
    tokio::time::timeout(Duration::from_secs(10), aac.recv())
        .await
        .expect("sound in time")
        .unwrap();
    // The sub stream: Verkada's low resolution, on the same streaming token.
    let sub = source_of(cam.as_ref(), StreamId::Sub);
    sub.acquire();
    sub.start();
    until("the sub plays", || sub.frames_total() >= 15).await;
    let s = fake.stats();
    assert_eq!(s.jwt_requests, 1, "one streaming token for both: {s:?}");
    let id = &fake.options().cameras[0].id;
    assert!(s.streams.contains_key(&format!("{id}/high/h264")) && s.streams.contains_key(&format!("{id}/low/h264")));
    assert_eq!((s.stale_jwts, s.misplaced, s.writes), (0, 0, 0));

    // Paced as a camera sends it: about 10 frames a second, not bursts.
    let (at, n) = (std::time::Instant::now(), main.frames_total());
    tokio::time::sleep(Duration::from_secs(4)).await;
    let rate = (main.frames_total() - n) as f64 / at.elapsed().as_secs_f64();
    assert!((6.0..=14.0).contains(&rate), "{rate} frames a second");

    // The streaming token lapses mid-stream: a new one, the video goes on.
    fake.expire_jwt();
    let n = main.frames_total();
    until_fake(&fake, "a new streaming token", |s| s.jwt_requests >= 2).await;
    until("video after the new token", || main.frames_total() >= n + 40).await;
    assert!(fake.stats().jwt_requests <= 3, "{:?}", fake.stats());

    // Nobody watches: the stream stops.
    for s in [&main, &sub] {
        s.release();
        s.stop();
    }
    drop(main);
    drop(sub);
    until_fake(&fake, "nothing fetched", |s| s.active.is_empty()).await;
    let fetched = fake.stats().segments;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(fake.stats().segments, fetched, "no segment while nobody watches");

    // Turned off again: none while off.
    cam.set_cloud_video(false);
    let source = source_of(cam.as_ref(), StreamId::Main);
    source.acquire();
    source.start();
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(source.frames_total(), 0);
    source.release();
    source.stop();
    assert_eq!(fake.stats().writes, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hevc_when_verkada_serves_no_h264_and_aes_segments() {
    let fake = FakeVerkada::start(FakeOptions::default()).await;
    fake.set_hevc_only(true);
    fake.set_encrypt(true);
    let f = factory(&fake);
    let (cam, _) = f.connect(&req(API_KEY, Some(2))).await.unwrap();
    cam.set_cloud_video(true);
    let main = source_of(cam.as_ref(), StreamId::Main);
    main.acquire();
    main.start();
    let (_, mut frames) = main.subscribe();
    let first = tokio::time::timeout(Duration::from_secs(30), frames.recv())
        .await
        .expect("a frame in time")
        .unwrap();
    assert_eq!(first.codec, VideoCodec::H265);
    until("30 frames", || main.frames_total() >= 30).await;
    let s = fake.stats();
    assert!(s.keys_served >= 1, "the segments' key fetched: {s:?}");
    let id = &fake.options().cameras[2].id;
    assert!(s.streams.contains_key(&format!("{id}/high/hevc")), "{s:?}");
    main.release();
    main.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tokens_lapse_the_key_is_revoked_and_a_new_one_given() {
    let fake = FakeVerkada::start(FakeOptions::default()).await;
    let f = factory(&fake);
    let (cam, _) = f.connect(&req(API_KEY, Some(0))).await.unwrap();
    let (other, _) = f.connect(&req(API_KEY, Some(1))).await.unwrap();
    let mut updates = other.login_updates().unwrap();

    // The API token lapses: a new one from the key, once.
    fake.expire();
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(cam.refresh_info().await.unwrap().is_some());
    assert_eq!(fake.stats().stale_tokens, 1);
    let tokens = fake.stats().token_requests;
    assert!(other.refresh_info().await.unwrap().is_some());
    assert_eq!(fake.stats().token_requests, tokens, "the organization shares it");

    // The key revoked in Command: auth_failed, and nothing more is tried.
    fake.revoke();
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(cam.refresh_info().await.err().unwrap(), DriverError::AuthFailed);
    let tried = fake.stats().token_requests;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(other.refresh_info().await.err().unwrap(), DriverError::AuthFailed);
    assert_eq!(fake.stats().token_requests, tried, "a revoked key isn't sent again");

    // A new key given for one camera (the hub's check of a new password):
    // every camera of the organization takes it.
    let key = fake.new_key();
    let checked = f.check_login(&req(&key, Some(0))).await.unwrap();
    assert_eq!(checked.name, "Lobby");
    let got = tokio::time::timeout(Duration::from_secs(5), updates.next()).await.unwrap().unwrap();
    assert_eq!(got, key, "the other camera stores the new key");
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(cam.refresh_info().await.unwrap().is_some());
    assert!(other.refresh_info().await.unwrap().is_some());

    // A camera restored with the old key after a restart: refused until
    // the new one comes.
    let g = factory(&fake);
    let restored = g
        .restore(
            &camstead_verkada::account_host(ORG_ID),
            ORG_ID,
            API_KEY,
            &json!({"camera": fake.options().cameras[0].id, "region": "us"}),
        )
        .unwrap();
    assert_eq!(restored.refresh_info().await.err().unwrap(), DriverError::AuthFailed);
    let fresh = g
        .restore(
            &camstead_verkada::account_host(ORG_ID),
            ORG_ID,
            &key,
            &json!({"camera": fake.options().cameras[0].id, "region": "us"}),
        )
        .unwrap();
    assert!(fresh.refresh_info().await.unwrap().is_some());
    assert!(
        restored.refresh_info().await.unwrap().is_some(),
        "the organization's account took it"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn motion_and_people_from_verkadas_events() {
    let fake = FakeVerkada::start(FakeOptions::default()).await;
    let f = factory(&fake);
    let (cam, _) = f.connect(&req(API_KEY, Some(0))).await.unwrap();
    let lobby = fake.options().cameras[0].id.clone();
    let dock = fake.options().cameras[1].id.clone();
    // Before the camera watches: only marked.
    fake.motion(&lobby, &[]);
    let mut events = cam.events().await.unwrap();
    assert_eq!(
        next_event(&mut events, "the first").await,
        DriverEvent::Detections(Default::default())
    );
    tokio::time::sleep(Duration::from_millis(600)).await;
    fake.motion(&dock, &["person"]); // another camera's
    fake.motion(&lobby, &["person"]);
    assert_eq!(
        next_event(&mut events, "a person").await,
        DriverEvent::Detections([Detection::Motion, Detection::Person].into())
    );
    assert!(fake.stats().event_reads >= 3);
    assert_eq!(fake.stats().writes, 0);

    // Over the rate limit: an events read is skipped, the next goes on.
    fake.slow(1);
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(fake.stats().rate_limited >= 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn verkadas_rate_limit_holds_every_call() {
    let fake = FakeVerkada::start(FakeOptions::default()).await;
    let f = factory(&fake);
    let (cam, _) = f.connect(&req(API_KEY, Some(1))).await.unwrap();
    fake.slow(1);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(matches!(cam.refresh_info().await.err().unwrap(), DriverError::Offline(m) if m.contains("slow down")));
    let calls = fake.stats().api_calls;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(cam.refresh_info().await.is_err(), "held");
    assert_eq!(fake.stats().api_calls, calls, "nothing sent while held");
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(cam.refresh_info().await.unwrap().is_some());
    // The Loading Dock has no time lapse: its main snapshot is low-res.
    assert!(cam.snapshot(StreamId::Main).await.unwrap().starts_with(&[0xff, 0xd8]));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_key_without_live_streaming_says_so() {
    let fake = FakeVerkada::start(FakeOptions::default()).await;
    fake.set_streaming(false);
    let f = factory(&fake);
    let (cam, _) = f.connect(&req(API_KEY, Some(0))).await.unwrap();
    cam.set_cloud_video(true);
    let main = source_of(cam.as_ref(), StreamId::Main);
    main.acquire();
    main.start();
    until_fake(&fake, "the streaming token asked", |s| s.jwt_requests >= 1).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(main.frames_total(), 0);
    assert_eq!(fake.stats().playlists, 0);
    main.release();
    main.stop();
}
