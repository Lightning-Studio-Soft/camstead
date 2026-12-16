//! The Camera RTP Stream Management service's TLV8 values: what the camera
//! can send (supported video, audio and RTP configurations), the endpoints
//! both sides exchange (addresses, ports, SRTP keys, SSRCs), and the
//! configuration the controller picks to start or end a stream.

use std::net::IpAddr;

use crate::tlv8::{Tlv, TlvBuf, uint};

/// Video codec types.
pub const VIDEO_H264: u8 = 0;

/// Audio codec types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioCodec {
    Pcmu,
    Pcma,
    AacEld,
    Opus,
    Other(u8),
}

impl AudioCodec {
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Pcmu,
            1 => Self::Pcma,
            2 => Self::AacEld,
            3 => Self::Opus,
            o => Self::Other(o),
        }
    }

    pub fn as_u8(self) -> u8 {
        match self {
            Self::Pcmu => 0,
            Self::Pcma => 1,
            Self::AacEld => 2,
            Self::Opus => 3,
            Self::Other(o) => o,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Pcmu => "G.711 µ-law",
            Self::Pcma => "G.711 A-law",
            Self::AacEld => "AAC-ELD",
            Self::Opus => "Opus",
            Self::Other(_) => "another codec",
        }
    }
}

/// SRTP suites.
pub const SRTP_AES_CM_128_HMAC_SHA1_80: u8 = 0;
pub const SRTP_AES_CM_256_HMAC_SHA1_80: u8 = 1;
pub const SRTP_NONE: u8 = 2;

/// One picture size the camera offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoSize {
    pub width: u16,
    pub height: u16,
    pub fps: u8,
}

/// What the camera offers for video (H.264 only in HAP).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VideoOffer {
    /// 0 baseline, 1 main, 2 high.
    pub profiles: Vec<u8>,
    /// 0 is 3.1, 1 is 3.2, 2 is 4.0.
    pub levels: Vec<u8>,
    pub sizes: Vec<VideoSize>,
}

impl VideoOffer {
    pub fn parse(raw: &[u8]) -> Result<Self, String> {
        let t = Tlv::decode(raw).map_err(|e| e.to_string())?;
        let mut offer = Self::default();
        for codec in t.all(1) {
            let c = Tlv::decode(codec).map_err(|e| e.to_string())?;
            if c.u8(1) != Some(VIDEO_H264) {
                continue;
            }
            for params in c.all(2) {
                let p = Tlv::decode(params).map_err(|e| e.to_string())?;
                offer.profiles.extend(p.all(1).filter_map(|v| v.first().copied()));
                offer.levels.extend(p.all(2).filter_map(|v| v.first().copied()));
            }
            for attrs in c.all(3) {
                let a = Tlv::decode(attrs).map_err(|e| e.to_string())?;
                let (Some(w), Some(h)) = (a.uint(1), a.uint(2)) else { continue };
                offer.sizes.push(VideoSize {
                    width: w as u16,
                    height: h as u16,
                    fps: a.uint(3).unwrap_or(30).min(255) as u8,
                });
            }
        }
        if offer.sizes.is_empty() {
            return Err("the camera offers no H.264 picture size".into());
        }
        offer.profiles.sort_unstable();
        offer.profiles.dedup();
        offer.levels.sort_unstable();
        offer.levels.dedup();
        Ok(offer)
    }

    /// The size for `main`: the largest up to 1920×1080, else the smallest.
    pub fn main(&self) -> VideoSize {
        let fits = |s: &&VideoSize| s.width <= 1920 && s.height <= 1080;
        self.sizes
            .iter()
            .filter(fits)
            .max_by_key(|s| (u32::from(s.width) * u32::from(s.height), s.fps))
            .or_else(|| self.sizes.iter().min_by_key(|s| u32::from(s.width) * u32::from(s.height)))
            .copied()
            .expect("an offer has sizes")
    }

    /// The size for `sub`: the largest up to 640 wide, else the smallest.
    pub fn sub(&self) -> VideoSize {
        self.sizes
            .iter()
            .filter(|s| s.width <= 640)
            .max_by_key(|s| (u32::from(s.width) * u32::from(s.height), s.fps))
            .or_else(|| self.sizes.iter().min_by_key(|s| u32::from(s.width) * u32::from(s.height)))
            .copied()
            .expect("an offer has sizes")
    }

    pub fn profile(&self) -> u8 {
        self.profiles.last().copied().unwrap_or(0)
    }

