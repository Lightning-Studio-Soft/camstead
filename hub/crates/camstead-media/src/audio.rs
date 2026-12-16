//! The camera's sound, once per source (never one encoder per viewer):
//! AAC-LC (RFC 3640 AAC-hbr) or G.711 (PCMA/PCMU, RFC 3551) → PCM → Opus
//! for live view, and the frames the hub's clips keep as they came (ADR
//! 0040, 0050). No ffmpeg process/runtime dependency.

use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;
use std::time::Instant;

use opus::{Application, Bitrate, Channels, Encoder};
use symphonia_codec_aac::AacDecoder;
use symphonia_core::codecs::audio::well_known::CODEC_ID_AAC;
use symphonia_core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia_core::packet::PacketRef;

const RATES: [u32; 13] = [
    96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
];
const OPUS_RATE: u32 = 48000;
/// 20 ms at 48 kHz: one Opus packet's length on its RTP clock.
const OPUS_SAMPLES: usize = 960;

/// What a camera's sound is (ADR 0050).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AudioCodec {
    /// AAC-LC (`MPEG4-GENERIC`, AAC-hbr).
    Aac,
    /// G.711 A-law (`PCMA`).
    Pcma,
    /// G.711 µ-law (`PCMU`).
    Pcmu,
}

impl AudioCodec {
    /// Decodes to silence (G.711 only): A-law's +8, µ-law's 0.
    pub fn silence_byte(self) -> Option<u8> {
        match self {
            AudioCodec::Aac => None,
            AudioCodec::Pcma => Some(0xd5),
            AudioCodec::Pcmu => Some(0xff),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioConfig {
    pub codec: AudioCodec,
    pub sample_rate: u32,
    pub channels: u8,
    /// AAC's AudioSpecificConfig; empty for G.711.
    pub asc: Vec<u8>,
}

impl AudioConfig {
    /// The camera's MPEG-4 AudioSpecificConfig from its SDP. AAC-LC only;
    /// other profiles stay silent without interrupting the video source.
    pub fn parse(asc: &[u8]) -> Option<Self> {
        if asc.len() < 2 {
            return None;
        }
        let aot = asc[0] >> 3;
        let index = ((asc[0] & 7) << 1) | (asc[1] >> 7);
        let channels = (asc[1] >> 3) & 15;
        // Reject 960-sample and dependency/core-coder forms for now.
        if aot != 2 || !(1..=2).contains(&channels) || asc[1] & 7 != 0 {
            return None;
        }
        Some(Self {
            codec: AudioCodec::Aac,
            sample_rate: *RATES.get(index as usize)?,
            channels,
            asc: asc.to_vec(),
        })
    }

    /// G.711 at `sample_rate` (8 kHz nearly always; MStar cameras send
    /// 16 kHz), one or two channels.
    pub fn g711(codec: AudioCodec, sample_rate: u32, channels: u8) -> Option<Self> {
        if codec == AudioCodec::Aac || !(8000..=48000).contains(&sample_rate) || !(1..=2).contains(&channels) {
            return None;
        }
        Some(Self {
            codec,
            sample_rate,
            channels,
            asc: Vec::new(),
        })
    }

    /// The sound an SDP media line offers: retina's lower-case encoding
    /// name (from `rtpmap`, or the static payload types 0 and 8), its clock
    /// rate and channels, and AAC's `config`. `None` for what the hub
    /// doesn't take (G.726, L16, Opus, …): the video goes on without sound.
    pub fn from_sdp(encoding: &str, clock_rate: u32, channels: Option<u16>, aac_config: Option<&[u8]>) -> Option<Self> {
        let channels = u8::try_from(channels.unwrap_or(1)).ok()?;
        match encoding {
            "mpeg4-generic" => Self::parse(aac_config?),
            "pcma" => Self::g711(AudioCodec::Pcma, clock_rate, channels),
            "pcmu" => Self::g711(AudioCodec::Pcmu, clock_rate, channels),
            _ => None,
        }
    }
}

impl fmt::Display for AudioConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self.codec {
            AudioCodec::Aac => "AAC-LC",
            AudioCodec::Pcma => "G.711 A-law",
            AudioCodec::Pcmu => "G.711 µ-law",
        };
        write!(f, "{name} {} Hz, {} channel(s)", self.sample_rate, self.channels)
    }
}

#[derive(Clone)]
pub struct AudioFrame {
    pub data: Arc<[u8]>,
    pub ts48k: u64,
    pub received: Instant,
}

/// AAC samples in one AAC-LC access unit (the 960-sample form isn't taken),
/// and the samples in one of the hub's G.711 frames.
pub const AAC_FRAME_SAMPLES: u32 = 1024;

/// One frame of the camera's sound as it sent it, for the hub's clips:
/// muxed as-is, never transcoded. An AAC-LC access unit (a raw data
/// block, no ADTS header), or [`AAC_FRAME_SAMPLES`] G.711 samples per
/// channel cut from the camera's packets (ADR 0050). The name is older
/// than G.711.
#[derive(Debug, Clone)]
pub struct AacFrame {
    pub data: Arc<[u8]>,
    /// The camera's audio timestamp on its video clock (90 kHz), in the
    /// same session as the video: both count from the PLAY's start
    /// (RTP-Info), so they line up.
    pub ts90k: u64,
    /// The audio's own clock (`sample_rate` units), from the same start.
    pub ts: u64,
    pub sample_rate: u32,
    pub channels: u8,
    pub codec: AudioCodec,
    pub received: Instant,
    /// The RTSP session (as [`crate::VideoFrame::session`]).
    pub session: u32,
}

/// A silent AAC-LC raw data block for `channels` (1 or 2): one element with
/// no spectral data, decoded as 1024 samples of silence. Holes in a clip's
/// sound are filled with it. Mono: SCE, `max_sfb` 1 with the zero
/// codebook, END. Stereo: a CPE with a common window, the same.
pub fn silent_aac(channels: u8) -> Option<&'static [u8]> {
    match channels {
        1 => Some(&[0x00, 0xc8, 0x00, 0x80, 0x23, 0x80]),
        2 => Some(&[0x21, 0x00, 0x49, 0x90, 0x02, 0x19, 0x00, 0x23, 0x80]),
        _ => None,
    }
}

/// A silent frame of `codec` for `channels`: [`silent_aac`], or a G.711
/// frame of [`AAC_FRAME_SAMPLES`] silent samples.
pub fn silent_frame(codec: AudioCodec, channels: u8) -> Option<Vec<u8>> {
    match codec.silence_byte() {
        None => silent_aac(channels).map(<[u8]>::to_vec),
        Some(byte) => (1..=2)
            .contains(&channels)
            .then(|| vec![byte; AAC_FRAME_SAMPLES as usize * usize::from(channels)]),
    }
}

