//! Talking through a HomeKit camera's speaker (ADR 0062): HAP takes the
//! controller's sound only inside a stream session, on the session's sound
//! port with the hub's own SRTP keys, in the codec the session agreed. The
//! hub's talk path hands every speaker 8 kHz PCM; it's cut into 20 ms
//! frames, encoded (Opus, or G.711 at the session's rate) and sent as SRTP
//! from the session's own socket. With no stream running (nobody watching),
//! talk opens a session of its own and keeps it while it lasts.

use async_trait::async_trait;
use camstead_core::driver::{DriverError, TalkSink};

use crate::rtp;
use crate::stream::{LiveStream, TalkPath};
use crate::stream_config::AudioCodec;

/// The payload type of the sessions' sound (`stream::AUDIO_PT`).
const AUDIO_PT: u8 = 110;
/// What the hub's talk path hands a speaker (`camstead-hub`'s `talk.rs`).
pub const PCM_RATE: u32 = 8000;
/// 20 ms of it: one packet.
const FRAME: usize = 160;

/// ITU-T G.711 µ-law.
pub fn mulaw(pcm: i16) -> u8 {
    const BIAS: i32 = 0x84;
    let mut x = i32::from(pcm);
    let sign = if x < 0 {
        x = -x;
        0x80
    } else {
        0
    };
    x = (x + BIAS).min(0x7fff);
    let exponent = (31 - (x as u32).leading_zeros()).saturating_sub(7).min(7);
    let mantissa = (x >> (exponent + 3)) & 0x0f;
    !((sign | (exponent << 4) as i32 | mantissa) as u8)
}

/// `pcm` at `k` times its rate, by straight lines from the sample before
/// (`last`, carried from frame to frame).
pub fn upsample(pcm: &[i16], k: usize, last: &mut i16) -> Vec<i16> {
    if k <= 1 {
        return pcm.to_vec();
    }
    let mut out = Vec::with_capacity(pcm.len() * k);
    for &s in pcm {
        let (from, to) = (i32::from(*last), i32::from(s));
        for j in 1..=k as i32 {
            out.push((from + (to - from) * j / k as i32) as i16);
        }
        *last = s;
    }
    out
}

/// One talk: PCM in, sound into the camera's session.
pub struct Talker {
    path: TalkPath,
    opus: Option<opus::Encoder>,
    /// The session's rate over the hub's (G.711 at 16 or 24 kHz).
    k: usize,
    last: i16,
    pending: Vec<i16>,
    seq: u16,
    ts: u32,
    /// The session talk opened itself, when no stream was running.
    _own: Option<LiveStream>,
    /// Packets sent (tests).
    pub sent: u64,
}

impl Talker {
    pub fn new(path: TalkPath, own: Option<LiveStream>) -> Result<Self, DriverError> {
        // Opus takes 8 kHz in whatever rate the session agreed: the
        // camera's decoder plays it at its own.
        let opus = match path.choice.codec {
            AudioCodec::Opus => Some(
                opus::Encoder::new(PCM_RATE, opus::Channels::Mono, opus::Application::Voip)
                    .map_err(|e| DriverError::Other(format!("opus: {e}")))?,
            ),
            AudioCodec::Pcma | AudioCodec::Pcmu => None,
            other => return Err(DriverError::Unsupported(format!("talk in {}", other.name()))),
        };
        let k = (path.choice.hz() / PCM_RATE).max(1) as usize;
        let mut start = [0u8; 4];
        crate::crypto::random(&mut start);
        Ok(Self {
            path,
            opus,
            k,
            last: 0,
            pending: Vec::new(),
            seq: u16::from_be_bytes([start[0], start[1]]),
            ts: u32::from_be_bytes(start),
            _own: own,
            sent: 0,
        })
    }

    /// One 20 ms frame's payload, and its RTP clock ticks.
    fn encode(&mut self, pcm: &[i16]) -> Result<(Vec<u8>, u32), DriverError> {
        match self.opus.as_mut() {
            Some(enc) => {
                let mut out = vec![0u8; 400];
                let n = enc.encode(pcm, &mut out).map_err(|e| DriverError::Other(format!("opus: {e}")))?;
                out.truncate(n);
                // Opus on RTP counts at 48 kHz (RFC 7587).
                Ok((out, 960))
            }
            None => {
                let at_rate = upsample(pcm, self.k, &mut self.last);
                let ticks = at_rate.len() as u32;
                let law = self.path.choice.codec;
                let payload = at_rate
                    .iter()
                    .map(|s| match law {
                        AudioCodec::Pcmu => mulaw(*s),
                        _ => camstead_cloudkeys::sound::alaw(*s),
                    })
                    .collect();
                Ok((payload, ticks))
            }
        }
    }
}

#[async_trait]
impl TalkSink for Talker {
    fn sample_rate(&self) -> u32 {
        PCM_RATE
    }

    async fn send_pcm(&mut self, samples: &[i16]) -> Result<(), DriverError> {
        self.pending.extend_from_slice(samples);
        while self.pending.len() >= FRAME {
            let pcm: Vec<i16> = self.pending.drain(..FRAME).collect();
            let (payload, ticks) = self.encode(&pcm)?;
            let packet = rtp::packet(false, AUDIO_PT, self.seq, self.ts, self.path.ssrc, &payload);
            let wire = match self.path.srtp.lock().expect("poisoned").as_mut() {
                Some(c) => c.protect_rtp(&packet),
                None => packet,
            };
            self.path
                .sock
                .send_to(&wire, self.path.to)
                .await
                .map_err(|e| DriverError::Offline(e.to_string()))?;
            self.seq = self.seq.wrapping_add(1);
            self.ts = self.ts.wrapping_add(ticks);
            self.sent += 1;
        }
        Ok(())
    }

    async fn close(&mut self) {
        self.pending.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mulaw_reference_points() {
        assert_eq!(mulaw(0), 0xff);
        assert_eq!(mulaw(-1), 0x7f);
        assert_eq!(mulaw(i16::MAX), 0x80);
    }

    #[test]
    fn upsampling_draws_straight_lines_across_frames() {
        let mut last = 0;
        assert_eq!(upsample(&[100, 300], 2, &mut last), [50, 100, 200, 300]);
        assert_eq!(upsample(&[0], 2, &mut last), [150, 0], "from the frame before");
        assert_eq!(upsample(&[300], 3, &mut last), [100, 200, 300]);
        assert_eq!(upsample(&[7, 8], 1, &mut last), [7, 8]);
        assert_eq!(upsample(&[i16::MIN], 2, &mut 32767).len(), 2);
    }
}
