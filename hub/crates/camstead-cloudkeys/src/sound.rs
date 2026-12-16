//! Opus to G.711 A-law (ADR 0060). Xiaomi's newer cameras send Opus at 48
//! kHz, stereo; the media engine takes AAC-LC and G.711 (ADR 0050), which
//! its clips keep as they came. Each Opus packet becomes A-law at 16 kHz,
//! mono (the sound of a camera's microphone; what MStar cameras send).

use bytes::Bytes;

use crate::feed::{AudioCodec, AudioFormat};

/// The rate the A-law comes out at.
pub const RATE: u32 = 16_000;
const OPUS_RATE: u32 = 48_000;
/// The longest Opus packet: 120 ms at 48 kHz.
const MAX_SAMPLES: usize = 5760;

pub struct OpusToAlaw {
    /// In a mutex only to be `Sync`: a camera session holds it across awaits.
    decoder: std::sync::Mutex<opus::Decoder>,
    channels: usize,
    pcm: Vec<i16>,
}

impl OpusToAlaw {
    /// For a stream of `channels` (1 or 2) Opus packets.
    pub fn new(channels: u8) -> Result<Self, String> {
        let ch = if channels == 1 {
            opus::Channels::Mono
        } else {
            opus::Channels::Stereo
        };
        let decoder = opus::Decoder::new(OPUS_RATE, ch).map_err(|e| format!("opus: {e}"))?;
        Ok(Self {
            decoder: std::sync::Mutex::new(decoder),
            channels: if channels == 1 { 1 } else { 2 },
            pcm: vec![0; MAX_SAMPLES * 2],
        })
    }

    /// What comes out.
    pub fn format() -> AudioFormat {
        AudioFormat::g711(AudioCodec::Pcma, RATE, 1)
    }

    /// One Opus packet as A-law; a packet that doesn't decode gives
    /// nothing (the engine fills holes with silence).
    pub fn convert(&mut self, packet: &[u8]) -> Option<Bytes> {
        let decoder = self.decoder.get_mut().expect("poisoned");
        let n = decoder.decode(packet, &mut self.pcm, false).ok()?;
        let ch = self.channels;
        let mut out = Vec::with_capacity(n / 3 + 1);
        // Mono, then every three samples averaged: 48 kHz to 16 kHz with
        // a crude low-pass, enough for a microphone.
        for chunk in self.pcm[..n * ch].chunks(3 * ch) {
            let sum: i32 = chunk.iter().map(|s| i32::from(*s)).sum();
            let mean = sum / chunk.len() as i32;
            out.push(alaw(mean.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16));
        }
        Some(Bytes::from(out))
    }
}

/// ITU-T G.711 A-law.
pub fn alaw(pcm: i16) -> u8 {
    let sign = if pcm < 0 { 0x00 } else { 0x80 };
    let magnitude = if pcm < 0 { -(i32::from(pcm) + 1) } else { i32::from(pcm) } as u32;
    let exponent = (31 - magnitude.max(1).leading_zeros()).saturating_sub(7).min(7);
    let mantissa = if exponent == 0 {
        magnitude >> 4
    } else {
        magnitude >> (exponent + 3)
    } & 0x0f;
    ((sign | (exponent << 4) | mantissa) as u8) ^ 0x55
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opus_tone_becomes_alaw_at_16k() {
        // 40 ms of a 1 kHz tone, stereo, as Xiaomi's cameras send it.
        let mut enc = opus::Encoder::new(48_000, opus::Channels::Stereo, opus::Application::Audio).unwrap();
        let mut conv = OpusToAlaw::new(2).unwrap();
        let mut total = 0;
        let mut loud = 0;
        for k in 0..10 {
            let pcm: Vec<i16> = (0..1920)
                .flat_map(|i| {
                    let t = (k * 1920 + i) as f64 / 48_000.0;
                    let s = ((t * 1000.0 * std::f64::consts::TAU).sin() * 12_000.0) as i16;
                    [s, s]
                })
                .collect();
            let mut packet = vec![0u8; 4000];
            let n = enc.encode(&pcm, &mut packet).unwrap();
            let out = conv.convert(&packet[..n]).unwrap();
            assert_eq!(out.len(), 640, "40 ms at 16 kHz");
            total += out.len();
            // Silence is 0xd5 (A-law's +8); the tone moves well away from it.
            loud += out.iter().filter(|b| (**b ^ 0x55) & 0x70 >= 0x50).count();
        }
        assert_eq!(total, 6400);
        assert!(loud > 1000, "{loud}");
        assert_eq!(OpusToAlaw::format().sample_rate, 16_000);
    }

    #[test]
    fn alaw_reference_points() {
        assert_eq!(alaw(0), 0xd5);
        assert_eq!(alaw(-1), 0x55);
        assert_eq!(alaw(i16::MAX), 0xaa);
        assert_eq!(alaw(i16::MIN), 0x2a);
    }
}
