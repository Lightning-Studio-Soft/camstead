//! A fake Wyze camera at home (ADR 0082): `camstead-tutk`'s fake DTLS
//! camera (IOTC plain or CC51, DTLS 0xCCAC, the AV login, frames, the
//! speaker channel) running Wyze's K commands as go2rtc's client sends
//! them (`pkg/wyze/client.go`, MIT): the challenge in the status asked for
//! (1, 3 or 6), the answer checked, the resolution, channels on and off,
//! the speaker opened on K10010 type 3. Video is ffmpeg's `testsrc2`, sound
//! a 1 kHz tone in the format asked for (µ-law, A-law or 16-bit PCM).
//! Checked in the QA against go2rtc's own Wyze client as well.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use camstead_cloudkeys::VideoCodec;
use camstead_tutk::fake::av::{AvConfig, AvLink, FakeAvCamera, Firmware, Pattern};
use camstead_tutk::{frame, hl};
use serde_json::json;

use crate::local::{
    self, FRAME_360P, K_AUTH, K_AUTH_RESULT, K_CHALLENGE, K_CHALLENGE_RESP, K_CONTROL, K_CONTROL_RESP, K_RES, K_RES_DB, K_RES_DB_RESP,
    K_RES_RESP, MEDIA_SPEAKER,
};

/// What the firmware saw.
#[derive(Debug, Default)]
pub struct Seen {
    pub challenges: AtomicU64,
    pub accepted: AtomicU64,
    pub refused: AtomicU64,
    /// The frame sizes asked for (K10056 / K10052), in order.
    pub frame_sizes: Mutex<Vec<u8>>,
    pub speaker_opens: AtomicU64,
}

/// Wyze's firmware for the fake camera.
pub struct WyzeFirmware {
    pub video: VideoCodec,
    /// The sound it sends (TUTK's codec id) and its rate.
    pub audio: (u8, u32),
    /// The challenge's status (1, 3 or 6).
    pub status: u8,
    pub seen: Arc<Seen>,
}

