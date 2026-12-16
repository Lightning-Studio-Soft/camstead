//! The HomeKit driver against the fake HAP camera: discovery, a wrong
//! setup code (one try, then held), pairing, a picture, streams through the
//! media engine's own source, events, a dropped connection, a restore from
//! the kept pairing, a moved port, removal, a bridge, and an accessory that
//! takes no more tries.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use camstead_core::api::{Detection, DeviceKind, StreamId};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, KEEP_AS_PASSWORD};
use camstead_homekit::fake::{FakeHap, FakeOptions};
use camstead_homekit::stream_config::{AudioChoice, AudioCodec};
use camstead_homekit::{HomekitFactory, Options, Pairing};
use camstead_media::{Source, SourceConfig};
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};

/// Logs with `RUST_LOG` (debugging a test).
fn logs() {
    let _ = tracing_subscriber::fmt()
        .with_test_writer()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .try_init();
}

fn factory(fake: &FakeHap) -> HomekitFactory {
    logs();
    HomekitFactory::new(Options::unicast(vec![fake.mdns_addr().expect("a responder")]))
}

fn req(fake: &FakeHap, password: &str, channel: Option<u8>) -> ConnectRequest {
    ConnectRequest {
        host: fake.addr().ip().to_string(),
        username: fake.options().id,
        password: password.into(),
        options: match channel {
            Some(c) => json!({ "channel": c }),
            None => json!({}),
        },
    }
}

async fn until(what: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..200 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}");
}

/// The camera's `stream` as the hub sets it up: its `homekit://` link and
/// its own frame source (ADR 0059).
fn source_of(cam: &dyn CameraDriver, stream: StreamId) -> Source {
    let src = cam.stream_source(stream);
    assert_eq!(src.url, format!("homekit://{}/{}", cam.host(), stream.as_str()));
    assert!(src.username.is_empty() && src.password.is_empty(), "no login in the link");
    let source = Source::new(SourceConfig {
        label: format!("porch/{}", stream.as_str()),
        url: src.url,
        username: src.username,
        password: src.password,
    });
    source.set_frame_source(stream, cam.frame_source());
    source
}