    pub fn level(&self) -> u8 {
        self.levels.last().copied().unwrap_or(0)
    }
}

/// One audio configuration the camera offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioChoice {
    pub codec: AudioCodec,
    pub channels: u8,
    /// 0 variable, 1 constant.
    pub bitrate_mode: u8,
    /// 0 is 8 kHz, 1 is 16 kHz, 2 is 24 kHz.
    pub rate: u8,
}

impl AudioChoice {
    pub fn hz(self) -> u32 {
        match self.rate {
            0 => 8000,
            1 => 16000,
            _ => 24000,
        }
    }
}

/// What the camera offers for sound.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AudioOffer {
    pub choices: Vec<AudioChoice>,
    pub comfort_noise: bool,
}

impl AudioOffer {
    pub fn parse(raw: &[u8]) -> Result<Self, String> {
        let t = Tlv::decode(raw).map_err(|e| e.to_string())?;
        let mut offer = Self {
            comfort_noise: t.u8(2) == Some(1),
            ..Self::default()
        };
        for codec in t.all(1) {
            let c = Tlv::decode(codec).map_err(|e| e.to_string())?;
            let Some(kind) = c.u8(1) else { continue };
            for params in c.all(2) {
                let p = Tlv::decode(params).map_err(|e| e.to_string())?;
                let rates: Vec<u8> = p.all(3).filter_map(|v| v.first().copied()).collect();
                for rate in if rates.is_empty() { vec![1] } else { rates } {
                    offer.choices.push(AudioChoice {
                        codec: AudioCodec::from_u8(kind),
                        channels: p.u8(1).unwrap_or(1).max(1),
                        bitrate_mode: p.u8(2).unwrap_or(0),
                        rate,
                    });
                }
            }
        }
        Ok(offer)
    }

    /// The configuration to ask for, and whether the hub plays its sound:
    /// G.711 as it comes, else Opus (made G.711 by the hub). A camera that
    /// offers only AAC-ELD still streams it (cameras want sound in the
    /// request), but its sound is left out.
    pub fn pick(&self) -> Option<(AudioChoice, bool)> {
        let by = |codec: AudioCodec| self.choices.iter().filter(move |c| c.codec == codec);
        if let Some(c) = by(AudioCodec::Pcma).chain(by(AudioCodec::Pcmu)).next() {
            return Some((*c, true));
        }
        // Opus at 16 kHz first (a microphone's), then any.
        if let Some(c) = by(AudioCodec::Opus).find(|c| c.rate == 1).or_else(|| by(AudioCodec::Opus).next()) {
            return Some((*c, true));
        }
        self.choices.first().map(|c| (*c, false))
    }
}

/// The SRTP suites the camera offers.
pub fn srtp_suites(raw: &[u8]) -> Vec<u8> {
    Tlv::decode(raw)
        .map(|t| t.all(2).filter_map(|v| v.first().copied()).collect())
        .unwrap_or_default()
}

/// One side's SRTP keys (a 16-byte key for AES-128, 14-byte salt).
#[derive(Clone, PartialEq, Eq)]
pub struct SrtpParams {
    pub suite: u8,
    pub key: Vec<u8>,
    pub salt: Vec<u8>,
}

impl std::fmt::Debug for SrtpParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SrtpParams").field("suite", &self.suite).finish_non_exhaustive()
    }
}

impl SrtpParams {
    fn tlv(&self) -> Vec<u8> {
        TlvBuf::new().u8(1, self.suite).put(2, &self.key).put(3, &self.salt).build()
    }

    fn parse(raw: &[u8]) -> Option<Self> {
        let t = Tlv::decode(raw).ok()?;
        Some(Self {
            suite: t.u8(1)?,
            key: t.get(2).unwrap_or_default().to_vec(),
            salt: t.get(3).unwrap_or_default().to_vec(),
        })
    }
}

/// One side's endpoints (`SetupEndpoints`): its address, its video and
/// audio ports, its SRTP keys, and (in the camera's answer) its SSRCs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    pub session: [u8; 16],
    /// 0 when it worked, 1 busy, 2 an error (the camera's answer).
    pub status: u8,
    pub address: IpAddr,
    pub video_port: u16,
    pub audio_port: u16,
    pub video_srtp: SrtpParams,
    pub audio_srtp: SrtpParams,
    pub video_ssrc: Option<u32>,
    pub audio_ssrc: Option<u32>,
}

