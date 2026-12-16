//! The hub's side of TUTK against the fake devices, on loopback: IOTC in
//! both forms, DTLS with and without a cookie, the AV login, commands,
//! frames, the speaker channel, and the older sessions 16 and 25.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use camstead_cloudkeys::VideoCodec;
use camstead_cloudkeys::sound::alaw;
use camstead_tutk::av::Av;
use camstead_tutk::fake::av::{AvConfig, AvLink, FakeAvCamera, Firmware, Pattern};
use camstead_tutk::fake::legacy::{FakeLegacyCamera, LegacyConfig, LegacyLink};
use camstead_tutk::fake::{Stats, legacy as fake_legacy};
use camstead_tutk::iotc::{self, IotcError, Target};
use camstead_tutk::legacy::{Conn, Version};
use camstead_tutk::{codec, frame, hl};

const UID: &str = "FAKEUID0000000000001";
const ENR: &str = "fake-enr-not-a-real-one-00000001";
const MAC: &str = "FAKE0000CAM1";

/// Answers every HL command with the next command id and the same payload;
/// streams the pattern after the first; command 99 opens the speaker.
struct Echo;

#[async_trait]
impl Firmware for Echo {
    async fn run(self: Arc<Self>, mut link: AvLink) {
        let mut pattern = Pattern::new(VideoCodec::H264);
        let mut streaming = false;
        let mut tick = tokio::time::interval(Pattern::frame_interval());
        loop {
            tokio::select! {
                c = link.next_command() => {
                    let Some(c) = c else { return };
                    let Some((cmd, payload)) = hl::parse(&c) else { continue };
                    let _ = link.answer(&hl::message(cmd + 1, payload)).await;
                    if cmd == 99 {
                        let _ = link.open_speaker().await;
                    }
                    streaming = true;
                }
                _ = tick.tick(), if streaming => {
                    let (ch, au, info) = pattern.video(4, 100);
                    if link.frame(ch, &au, &info).await.is_err() {
                        return;
                    }
                    for _ in 0..5 {
                        let (pcm, info) = pattern.audio(codec::PCMA, 8000);
                        let _ = link.frame(frame::CHANNEL_AUDIO, &pcm, &info).await;
                    }
                }
            }
        }
    }
}

fn config(cc51: bool, hello_verify: bool) -> AvConfig {
    AvConfig {
        uid: UID.into(),
        enr: ENR.into(),
        mac: MAC.into(),
        cc51,
        two_way: true,
        hello_verify,
    }
}

fn target(addr: SocketAddr, enr: &str) -> Target {
    Target {
        ip: addr.ip(),
        port: addr.port(),
        uid: UID.into(),
        auth: iotc::auth_key(enr, MAC),
    }
}

fn is(hl_cmd: u16) -> impl Fn(&[u8]) -> bool {
    move |d: &[u8]| {
        camstead_tutk::av::command_hl(d)
            .and_then(hl::parse)
            .is_some_and(|(c, _)| c == hl_cmd)
    }
}

