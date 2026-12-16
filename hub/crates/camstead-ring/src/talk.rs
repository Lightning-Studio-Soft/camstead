//! Two-way talk through Ring's live session (ADR 0061): the phone's voice,
//! as the hub's talk path hands it over (8 kHz mono PCM,
//! `TalkSink::sample_rate`), goes back on the same WebRTC session the
//! video comes on, in the audio codec Ring's answer picked:
//!
//! - **Opus** when the answer has it (ring-client-api's `isUsingOpus`):
//!   one 20 ms frame a packet on Opus's 48 kHz RTP clock (RFC 7587), mono.
//! - **G.711 µ-law** otherwise: 160 samples a packet on the 8 kHz clock.
//!
//! Ring's speaker is off in a live session until the client sends
//! `camera_options` with `stealth_mode: false`, once Ring said
//! `camera_connected` (ring-client-api's `activateCameraSpeaker`, go2rtc's
//! `AddTrack`). The hub sends it when talk starts and `stealth_mode: true`
//! when the last talker stops, which puts the session back as it began
//! (neither reference sends that: their speaker stays on until the call
//! ends).
//!
//! A talker holds the camera's session like a viewer does, so its lifetime
//! is unchanged: it ends shortly after the last viewer or talker leaves.
//! Nothing is sent while video through Ring is off for the camera: a
//! talker isn't opened then, and one open stops at the next packet.

use std::time::{Duration, Instant};

use async_trait::async_trait;
use camstead_core::driver::{DriverError, TalkSink};
use str0m::media::{Frequency, MediaTime, Pt};
use tokio::sync::{mpsc, watch};

use crate::live::{Hold, LiveVideo, off};

/// The rate the hub's talk path sends PCM at.
pub const PCM_RATE: u32 = 8000;
/// 20 ms of PCM: one packet.
pub const FRAME: usize = 160;

/// What a talker tells the camera's live session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Talk {
    /// A talker started: the speaker on.
    Start,
    /// 8 kHz mono PCM from the phone.
    Pcm(Vec<i16>),
    /// A talker stopped: the speaker off once nobody talks.
    Stop,
}

/// The codec the hub talks in: whichever Ring's answer picked.
pub enum Codec {
    Opus(Box<opus::Encoder>),
    Pcmu,
}

impl Codec {
    pub fn opus() -> Result<Self, String> {
        let mut enc =
            opus::Encoder::new(PCM_RATE, opus::Channels::Mono, opus::Application::Voip).map_err(|e| format!("Opus encoder: {e}"))?;
        let _ = enc.set_bitrate(opus::Bitrate::Bits(24_000));
        Ok(Self::Opus(Box::new(enc)))
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Opus(_) => "opus",
            Self::Pcmu => "pcmu",
        }
    }

    /// The RTP clock: 48 kHz for Opus whatever its input, 8 kHz for G.711.
    fn clock(&self) -> u64 {
        match self {
            Self::Opus(_) => 48_000,
            Self::Pcmu => 8_000,
        }
    }

    fn frequency(&self) -> Frequency {
        match self {
            Self::Opus(_) => Frequency::FORTY_EIGHT_KHZ,
            Self::Pcmu => Frequency::EIGHT_KHZ,
        }
    }

    fn encode(&mut self, frame: &[i16]) -> Option<Vec<u8>> {
        match self {
            Self::Opus(enc) => {
                let mut out = vec![0u8; 1275];
                let n = enc.encode(frame, &mut out).ok()?;
                out.truncate(n);
                Some(out)
            }
            Self::Pcmu => Some(frame.iter().map(|s| ulaw(*s)).collect()),
        }
    }
}

/// The hub's audio into Ring's session: the codec, the payload type
/// Ring's answer gave it, and the RTP timeline.
pub struct Uplink {
    pub pt: Pt,
    pub codec: Codec,
    pending: Vec<i16>,
    /// The next packet's time, on the codec's clock.
    ts: u64,
    /// When the timeline started: a new talk after a pause starts where
    /// the wall clock is, so the gap shows in the timestamps.
    origin: Instant,
    pub packets: u64,
}

impl Uplink {
    pub fn new(pt: Pt, codec: Codec) -> Self {
        Self {
            pt,
            codec,
            pending: Vec::with_capacity(FRAME * 4),
            ts: 0,
            origin: Instant::now(),
            packets: 0,
        }
    }

    /// A talk starts: the timeline catches up with the wall clock.
    pub fn resume(&mut self) {
        self.pending.clear();
        let now = elapsed_ticks(self.origin.elapsed(), self.codec.clock());
        self.ts = self.ts.max(now);
    }

    /// PCM in; packets out (payload and RTP time), 20 ms each.
    pub fn push(&mut self, pcm: &[i16]) -> Vec<(Vec<u8>, MediaTime)> {
        self.pending.extend_from_slice(pcm);
        let mut out = Vec::new();
        while self.pending.len() >= FRAME {
            let frame: Vec<i16> = self.pending.drain(..FRAME).collect();
            out.extend(self.packet(&frame));
        }
        out
    }

    /// The rest, padded with silence to a whole packet.
    pub fn flush(&mut self) -> Option<(Vec<u8>, MediaTime)> {
        if self.pending.is_empty() {
            return None;
        }
        let mut frame = std::mem::take(&mut self.pending);
        frame.resize(FRAME, 0);
        self.packet(&frame)
    }

    fn packet(&mut self, frame: &[i16]) -> Option<(Vec<u8>, MediaTime)> {
        let data = self.codec.encode(frame)?;
        let at = MediaTime::new(self.ts, self.codec.frequency());
        self.ts += self.codec.clock() * FRAME as u64 / u64::from(PCM_RATE);
        self.packets += 1;
        Some((data, at))
    }
}

