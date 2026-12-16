//! Two-way talk through Ring's live session (ADR 0061), against the fake
//! Ring cloud: refused before the owner's opt-in (nothing asked of Ring),
//! the speaker switched on with `camera_options`, a tone in 8 kHz PCM
//! reaching the fake's media server as Opus (or G.711 when Ring's answer
//! has only that) and decoded there as the same tone, nothing after stop,
//! the session ended as usual after, a viewer's video and sound going on
//! while talking, talk cut when the opt-in goes off, and a Ring device
//! without a speaker refusing it.

use std::time::Duration;

use camstead_core::api::StreamId;
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverFactory, TalkSink};
use camstead_media::{Source, SourceConfig};
use camstead_ring::RingFactory;
use camstead_ring::driver::Options;
use camstead_ring::fake::{FakeAudio, FakeDevice, FakeRing, Options as FakeOptions, Stats, strongest_tone};
use serde_json::json;

fn factory(fake: &FakeRing) -> RingFactory {
    let mut opts = Options::at(&fake.url());
    opts.linger = Duration::from_millis(300);
    opts.poll_every = Duration::from_millis(200);
    RingFactory::new(opts)
}

fn req(fake: &FakeRing, code: Option<&str>, channel: Option<u8>) -> ConnectRequest {
    ConnectRequest {
        host: String::new(),
        username: fake.options().email.clone(),
        password: fake.options().password.clone(),
        options: json!({ "makerCode": code, "channel": channel }),
    }
}

/// The account's camera on `channel`, signed in with the code.
async fn camera(fake: &FakeRing, f: &RingFactory, channel: u8) -> (std::sync::Arc<dyn CameraDriver>, camstead_core::driver::DriverInfo) {
    assert!(f.connect(&req(fake, None, Some(channel))).await.is_err(), "Ring sends a code");
    f.connect(&req(fake, Some("123456"), Some(channel))).await.unwrap()
}

