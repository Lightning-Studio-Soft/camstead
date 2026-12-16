//! The SimpliSafe driver against the fake SimpliSafe cloud
//! (`camstead_simplisafe::fake`): the sign-in on SimpliSafe's page (the
//! address it ends on pasted back), the account's cameras as channels (two
//! systems'), only the refresh token kept, no live view before the owner
//! turns it on, live video and sound over FLV, LiveKit (through the TURN
//! relay) and Kinesis through the camera's frame source, each ended when
//! nobody watches, LiveKit's ten minutes (shortened) followed by the next
//! session, a battery camera woken only when no other is on its system,
//! motion and a doorbell press from the event socket, the privacy shutter
//! honoured (also when it closed since the cameras were last read), the
//! token refreshed, turned over, revoked and signed in again.

use std::sync::Arc;
use std::time::Duration;

use camstead_core::api::{Detection, DeviceKind, StreamId};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, KEEP_AS_PASSWORD, MakerCloudError};
use camstead_media::{Source, SourceConfig};
use camstead_simplisafe::fake::{self, FakeSimplisafe, Options as FakeOptions};
use camstead_simplisafe::{Login, SimplisafeFactory};
use futures::StreamExt;
use serde_json::json;

fn factory(fake: &FakeSimplisafe) -> SimplisafeFactory {
    let mut opts = fake.driver_options();
    opts.timing.linger = Duration::from_millis(300);
    opts.timing.retry_after = Duration::from_millis(500);
    opts.recheck_every = Duration::from_millis(800);
    SimplisafeFactory::new(opts)
}

fn req(code: Option<&str>, channel: Option<u8>) -> ConnectRequest {
    ConnectRequest {
        host: String::new(),
        username: fake::EMAIL.into(),
        password: String::new(),
        options: json!({ "channel": channel, "oauth": { "code": code } }),
    }
}

fn page_of(e: DriverError) -> String {
    match e {
        DriverError::MakerCloud {
            maker,
            error: MakerCloudError::ConsentNeeded(url),
        } if maker == "SimpliSafe" => url,
        other => panic!("SimpliSafe's page expected, got {other:?}"),
    }
}

/// Signs in on the fake's page: the address it ended on.
async fn signed_in(fake: &FakeSimplisafe, f: &SimplisafeFactory) -> String {
    let url = page_of(f.connect(&req(None, None)).await.err().unwrap());
    fake.browser(&url, fake::EMAIL, fake::PASSWORD).await.unwrap()
}

/// Signed in, and the account's camera `channel` added (which reads the
/// account's cameras: the list the driver shares, 15 s).
async fn added(fake: &FakeSimplisafe, f: &SimplisafeFactory, channel: u8) -> Arc<dyn CameraDriver> {
    let back = signed_in(fake, f).await;
    let _ = f.connect(&req(Some(&back), None)).await;
    f.connect(&req(None, Some(channel))).await.unwrap().0
}

async fn until(what: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..500 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}");
}

async fn until_fake(fake: &FakeSimplisafe, what: &str, ok: impl Fn(&fake::Stats) -> bool) {
    for _ in 0..500 {
        if ok(&fake.stats()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}: {:?}", fake.stats());
}

fn source_of(cam: &dyn CameraDriver, stream: StreamId) -> Source {
    let src = cam.stream_source(stream);
    assert_eq!(src.url, format!("simplisafe://{}/{}", cam.host(), stream.as_str()));
    let source = Source::new(SourceConfig {
        label: format!("simplisafe/{}", stream.as_str()),
        url: src.url,
        username: src.username,
        password: src.password,
    });
    source.set_frame_source(stream, cam.frame_source());
    source
}

/// Plays `cam` until `n` frames and some sound came; returns the source.
async fn plays(cam: &dyn CameraDriver, n: u64) -> Source {
    let source = source_of(cam, StreamId::Main);
    let mut aac = source.subscribe_aac();
    let mut audio = source.subscribe_audio();
    source.acquire();
    source.start();
    until("frames", || source.frames_total() >= n).await;
    let sound = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::select! {
            a = aac.recv() => a.is_ok(),
            a = audio.recv() => a.is_ok(),
        }
    })
    .await
    .expect("sound in time");
    assert!(sound);
    source
}

