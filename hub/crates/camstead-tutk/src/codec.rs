//! TUTK's codec ids and sound flags (go2rtc's `pkg/tutk/codec.go`, MIT,
//! whose table cites seydx/tutk_wyze).

pub const MPEG4: u8 = 0x4c;
pub const H263: u8 = 0x4d;
pub const H264: u8 = 0x4e;
pub const MJPEG: u8 = 0x4f;
pub const H265: u8 = 0x50;

pub const AAC_RAW: u8 = 0x86;
pub const AAC_ADTS: u8 = 0x87;
pub const AAC_LATM: u8 = 0x88;
pub const PCMU: u8 = 0x89;
pub const PCMA: u8 = 0x8a;
pub const ADPCM: u8 = 0x8b;
/// 16-bit linear PCM, little-endian.
pub const PCML: u8 = 0x8c;
pub const SPEEX: u8 = 0x8d;
pub const MP3: u8 = 0x8e;
pub const G726: u8 = 0x8f;
pub const AAC_ALT: u8 = 0x90;
pub const OPUS: u8 = 0x92;

/// The sample rates a sound frame's flags index (bits 2 to 5).
pub const SAMPLE_RATES: [u32; 9] = [8000, 11025, 12000, 16000, 22050, 24000, 32000, 44100, 48000];

pub fn is_video(id: u8) -> bool {
    (MPEG4..=H265).contains(&id)
}

pub fn is_audio(id: u8) -> bool {
    (AAC_RAW..=OPUS).contains(&id)
}

pub fn is_aac(id: u8) -> bool {
    matches!(id, AAC_RAW | AAC_ADTS | AAC_LATM | AAC_ALT)
}

/// A sample rate's index in [`SAMPLE_RATES`] (16 kHz's for one it lacks).
pub fn sample_rate_index(rate: u32) -> u8 {
    SAMPLE_RATES.iter().position(|r| *r == rate).unwrap_or(3) as u8
}

/// Samples per channel in one frame of `id`.
pub fn samples_per_frame(id: u8) -> u32 {
    match id {
        AAC_RAW | AAC_ADTS | AAC_LATM | AAC_ALT => 1024,
        PCMU | PCMA | PCML | ADPCM | SPEEX | G726 => 160,
        MP3 => 1152,
        OPUS => 960,
        _ => 1024,
    }
}

/// A sound frame's flags: the rate's index in bits 2 to 5, 16-bit in bit
/// 1, stereo in bit 0.
pub fn audio_flags(rate: u32, stereo: bool) -> u8 {
    (sample_rate_index(rate) << 2) | 0x02 | u8::from(stereo)
}

/// The rate and channels a sound frame's flags say.
pub fn audio_params(flags: u8) -> (u32, u8) {
    let rate = SAMPLE_RATES.get(usize::from((flags >> 2) & 0x0f)).copied().unwrap_or(16_000);
    (rate, if flags & 1 == 1 { 2 } else { 1 })
}

/// ITU-T G.711 µ-law (A-law is `camstead_cloudkeys::sound::alaw`).
pub fn ulaw(pcm: i16) -> u8 {
    const BIAS: i32 = 0x84;
    let mut s = i32::from(pcm);
    let sign = if s < 0 {
        s = -s;
        0x80
    } else {
        0
    };
    s = (s + BIAS).min(0x7fff);
    let exponent = (31 - (s as u32).leading_zeros()).saturating_sub(7).min(7);
    let mantissa = (s >> (exponent + 3)) & 0x0f;
    !((sign | (exponent << 4) as i32 | mantissa) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ulaw_known_values() {
        // G.711's table: 0 is 0xff, the extremes 0x80 and 0x00.
        assert_eq!(ulaw(0), 0xff);
        assert_eq!(ulaw(i16::MAX), 0x80);
        assert_eq!(ulaw(i16::MIN + 1), 0x00);
    }

    #[test]
    fn kinds_and_flags() {
        assert!(is_video(H264) && is_video(H265) && !is_video(PCMA));
        assert!(is_audio(PCMU) && is_audio(OPUS) && !is_audio(H264));
        assert_eq!(audio_params(audio_flags(8000, false)), (8000, 1));
        assert_eq!(audio_params(audio_flags(16000, true)), (16000, 2));
        assert_eq!(audio_flags(16000, false), (3 << 2) | 2);
        assert_eq!(sample_rate_index(44100), 7);
        assert_eq!(sample_rate_index(9999), 3);
        assert_eq!(samples_per_frame(PCMA), 160);
    }
}