/// Waits for the fake Ring cloud to say so; says what it saw if it doesn't.
async fn until_fake(fake: &FakeRing, what: &str, ok: impl Fn(&Stats) -> bool) {
    for _ in 0..200 {
        if ok(&fake.stats()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}: {:?}", fake.stats());
}

/// `secs` of a `hz` tone, 8 kHz mono, as the hub's talk path hands it
/// over: 160 samples every 20 ms.
async fn say(talk: &mut Box<dyn TalkSink>, hz: f64, secs: f64) -> Result<(), DriverError> {
    let frames = (secs * 50.0) as u64;
    let mut tick = tokio::time::interval(Duration::from_millis(20));
    for k in 0..frames {
        tick.tick().await;
        let pcm: Vec<i16> = (0..160u64)
            .map(|i| {
                let t = (k * 160 + i) as f64 / 8000.0;
                (10_000.0 * (2.0 * std::f64::consts::PI * hz * t).sin()) as i16
            })
            .collect();
        talk.send_pcm(&pcm).await?;
    }
    Ok(())
}

/// The strongest tone the speaker played, 100 Hz to 3.5 kHz in 50 Hz steps.
fn played(fake: &FakeRing) -> (f64, f64) {
    let pcm = fake.talk_pcm();
    // The codec's first frames settle: from 200 ms in.
    let from = pcm.len().min(1600);
    strongest_tone(&pcm[from..], 8000, (2..=70).map(|k| f64::from(k) * 50.0)).expect("something played")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn talk_goes_into_ring_s_session_as_opus() {
    let fake = FakeRing::start(FakeOptions::default()).await;
    let f = factory(&fake);
    // The doorbell (channel 1, Ring's id 30).
    let (cam, info) = camera(&fake, &f, 1).await;
    assert!(info.capabilities.talk, "a doorbell has a speaker");

    // Before the owner's yes: refused, and nothing asked of Ring.
    let e = cam.open_talk().await.err().expect("refused while off");
    assert!(matches!(e, DriverError::Unsupported(ref m) if m.contains("off")), "{e:?}");
    let st = fake.stats();
    assert_eq!((st.tickets, st.live_views, st.speaker_changes.len()), (0, 0, 0));

    // On: talk starts Ring's session (as a viewer would) and its speaker.
    cam.set_cloud_video(true);
    let mut talk = cam.open_talk().await.unwrap();
    assert_eq!(talk.sample_rate(), 8000, "what the hub's talk path sends");
    until_fake(&fake, "the speaker on", |s| s.speaker_changes == [true] && s.speaker_on).await;
    assert_eq!(fake.stats().live_views, 1);

    // A 600 Hz tone in: Opus packets every 20 ms, the same tone out.
    say(&mut talk, 600.0, 2.0).await.unwrap();
    until_fake(&fake, "the tone played", |s| s.talk_samples >= 14_000).await;
    let st = fake.stats();
    assert_eq!(st.talk_codec.as_deref(), Some("opus"), "Ring's answer has Opus");
    assert!((95..=101).contains(&st.talk_packets), "{} packets for 2 s", st.talk_packets);
    assert!(st.talk_packets_muted <= 2, "the speaker was on first: {st:?}");
    let (hz, share) = played(&fake);
    assert_eq!(hz, 600.0, "the tone that went in");
    assert!(share > 0.7, "a clean tone: {share}");

    // Stopped: the speaker off, and not one packet more.
    talk.close().await;
    until_fake(&fake, "the speaker off", |s| s.speaker_changes == [true, false] && !s.speaker_on).await;
    let sent = fake.stats().talk_packets;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(fake.stats().talk_packets, sent, "nothing after stop");
    drop(talk);
    // The session's lifetime as before: it ends once nobody holds it.
    until_fake(&fake, "Ring's session ended", |s| s.live_now == 0 && s.live_ended == 1).await;
    assert_eq!(fake.stats().speaker_changes, [true, false], "no speaker message on the way out");
    cam.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn talk_follows_the_codec_ring_answers() {
    for (audio, codec, hz) in [(FakeAudio::Pcmu, "pcmu", 1000.0), (FakeAudio::Opus, "opus", 400.0)] {
        let fake = FakeRing::start(FakeOptions {
            audio,
            ..FakeOptions::default()
        })
        .await;
        let f = factory(&fake);
        let (cam, _) = camera(&fake, &f, 1).await;
        cam.set_cloud_video(true);
        let mut talk = cam.open_talk().await.unwrap();
        say(&mut talk, hz, 1.5).await.unwrap();
        until_fake(&fake, "the tone played", |s| s.talk_samples >= 10_000).await;
        assert_eq!(fake.stats().talk_codec.as_deref(), Some(codec), "{audio:?}");
        let (heard, share) = played(&fake);
        assert_eq!(heard, hz, "{audio:?}");
        assert!(share > 0.7, "{audio:?}: {share}");
        talk.close().await;
        until_fake(&fake, "the speaker off", |s| s.speaker_changes == [true, false]).await;
        cam.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_viewer_keeps_video_and_sound_while_talking() {
    // Opus only in Ring's answer: the camera's sound comes as Opus too.
    let fake = FakeRing::start(FakeOptions {
        audio: FakeAudio::Opus,
        ..FakeOptions::default()
    })
    .await;
    let f = factory(&fake);
    let (cam, _) = camera(&fake, &f, 1).await;
    cam.set_cloud_video(true);
    // A viewer first, as on a phone, through the camera's frame source.
    let src = cam.stream_source(StreamId::Sub);
    let source = Source::new(SourceConfig {
        label: "front-door/sub".into(),
        url: src.url,
        username: src.username,
        password: src.password,
    });
    source.set_frame_source(StreamId::Sub, cam.frame_source());
    let mut sound = source.subscribe_audio();
    source.acquire();
    source.start();
    for _ in 0..200 {
        if source.frames_total() >= 15 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(source.frames_total() >= 15, "the viewer plays");
    // Talk joins the viewer's session.
    let mut talk = cam.open_talk().await.unwrap();
    assert_eq!(fake.stats().live_views, 1, "one session for both");
    let frames = source.frames_total();
    say(&mut talk, 500.0, 1.0).await.unwrap();
    assert!(source.frames_total() > frames + 5, "video goes on while talking");
    let heard = tokio::time::timeout(Duration::from_secs(5), sound.recv()).await;
    assert!(matches!(heard, Ok(Ok(_))), "the camera's sound goes on too");
    until_fake(&fake, "the tone played", |s| s.talk_samples >= 6_000).await;
    assert_eq!(played(&fake).0, 500.0);
    talk.close().await;
    // The hub's talk path drops its sink once closed.
    drop(talk);
    until_fake(&fake, "the speaker off", |s| s.speaker_changes == [true, false]).await;
    // The viewer still holds the session: it doesn't end with talk.
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(fake.stats().live_now, 1);
    source.release();
    source.stop();
    until_fake(&fake, "ended after the viewer left", |s| s.live_now == 0).await;
    cam.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn turning_video_off_cuts_talk() {
    let fake = FakeRing::start(FakeOptions::default()).await;
    let f = factory(&fake);
    let (cam, _) = camera(&fake, &f, 1).await;
    cam.set_cloud_video(true);
    let mut talk = cam.open_talk().await.unwrap();
    say(&mut talk, 600.0, 0.5).await.unwrap();
    until_fake(&fake, "talk heard", |s| s.talk_packets >= 20).await;
    cam.set_cloud_video(false);
    let e = say(&mut talk, 600.0, 0.5).await.expect_err("cut");
    assert!(matches!(e, DriverError::Unsupported(_)), "{e:?}");
    until_fake(&fake, "Ring's session ended at once", |s| s.live_now == 0).await;
    let sent = fake.stats().talk_packets;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(fake.stats().talk_packets, sent);
    assert!(cam.open_talk().await.is_err(), "and no new talk while off");
    assert_eq!(fake.stats().live_views, 1);
    talk.close().await;
    cam.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_ring_device_without_a_speaker_refuses_talk() {
    let fake = FakeRing::start(FakeOptions {
        devices: vec![FakeDevice::doorbell(30, "Front Door"), FakeDevice::third_party(40, "Garage")],
        ..FakeOptions::default()
    })
    .await;
    let f = factory(&fake);
    // Channels in Ring's id order: 30, then 40.
    let (cam, info) = camera(&fake, &f, 1).await;
    assert_eq!(info.name, "Garage");
    assert!(!info.capabilities.talk, "no speaker Ring reaches");
    cam.set_cloud_video(true);
    let e = cam.open_talk().await.err().expect("refused");
    assert_eq!(e, DriverError::Unsupported("this Ring device has no speaker".into()));
    let st = fake.stats();
    assert_eq!(
        (st.tickets, st.live_views, st.speaker_changes.len()),
        (0, 0, 0),
        "nothing asked of Ring"
    );
    cam.close().await;
}