async fn next_event(events: &mut futures::stream::BoxStream<'static, DriverEvent>, what: &str) -> DriverEvent {
    tokio::time::timeout(Duration::from_secs(10), events.next())
        .await
        .unwrap_or_else(|_| panic!("{what} in time"))
        .unwrap()
}

/// Waits for the event that isn't the start's (an empty set, no privacy).
async fn next_change(events: &mut futures::stream::BoxStream<'static, DriverEvent>, what: &str) -> DriverEvent {
    loop {
        match next_event(events, what).await {
            DriverEvent::Detections(d) if d.is_empty() => continue,
            DriverEvent::Privacy(false) => continue,
            other => return other,
        }
    }
}

const LIVING: &str = "fa1ce000000000000000000000000001";
const DOOR: &str = "fa1ce000000000000000000000000002";
const YARD: &str = "fa1ce000000000000000000000000003";
const PORCH: &str = "fa1ce000000000000000000000000005";
const SHUTTER_CLOSED: &str = "the camera's privacy shutter is closed";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_simplisafe_account_from_its_sign_in_page_to_live_video() {
    let fake = FakeSimplisafe::start(FakeOptions::default()).await;
    let f = factory(&fake);

    // The email alone: SimpliSafe's page to sign in on.
    let url = page_of(f.connect(&req(None, None)).await.err().unwrap());
    assert!(url.contains("/authorize?") && url.contains("code_challenge="), "{url}");
    assert_eq!(fake.stats().pages, 0, "the hub itself never opens the page");
    let back = fake.browser(&url, fake::EMAIL, fake::PASSWORD).await.unwrap();
    assert!(back.starts_with("com.simplisafe.mobile://") && back.contains("code="), "{back}");
    // Another code (wrong), then the right one: the account's cameras.
    let state = back.split("state=").nth(1).unwrap().to_string();
    let wrong = format!("com.simplisafe.mobile://auth.simplisafe.com/ios/com.simplisafe.mobile/callback?code=not-it&state={state}");
    assert_eq!(
        f.connect(&req(Some(&wrong), None)).await.err().unwrap(),
        DriverError::maker("SimpliSafe", MakerCloudError::CodeWrong)
    );
    let Err(DriverError::ChooseChannel(device)) = f.connect(&req(Some(&back), None)).await else {
        panic!("a listing");
    };
    assert_eq!(fake.stats().sign_ins, 1);
    assert_eq!(device.kind, DeviceKind::Account);
    let names: Vec<&str> = device.channels.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Living Room", "Front Door", "Back Yard", "Hallway", "Cabin Porch"]);
    assert_eq!(device.channels[0].model.as_deref(), Some("SimpliCam, Home"));
    assert_eq!(device.channels[4].model.as_deref(), Some("Outdoor Camera, Cabin"));
    assert!(device.channels[1].capabilities.detections.contains(&Detection::Visitor));
    assert!(device.channels[2].capabilities.battery);

    // The first camera, without signing in again.
    let (cam, info) = f.connect(&req(None, Some(0))).await.unwrap();
    assert_eq!(fake.stats().sign_ins, 1);
    let kept = info.extra[KEEP_AS_PASSWORD].as_str().unwrap().to_string();
    let login = Login::decode_kept(&kept).unwrap();
    assert_eq!((fake.refresh_tokens(), login.uid), (vec![login.rt.clone()], fake::UID));
    assert!(!kept.contains(fake::PASSWORD));
    assert_eq!(info.serial.as_deref(), Some("00000001"));

    // A picture from the media server (the shutter is open).
    assert!(cam.snapshot(StreamId::Sub).await.unwrap().starts_with(&[0xff, 0xd8]));
    assert_eq!(fake.stats().pictures, 1);

    // No live view before the owner turns it on.
    let source = source_of(cam.as_ref(), StreamId::Main);
    source.acquire();
    source.start();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(source.frames_total(), 0);
    assert_eq!(fake.stats().flv_views, 0, "no live view before the opt-in");
    source.stop();

    // Turned on: SimpliSafe's FLV, video and sound into the hub's source.
    cam.set_cloud_video(true);
    let source = plays(cam.as_ref(), 30).await;
    assert_eq!(fake.stats().flv_views, 1);
    source.release();
    source.stop();
    until_fake(&fake, "the live view ended", |s| s.flv_now == 0).await;

    // Motion from the event socket.
    let mut events = cam.events().await.unwrap();
    assert_eq!(
        next_event(&mut events, "the first").await,
        DriverEvent::Detections(Default::default())
    );
    assert_eq!(next_event(&mut events, "the privacy").await, DriverEvent::Privacy(false));
    fake.motion(DOOR); // another camera's
    fake.motion(LIVING);
    assert_eq!(
        next_change(&mut events, "the motion").await,
        DriverEvent::Detections([Detection::Motion].into())
    );

    // The doorbell's press.
    let (door, _) = f.connect(&req(None, Some(1))).await.unwrap();
    let mut door_events = door.events().await.unwrap();
    assert_eq!(
        next_event(&mut door_events, "the first").await,
        DriverEvent::Detections(Default::default())
    );
    assert_eq!(next_event(&mut door_events, "the privacy").await, DriverEvent::Privacy(false));
    fake.ding(DOOR);
    assert_eq!(
        next_change(&mut door_events, "the press").await,
        DriverEvent::Detections([Detection::Visitor].into())
    );
    drop(door_events);
    assert_eq!(fake.stats().socket_identifies, 1, "one socket for the account");

    // The owner closes the privacy shutter in SimpliSafe's app: privacy
    // for the hub, no picture, no video, nothing that would open it.
    fake.set_shutter(LIVING, true);
    loop {
        match next_event(&mut events, "the shutter").await {
            DriverEvent::Privacy(true) => break,
            DriverEvent::Detections(_) => continue,
            other => panic!("{other:?}"),
        }
    }
    assert!(matches!(cam.snapshot(StreamId::Sub).await, Err(DriverError::Unsupported(_))));
    let source = source_of(cam.as_ref(), StreamId::Main);
    source.acquire();
    source.start();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(source.frames_total(), 0, "no video while the shutter is closed");
    source.release();
    source.stop();
    assert_eq!((fake.stats().shutter_opened, fake.stats().flv_views), (0, 1));
    fake.set_shutter(LIVING, false);
    loop {
        if let DriverEvent::Privacy(false) = next_event(&mut events, "the shutter open").await {
            break;
        }
    }
    drop(events);

    // The access token expires: refreshed (SimpliSafe keeps the refresh token).
    fake.expire();
    let refreshes = fake.stats().refreshes;
    assert!(cam.snapshot(StreamId::Sub).await.is_ok() || cam.snapshot(StreamId::Sub).await.is_ok());
    assert!(fake.stats().refreshes > refreshes);
    assert_eq!(fake.refresh_tokens(), vec![login.rt.clone()]);

    // Restored from what the hub stored.
    let restored = f.restore(cam.host(), fake::EMAIL, &kept, &info.extra).unwrap();
    assert!(restored.snapshot(StreamId::Sub).await.is_ok());

    // Revoked: refused, not tried again until signed in again.
    fake.revoke();
    let e = loop {
        match cam.snapshot(StreamId::Sub).await {
            Err(e) => break e,
            Ok(_) => fake.expire(),
        }
    };
    assert_eq!(e, DriverError::AuthFailed);
    let refused = fake.stats().refused_refreshes;
    assert_eq!(cam.snapshot(StreamId::Sub).await.err().unwrap(), DriverError::AuthFailed);
    assert_eq!(fake.stats().refused_refreshes, refused, "not tried again");
    // Signing in again (the hub's `PUT …/password` sends the kept login
    // with an empty `oauth`): SimpliSafe's page again, then its address.
    let again = ConnectRequest {
        password: kept.clone(),
        options: json!({ "channel": 0, "oauth": {} }),
        ..req(None, Some(0))
    };
    let url = page_of(f.connect(&again).await.err().unwrap());
    let back = fake.browser(&url, fake::EMAIL, fake::PASSWORD).await.unwrap();
    f.connect(&req(Some(&back), Some(0))).await.unwrap();
    assert!(
        cam.snapshot(StreamId::Sub).await.is_ok(),
        "the account's other cameras take the new sign-in"
    );

    cam.close().await;
    door.close().await;
    restored.close().await;
    let st = fake.stats();
    assert_eq!((st.alarm_requests, st.shutter_opened, st.woken_unwatched), (0, 0, 0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn webrtc_live_views_through_livekit_and_kinesis() {
    let fake = FakeSimplisafe::start(FakeOptions {
        rotate: true,
        livekit_seconds: 4,
        ..FakeOptions::default()
    })
    .await;
    let f = factory(&fake);
    let back = signed_in(&fake, &f).await;
    let _ = f.connect(&req(Some(&back), None)).await;
    let (yard, _) = f.connect(&req(None, Some(2))).await.unwrap();
    let (hall, _) = f.connect(&req(None, Some(3))).await.unwrap();
    let (porch, _) = f.connect(&req(None, Some(4))).await.unwrap();

    // The Outdoor Camera through LiveKit, its media through the TURN relay.
    yard.set_cloud_video(true);
    let source = plays(yard.as_ref(), 20).await;
    let st = fake.stats();
    assert_eq!((st.live_view_calls, st.livekit_joins), (1, 1));
    assert_eq!(st.wakes, 0, "another battery camera is on the system: nothing woken");
    let turn = fake.turn_stats();
    assert!(turn.allocations >= 1 && turn.relayed_in > 10 && turn.relayed_out > 0, "{turn:?}");
    // SimpliSafe's ten minutes (four seconds here): the next session.
    until_fake(&fake, "LiveKit ended a session and the next started", |s| {
        s.livekit_ended_by_server >= 1 && s.livekit_joins >= 2
    })
    .await;
    let before = source.frames_total();
    until("frames from the next session", || source.frames_total() >= before + 10).await;
    source.release();
    source.stop();
    until_fake(&fake, "LiveKit left", |s| s.livekit_now == 0).await;

    // The indoor camera through Kinesis.
    hall.set_cloud_video(true);
    let source = plays(hall.as_ref(), 20).await;
    assert_eq!(fake.stats().kvs_viewers, 1);
    source.release();
    source.stop();
    until_fake(&fake, "the Kinesis viewer left", |s| s.kvs_now == 0).await;

    // The cabin's only battery camera: woken for its live view.
    porch.set_cloud_video(true);
    let source = plays(porch.as_ref(), 10).await;
    let st = fake.stats();
    assert_eq!((st.wakes, st.woken_unwatched), (1, 0));
    source.release();
    source.stop();

    // An event's picture (uploaded a moment after), with a refresh that
    // turns the token over: the hub hears the new one.
    let mut updates = yard.login_updates().unwrap();
    let mut events = yard.events().await.unwrap();
    assert!(
        matches!(yard.snapshot(StreamId::Sub).await, Err(DriverError::Unsupported(_))),
        "no picture before an event"
    );
    fake.motion(YARD);
    assert_eq!(
        next_change(&mut events, "the motion").await,
        DriverEvent::Detections([Detection::Motion].into())
    );
    fake.expire();
    assert!(yard.snapshot(StreamId::Sub).await.unwrap().starts_with(&[0xff, 0xd8]));
    assert_eq!(fake.stats().event_pictures, 1);
    let next = tokio::time::timeout(Duration::from_secs(5), updates.next()).await.unwrap().unwrap();
    assert_eq!(fake.refresh_tokens(), vec![Login::decode_kept(&next).unwrap().rt]);
    drop(events);
    for c in [yard, hall, porch] {
        c.close().await;
    }
    let st = fake.stats();
    assert_eq!((st.alarm_requests, st.woken_unwatched), (0, 0));
}

// The owner closes a privacy shutter in SimpliSafe's app just after the
// driver read the account's cameras: the list it shares (15 s) still says
// open. Nothing that could open the shutter (the media server's picture, a
// live view, a wake) goes to SimpliSafe before a read made after the
// request says it's open. No events are watched here, so nothing else reads
// the list again.

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_picture_never_opens_a_shutter_closed_since_the_last_read() {
    let fake = FakeSimplisafe::start(FakeOptions::default()).await;
    let f = factory(&fake);
    let cam = added(&fake, &f, 0).await;
    assert!(cam.snapshot(StreamId::Sub).await.is_ok(), "the shutter open: a picture");
    assert_eq!(fake.stats().pictures, 1);

    fake.set_shutter(LIVING, true);
    let reads = fake.stats().subscription_reads;
    let shot = cam.snapshot(StreamId::Sub).await;
    let st = fake.stats();
    assert_eq!(st.shutter_opened, 0, "no picture asked through the closed shutter");
    assert_eq!(shot.err(), Some(DriverError::Unsupported(SHUTTER_CLOSED.into())));
    assert_eq!((st.pictures, st.subscription_reads), (1, reads + 1), "the camera read again first");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_live_view_never_opens_a_shutter_closed_since_the_last_read() {
    let fake = FakeSimplisafe::start(FakeOptions::default()).await;
    let f = factory(&fake);
    let cam = added(&fake, &f, 0).await;
    cam.set_cloud_video(true);

    fake.set_shutter(LIVING, true);
    let reads = fake.stats().subscription_reads;
    let source = source_of(cam.as_ref(), StreamId::Main);
    source.acquire();
    source.start();
    // Two tries (the second only once the first ended), each refused after
    // reading the camera again.
    until_fake(&fake, "two tries", |s| {
        s.subscription_reads >= reads + 2 || s.flv_views > 0 || s.shutter_opened > 0
    })
    .await;
    let st = fake.stats();
    assert_eq!(st.shutter_opened, 0, "no live view asked through the closed shutter");
    assert_eq!((st.flv_views, source.frames_total()), (0, 0));

    // Open again: the next try plays.
    fake.set_shutter(LIVING, false);
    source.retry_now();
    until("frames once it's open", || source.frames_total() >= 10).await;
    source.release();
    source.stop();
    until_fake(&fake, "the live view ended", |s| s.flv_now == 0).await;
    let st = fake.stats();
    assert_eq!((st.shutter_opened, st.flv_views), (0, 1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_battery_camera_is_never_woken_or_viewed_through_a_closed_shutter() {
    let fake = FakeSimplisafe::start(FakeOptions::default()).await;
    let f = factory(&fake);
    // The cabin's only battery camera: woken for its live view.
    let porch = added(&fake, &f, 4).await;
    porch.set_cloud_video(true);

    fake.set_shutter(PORCH, true);
    let reads = fake.stats().subscription_reads;
    let source = source_of(porch.as_ref(), StreamId::Main);
    source.acquire();
    source.start();
    until_fake(&fake, "two tries", |s| {
        s.subscription_reads >= reads + 2 || s.wakes > 0 || s.live_view_calls > 0
    })
    .await;
    let st = fake.stats();
    assert_eq!(st.shutter_opened, 0, "nothing woken or viewed through the closed shutter");
    assert_eq!((st.wakes, st.live_view_calls), (0, 0));

    // Opened, then closed again while SimpliSafe wakes the camera: read
    // again after the wake, so no live view is asked.
    fake.close_shutter_when_woken(PORCH);
    fake.set_shutter(PORCH, false);
    let reads = fake.stats().subscription_reads;
    source.retry_now();
    until_fake(&fake, "woken, then the next try", |s| {
        (s.wakes >= 1 && s.subscription_reads >= reads + 3) || s.live_view_calls > 0
    })
    .await;
    let st = fake.stats();
    assert_eq!(st.shutter_opened, 0, "no live view asked once it closed");
    assert_eq!((st.wakes, st.live_view_calls), (1, 0));

    // Open: woken and viewed.
    fake.set_shutter(PORCH, false);
    source.retry_now();
    until("frames once it's open", || source.frames_total() >= 10).await;
    source.release();
    source.stop();
    until_fake(&fake, "LiveKit left", |s| s.livekit_now == 0).await;
    let st = fake.stats();
    assert_eq!((st.shutter_opened, st.wakes, st.live_view_calls, st.woken_unwatched), (0, 2, 1, 0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn simplisafe_s_cloud_down_is_offline_soon() {
    let fake = FakeSimplisafe::start(FakeOptions::default()).await;
    let f = factory(&fake);
    let back = signed_in(&fake, &f).await;
    let _ = f.connect(&req(Some(&back), None)).await;
    let (cam, _) = f.connect(&req(None, Some(0))).await.unwrap();
    fake.set_down(true);
    fake.expire();
    tokio::time::sleep(Duration::from_secs(16)).await; // the camera list's 15 s
    let started = std::time::Instant::now();
    let e = cam.snapshot(StreamId::Sub).await.err().unwrap();
    assert!(
        matches!(
            e,
            DriverError::MakerCloud {
                error: MakerCloudError::Unreachable(_),
                ..
            }
        ),
        "{e:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(15));
}