/// Complete access units from the common MPEG4-GENERIC/AAC-hbr RTP format
/// (sizeLength=13, indexLength=3, indexDeltaLength=3). Fragments and malformed
/// lengths are discarded; an incomplete AU must never reach the decoder.
pub fn aac_units(payload: &[u8]) -> Option<Vec<&[u8]>> {
    if payload.len() < 4 {
        return None;
    }
    let header_bits = u16::from_be_bytes([payload[0], payload[1]]) as usize;
    if header_bits == 0 || !header_bits.is_multiple_of(16) {
        return None;
    }
    let count = header_bits / 16;
    if count > 64 || 2 + count * 2 > payload.len() {
        return None;
    }
    let mut offset = 2 + count * 2;
    let mut units = Vec::with_capacity(count);
    for i in 0..count {
        let h = u16::from_be_bytes([payload[2 + i * 2], payload[3 + i * 2]]);
        let len = (h >> 3) as usize;
        if len == 0 || h & 7 != 0 || offset + len > payload.len() {
            return None;
        }
        units.push(&payload[offset..offset + len]);
        offset += len;
    }
    if offset != payload.len() {
        return None;
    }
    Some(units)
}

// ---------------------------------------------------------------- G.711

/// ITU-T G.711 A-law to 16-bit linear (the reference expansion: Sun's
/// `alaw2linear`, as libavcodec's).
const fn alaw_to_linear(code: u8) -> i16 {
    let a = code ^ 0x55;
    let mut t = ((a & 0x0f) as i32) << 4;
    let segment = ((a & 0x70) >> 4) as i32;
    match segment {
        0 => t += 8,
        1 => t += 0x108,
        _ => t = (t + 0x108) << (segment - 1),
    }
    (if a & 0x80 != 0 { t } else { -t }) as i16
}

/// ITU-T G.711 µ-law to 16-bit linear (Sun's `ulaw2linear`).
const fn ulaw_to_linear(code: u8) -> i16 {
    let u = !code;
    let t = ((((u & 0x0f) as i32) << 3) + 0x84) << ((u & 0x70) >> 4);
    (if u & 0x80 != 0 { 0x84 - t } else { t - 0x84 }) as i16
}

const fn table(alaw: bool) -> [i16; 256] {
    let mut t = [0i16; 256];
    let mut i = 0;
    while i < 256 {
        t[i] = if alaw { alaw_to_linear(i as u8) } else { ulaw_to_linear(i as u8) };
        i += 1;
    }
    t
}

static ALAW: [i16; 256] = table(true);
static ULAW: [i16; 256] = table(false);

/// G.711 bytes to linear PCM (interleaved as they came), appended to `out`.
pub fn g711_decode(codec: AudioCodec, data: &[u8], out: &mut Vec<i16>) {
    let table = match codec {
        AudioCodec::Pcma => &ALAW,
        AudioCodec::Pcmu => &ULAW,
        AudioCodec::Aac => return,
    };
    out.extend(data.iter().map(|b| table[usize::from(*b)]));
}

/// Cuts the camera's G.711 packets (whatever their length) into frames of
/// [`AAC_FRAME_SAMPLES`] samples, each stamped with its first sample's
/// time, so clips place them like AAC frames. A short hole (under a
/// second) is filled with silence inside the frame; a longer one, or time
/// going back, ends the frame (padded) and starts a new one there.
struct G711Frames {
    codec: AudioCodec,
    channels: usize,
    rate: u64,
    buf: Vec<u8>,
    /// The time of `buf`'s first sample, and of the next sample expected.
    start: u64,
    next: u64,
}

impl G711Frames {
    fn new(config: &AudioConfig) -> Self {
        Self {
            codec: config.codec,
            channels: usize::from(config.channels.max(1)),
            rate: u64::from(config.sample_rate.max(1)),
            buf: Vec::new(),
            start: 0,
            next: 0,
        }
    }

    fn frame_bytes(&self) -> usize {
        AAC_FRAME_SAMPLES as usize * self.channels
    }

    fn push(&mut self, payload: &[u8], ts: u64, out: &mut Vec<(u64, Vec<u8>)>) {
        let samples = payload.len() / self.channels;
        if samples == 0 {
            return;
        }
        let silence = self.codec.silence_byte().unwrap_or(0);
        if self.buf.is_empty() {
            self.start = ts;
            self.next = ts;
        } else if ts > self.next && ts - self.next < self.rate {
            let hole = (ts - self.next) as usize * self.channels;
            self.extend(&vec![silence; hole], out);
        } else if ts != self.next {
            let pad = self.frame_bytes() - self.buf.len();
            self.extend(&vec![silence; pad], out);
            self.start = ts;
            self.next = ts;
        }
        self.extend(&payload[..samples * self.channels], out);
    }

    fn extend(&mut self, mut data: &[u8], out: &mut Vec<(u64, Vec<u8>)>) {
        let frame = self.frame_bytes();
        while !data.is_empty() {
            let take = (frame - self.buf.len()).min(data.len());
            self.buf.extend_from_slice(&data[..take]);
            data = &data[take..];
            self.next += (take / self.channels) as u64;
            if self.buf.len() == frame {
                out.push((self.start, std::mem::take(&mut self.buf)));
                self.start += u64::from(AAC_FRAME_SAMPLES);
            }
        }
    }
}

// ---------------------------------------------------------------- Opus

/// Streaming linear resampler/downmix for voice audio. Integer phase avoids
/// drift across AAC's 1024-sample blocks and Opus's 960-sample packets.
#[derive(Default)]
struct Resampler {
    samples: VecDeque<i16>,
    position: u64,
    rate: u32,
}

impl Resampler {
    fn push(&mut self, pcm: &[i16], channels: usize, rate: u32) -> Vec<i16> {
        if channels == 0 || rate == 0 {
            return Vec::new();
        }
        if self.rate != rate {
            self.samples.clear();
            self.position = 0;
            self.rate = rate;
        }
        self.samples.extend(downmix(pcm, channels));
        let mut out = Vec::new();
        loop {
            let index = (self.position / u64::from(OPUS_RATE)) as usize;
            if index + 1 >= self.samples.len() {
                break;
            }
            let fraction = (self.position % u64::from(OPUS_RATE)) as i64;
            let a = i64::from(self.samples[index]);
            let b = i64::from(self.samples[index + 1]);
            out.push((a + (b - a) * fraction / i64::from(OPUS_RATE)) as i16);
            self.position += u64::from(rate);
        }
        let consumed = (self.position / u64::from(OPUS_RATE)) as usize;
        // Retain the interpolation edge for the next block.
        let remove = consumed.min(self.samples.len().saturating_sub(1));
        self.samples.drain(..remove);
        self.position -= remove as u64 * u64::from(OPUS_RATE);
        out
    }
}

fn downmix(pcm: &[i16], channels: usize) -> impl Iterator<Item = i16> + '_ {
    pcm.chunks_exact(channels)
        .map(move |v| (v.iter().map(|x| i32::from(*x)).sum::<i32>() / channels as i32) as i16)
}

/// The camera's PCM → mono Opus packets on a 48 kHz timeline. libopus
/// takes 8, 12, 16, 24 and 48 kHz as they are (G.711's 8 kHz, the E1
/// Pro's 16 kHz: its own band limit, no resampling); other rates are
/// resampled to 48 kHz. The timeline follows the camera's: a short hole
/// is silence, a jump starts it over.
struct OpusOut {
    encoder: Encoder,
    /// The rate libopus is given.
    rate: u32,
    resampler: Option<Resampler>,
    pending: VecDeque<i16>,
    /// The 48 kHz time of the next packet out.
    out_ts: u64,
    /// The camera's time (its own clock) of the next sample expected.
    in_next: Option<u64>,
}