impl Endpoints {
    /// The controller's request.
    pub fn request(&self) -> Vec<u8> {
        TlvBuf::new()
            .put(1, &self.session)
            .put(3, &self.address_tlv())
            .put(4, &self.video_srtp.tlv())
            .put(5, &self.audio_srtp.tlv())
            .build()
    }

    /// The accessory's answer (the fake writes it).
    pub fn answer(&self) -> Vec<u8> {
        TlvBuf::new()
            .put(1, &self.session)
            .u8(2, self.status)
            .put(3, &self.address_tlv())
            .put(4, &self.video_srtp.tlv())
            .put(5, &self.audio_srtp.tlv())
            .u32(6, self.video_ssrc.unwrap_or(0))
            .u32(7, self.audio_ssrc.unwrap_or(0))
            .build()
    }

    fn address_tlv(&self) -> Vec<u8> {
        TlvBuf::new()
            .u8(1, u8::from(self.address.is_ipv6()))
            .put(2, self.address.to_string().as_bytes())
            .u16(3, self.video_port)
            .u16(4, self.audio_port)
            .build()
    }

    /// Either side's, from its TLV8.
    pub fn parse(raw: &[u8]) -> Result<Self, String> {
        let t = Tlv::decode(raw).map_err(|e| e.to_string())?;
        let session: [u8; 16] = t.get(1).and_then(|s| s.try_into().ok()).ok_or("a session id that isn't 16 bytes")?;
        let a = t.nested(3).ok_or("no address")?;
        let address: IpAddr = a
            .get(2)
            .and_then(|s| std::str::from_utf8(s).ok())
            .and_then(|s| s.trim().parse().ok())
            .ok_or("an address that doesn't read")?;
        Ok(Self {
            session,
            status: t.u8(2).unwrap_or(0),
            address,
            video_port: a.uint(3).ok_or("no video port")? as u16,
            audio_port: a.uint(4).unwrap_or(0) as u16,
            video_srtp: t.get(4).and_then(SrtpParams::parse).ok_or("no video SRTP")?,
            audio_srtp: t.get(5).and_then(SrtpParams::parse).ok_or("no audio SRTP")?,
            video_ssrc: t.get(6).and_then(uint).map(|v| v as u32),
            audio_ssrc: t.get(7).and_then(uint).map(|v| v as u32),
        })
    }
}

/// Session commands of `SelectedRTPStreamConfiguration`.
pub const COMMAND_END: u8 = 0;
pub const COMMAND_START: u8 = 1;