async fn next_event(events: &mut BoxStream<'static, DriverEvent>) -> Option<BTreeSet<Detection>> {
    match tokio::time::timeout(Duration::from_secs(10), events.next())
        .await
        .expect("an event in time")?
    {
        DriverEvent::Detections(d) => Some(d),
        DriverEvent::Privacy(_) => panic!("no privacy here"),
        DriverEvent::Positions(_) => panic!("no boxes here"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_homekit_camera_from_discovery_to_removal() {
    let fake = FakeHap::start(FakeOptions::default()).await;
    let f = factory(&fake);

    // Found, unpaired.
    let found = f.discover(&[]).await;
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].host, "127.0.0.1");
    assert_eq!(found[0].id.as_deref(), Some("0E:12:A7:C3:55:F0"));
    assert_eq!(found[0].paired, Some(false));
    assert_eq!(found[0].model.as_deref(), Some("Camstead Fake HAP"));

    // A wrong code: refused once, then held without another try.
    assert_eq!(
        f.connect(&req(&fake, "222-33-444", None)).await.err(),
        Some(DriverError::AuthFailed)
    );
    assert_eq!(fake.stats().wrong_codes, 1);
    assert_eq!(f.connect(&req(&fake, "22233444", None)).await.err(), Some(DriverError::AuthFailed));
    assert_eq!(fake.stats().wrong_codes, 1, "the same code isn't sent again");
    assert_eq!(fake.stats().pair_setups, 1);
    // Not a code at all: refused before anything is sent.
    assert!(matches!(
        f.connect(&req(&fake, "123-45-678", None)).await,
        Err(DriverError::InvalidSetting(_))
    ));

    // The right code, from the label's QR payload.
    let (cam, info) = f.connect(&req(&fake, &fake.setup_payload(), None)).await.unwrap();
    assert_eq!(fake.stats().controllers, 1);
    assert_eq!(info.name, "Fake Cam");
    assert_eq!(info.model.as_deref(), Some("Camstead Fake HAP"));
    assert_eq!(info.channel, None);
    assert!(info.capabilities.snapshot && info.capabilities.audio);
    assert_eq!(info.capabilities.detections, vec![Detection::Motion]);
    let sizes: Vec<(u32, u32)> = info.streams.iter().map(|s| (s.width, s.height)).collect();
    assert_eq!(sizes, vec![(1920, 1080), (640, 360)]);
    // What the hub keeps: the pairing, never the code.
    let kept = info.extra[KEEP_AS_PASSWORD].as_str().unwrap().to_string();
    let pairing = Pairing::decode(&kept).expect("a kept pairing");
    assert_eq!(pairing.accessory, "0E:12:A7:C3:55:F0");
    assert!(fake.knows(&pairing.controller_id()));
    assert!(!kept.contains("031") && kept.len() <= 128);
    let mut extra: Value = info.extra.clone();
    extra.as_object_mut().unwrap().remove(KEEP_AS_PASSWORD);
    assert_eq!(
        extra,
        json!({ "id": "0E:12:A7:C3:55:F0", "port": fake.addr().port(), "aid": 1, "streams": 2 })
    );
    assert!(!cam.single_stream(None));
    // Discovery says it's paired now.
    assert_eq!(f.discover(&[]).await[0].paired, Some(true));

    // A picture.
    let jpeg = cam.snapshot(StreamId::Sub).await.unwrap();
    assert!(jpeg.starts_with(&[0xff, 0xd8]));
    assert_eq!(fake.stats().snapshots, 1);

    // Main and sub at once, through the media engine's own sources.
    let main = source_of(cam.as_ref(), StreamId::Main);
    let mut audio = main.subscribe_audio();
    main.acquire();
    main.start();
    let (_, mut frames) = main.subscribe();
    let first = tokio::time::timeout(Duration::from_secs(20), frames.recv())
        .await
        .expect("a frame in time")
        .unwrap();
    assert!(first.keyframe, "it starts at a keyframe");
    // The fake sends its first keyframe only when asked for one.
    assert!(fake.stats().keyframe_requests >= 1, "a keyframe asked for at the start");
    until("30 frames", || main.frames_total() >= 30).await;
    assert!(
        tokio::time::timeout(Duration::from_secs(10), audio.recv())
            .await
            .expect("sound in time")
            .is_ok(),
        "Opus from the camera arrives as sound"
    );
    assert_eq!(fake.stats().last_size, Some((1920, 1080)));
    assert_eq!(fake.stats().last_audio, Some(3), "Opus asked for");
    let sub = source_of(cam.as_ref(), StreamId::Sub);
    sub.acquire();
    sub.start();
    until("sub frames", || sub.frames_total() >= 10).await;
    assert_eq!(fake.stats().streams_now, 2);
    assert_eq!(fake.stats().last_size, Some((640, 360)));
    until("receiver reports", || fake.stats().receiver_reports >= 2).await;
    assert!(fake.stats().keyframe_requests >= 2, "each stream asked for its first keyframe");

    // Nobody watches: both streams end at the camera.
    main.release();
    main.stop();
    sub.release();
    sub.stop();
    until("streams ended", || fake.stats().streams_now == 0).await;
    assert!(fake.stats().streams_ended >= 2);

    // Events: motion on and off.
    let mut events = cam.events().await.unwrap();
    assert_eq!(next_event(&mut events).await, Some(BTreeSet::new()));
    until("subscribed", || fake.stats().subscriptions >= 1).await;
    fake.motion(1, true);
    assert_eq!(next_event(&mut events).await, Some(BTreeSet::from([Detection::Motion])));
    fake.motion(1, false);
    assert_eq!(next_event(&mut events).await, Some(BTreeSet::new()));
    // The camera drops the connection (a reboot): the events end, and the
    // next subscription connects again.
    fake.drop_connections();
    assert_eq!(next_event(&mut events).await, None);
    let mut events = cam.events().await.unwrap();
    assert_eq!(next_event(&mut events).await, Some(BTreeSet::new()));
    fake.motion(1, true);
    assert_eq!(next_event(&mut events).await, Some(BTreeSet::from([Detection::Motion])));
    fake.motion(1, false);
    drop(events);

    // Another hub process (a restart) restores it from what was kept, with
    // a port that's no longer the camera's: it's found again by its id.
    let f2 = factory(&fake);
    let stale = json!({ "id": "0E:12:A7:C3:55:F0", "port": 1, "aid": 1, "streams": 2 });
    let restored = f2.restore("127.0.0.1", "0E:12:A7:C3:55:F0", &kept, &stale).unwrap();
    assert!(restored.snapshot(StreamId::Main).await.unwrap().starts_with(&[0xff, 0xd8]));
    assert_eq!(fake.stats().pair_setups, 2, "no pair-setup on restore");
    restored.close().await;
    drop(restored);

    // A fresh hub with the code can't pair: it's paired already.
    let other = factory(&fake);
    assert_eq!(
        other.connect(&req(&fake, "031-45-154", None)).await.err(),
        Some(DriverError::PairedElsewhere)
    );

    // Removed: the hub's pairing goes from the camera.
    cam.forget().await;
    cam.close().await;
    assert!(!fake.knows(&pairing.controller_id()));
    assert_eq!(fake.stats().removals, 1);
    assert_eq!(f.discover(&[]).await[0].paired, Some(false), "unpaired again");
    // Its kept pairing no longer verifies.
    let gone = f2
        .restore(
            "127.0.0.1",
            "0E:12:A7:C3:55:F0",
            &kept,
            &json!({ "id": "0E:12:A7:C3:55:F0", "port": fake.addr().port(), "aid": 1 }),
        )
        .unwrap();
    assert_eq!(gone.snapshot(StreamId::Sub).await.err(), Some(DriverError::AuthFailed));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bridge_with_two_doorbell_cameras() {
    let fake = FakeHap::start(FakeOptions {
        id: "0E:12:A7:C3:55:F1".into(),
        name: "Fake Base".into(),
        category: 2,
        cameras: 2,
        doorbell: true,
        ..FakeOptions::default()
    })
    .await;
    let f = factory(&fake);
    let Err(DriverError::ChooseChannel(device)) = f.connect(&req(&fake, "031-45-154", None)).await else {
        panic!("a listing");
    };
    assert_eq!(device.kind, DeviceKind::Hub);
    assert_eq!(device.name, "Fake Base");
    let names: Vec<&str> = device.channels.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Fake Base 1", "Fake Base 2"]);
    assert!(device.channels[0].capabilities.detections.contains(&Detection::Visitor));
    // Each camera, with the same code: one pairing for the bridge.
    let (one, info1) = f.connect(&req(&fake, "031-45-154", Some(0))).await.unwrap();
    let (two, info2) = f.connect(&req(&fake, "031-45-154", Some(1))).await.unwrap();
    assert_eq!((info1.channel, info2.channel), (Some(0), Some(1)));
    assert_eq!(info2.extra["aid"], json!(3));
    assert_eq!(fake.stats().pair_setups, 1);
    assert_eq!(info1.extra[KEEP_AS_PASSWORD], info2.extra[KEEP_AS_PASSWORD]);

    // A press on the second: a visitor there only, for a few seconds.
    let mut e1 = one.events().await.unwrap();
    let mut e2 = two.events().await.unwrap();
    assert_eq!(next_event(&mut e1).await, Some(BTreeSet::new()));
    assert_eq!(next_event(&mut e2).await, Some(BTreeSet::new()));
    until("subscribed", || fake.stats().subscriptions >= 4).await;
    fake.ring(3);
    assert_eq!(next_event(&mut e2).await, Some(BTreeSet::from([Detection::Visitor])));
    assert_eq!(next_event(&mut e2).await, Some(BTreeSet::new()), "the press ends by itself");
    assert!(
        tokio::time::timeout(Duration::from_millis(300), e1.next()).await.is_err(),
        "nothing on the first camera"
    );

    // Removing one camera keeps the bridge's pairing; the last removes it.
    let id = Pairing::decode(info1.extra[KEEP_AS_PASSWORD].as_str().unwrap())
        .unwrap()
        .controller_id();
    let one: Arc<dyn CameraDriver> = one;
    one.forget().await;
    one.close().await;
    drop(one);
    assert!(fake.knows(&id), "the other camera still uses it");
    two.forget().await;
    assert!(!fake.knows(&id));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_accessory_that_takes_no_more_tries() {
    let fake = FakeHap::start(FakeOptions {
        max_tries: 1,
        ..FakeOptions::default()
    })
    .await;
    let f = factory(&fake);
    assert_eq!(
        f.connect(&req(&fake, "222-33-444", None)).await.err(),
        Some(DriverError::AuthFailed)
    );
    // Another code: the camera refuses every try now; the hub holds it.
    assert_eq!(
        f.connect(&req(&fake, "222-33-445", None)).await.err(),
        Some(DriverError::LockedOut(None))
    );
    let tries = fake.stats().pair_setups;
    assert!(matches!(
        f.connect(&req(&fake, "031-45-154", None)).await.err(),
        Some(DriverError::LockedOut(Some(_)))
    ));
    assert_eq!(fake.stats().pair_setups, tries, "nothing sent while held");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_camera_pairs_again_with_its_code() {
    let fake = FakeHap::start(FakeOptions::default()).await;
    let f = factory(&fake);
    let (cam, info) = f.connect(&req(&fake, "031-45-154", None)).await.unwrap();
    let old = Pairing::decode(info.extra[KEEP_AS_PASSWORD].as_str().unwrap()).unwrap();
    // Reset: it forgets the hub and drops its connections; once the hub
    // connects again, its pairing is refused. Until the hub has seen the
    // old connection close, a request on it may still be answered or fail
    // as it closes (how soon depends on the machine's load).
    fake.reset();
    let refused = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            match cam.snapshot(StreamId::Sub).await {
                Ok(_) => {}
                Err(DriverError::Offline(m)) if m.starts_with("the connection to the camera closed") => {}
                Err(e) => return e,
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the pairing refused in time");
    assert_eq!(refused, DriverError::AuthFailed);
    // The code again (the owner's "password" for it): a new pairing.
    let (_, info) = f.connect(&req(&fake, "031-45-154", None)).await.unwrap();
    let new = Pairing::decode(info.extra[KEEP_AS_PASSWORD].as_str().unwrap()).unwrap();
    assert_ne!(new.controller, old.controller);
    assert!(fake.knows(&new.controller_id()) && !fake.knows(&old.controller_id()));
    assert_eq!(fake.stats().pair_setups, 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn main_and_sub_opened_together_take_two_services() {
    let fake = FakeHap::start(FakeOptions::default()).await;
    let f = factory(&fake);
    let (cam, _) = f.connect(&req(&fake, "031-45-154", None)).await.unwrap();
    let frames = cam.frame_source().unwrap();
    let (main, sub) = (cam.stream_source(StreamId::Main), cam.stream_source(StreamId::Sub));
    let (a, b) = tokio::join!(frames.open(StreamId::Main, &main), frames.open(StreamId::Sub, &sub));
    let (mut a, mut b) = (a.unwrap(), b.unwrap());
    assert!(a.next().await.unwrap().is_ok() && b.next().await.unwrap().is_ok());
    until("two streams", || fake.stats().streams_now == 2).await;
    // A third finds both services taken.
    let third = frames.open(StreamId::Sub, &sub).await;
    assert!(third.is_err(), "no third service");
    drop((a, b));
    until("both ended", || fake.stats().streams_now == 0).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn talk_goes_into_a_stream_session() {
    let fake = FakeHap::start(FakeOptions::default()).await;
    let f = factory(&fake);
    let (cam, info) = f.connect(&req(&fake, "031-45-154", None)).await.unwrap();
    assert!(info.capabilities.talk, "a speaker, and Opus agreed");
    // The hub's talk path hands every speaker 8 kHz.
    let tone = camstead_cloudkeys::testing::tone(8000, 1000, 0);

    // Nobody watching: talk opens a session of its own, ended with it.
    let mut talk = cam.open_talk().await.unwrap();
    assert_eq!(talk.sample_rate(), 8000);
    until("its own session", || fake.stats().streams_now == 1).await;
    for chunk in tone.chunks(160) {
        talk.send_pcm(chunk).await.unwrap();
    }
    until("50 frames of talk", || fake.stats().talk_packets >= 50).await;
    heard(&fake, 16_000);
    talk.close().await;
    drop(talk);
    until("its session ended", || fake.stats().streams_now == 0).await;

    // While a stream runs, talk goes into it: no second session.
    let frames = cam.frame_source().unwrap();
    let mut sub = frames.open(StreamId::Sub, &cam.stream_source(StreamId::Sub)).await.unwrap();
    assert!(sub.next().await.unwrap().is_ok());
    let mut talk = cam.open_talk().await.unwrap();
    let before = fake.stats().talk_packets;
    for chunk in tone.chunks(100) {
        talk.send_pcm(chunk).await.unwrap();
    }
    until("talk into the running stream", || fake.stats().talk_packets >= before + 50).await;
    assert_eq!(fake.stats().streams_now, 1);
    drop((talk, sub));

    // G.711 at 16 kHz: the hub's 8 kHz drawn out to the session's rate.
    let law = FakeHap::start(FakeOptions {
        id: "0E:12:A7:C3:55:F6".into(),
        audio: vec![AudioChoice {
            codec: AudioCodec::Pcma,
            channels: 1,
            bitrate_mode: 0,
            rate: 1,
        }],
        ..FakeOptions::default()
    })
    .await;
    let (cam, info) = factory(&law).connect(&req(&law, "031-45-154", None)).await.unwrap();
    assert!(info.capabilities.talk);
    let mut talk = cam.open_talk().await.unwrap();
    until("its own session", || law.stats().streams_now == 1).await;
    for chunk in tone.chunks(160) {
        talk.send_pcm(chunk).await.unwrap();
    }
    until("50 frames of talk", || law.stats().talk_packets >= 50).await;
    assert_eq!(law.stats().talk_samples, 50 * 320, "20 ms at 16 kHz a packet");
    heard(&law, 16_000);
    drop(talk);

    // A camera without a speaker takes no talk.
    let mute = FakeHap::start(FakeOptions {
        id: "0E:12:A7:C3:55:F7".into(),
        speaker: false,
        ..FakeOptions::default()
    })
    .await;
    let (cam, info) = factory(&mute).connect(&req(&mute, "031-45-154", None)).await.unwrap();
    assert!(!info.capabilities.talk);
    assert!(matches!(cam.open_talk().await.err(), Some(DriverError::Unsupported(_))));
}

/// The fake's speaker played the 1 kHz tone at the session's rate.
fn heard(fake: &FakeHap, rate: u32) {
    let st = fake.stats();
    assert_eq!(st.talk_rate, rate);
    let secs = st.talk_samples as f64 / f64::from(rate);
    let hz = st.talk_cycles as f64 / secs;
    assert!(secs > 0.9 && (950.0..1050.0).contains(&hz), "{secs:.2} s at {hz:.0} Hz: {st:?}");
}