impl OpusOut {
    fn new(source_rate: u32) -> Result<Self, opus::Error> {
        let native = matches!(source_rate, 8000 | 12000 | 16000 | 24000 | 48000);
        let rate = if native { source_rate } else { OPUS_RATE };
        let mut encoder = Encoder::new(rate, Channels::Mono, Application::Voip)?;
        encoder.set_bitrate(Bitrate::Bits(32000))?;
        encoder.set_complexity(3)?;
        Ok(Self {
            encoder,
            rate,
            resampler: (!native).then(Resampler::default),
            pending: VecDeque::new(),
            out_ts: 0,
            in_next: None,
        })
    }

    /// Interleaved PCM at `source_rate`, its first sample at `ts` (the
    /// camera's clock).
    fn push(&mut self, pcm: &[i16], channels: usize, source_rate: u32, ts: u64) -> Result<Vec<AudioFrame>, &'static str> {
        if channels == 0 || source_rate == 0 {
            return Ok(Vec::new());
        }
        let frames = (pcm.len() / channels) as u64;
        let second = u64::from(source_rate);
        let mut pcm = pcm;
        match self.in_next {
            Some(next) if ts == next => {}
            // A packet or two lost: silence keeps the sound in step.
            Some(next) if ts > next && ts - next < second => {
                self.feed(&vec![0; (ts - next) as usize * channels], channels, source_rate);
            }
            // Overlapping what was heard: only what's new.
            Some(next) if ts < next && next - ts < frames => pcm = &pcm[(next - ts) as usize * channels..],
            Some(next) if ts < next && next - ts < second => return Ok(Vec::new()),
            _ => {
                self.pending.clear();
                if let Some(r) = &mut self.resampler {
                    *r = Resampler::default();
                }
                self.out_ts = ts.saturating_mul(u64::from(OPUS_RATE)) / second;
            }
        }
        self.in_next = Some(ts + frames);
        self.feed(pcm, channels, source_rate);
        let frame = self.rate as usize / 50;
        let mut output = Vec::new();
        while self.pending.len() >= frame {
            let samples: Vec<_> = self.pending.drain(..frame).collect();
            let mut encoded = [0u8; 1275];
            let len = self.encoder.encode(&samples, &mut encoded).map_err(|_| "Opus encode failed")?;
            output.push(AudioFrame {
                data: Arc::from(&encoded[..len]),
                ts48k: self.out_ts,
                received: Instant::now(),
            });
            self.out_ts += OPUS_SAMPLES as u64;
        }
        Ok(output)
    }

    fn feed(&mut self, pcm: &[i16], channels: usize, source_rate: u32) {
        match &mut self.resampler {
            Some(r) => self.pending.extend(r.push(pcm, channels, source_rate)),
            None => self.pending.extend(downmix(pcm, channels)),
        }
    }
}

/// AAC-LC access units → interleaved 16-bit PCM. It runs in the task that
/// reads the camera's stream, so a slow decoder holds up the video and the
/// recordings too, not just the sound.
struct AacPcm {
    decoder: AacDecoder,
    channels: usize,
    pcm: Vec<i16>,
}

impl AacPcm {
    fn new(config: &AudioConfig) -> Result<Self, &'static str> {
        // The two bytes [`AudioConfig::parse`] checked: an HE-AAC extension
        // after them is left out, and its AAC-LC core plays.
        let asc = config.asc.get(..2).ok_or("no AudioSpecificConfig")?;
        let mut params = AudioCodecParameters::new();
        params.for_codec(CODEC_ID_AAC).with_extra_data(asc.into());
        Ok(Self {
            decoder: AacDecoder::try_new(&params, &AudioDecoderOptions::default()).map_err(|_| "AAC decoder unavailable")?,
            channels: usize::from(config.channels),
            pcm: Vec::new(),
        })
    }

    /// One access unit's samples.
    fn decode(&mut self, au: &[u8]) -> Result<&[i16], &'static str> {
        let packet = PacketRef::new(0, Default::default(), Default::default(), au);
        let decoded = self.decoder.decode_ref(&packet).map_err(|_| "AAC decode failed")?;
        if decoded.num_planes() != self.channels {
            return Err("unsupported audio layout");
        }
        decoded.copy_to_vec_interleaved(&mut self.pcm);
        Ok(&self.pcm)
    }

    /// Packets were lost: the next unit doesn't overlap the last one's.
    fn reset(&mut self) {
        self.decoder.reset();
    }
}

/// AAC-LC access units → PCM → Opus.
pub struct AudioTranscoder {
    config: AudioConfig,
    decoder: AacPcm,
    opus: OpusOut,
}

impl AudioTranscoder {
    pub fn new(config: AudioConfig) -> Result<Self, &'static str> {
        Ok(Self {
            opus: OpusOut::new(config.sample_rate).map_err(|_| "Opus unavailable")?,
            decoder: AacPcm::new(&config)?,
            config,
        })
    }

    pub fn encode(&mut self, au: &[u8], input_timestamp: u64) -> Result<Vec<AudioFrame>, &'static str> {
        let pcm = self.decoder.decode(au)?;
        self.opus
            .push(pcm, usize::from(self.config.channels), self.config.sample_rate, input_timestamp)
    }

    /// Packets were lost: the decoder starts over (the Opus timeline goes on).
    fn reset_decoder(&mut self) {
        self.decoder.reset();
    }
}

/// What one RTP packet of sound gave.
#[derive(Default)]
pub struct Ingested {
    /// Opus for live view (only while someone listens).
    pub live: Vec<AudioFrame>,
    /// Frames for the hub's clips (only while a clip takes them).
    pub clips: Vec<AacFrame>,
    /// Packets that couldn't be decoded for live view.
    pub errors: u32,
}

/// One RTSP session's sound: each packet becomes Opus for live view (decoded
/// only while someone listens) and the frames clips keep as they came.
pub struct AudioIngest {
    config: AudioConfig,
    session: u32,
    aac: Option<AudioTranscoder>,
    g711: Option<(OpusOut, Vec<i16>)>,
    frames: Option<G711Frames>,
}

impl AudioIngest {
    pub fn new(config: AudioConfig, session: u32) -> Self {
        Self {
            config,
            session,
            aac: None,
            g711: None,
            frames: None,
        }
    }

    pub fn config(&self) -> &AudioConfig {
        &self.config
    }

    /// One RTP packet: its payload, its time on the sound's clock (from the
    /// PLAY's start), whether packets were lost before it, and whether
    /// anyone takes live sound / clip frames now.
    pub fn packet(&mut self, payload: &[u8], ts: u64, lost: bool, live: bool, clips: bool) -> Ingested {
        let mut out = Ingested::default();
        if self.config.codec == AudioCodec::Aac {
            self.aac_packet(payload, ts, lost, live, clips, &mut out);
        } else {
            self.g711_packet(payload, ts, live, clips, &mut out);
        }
        out
    }