#[tokio::test]
async fn a_dtls_camera_in_both_forms() {
    for (cc51, verify) in [(false, false), (false, true), (true, false), (true, true)] {
        let cam = FakeAvCamera::start("127.0.0.1:0".parse().unwrap(), config(cc51, verify), Arc::new(Echo))
            .await
            .unwrap();
        let av = Av::connect(&target(cam.addr(), ENR), ENR, Duration::from_secs(5)).await.unwrap();
        assert_eq!((av.cc51(), av.two_way()), (cc51, true));
        let answer = av
            .command(&hl::message(10000, b"{}"), is(10001), Duration::from_secs(5))
            .await
            .unwrap();
        assert_eq!(
            camstead_tutk::av::command_hl(&answer).and_then(hl::parse),
            Some((10001, &b"{}"[..]))
        );
        let (mut video, mut keys, mut sound) = (0, 0, 0);
        while video < 12 {
            let p = av.next_frame().await.unwrap();
            if p.channel == frame::CHANNEL_AUDIO {
                assert_eq!((p.codec, codec::audio_params(p.flags)), (codec::PCMA, (8000, 1)));
                sound += 1;
            } else {
                assert_eq!(p.codec, codec::H264);
                video += 1;
                keys += usize::from(p.keyframe);
            }
        }
        assert!(keys >= 1 && sound >= 20, "{keys} keyframes, {sound} sound frames");
        assert!(Stats::get(&cam.stats.acks) > 0, "the hub acknowledges");
        assert_eq!(Stats::get(&cam.stats.logins), 1);
        // Talk: the speaker opened, a 600 Hz tone heard.
        av.open_speaker(&hl::message(99, &[3, 1]), is(100), Duration::from_secs(5))
            .await
            .unwrap();
        for i in 0..60u32 {
            let pcm: Vec<u8> = (0..160u32)
                .map(|s| {
                    let t = f64::from(i * 160 + s) / 8000.0;
                    alaw(((t * 600.0 * std::f64::consts::TAU).sin() * 8000.0) as i16)
                })
                .collect();
            av.send_audio(codec::PCMA, 8000, false, i * 20_000, &pcm).await.unwrap();
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        let hz = Stats::get(&cam.stats.talk_hz);
        assert!(Stats::get(&cam.stats.talk_frames) >= 50, "{:?}", cam.stats.snapshot());
        assert!((570..=630).contains(&hz), "heard {hz} Hz");
        av.close().await;
    }
}

#[tokio::test]
async fn a_wrong_key_or_uid_isnt_answered() {
    let cam = FakeAvCamera::start("127.0.0.1:0".parse().unwrap(), config(false, false), Arc::new(Echo))
        .await
        .unwrap();
    let r = Av::connect(&target(cam.addr(), "another-enr"), "another-enr", Duration::from_secs(1)).await;
    assert!(matches!(r, Err(camstead_tutk::av::AvError::Iotc(IotcError::NoAnswer))));
    assert!(Stats::get(&cam.stats.refused_discoveries) > 0);
    let mut t = target(cam.addr(), ENR);
    t.uid = "FAKEUID0000000000002".into();
    assert!(Av::connect(&t, ENR, Duration::from_secs(1)).await.is_err());
    // The right auth key but a wrong ENR as the PSK: DTLS fails.
    let r = Av::connect(&target(cam.addr(), ENR), "another-enr", Duration::from_secs(2)).await;
    assert!(matches!(r, Err(camstead_tutk::av::AvError::Dtls(_))), "{:?}", r.err());
}

#[tokio::test]
async fn a_camera_that_goes_quiet_ends_the_stream() {
    let cam = FakeAvCamera::start("127.0.0.1:0".parse().unwrap(), config(false, false), Arc::new(Echo))
        .await
        .unwrap();
    let av = Av::connect(&target(cam.addr(), ENR), ENR, Duration::from_secs(5)).await.unwrap();
    av.command(&hl::message(1, b""), is(2), Duration::from_secs(5)).await.unwrap();
    av.next_frame().await.unwrap();
    cam.power.set_off(true);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let mut ended = false;
    for _ in 0..400 {
        if av.next_frame().await.is_err() {
            ended = true;
            break;
        }
    }
    assert!(ended, "the stream ends once the camera is gone");
}

/// Answers command 0x100 with 0x101 and the same data; streams frames of a
/// 32-byte header and a payload after it.
struct Miss;

#[async_trait]
impl fake_legacy::Firmware for Miss {
    async fn run(self: Arc<Self>, mut link: LegacyLink) {
        let mut tick = tokio::time::interval(LegacyLink::interval(20));
        let mut streaming = false;
        let mut n = 0u32;
        loop {
            tokio::select! {
                c = link.next_command() => {
                    let Some((t, data)) = c else { return };
                    link.answer(t + 1, &data).await;
                    streaming = true;
                }
                _ = tick.tick(), if streaming => {
                    n += 1;
                    let mut header = vec![0u8; 32];
                    header[..4].copy_from_slice(&n.to_le_bytes());
                    // Big and small frames: chunked and single.
                    let payload = vec![(n % 251) as u8; if n.is_multiple_of(3) { 2500 } else { 300 }];
                    link.media(&header, &payload).await;
                }
            }
        }
    }
}

#[tokio::test]
async fn the_older_sessions_16_and_25() {
    for version in [Version::S16, Version::S25] {
        let cfg = LegacyConfig {
            uid: UID.into(),
            username: "Miss".into(),
            password: "client".into(),
            version,
        };
        let cam = FakeLegacyCamera::start("127.0.0.1:0".parse().unwrap(), cfg, Arc::new(Miss))
            .await
            .unwrap();
        let (ip, port) = (cam.addr().ip(), cam.addr().port());
        let conn = Conn::connect(ip, port, UID, "Miss", "client", Duration::from_secs(5))
            .await
            .unwrap();
        assert_eq!(conn.session(), version);
        assert!(conn.version().contains("SDK 3.3.0.6"), "{}", conn.version());
        conn.write_command(0x100, br#"{"hello":1}"#).await.unwrap();
        let (t, data) = tokio::time::timeout(Duration::from_secs(5), conn.read_command())
            .await
            .unwrap()
            .unwrap();
        assert_eq!((t, data.as_slice()), (0x101, &br#"{"hello":1}"#[..]));
        let mut seen = Vec::new();
        while seen.len() < 9 {
            let (h, p) = tokio::time::timeout(Duration::from_secs(5), conn.read_media())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(h.len(), 32);
            let n = u32::from_le_bytes(h[..4].try_into().unwrap());
            assert_eq!(p.len(), if n.is_multiple_of(3) { 2500 } else { 300 }, "{version:?} frame {n}");
            assert!(p.iter().all(|b| *b == (n % 251) as u8));
            seen.push(n);
        }
        assert!(seen.windows(2).all(|w| w[1] == w[0] + 1), "in order, none lost: {seen:?}");
        // A wrong login isn't answered.
        let r = Conn::connect(ip, port, UID, "Miss", "wrong", Duration::from_secs(1)).await;
        assert!(matches!(r, Err(IotcError::NoAnswer)));
    }
}