fn elapsed_ticks(d: Duration, clock: u64) -> u64 {
    (d.as_micros() as u64).saturating_mul(clock) / 1_000_000
}

/// ITU-T G.711 µ-law of one sample (as its reference encoder).
pub fn ulaw(sample: i16) -> u8 {
    const BIAS: i32 = 0x84;
    const CLIP: i32 = 32635;
    let mut s = i32::from(sample);
    let sign = if s < 0 {
        s = -s;
        0x80
    } else {
        0
    };
    s = s.min(CLIP) + BIAS;
    let mut exponent = 7;
    let mut mask = 0x4000;
    while exponent > 0 && s & mask == 0 {
        exponent -= 1;
        mask >>= 1;
    }
    let mantissa = (s >> (exponent + 3)) & 0x0f;
    !(sign | (exponent << 4) | mantissa) as u8
}

/// G.711 µ-law back to linear (the reference decoder).
pub fn ulaw_decode(byte: u8) -> i16 {
    let b = !byte;
    let sign = b & 0x80;
    let exponent = (b >> 4) & 0x07;
    let mantissa = i32::from(b & 0x0f);
    let magnitude = (((mantissa << 3) + 0x84) << exponent) - 0x84;
    (if sign != 0 { -magnitude } else { magnitude }) as i16
}

/// The camera's speaker, through its Ring session: what the hub's talk
/// path opens (`CameraDriver::open_talk`).
pub struct RingTalk {
    live: LiveVideo,
    tx: mpsc::Sender<Talk>,
    ended: watch::Receiver<Option<String>>,
    closed: bool,
    _hold: Hold,
}

impl RingTalk {
    pub(crate) fn new(live: LiveVideo, tx: mpsc::Sender<Talk>, ended: watch::Receiver<Option<String>>, hold: Hold) -> Self {
        Self {
            live,
            tx,
            ended,
            closed: false,
            _hold: hold,
        }
    }

    fn stop(&mut self) {
        if !self.closed {
            self.closed = true;
            // The session's loop may be gone: nothing to switch off then.
            let _ = self.tx.try_send(Talk::Stop);
        }
    }
}

#[async_trait]
impl TalkSink for RingTalk {
    fn sample_rate(&self) -> u32 {
        PCM_RATE
    }

    async fn send_pcm(&mut self, samples: &[i16]) -> Result<(), DriverError> {
        // Turned off while talking: not one more packet.
        if !self.live.allowed() {
            self.stop();
            return Err(off());
        }
        if let Some(why) = self.ended.borrow().clone() {
            return Err(DriverError::Offline(why));
        }
        if self.closed {
            return Err(DriverError::Offline("talk ended".into()));
        }
        self.tx
            .send(Talk::Pcm(samples.to_vec()))
            .await
            .map_err(|_| DriverError::Offline("Ring's session ended".into()))
    }

    async fn close(&mut self) {
        if !self.closed {
            self.closed = true;
            let _ = tokio::time::timeout(Duration::from_secs(1), self.tx.send(Talk::Stop)).await;
        }
    }
}

impl Drop for RingTalk {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ulaw_round_trips_within_its_step() {
        assert_eq!(ulaw(0), 0xff);
        assert_eq!(ulaw(-32768), 0x00);
        for s in [-30000i16, -1000, -8, 0, 7, 500, 12000, 32000] {
            let back = ulaw_decode(ulaw(s));
            let step = (i32::from(s).abs() / 16).max(8);
            assert!((i32::from(back) - i32::from(s)).abs() <= step, "{s} came back {back}");
        }
    }

    #[test]
    fn opus_packets_every_20_ms_on_the_48k_clock() {
        let mut up = Uplink::new(Pt::new_with_value(111), Codec::opus().unwrap());
        let tone: Vec<i16> = (0..400).map(|i| ((i as f32 * 0.47).sin() * 8000.0) as i16).collect();
        let out = up.push(&tone);
        assert_eq!(out.len(), 2, "two whole frames; 80 samples wait");
        assert_eq!(out[0].1.numer(), 0);
        assert_eq!(out[1].1.numer(), 960);
        assert_eq!(out[1].1.denom(), 48_000);
        let last = up.flush().expect("the rest, padded");
        assert_eq!(last.1.numer(), 1920);
        assert!(up.flush().is_none());
        let mut dec = opus::Decoder::new(8000, opus::Channels::Mono).unwrap();
        let mut pcm = [0i16; 960];
        assert_eq!(dec.decode(&out[0].0, &mut pcm, false).unwrap(), 160);
        assert_eq!(up.packets, 3);
    }

    #[test]
    fn pcmu_packets_are_160_bytes_on_the_8k_clock() {
        let mut up = Uplink::new(Pt::new_with_value(0), Codec::Pcmu);
        let out = up.push(&[1000; 320]);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].0.len(), 160);
        assert_eq!((out[1].1.numer(), out[1].1.denom()), (160, 8000));
        assert!(out[0].0.iter().all(|b| *b == ulaw(1000)));
    }

    #[test]
    fn a_talk_after_a_pause_starts_where_the_clock_is() {
        let mut up = Uplink::new(Pt::new_with_value(0), Codec::Pcmu);
        up.origin = Instant::now() - Duration::from_secs(3);
        up.push(&[0; 160]);
        up.resume();
        let out = up.push(&[0; 160]);
        assert!(out[0].1.numer() >= 3 * 8000, "{}", out[0].1.numer());
    }
}