    fn clip_frame(&self, data: &[u8], at: u64) -> AacFrame {
        let rate = u64::from(self.config.sample_rate.max(1));
        AacFrame {
            data: Arc::from(data),
            ts90k: at * 90_000 / rate,
            ts: at,
            sample_rate: self.config.sample_rate,
            channels: self.config.channels,
            codec: self.config.codec,
            received: Instant::now(),
            session: self.session,
        }
    }

    fn aac_packet(&mut self, payload: &[u8], ts: u64, lost: bool, live: bool, clips: bool, out: &mut Ingested) {
        let Some(units) = aac_units(payload) else {
            return;
        };
        if clips {
            // The camera's own AAC for clips, as it came (cheap: no decode).
            for (i, unit) in units.iter().enumerate() {
                out.clips.push(self.clip_frame(unit, ts + i as u64 * u64::from(AAC_FRAME_SAMPLES)));
            }
        }
        if !live {
            self.aac = None;
            return;
        }
        if self.aac.is_none() {
            self.aac = AudioTranscoder::new(self.config.clone()).ok();
        } else if lost && let Some(t) = &mut self.aac {
            t.reset_decoder();
        }
        let Some(transcoder) = &mut self.aac else { return };
        for (i, unit) in units.iter().enumerate() {
            match transcoder.encode(unit, ts + i as u64 * u64::from(AAC_FRAME_SAMPLES)) {
                Ok(frames) => out.live.extend(frames),
                Err(_) => out.errors += 1,
            }
        }
    }

    fn g711_packet(&mut self, payload: &[u8], ts: u64, live: bool, clips: bool, out: &mut Ingested) {
        if clips {
            let frames = self.frames.get_or_insert_with(|| G711Frames::new(&self.config));
            let mut cut = Vec::new();
            frames.push(payload, ts, &mut cut);
            for (at, data) in cut {
                out.clips.push(self.clip_frame(&data, at));
            }
        } else {
            // A clip that starts later starts on a fresh frame.
            self.frames = None;
        }
        if !live {
            self.g711 = None;
            return;
        }
        if self.g711.is_none() {
            self.g711 = OpusOut::new(self.config.sample_rate).ok().map(|o| (o, Vec::new()));
        }
        let Some((opus, pcm)) = &mut self.g711 else {
            out.errors += 1;
            return;
        };
        pcm.clear();
        g711_decode(self.config.codec, payload, pcm);
        match opus.push(pcm, usize::from(self.config.channels), self.config.sample_rate, ts) {
            Ok(frames) => out.live.extend(frames),
            Err(_) => out.errors += 1,
        }
    }
}

// ---------------------------------------------------------------- PCM

/// The camera's sound as PCM, for the hub's sound detection (ADR 0117):
/// the frames clips take ([`crate::Source::subscribe_aac`]) decoded, AAC-LC
/// with the decoder live view uses, G.711 with the ITU tables. Interleaved
/// 16-bit samples at the camera's own rate and channels.
pub struct PcmDecoder {
    config: AudioConfig,
    aac: Option<AacPcm>,
    last_ts: Option<u64>,
}

impl PcmDecoder {
    pub fn new(config: AudioConfig) -> Self {
        Self {
            aac: (config.codec == AudioCodec::Aac).then(|| AacPcm::new(&config).ok()).flatten(),
            config,
            last_ts: None,
        }
    }

    pub fn config(&self) -> &AudioConfig {
        &self.config
    }

    /// One frame's samples appended to `out`. A frame of another codec,
    /// rate or layout than the decoder's gives nothing (the caller makes a
    /// new decoder for the stream's new sound); an AAC frame after a hole
    /// starts the decoder over.
    pub fn decode(&mut self, frame: &AacFrame, out: &mut Vec<i16>) -> Result<(), &'static str> {
        if frame.codec != self.config.codec || frame.sample_rate != self.config.sample_rate || frame.channels != self.config.channels {
            return Err("frame doesn't match the decoder");
        }
        let expected = self.last_ts.map(|t| t + u64::from(AAC_FRAME_SAMPLES));
        self.last_ts = Some(frame.ts);
        let Some(decoder) = &mut self.aac else {
            g711_decode(self.config.codec, &frame.data, out);
            return Ok(());
        };
        if expected.is_some_and(|e| e != frame.ts) {
            decoder.reset();
        }
        out.extend_from_slice(decoder.decode(&frame.data)?);
        Ok(())
    }
}
/// Opus microphone packets → 8 kHz mono PCM for a G.711 camera backchannel.
/// The FIR low-pass removes frequencies above the speaker's Nyquist limit
/// before decimating, instead of aliasing phone audio into the voice band.
pub struct TalkDecoder {
    decoder: opus::Decoder,
    history: VecDeque<f64>,
    coefficients: Vec<f64>,
    phase: usize,
    pending: VecDeque<i16>,
}

impl TalkDecoder {
    pub fn new() -> Result<Self, opus::Error> {
        let taps = 63;
        let cutoff = 3400.0 / 48000.0;
        let mut coefficients: Vec<f64> = (0..taps)
            .map(|i| {
                let x = i as f64 - (taps - 1) as f64 / 2.0;
                let sinc = if x == 0.0 {
                    2.0 * cutoff
                } else {
                    (2.0 * std::f64::consts::PI * cutoff * x).sin() / (std::f64::consts::PI * x)
                };
                sinc * (0.54 - 0.46 * (2.0 * std::f64::consts::PI * i as f64 / (taps - 1) as f64).cos())
            })
            .collect();
        let sum: f64 = coefficients.iter().sum();
        for coefficient in &mut coefficients {
            *coefficient /= sum;
        }
        Ok(Self {
            decoder: opus::Decoder::new(48000, Channels::Mono)?,
            history: VecDeque::from(vec![0.0; taps]),
            coefficients,
            phase: 0,
            pending: VecDeque::new(),
        })
    }