/// The configuration the controller picks.
#[derive(Debug, Clone, PartialEq)]
pub struct Selected {
    pub session: [u8; 16],
    pub command: u8,
    pub video: Option<SelectedVideo>,
    pub audio: Option<SelectedAudio>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SelectedVideo {
    pub profile: u8,
    pub level: u8,
    pub size: VideoSize,
    pub payload_type: u8,
    pub ssrc: u32,
    pub max_kbps: u16,
    pub rtcp_interval: f32,
    pub mtu: u16,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SelectedAudio {
    pub choice: AudioChoice,
    /// Milliseconds of sound per packet.
    pub packet_ms: u8,
    pub payload_type: u8,
    pub ssrc: u32,
    pub max_kbps: u16,
    pub rtcp_interval: f32,
    pub comfort_noise_payload_type: u8,
}

impl Selected {
    pub fn end(session: [u8; 16]) -> Self {
        Self {
            session,
            command: COMMAND_END,
            video: None,
            audio: None,
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut b = TlvBuf::new().put(1, &TlvBuf::new().put(1, &self.session).u8(2, self.command).build());
        if let Some(v) = &self.video {
            let params = TlvBuf::new().u8(1, v.profile).u8(2, v.level).u8(3, 0).build();
            let attrs = TlvBuf::new().u16(1, v.size.width).u16(2, v.size.height).u8(3, v.size.fps).build();
            let rtp = TlvBuf::new()
                .u8(1, v.payload_type)
                .u32(2, v.ssrc)
                .u16(3, v.max_kbps)
                .f32(4, v.rtcp_interval)
                .u16(5, v.mtu)
                .build();
            b = b.put(
                2,
                &TlvBuf::new().u8(1, VIDEO_H264).put(2, &params).put(3, &attrs).put(4, &rtp).build(),
            );
        }
        if let Some(a) = &self.audio {
            let params = TlvBuf::new()
                .u8(1, a.choice.channels)
                .u8(2, a.choice.bitrate_mode)
                .u8(3, a.choice.rate)
                .u8(4, a.packet_ms)
                .build();
            let rtp = TlvBuf::new()
                .u8(1, a.payload_type)
                .u32(2, a.ssrc)
                .u16(3, a.max_kbps)
                .f32(4, a.rtcp_interval)
                .u8(6, a.comfort_noise_payload_type)
                .build();
            b = b.put(
                3,
                &TlvBuf::new()
                    .u8(1, a.choice.codec.as_u8())
                    .put(2, &params)
                    .put(3, &rtp)
                    .u8(4, 0)
                    .build(),
            );
        }
        b.build()
    }

    /// What a controller sent (the fake reads it).
    pub fn parse(raw: &[u8]) -> Result<Self, String> {
        let t = Tlv::decode(raw).map_err(|e| e.to_string())?;
        let s = t.nested(1).ok_or("no session control")?;
        let session: [u8; 16] = s.get(1).and_then(|v| v.try_into().ok()).ok_or("a session id that isn't 16 bytes")?;
        let command = s.u8(2).ok_or("no command")?;
        let video = match t.nested(2) {
            None => None,
            Some(v) => {
                let p = v.nested(2).unwrap_or_default();
                let a = v.nested(3).unwrap_or_default();
                let r = v.nested(4).unwrap_or_default();
                Some(SelectedVideo {
                    profile: p.u8(1).unwrap_or(0),
                    level: p.u8(2).unwrap_or(0),
                    size: VideoSize {
                        width: a.uint(1).unwrap_or(0) as u16,
                        height: a.uint(2).unwrap_or(0) as u16,
                        fps: a.uint(3).unwrap_or(0) as u8,
                    },
                    payload_type: r.u8(1).unwrap_or(99),
                    ssrc: r.uint(2).unwrap_or(0) as u32,
                    max_kbps: r.uint(3).unwrap_or(0) as u16,
                    rtcp_interval: r.get(4).and_then(f32_le).unwrap_or(0.5),
                    mtu: r.uint(5).unwrap_or(1378) as u16,
                })
            }
        };
        let audio = match t.nested(3) {
            None => None,
            Some(v) => {
                let p = v.nested(2).unwrap_or_default();
                let r = v.nested(3).unwrap_or_default();
                Some(SelectedAudio {
                    choice: AudioChoice {
                        codec: AudioCodec::from_u8(v.u8(1).unwrap_or(3)),
                        channels: p.u8(1).unwrap_or(1),
                        bitrate_mode: p.u8(2).unwrap_or(0),
                        rate: p.u8(3).unwrap_or(1),
                    },
                    packet_ms: p.u8(4).unwrap_or(20),
                    payload_type: r.u8(1).unwrap_or(110),
                    ssrc: r.uint(2).unwrap_or(0) as u32,
                    max_kbps: r.uint(3).unwrap_or(0) as u16,
                    rtcp_interval: r.get(4).and_then(f32_le).unwrap_or(5.0),
                    comfort_noise_payload_type: r.u8(6).unwrap_or(13),
                })
            }
        };
        Ok(Self {
            session,
            command,
            video,
            audio,
        })
    }
}

fn f32_le(v: &[u8]) -> Option<f32> {
    Some(f32::from_le_bytes(v.try_into().ok()?))
}

/// The camera's streaming status (0 available, 1 in use, 2 unavailable).
pub fn streaming_status(raw: &[u8]) -> Option<u8> {
    Tlv::decode(raw).ok()?.u8(1)
}

/// What the fake camera offers (and the tests): the sizes, with the
/// profiles and levels HAP-python's example lists.
pub fn video_offer(sizes: &[VideoSize]) -> Vec<u8> {
    let params = TlvBuf::new()
        .u8(3, 0)
        .u8(1, 0)
        .sep()
        .u8(1, 1)
        .sep()
        .u8(1, 2)
        .u8(2, 0)
        .sep()
        .u8(2, 1)
        .sep()
        .u8(2, 2)
        .build();
    let mut codec = TlvBuf::new().u8(1, VIDEO_H264).put(2, &params);
    for s in sizes {
        // The frame rate in two bytes, as HAP-python writes it.
        codec = codec.put(3, &TlvBuf::new().u16(1, s.width).u16(2, s.height).u16(3, u16::from(s.fps)).build());
    }
    TlvBuf::new().put(1, &codec.build()).build()
}

/// An audio offer of `choices`.
pub fn audio_offer(choices: &[AudioChoice]) -> Vec<u8> {
    let mut b = TlvBuf::new();
    for (i, c) in choices.iter().enumerate() {
        if i > 0 {
            b = b.sep();
        }
        let params = TlvBuf::new().u8(1, c.channels).u8(2, c.bitrate_mode).u8(3, c.rate).build();
        b = b.put(1, &TlvBuf::new().u8(1, c.codec.as_u8()).put(2, &params).build());
    }
    b.u8(2, 0).build()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(width: u16, height: u16, fps: u8) -> VideoSize {
        VideoSize { width, height, fps }
    }

    #[test]
    fn sizes_for_main_and_sub() {
        let raw = video_offer(&[
            size(320, 240, 15),
            size(1920, 1080, 30),
            size(1280, 720, 30),
            size(640, 360, 30),
            size(2560, 1440, 30),
        ]);
        let v = VideoOffer::parse(&raw).unwrap();
        assert_eq!(v.sizes.len(), 5, "short type-3 items stay apart");
        assert_eq!(v.main(), size(1920, 1080, 30));
        assert_eq!(v.sub(), size(640, 360, 30));
        assert_eq!((v.profile(), v.level()), (2, 2), "high, 4.0");
        let only_big = VideoOffer::parse(&video_offer(&[size(2560, 1440, 20)])).unwrap();
        assert_eq!(only_big.main(), size(2560, 1440, 20));
        assert_eq!(only_big.sub(), size(2560, 1440, 20));
        assert!(VideoOffer::parse(&[]).is_err());
    }

    #[test]
    fn sound_g711_then_opus_then_without() {
        let c = |codec, rate| AudioChoice {
            codec,
            channels: 1,
            bitrate_mode: 0,
            rate,
        };
        let a = AudioOffer::parse(&audio_offer(&[
            c(AudioCodec::AacEld, 1),
            c(AudioCodec::Opus, 2),
            c(AudioCodec::Opus, 1),
        ]))
        .unwrap();
        assert_eq!(a.choices.len(), 3);
        assert_eq!(a.pick(), Some((c(AudioCodec::Opus, 1), true)));
        let eld = AudioOffer::parse(&audio_offer(&[c(AudioCodec::AacEld, 1)])).unwrap();
        assert_eq!(eld.pick(), Some((c(AudioCodec::AacEld, 1), false)), "streamed, not played");
        let g711 = AudioOffer::parse(&audio_offer(&[c(AudioCodec::Opus, 1), c(AudioCodec::Pcmu, 0)])).unwrap();
        assert_eq!(g711.pick().unwrap().0.codec, AudioCodec::Pcmu);
        assert_eq!(AudioOffer::default().pick(), None);
    }

    #[test]
    fn endpoints_and_selection_round_trip() {
        let srtp = |b: u8| SrtpParams {
            suite: 0,
            key: vec![b; 16],
            salt: vec![b; 14],
        };
        let e = Endpoints {
            session: [3; 16],
            status: 0,
            address: "192.168.1.20".parse().unwrap(),
            video_port: 50000,
            audio_port: 50002,
            video_srtp: srtp(1),
            audio_srtp: srtp(2),
            video_ssrc: Some(0x1234),
            audio_ssrc: Some(0x5678),
        };
        assert_eq!(Endpoints::parse(&e.answer()).unwrap(), e);
        let req = Endpoints::parse(&e.request()).unwrap();
        assert_eq!((req.video_ssrc, req.address), (None, e.address));
        assert!(!format!("{:?}", e.video_srtp).contains("key: ["));

        let s = Selected {
            session: [3; 16],
            command: COMMAND_START,
            video: Some(SelectedVideo {
                profile: 2,
                level: 2,
                size: size(1920, 1080, 30),
                payload_type: 99,
                ssrc: 7,
                max_kbps: 2000,
                rtcp_interval: 0.5,
                mtu: 1378,
            }),
            audio: Some(SelectedAudio {
                choice: AudioChoice {
                    codec: AudioCodec::Opus,
                    channels: 1,
                    bitrate_mode: 0,
                    rate: 1,
                },
                packet_ms: 20,
                payload_type: 110,
                ssrc: 8,
                max_kbps: 24,
                rtcp_interval: 5.0,
                comfort_noise_payload_type: 13,
            }),
        };
        assert_eq!(Selected::parse(&s.encode()).unwrap(), s);
        let end = Selected::end([3; 16]);
        assert_eq!(Selected::parse(&end.encode()).unwrap(), end);
        assert_eq!(streaming_status(&TlvBuf::new().u8(1, 1).build()), Some(1));
    }
}