#[async_trait]
impl Firmware for WyzeFirmware {
    async fn run(self: Arc<Self>, mut link: AvLink) {
        let enr = link.config().enr.clone();
        let mut challenge = None;
        let (mut video, mut audio) = (false, false);
        let mut frame_size = 0u8;
        let mut pattern = Pattern::new(self.video);
        let mut tick = tokio::time::interval(Pattern::frame_interval());
        loop {
            tokio::select! {
                c = link.next_command() => {
                    let Some(c) = c else { return };
                    let Some((cmd, p)) = hl::parse(&c) else { continue };
                    let answer = match cmd {
                        K_AUTH => {
                            let c: [u8; 16] = rand::random();
                            challenge = Some(c);
                            self.seen.challenges.fetch_add(1, Ordering::SeqCst);
                            let mut a = vec![self.status];
                            a.extend_from_slice(&c);
                            hl::message(K_CHALLENGE, &a)
                        }
                        K_CHALLENGE_RESP if p.len() >= 22 => {
                            let ok = challenge.is_some_and(|c| local::challenge_response(&c, &enr, self.status) == p[..16]);
                            if ok {
                                self.seen.accepted.fetch_add(1, Ordering::SeqCst);
                                video = p[20] == 1;
                                audio = p[21] == 1;
                                hl::message(K_AUTH_RESULT, json!({"connectionRes": "1", "cameraInfo": {"channelRequestResult": {"audio": "1", "video": "1"}}}).to_string().as_bytes())
                            } else {
                                self.seen.refused.fetch_add(1, Ordering::SeqCst);
                                hl::message(K_AUTH_RESULT, br#"{"connectionRes":"2"}"#)
                            }
                        }
                        K_RES if !p.is_empty() => {
                            frame_size = p[0].saturating_sub(1);
                            self.seen.frame_sizes.lock().expect("poisoned").push(frame_size);
                            hl::message(K_RES_RESP, &[1])
                        }
                        K_RES_DB if p.len() >= 3 => {
                            frame_size = p[2].saturating_sub(1);
                            self.seen.frame_sizes.lock().expect("poisoned").push(frame_size);
                            hl::message(K_RES_DB_RESP, &[1])
                        }
                        K_CONTROL if p.len() >= 2 => hl::message(K_CONTROL_RESP, &[p[0], 1]),
                        _ => continue,
                    };
                    if link.answer(&answer).await.is_err() {
                        return;
                    }
                    if cmd == K_CONTROL && p[0] == MEDIA_SPEAKER && p[1] == 1 {
                        self.seen.speaker_opens.fetch_add(1, Ordering::SeqCst);
                        let _ = link.open_speaker().await;
                    }
                }
                _ = tick.tick(), if video => {
                    let (tier, bitrate) = if frame_size == FRAME_360P { (1, 30) } else { (4, 100) };
                    let (ch, au, info) = pattern.video(tier, bitrate);
                    if link.frame(ch, &au, &info).await.is_err() {
                        return;
                    }
                    if audio {
                        // 100 ms of sound a picture, as five 20 ms frames.
                        for _ in 0..5 {
                            let (data, info) = pattern.audio(self.audio.0, self.audio.1);
                            if link.frame(frame::CHANNEL_AUDIO, &data, &info).await.is_err() {
                                return;
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The QA's fake cameras at home: their device's id, model and name, its
/// made-up TUTK UID and ENR, and how it speaks (CC51 or the plain form; its
/// DTLS server's cookie; the challenge's status; its sound).
pub struct Home {
    pub mac: &'static str,
    pub model: &'static str,
    pub name: &'static str,
    pub uid: &'static str,
    pub enr: &'static str,
    pub cc51: bool,
    pub hello_verify: bool,
    pub status: u8,
    pub audio: (u8, u32),
}

pub const HOMES: [Home; 3] = [
    Home {
        mac: crate::fake::CAM,
        model: "WYZE_CAKP2JFUS",
        name: "Front Porch",
        uid: "FAKEWYZEUID000000001",
        enr: "Fake-Wyze-ENR-not-real-0000000001",
        cc51: false,
        hello_verify: true,
        status: 3,
        audio: (camstead_tutk::codec::PCML, 16_000),
    },
    Home {
        mac: crate::fake::DOORBELL,
        model: "HL_DB2",
        name: "Front Door",
        uid: "FAKEWYZEUID000000002",
        enr: "Fake-Wyze-ENR-not-real-0000000002",
        cc51: true,
        hello_verify: false,
        status: 6,
        audio: (camstead_tutk::codec::PCMU, 8000),
    },
    Home {
        mac: "FAKE0000DB13",
        model: "WYZEDB3",
        name: "Side Door",
        uid: "FAKEWYZEUID000000003",
        enr: "Fake-Wyze-ENR-not-real-0000000003",
        cc51: false,
        hello_verify: false,
        status: 1,
        audio: (camstead_tutk::codec::PCMA, 8000),
    },
];

/// A fake Wyze camera at `bind`, its keys `uid`, `enr` and `mac`.
pub struct FakeCamera {
    pub camera: FakeAvCamera,
    pub seen: Arc<Seen>,
}

impl FakeCamera {
    #[allow(clippy::too_many_arguments)]
    pub async fn start(
        bind: SocketAddr,
        uid: &str,
        enr: &str,
        mac: &str,
        cc51: bool,
        hello_verify: bool,
        audio: (u8, u32),
        status: u8,
    ) -> std::io::Result<Self> {
        let seen = Arc::new(Seen::default());
        let fw = Arc::new(WyzeFirmware {
            video: VideoCodec::H264,
            audio,
            status,
            seen: Arc::clone(&seen),
        });
        let cfg = AvConfig {
            uid: uid.into(),
            enr: enr.into(),
            mac: mac.into(),
            cc51,
            two_way: true,
            hello_verify,
        };
        Ok(Self {
            camera: FakeAvCamera::start(bind, cfg, fw).await?,
            seen,
        })
    }
}