    pub fn decode(&mut self, packet: &[u8]) -> Result<Vec<Vec<i16>>, opus::Error> {
        let mut pcm = [0i16; 5760];
        let count = self.decoder.decode(packet, &mut pcm, false)?;
        for sample in &pcm[..count] {
            self.history.pop_front();
            self.history.push_back(f64::from(*sample));
            self.phase += 1;
            if self.phase == 6 {
                self.phase = 0;
                let sample: f64 = self.history.iter().zip(&self.coefficients).map(|(s, c)| s * c).sum();
                self.pending
                    .push_back(sample.round().clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16);
            }
        }
        let mut frames = Vec::new();
        while self.pending.len() >= 160 {
            frames.push(self.pending.drain(..160).collect());
        }
        Ok(frames)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aac_hbr_units_are_bounded_and_complete() {
        assert_eq!(aac_units(&[0, 16, 0, 24, 1, 2, 3]), Some(vec![&[1, 2, 3][..]]));
        assert_eq!(aac_units(&[0, 32, 0, 16, 0, 8, 1, 2, 3]), Some(vec![&[1, 2][..], &[3][..]]));
        for bad in [vec![], vec![0, 15, 0, 8, 1], vec![0, 16, 0, 32, 1], vec![0, 16, 0, 9, 1]] {
            assert!(aac_units(&bad).is_none());
        }
    }
    #[test]
    fn parses_lc_and_rejects_unhandled_configs() {
        let c = AudioConfig::parse(&[0x14, 0x08]).unwrap();
        assert_eq!((c.codec, c.sample_rate, c.channels), (AudioCodec::Aac, 16000, 1));
        assert!(AudioConfig::parse(&[0x14, 0x0c]).is_none());
        assert!(AudioConfig::parse(&[]).is_none());
    }

    /// What retina makes of the SDPs cameras send: static payload types 0
    /// and 8 (PCMU/PCMA at 8 kHz, no rtpmap), dynamic ones with an rtpmap,
    /// MStar's 16 kHz µ-law, and codecs the hub doesn't take.
    #[test]
    fn takes_g711_and_aac_from_the_sdp() {
        let pcma = AudioConfig::from_sdp("pcma", 8000, None, None).unwrap();
        assert_eq!((pcma.codec, pcma.sample_rate, pcma.channels), (AudioCodec::Pcma, 8000, 1));
        assert!(pcma.asc.is_empty());
        let pcmu16 = AudioConfig::from_sdp("pcmu", 16000, Some(1), None).unwrap();
        assert_eq!((pcmu16.codec, pcmu16.sample_rate), (AudioCodec::Pcmu, 16000));
        assert_eq!(AudioConfig::from_sdp("pcmu", 8000, Some(2), None).unwrap().channels, 2);
        let aac = AudioConfig::from_sdp("mpeg4-generic", 16000, Some(1), Some(&[0x14, 0x08])).unwrap();
        assert_eq!(aac, AudioConfig::parse(&[0x14, 0x08]).unwrap());
        for (encoding, rate, channels) in [("g726-32", 8000, None), ("l16", 16000, Some(1)), ("opus", 48000, Some(2))] {
            assert!(AudioConfig::from_sdp(encoding, rate, channels, None).is_none(), "{encoding}");
        }
        assert!(AudioConfig::from_sdp("pcma", 8000, Some(6), None).is_none());
        assert!(AudioConfig::from_sdp("pcma", 4000, None, None).is_none());
        assert!(AudioConfig::from_sdp("mpeg4-generic", 16000, None, None).is_none());
        assert_eq!(pcma.to_string(), "G.711 A-law 8000 Hz, 1 channel(s)");
    }

    /// ITU-T G.711's expansion, every code: against libavcodec's decoders
    /// (ffmpeg `-f alaw`/`-f mulaw` of the bytes 0–255 to s16le, made by
    /// `docs/qa/2026-10-18-g711/make_fixtures.sh`) and the reference values.
    #[test]
    fn g711_decodes_like_the_reference() {
        for (codec, fixture) in [
            (AudioCodec::Pcma, &include_bytes!("../tests/fixtures/g711/alaw_codes.s16le")[..]),
            (AudioCodec::Pcmu, &include_bytes!("../tests/fixtures/g711/ulaw_codes.s16le")[..]),
        ] {
            let codes: Vec<u8> = (0..=255).collect();
            let mut pcm = Vec::new();
            g711_decode(codec, &codes, &mut pcm);
            let reference: Vec<i16> = fixture.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect();
            assert_eq!(pcm, reference, "{codec:?}");
        }
        // G.711 Table 1 and 2 ends, scaled to 16 bits (Sun's g711.c).
        let one = |codec, code| {
            let mut v = Vec::new();
            g711_decode(codec, &[code], &mut v);
            v[0]
        };
        assert_eq!([0xd5, 0x55, 0xaa, 0x2a].map(|c| one(AudioCodec::Pcma, c)), [8, -8, 32256, -32256]);
        assert_eq!([0xff, 0x7f, 0x80, 0x00].map(|c| one(AudioCodec::Pcmu, c)), [0, 0, 32124, -32124]);
        // The silent bytes clips are padded with.
        assert_eq!(one(AudioCodec::Pcma, AudioCodec::Pcma.silence_byte().unwrap()), 8);
        assert_eq!(one(AudioCodec::Pcmu, AudioCodec::Pcmu.silence_byte().unwrap()), 0);
        let mut none = Vec::new();
        g711_decode(AudioCodec::Aac, &[1, 2], &mut none);
        assert!(none.is_empty());
    }

    #[test]
    fn g711_frames_are_cut_whole_and_follow_the_clock() {
        let config = AudioConfig::g711(AudioCodec::Pcmu, 8000, 1).unwrap();
        let mut frames = G711Frames::new(&config);
        let mut out = Vec::new();
        // 160-byte packets (20 ms): 1024 samples make a frame, stamped with
        // its first sample's time.
        for i in 0..13u64 {
            frames.push(&[i as u8; 160], 1000 + i * 160, &mut out);
        }
        assert_eq!(out.len(), 2);
        assert_eq!((out[0].0, out[1].0), (1000, 2024));
        assert!(out.iter().all(|(_, d)| d.len() == 1024));
        assert_eq!(&out[1].1[..2], &[6, 6], "2024 is sample 1024 = packet 6's 64th");
        // A lost packet: silence in its place, the frame stays on the clock.
        out.clear();
        frames.push(&[20; 160], 1000 + 14 * 160, &mut out);
        frames.push(&[21; 1024], 1000 + 15 * 160, &mut out);
        assert_eq!(out[0].0, 3048);
        let f = &out[0].1;
        let at = |t: u64| f[(t - 3048) as usize];
        // Packet 12's last 32 samples open it, then packet 13's place.
        assert_eq!((at(3048), at(1000 + 13 * 160), at(1000 + 14 * 160)), (12, 0xff, 20));
        // Time going back (a new start): the frame is padded and closed, and
        // the next one starts at the new time.
        out.clear();
        let before = frames.buf.len();
        frames.push(&[30; 100], 50, &mut out);
        assert_eq!(out.len(), 1);
        assert!(out[0].1[before..].iter().all(|b| *b == 0xff));
        assert_eq!((frames.start, frames.next, frames.buf.len()), (50, 150, 100));
        // Stereo: frames of 1024 samples per channel; an odd byte is dropped.
        let mut stereo = G711Frames::new(&AudioConfig::g711(AudioCodec::Pcma, 8000, 2).unwrap());
        out.clear();
        for i in 0..7u64 {
            stereo.push(&[1; 321], i * 160, &mut out);
        }
        assert_eq!((out.len(), out[0].1.len()), (1, 2048));
    }

    #[test]
    fn resampling_has_no_block_boundary_drift() {
        let mut r = Resampler::default();
        let mut n = 0;
        for _ in 0..100 {
            n += r.push(&[1000; 1024], 1, 16000).len();
        }
        assert_eq!(n, (102400 - 1) * 3);
        let stereo = Resampler::default().push(&[1000, -1000, 1000, -1000], 2, 48000);
        assert_eq!(stereo, vec![0]);
    }

    #[test]
    fn silent_frames_decode_as_silence() {
        // 16 kHz mono (the E1 Pro's) and stereo.
        for (channels, asc) in [(1u8, [0x14u8, 0x08]), (2, [0x14, 0x10])] {
            let config = AudioConfig::parse(&asc).unwrap();
            let mut decoder = AacPcm::new(&config).unwrap();
            // Twice: the second block overlaps the first's window.
            for _ in 0..2 {
                let pcm = decoder.decode(silent_aac(channels).unwrap()).unwrap();
                assert_eq!(pcm.len(), AAC_FRAME_SAMPLES as usize * usize::from(channels));
                assert!(pcm.iter().all(|s| *s == 0), "{channels} channels");
            }
        }
        assert!(silent_aac(3).is_none());
        assert_eq!(silent_frame(AudioCodec::Aac, 1).unwrap(), silent_aac(1).unwrap());
        assert_eq!(silent_frame(AudioCodec::Pcmu, 2).unwrap(), vec![0xff; 2048]);
        assert_eq!(silent_frame(AudioCodec::Pcma, 1).unwrap(), vec![0xd5; 1024]);
        assert!(silent_frame(AudioCodec::Pcma, 3).is_none());
    }

    /// Opus decoded back: (packets, mean level, the strength of `hz`, of
    /// `other`) over the decoded 48 kHz PCM.
    fn opus_level(frames: &[AudioFrame], hz: f64, other: f64) -> (usize, f64, f64, f64) {
        let mut decoder = opus::Decoder::new(48000, Channels::Mono).unwrap();
        let mut pcm = Vec::new();
        for frame in frames {
            let mut out = [0i16; 960];
            assert_eq!(decoder.decode(&frame.data, &mut out, false).unwrap(), 960);
            pcm.extend(out.iter().map(|v| f64::from(*v)));
        }
        // Past libopus's start-up.
        let pcm = &pcm[pcm.len().min(960)..];
        let level = pcm.iter().map(|v| v.abs()).sum::<f64>() / pcm.len().max(1) as f64;
        (frames.len(), level, goertzel(pcm, 48000.0, hz), goertzel(pcm, 48000.0, other))
    }

    /// The amplitude of `hz` in `x` (the Goertzel algorithm).
    fn goertzel(x: &[f64], rate: f64, hz: f64) -> f64 {
        let k = 2.0 * (2.0 * std::f64::consts::PI * hz / rate).cos();
        let (mut s1, mut s2) = (0.0, 0.0);
        for v in x {
            let s0 = v + k * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        (s1 * s1 + s2 * s2 - k * s1 * s2).max(0.0).sqrt() * 2.0 / x.len().max(1) as f64
    }

    /// The frames clips take decode back to PCM for sound detection (ADR
    /// 0117): AAC-LC through the live decoder, G.711 through the tables;
    /// a frame of another format is refused.
    #[test]
    fn clip_frames_decode_to_pcm() {
        let input = include_bytes!("../tests/fixtures/tone.aac");
        let config = AudioConfig::parse(&[0x14, 0x08]).unwrap();
        let mut decoder = PcmDecoder::new(config.clone());
        let (mut offset, mut ts, mut pcm) = (0, 0u64, Vec::new());
        while offset + 7 <= input.len() {
            let length = ((usize::from(input[offset + 3]) & 3) << 11)
                | (usize::from(input[offset + 4]) << 3)
                | (usize::from(input[offset + 5]) >> 5);
            let frame = AacFrame {
                data: Arc::from(&input[offset + 7..offset + length]),
                ts90k: ts * 90_000 / 16_000,
                ts,
                sample_rate: 16_000,
                channels: 1,
                codec: AudioCodec::Aac,
                received: Instant::now(),
                session: 1,
            };
            decoder.decode(&frame, &mut pcm).unwrap();
            ts += 1024;
            offset += length;
        }
        assert!(pcm.len() >= 7000, "half a second at 16 kHz: {}", pcm.len());
        let x: Vec<f64> = pcm[2048..].iter().map(|s| f64::from(*s)).collect();
        assert!(goertzel(&x, 16_000.0, 1000.0) > 10.0 * goertzel(&x, 16_000.0, 440.0));

        let g711 = AudioConfig::g711(AudioCodec::Pcmu, 8000, 1).unwrap();
        let mut decoder = PcmDecoder::new(g711);
        let frame = AacFrame {
            data: Arc::from(vec![0x80u8; 1024]),
            ts90k: 0,
            ts: 0,
            sample_rate: 8000,
            channels: 1,
            codec: AudioCodec::Pcmu,
            received: Instant::now(),
            session: 1,
        };
        let mut out = Vec::new();
        decoder.decode(&frame, &mut out).unwrap();
        let mut reference = Vec::new();
        g711_decode(AudioCodec::Pcmu, &frame.data, &mut reference);
        assert_eq!(out, reference);
        let other = AacFrame {
            codec: AudioCodec::Pcma,
            ..frame
        };
        assert!(decoder.decode(&other, &mut out).is_err());
    }
    /// The decoder shares the task that reads the camera's stream: one that
    /// took two seconds a second on a Raspberry Pi 4 halved its live video
    /// (2026-12-08). A minute of sound in under 3 s here leaves the slowest
    /// hub plenty (it takes a small part of one).
    #[test]
    fn aac_decodes_far_faster_than_it_plays() {
        let input = include_bytes!("../tests/fixtures/tone.aac");
        let (mut offset, mut units) = (0, Vec::new());
        while offset + 7 <= input.len() {
            let length = ((usize::from(input[offset + 3]) & 3) << 11)
                | (usize::from(input[offset + 4]) << 3)
                | (usize::from(input[offset + 5]) >> 5);
            units.push(&input[offset + 7..offset + length]);
            offset += length;
        }
        let mut decoder = AacPcm::new(&AudioConfig::parse(&[0x14, 0x08]).unwrap()).unwrap();
        let minute = 60 * 16_000 / AAC_FRAME_SAMPLES as usize;
        let started = Instant::now();
        for unit in units.iter().cycle().take(minute) {
            decoder.decode(unit).unwrap();
        }
        let took = started.elapsed();
        assert!(took.as_secs_f64() < 3.0, "a minute of sound took {took:?}");
    }

    /// An AudioSpecificConfig with HE-AAC's extension (sync 0x2b7) still
    /// plays its AAC-LC core; a unit of noise is an error, and the next one
    /// plays.
    #[test]
    fn aac_survives_extensions_and_noise() {
        let mut config = AudioConfig::parse(&[0x14, 0x08, 0x56, 0xe5, 0xa0]).unwrap();
        assert_eq!(config.sample_rate, 16_000);
        let mut decoder = AacPcm::new(&config).unwrap();
        for noise in [&[][..], &[0xff; 40], &[0x21, 0x00], &[0x01, 0x42, 0x9c, 0x77, 0x13]] {
            let _ = decoder.decode(noise);
            decoder.reset();
            assert_eq!(decoder.decode(silent_aac(1).unwrap()).unwrap().len(), 1024);
        }
        config.asc.clear();
        assert!(AacPcm::new(&config).is_err());
    }

    #[test]
    fn synthetic_aac_tone_becomes_decodable_opus() {
        // Generated, not camera audio: ffmpeg sine=1000 Hz, 16 kHz mono,
        // 0.5 seconds, AAC-LC 32 kbit/s in ADTS.
        let input = include_bytes!("../tests/fixtures/tone.aac");
        let mut encoder = AudioTranscoder::new(AudioConfig::parse(&[0x14, 0x08]).unwrap()).unwrap();
        let (mut offset, mut timestamp, mut frames) = (0, 0, Vec::new());
        while offset + 7 <= input.len() {
            let length = ((usize::from(input[offset + 3]) & 3) << 11)
                | (usize::from(input[offset + 4]) << 3)
                | (usize::from(input[offset + 5]) >> 5);
            assert!(length >= 7 && offset + length <= input.len());
            frames.extend(encoder.encode(&input[offset + 7..offset + length], timestamp).unwrap());
            timestamp += 1024;
            offset += length;
        }
        let (count, level, tone, other) = opus_level(&frames, 1000.0, 440.0);
        assert!(count >= 25, "at least half a second of Opus: {count}");
        assert!(level > 1000.0, "not a silent/corrupted decode: {level}");
        assert!(tone > 10.0 * other, "the 1 kHz tone, not something else: {tone} vs {other}");
        // One packet per 20 ms on the 48 kHz clock.
        assert!(frames.windows(2).all(|w| w[1].ts48k == w[0].ts48k + 960));
    }

    /// A 1 kHz tone at 8 and 16 kHz in G.711 (both laws, mono and stereo,
    /// 20 ms packets) through `AudioIngest`: Opus with the tone's level and
    /// pitch, on a 48 kHz timeline, and clip frames that decode to it.
    #[test]
    fn g711_becomes_opus_and_clip_frames() {
        let encode = |codec, v: f64| -> u8 {
            // Search the table: the code that decodes nearest (test-only).
            let mut best = (0u8, f64::MAX);
            for code in 0..=255u8 {
                let mut d = Vec::new();
                g711_decode(codec, &[code], &mut d);
                let e = (f64::from(d[0]) - v).abs();
                if e < best.1 {
                    best = (code, e);
                }
            }
            best.0
        };
        for (codec, rate, channels) in [
            (AudioCodec::Pcma, 8000u32, 1u8),
            (AudioCodec::Pcmu, 8000, 1),
            (AudioCodec::Pcmu, 16000, 1),
            (AudioCodec::Pcma, 8000, 2),
        ] {
            let config = AudioConfig::g711(codec, rate, channels).unwrap();
            let mut ingest = AudioIngest::new(config, 7);
            let per_packet = rate as usize / 50;
            let (mut live, mut clips) = (Vec::new(), Vec::new());
            for p in 0..50u64 {
                let mut payload = Vec::new();
                for n in 0..per_packet as u64 {
                    let t = (p * per_packet as u64 + n) as f64 / f64::from(rate);
                    let code = encode(codec, 8000.0 * (2.0 * std::f64::consts::PI * 1000.0 * t).sin());
                    payload.extend(std::iter::repeat_n(code, usize::from(channels)));
                }
                let out = ingest.packet(&payload, 40_000 + p * per_packet as u64, false, true, true);
                assert_eq!(out.errors, 0);
                live.extend(out.live);
                clips.extend(out.clips);
            }
            let label = format!("{codec:?} {rate} Hz × {channels}");
            let (count, level, tone, other) = opus_level(&live, 1000.0, 440.0);
            assert!(count >= 48, "{label}: a second of Opus, {count} packets");
            assert!(
                (4000.0..6500.0).contains(&level),
                "{label}: the tone's level (8000 peak → ~5100 mean): {level}"
            );
            assert!(tone > 6000.0 && tone > 50.0 * other, "{label}: 1 kHz: {tone} vs {other}");
            assert_eq!(live[0].ts48k, 40_000 * 48_000 / u64::from(rate), "{label}: on the camera's clock");
            assert!(live.windows(2).all(|w| w[1].ts48k == w[0].ts48k + 960), "{label}");
            // Clip frames: whole 1024-sample frames on the camera's clock,
            // decoding to the same tone.
            let samples = u64::from(AAC_FRAME_SAMPLES);
            assert_eq!(clips.len() as u64, 50 * per_packet as u64 / samples, "{label}");
            for (i, f) in clips.iter().enumerate() {
                assert_eq!((f.codec, f.session, f.sample_rate, f.channels), (codec, 7, rate, channels));
                assert_eq!(f.ts, 40_000 + i as u64 * samples);
                assert_eq!(f.ts90k, f.ts * 90_000 / u64::from(rate));
                assert_eq!(f.data.len(), samples as usize * usize::from(channels));
            }
            let mut pcm = Vec::new();
            g711_decode(codec, &clips[0].data, &mut pcm);
            let mono: Vec<f64> = pcm.chunks_exact(usize::from(channels)).map(|c| f64::from(c[0])).collect();
            assert!(
                goertzel(&mono, f64::from(rate), 1000.0) > 7500.0,
                "{label}: the clip keeps the tone"
            );
        }
    }

    /// A fixture of `rtp_audio_dump`.
    struct RtpFixture {
        /// The SDP's encoding, clock rate and channels.
        encoding: String,
        clock: u32,
        channels: u16,
        /// Each packet's time, loss and payload.
        packets: Vec<(u64, bool, Vec<u8>)>,
    }

    fn rtp_fixture(bytes: &[u8]) -> RtpFixture {
        let text = bytes.iter().enumerate().filter(|(_, b)| **b == b'\n').nth(1).unwrap().0 + 1;
        let header = std::str::from_utf8(&bytes[..text]).unwrap();
        let mut lines = header.lines();
        assert_eq!(lines.next(), Some("CSRTP1"));
        let fields: Vec<&str> = lines.next().unwrap().split(' ').collect();
        let (mut at, mut packets) = (text, Vec::new());
        while at < bytes.len() {
            let ts = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
            let len = usize::from(u16::from_be_bytes([bytes[at + 5], bytes[at + 6]]));
            packets.push((u64::from(ts), bytes[at + 4] > 0, bytes[at + 7..at + 7 + len].to_vec()));
            at += 7 + len;
        }
        RtpFixture {
            encoding: fields[0].into(),
            clock: fields[1].parse().unwrap(),
            channels: fields[2].parse().unwrap(),
            packets,
        }
    }

    /// 20 ms windows of `pcm` (at `rate`) where the beep sounds: the 1 kHz
    /// beep at half scale, the 440 Hz bed at 0.05 between. Returns the
    /// beeps' first windows and how many windows were the bed alone.
    fn beeps(pcm: &[f64], rate: f64) -> (Vec<usize>, usize, usize) {
        let window = (rate / 50.0) as usize;
        let (mut starts, mut bed, mut in_beep, mut run) = (Vec::new(), 0, false, 0);
        let windows = pcm.len() / window;
        for (i, w) in pcm.chunks_exact(window).enumerate() {
            let (beep, a440) = (goertzel(w, rate, 1000.0), goertzel(w, rate, 440.0));
            if beep > 0.25 * 32768.0 {
                if !in_beep {
                    starts.push(i);
                    run = 0;
                }
                in_beep = true;
                run += 1;
                assert!(run <= 6, "a beep is 100 ms: window {i}");
            } else {
                if in_beep {
                    assert!(run >= 4, "a beep is 100 ms, {run} windows");
                }
                in_beep = false;
                if (0.03 * 32768.0..0.07 * 32768.0).contains(&a440) && beep < 0.01 * 32768.0 {
                    bed += 1;
                }
            }
        }
        (starts, bed, windows)
    }

    /// RTP recorded from mediamtx (ffmpeg's PCMA and PCMU, 8 and 16 kHz,
    /// packets of 20 and 40 ms) through `AudioIngest`, as the source feeds
    /// it: the Opus decoded back has the beeps (1 kHz, 100 ms, every 2 s)
    /// and the 440 Hz bed at their levels, at the same moments as in the
    /// clip frames, which run on without a hole.
    #[test]
    fn recorded_g711_rtp_becomes_opus_and_clip_frames() {
        for (name, bytes, codec, rate) in [
            (
                "pcma_8k",
                &include_bytes!("../tests/fixtures/g711/pcma_8k.rtp")[..],
                AudioCodec::Pcma,
                8000u32,
            ),
            (
                "pcmu_8k",
                &include_bytes!("../tests/fixtures/g711/pcmu_8k.rtp")[..],
                AudioCodec::Pcmu,
                8000,
            ),
            (
                "pcmu_16k",
                &include_bytes!("../tests/fixtures/g711/pcmu_16k.rtp")[..],
                AudioCodec::Pcmu,
                16000,
            ),
        ] {
            let RtpFixture {
                encoding,
                clock,
                channels,
                packets,
            } = rtp_fixture(bytes);
            let config = AudioConfig::from_sdp(&encoding, clock, Some(channels), None).unwrap();
            assert_eq!((config.codec, config.sample_rate, config.channels), (codec, rate, 1), "{name}");
            let mut ingest = AudioIngest::new(config, 1);
            let (mut live, mut clips) = (Vec::new(), Vec::new());
            for (ts, lost, payload) in &packets {
                let out = ingest.packet(payload, *ts, *lost, true, true);
                assert_eq!(out.errors, 0, "{name}");
                live.extend(out.live);
                clips.extend(out.clips);
            }
            // Live: Opus, one packet per 20 ms on the camera's clock.
            assert!(live.windows(2).all(|w| w[1].ts48k == w[0].ts48k + 960), "{name}");
            let mut decoder = opus::Decoder::new(48000, Channels::Mono).unwrap();
            let mut heard = Vec::new();
            for frame in &live {
                let mut out = [0i16; 960];
                assert_eq!(decoder.decode(&frame.data, &mut out, false).unwrap(), 960);
                heard.extend(out.iter().map(|v| f64::from(*v)));
            }
            let (live_beeps, live_bed, live_windows) = beeps(&heard, 48000.0);
            assert!(!live_beeps.is_empty(), "{name}: a beep in live view");
            assert!(
                live_bed * 10 >= live_windows * 7,
                "{name}: the bed between: {live_bed} of {live_windows}"
            );
            // Clips: whole frames, contiguous, the same sound.
            assert!(
                clips.windows(2).all(|w| w[1].ts == w[0].ts + u64::from(AAC_FRAME_SAMPLES)),
                "{name}"
            );
            let mut kept = Vec::new();
            for f in &clips {
                g711_decode(codec, &f.data, &mut kept);
            }
            let kept: Vec<f64> = kept.iter().map(|v| f64::from(*v)).collect();
            let (clip_beeps, clip_bed, clip_windows) = beeps(&kept, f64::from(rate));
            assert!(clip_bed * 10 >= clip_windows * 8, "{name}: {clip_bed} of {clip_windows}");
            // The same beep at the same moment (within a 20 ms window) on
            // the camera's clock.
            let live_at = |i: usize| live[0].ts48k as f64 / 48000.0 + i as f64 * 0.02;
            let clip_at = |i: usize| clips[0].ts as f64 / f64::from(rate) + i as f64 * 0.02;
            let first = clip_beeps.iter().map(|i| clip_at(*i)).find(|t| *t >= live_at(0)).unwrap();
            assert!(
                live_beeps.iter().any(|i| (live_at(*i) - first).abs() <= 0.021),
                "{name}: the beep at {first:.3} s in the clip, live at {:?}",
                live_beeps.iter().map(|i| live_at(*i)).collect::<Vec<_>>()
            );
        }
    }

    /// Live and clips are only made while someone takes them; a clip that
    /// starts later starts on a fresh frame, a listener on the camera's time.
    #[test]
    fn g711_work_stops_with_its_last_taker() {
        let mut ingest = AudioIngest::new(AudioConfig::g711(AudioCodec::Pcma, 8000, 1).unwrap(), 1);
        let out = ingest.packet(&[0xd5; 160], 0, false, false, false);
        assert!(out.live.is_empty() && out.clips.is_empty());
        assert!(ingest.g711.is_none() && ingest.frames.is_none());
        for p in 1..8u64 {
            ingest.packet(&[0xd5; 160], p * 160, false, false, true);
        }
        let out = ingest.packet(&[0xd5; 160], 8 * 160, false, true, false);
        assert!(ingest.frames.is_none(), "the half-made frame is dropped with its last clip");
        assert!(out.clips.is_empty());
        let mut clips = Vec::new();
        for p in 9..17u64 {
            clips.extend(ingest.packet(&[0xd5; 160], p * 160, false, true, true).clips);
        }
        assert_eq!(clips[0].ts, 9 * 160, "a new frame starts where the clip came in");
    }

    #[test]
    fn opus_out_follows_holes_and_jumps() {
        let mut opus = OpusOut::new(8000).unwrap();
        let tone: Vec<i16> = (0..160)
            .map(|n| ((n as f64 / 8.0 * std::f64::consts::TAU).sin() * 8000.0) as i16)
            .collect();
        let mut frames = Vec::new();
        for p in 0..5u64 {
            frames.extend(opus.push(&tone, 1, 8000, p * 160).unwrap());
        }
        // Packet 5 lost: its 20 ms are silence, the timeline goes on.
        frames.extend(opus.push(&tone, 1, 8000, 6 * 160).unwrap());
        assert_eq!(frames.len(), 7);
        assert!(frames.windows(2).all(|w| w[1].ts48k == w[0].ts48k + 960));
        // A repeated packet is left out, a jump of 2 s starts over there.
        assert!(opus.push(&tone, 1, 8000, 6 * 160).unwrap().is_empty());
        let after = opus.push(&tone, 1, 8000, 7 * 160 + 16000).unwrap();
        assert_eq!(after[0].ts48k, (7 * 160 + 16000) * 6);
        // 44.1 kHz isn't one libopus takes: resampled to 48 kHz.
        let mut resampled = OpusOut::new(44100).unwrap();
        assert_eq!(resampled.rate, 48000);
        let out = resampled.push(&vec![1000; 4410], 1, 44100, 0).unwrap();
        assert_eq!(out.len(), 4, "100 ms in, 80 ms out (the rest waits)");
    }
}
