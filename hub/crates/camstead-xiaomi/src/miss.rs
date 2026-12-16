//! "miss" (Mi Secure Streaming) over CS2 (ported from go2rtc's
//! `pkg/xiaomi/miss/client.go` and `producer.go`, MIT): the login with the
//! cloud's signature over our key, then every command and every media
//! payload ChaCha20-encrypted with the box key of our pair and the
//! camera's.
//!
//! Media items have a 32-byte little-endian header: length, codec,
//! sequence, flags, timestamp (ms); then the encrypted payload, one whole
//! access unit of video or a frame of sound.

use std::net::IpAddr;

use bytes::Bytes;
use camstead_cloudkeys::sound::OpusToAlaw;
use camstead_cloudkeys::{AudioCodec, AudioFormat, FeedError, Unit, VideoCodec};
use tracing::debug;

use crate::crypto;
use crate::cs2::Conn;

pub const CMD_AUTH: u32 = 0x100;
pub const CMD_AUTH_RES: u32 = 0x101;
pub const CMD_VIDEO_START: u32 = 0x102;
pub const CMD_VIDEO_STOP: u32 = 0x103;
pub const CMD_ENCODED: u32 = 0x1001;

pub const CODEC_H264: u32 = 4;
pub const CODEC_H265: u32 = 5;
pub const CODEC_PCM: u32 = 1024;
pub const CODEC_PCMU: u32 = 1026;
pub const CODEC_PCMA: u32 = 1027;
pub const CODEC_OPUS: u32 = 1032;

pub const HEADER: usize = 32;

/// Models whose firmware is older than miss's usual commands (go2rtc
/// starts them with TUTK's ICAM commands instead): not spoken yet.
const OLD_START: [&str; 2] = ["isa.camera.df3", "isa.camera.isc5c1"];
/// Models whose clock in the media header isn't milliseconds.
const ARRIVAL_CLOCK: [&str; 3] = ["isa.camera.df3", "isa.camera.isc5c1", "loock.cateye.v02"];
/// Models whose HD is quality 3 (2 is lower there).
const HD_AT_3: [&str; 2] = ["chuangmi.camera.046c04", "chuangmi.camera.72ac1"];

/// The quality to ask for: main is HD, sub SD (go2rtc's `StartMedia`).
pub fn quality(model: &str, main: bool) -> u8 {
    match (main, HD_AT_3.contains(&model)) {
        (true, true) => 3,
        (true, false) => 2,
        (false, _) => 1,
    }
}

fn camera(e: impl std::fmt::Display) -> FeedError {
    FeedError::Camera(e.to_string())
}

/// What miss runs over: CS2, or the older TUTK (ADR 0082) when Xiaomi's
/// cloud names it as the camera's vendor (go2rtc's `miss.NewClient` with
/// `tutk.Dial(host, uid, "Miss", "client")`).
pub enum Link {
    Cs2(Conn),
    Tutk(camstead_tutk::legacy::Conn),
}

/// miss's own login over TUTK (go2rtc's).
pub const TUTK_USER: &str = "Miss";
pub const TUTK_PASSWORD: &str = "client";

impl Link {
    pub async fn cs2(ip: IpAddr, port: u16) -> Result<Self, FeedError> {
        Ok(Self::Cs2(Conn::dial(ip, port).await.map_err(camera)?))
    }

    /// TUTK to the camera's own address at home, with its UID.
    pub async fn tutk(ip: IpAddr, port: u16, uid: &str) -> Result<Self, FeedError> {
        let c = camstead_tutk::legacy::Conn::connect(ip, port, uid, TUTK_USER, TUTK_PASSWORD, std::time::Duration::from_secs(5))
            .await
            .map_err(camera)?;
        Ok(Self::Tutk(c))
    }

    pub fn protocol(&self) -> String {
        match self {
            Self::Cs2(c) => c.protocol.to_string(),
            Self::Tutk(c) => format!("tutk+udp ({})", c.version()),
        }
    }

    async fn command(&self, cmd: u32, data: &[u8]) -> Result<(), FeedError> {
        match self {
            Self::Cs2(c) => c.command(cmd, data).await.map_err(camera),
            Self::Tutk(c) => c.write_command(cmd, data).await.map_err(camera),
        }
    }

    async fn read_command(&self) -> Result<(u32, Vec<u8>), FeedError> {
        match self {
            Self::Cs2(c) => c.read_command().await.map_err(camera),
            Self::Tutk(c) => c.read_command().await.map_err(camera),
        }
    }

    /// The next media item: its 32-byte header and its payload.
    async fn read_media(&self) -> Result<Vec<u8>, FeedError> {
        match self {
            Self::Cs2(c) => c.read_media().await.map_err(camera),
            Self::Tutk(c) => {
                let (mut header, payload) = c.read_media().await.map_err(camera)?;
                header.extend_from_slice(&payload);
                Ok(header)
            }
        }
    }
}

/// One miss session: logged in, its media started.
pub struct Session {
    conn: Link,
    key: [u8; 32],
    model: String,
    opus: Option<OpusToAlaw>,
    started: std::time::Instant,
}

impl Session {
    /// Over `conn` (CS2 or TUTK, reached at home), logs in with our public
    /// key and the cloud's signature over it, and starts its video at
    /// `quality` with sound.
    pub async fn open(
        conn: Link,
        model: &str,
        client_public: &[u8; 32],
        sign: &str,
        key: [u8; 32],
        quality: u8,
    ) -> Result<Self, FeedError> {
        if OLD_START.contains(&model) {
            return Err(FeedError::Unsupported(format!(
                "{model} starts its video the older way, which Camstead doesn't speak yet"
            )));
        }
        debug!(protocol = %conn.protocol(), "xiaomi: connected");
        let login = format!(
            r#"{{"public_key":"{}","sign":"{sign}","uuid":"","support_encrypt":0}}"#,
            hex::encode(client_public)
        );
        conn.command(CMD_AUTH, login.as_bytes()).await?;
        let (_, answer) = tokio::time::timeout(std::time::Duration::from_secs(5), conn.read_command())
            .await
            .map_err(|_| FeedError::Camera("the camera didn't answer the login".into()))??;
        if !String::from_utf8_lossy(&answer).contains(r#""result":"success""#) {
            // The cloud's signature didn't do: a key for another camera, or
            // one the camera no longer takes. The next connect gets a new one.
            return Err(FeedError::Camera("the camera refused the key".into()));
        }
        let session = Self {
            conn,
            key,
            model: model.to_string(),
            opus: None,
            started: std::time::Instant::now(),
        };
        let start = format!(r#"{{"videoquality":{quality},"enableaudio":1}}"#);
        session.encrypted(CMD_VIDEO_START, start.as_bytes()).await?;
        Ok(session)
    }

    /// A command as the camera takes them once logged in: the command word
    /// and its JSON, sealed.
    async fn encrypted(&self, cmd: u32, json: &[u8]) -> Result<(), FeedError> {
        let mut plain = cmd.to_be_bytes().to_vec();
        plain.extend_from_slice(json);
        self.conn.command(CMD_ENCODED, &crypto::seal(&self.key, &plain)).await
    }

    /// The next unit of video or sound (other codecs are left out).
    pub async fn next(&mut self) -> Result<Unit, FeedError> {
        loop {
            let item = self.conn.read_media().await?;
            if item.len() < HEADER {
                continue;
            }
            let u32le = |i: usize| u32::from_le_bytes([item[i], item[i + 1], item[i + 2], item[i + 3]]);
            let codec = u32le(4);
            let flags = u32le(12);
            let ts_ms = if ARRIVAL_CLOCK.contains(&self.model.as_str()) {
                self.started.elapsed().as_millis() as u64
            } else {
                u64::from_le_bytes(item[16..24].try_into().expect("8 bytes"))
            };
            let Some(payload) = crypto::open(&self.key, &item[HEADER..]) else {
                continue;
            };
            match codec {
                CODEC_H264 | CODEC_H265 => {
                    let codec = if codec == CODEC_H264 { VideoCodec::H264 } else { VideoCodec::H265 };
                    let keyframe = camstead_cloudkeys::feed::is_keyframe(codec, &payload);
                    return Ok(Unit::Video {
                        codec,
                        data: Bytes::from(payload),
                        keyframe,
                        ts_ms,
                    });
                }
                CODEC_PCMA | CODEC_PCMU => {
                    let g711 = if codec == CODEC_PCMA { AudioCodec::Pcma } else { AudioCodec::Pcmu };
                    return Ok(Unit::Audio {
                        format: AudioFormat::g711(g711, sample_rate(flags), 1),
                        data: Bytes::from(payload),
                        ts_ms,
                    });
                }
                CODEC_OPUS => {
                    // Opus at 48 kHz, stereo (go2rtc's table): G.711 for the engine.
                    let opus = match &mut self.opus {
                        Some(o) => o,
                        None => self.opus.insert(OpusToAlaw::new(2).map_err(FeedError::Camera)?),
                    };
                    let Some(data) = opus.convert(&payload) else { continue };
                    return Ok(Unit::Audio {
                        format: OpusToAlaw::format(),
                        data,
                        ts_ms,
                    });
                }
                CODEC_PCM => continue,
                _ => continue,
            }
        }
    }

    /// Stops the camera's stream (best effort; closing ends it anyway).
    pub async fn stop(&self) {
        let _ = tokio::time::timeout(std::time::Duration::from_millis(500), self.encrypted(CMD_VIDEO_STOP, b"")).await;
    }
}

/// The G.711 rate a media header's flags say (go2rtc's `SampleRate`).
pub fn sample_rate(flags: u32) -> u32 {
    if (flags >> 3) & 0b1111 != 0 { 16_000 } else { 8_000 }
}

/// A media item as a camera sends it: the header, then `sealed`.
pub fn media_item(codec: u32, seq: u32, flags: u32, ts_ms: u64, sealed: &[u8]) -> Vec<u8> {
    let mut item = vec![0u8; HEADER];
    item[..4].copy_from_slice(&(sealed.len() as u32).to_le_bytes());
    item[4..8].copy_from_slice(&codec.to_le_bytes());
    item[8..12].copy_from_slice(&seq.to_le_bytes());
    item[12..16].copy_from_slice(&flags.to_le_bytes());
    item[16..24].copy_from_slice(&ts_ms.to_le_bytes());
    item.extend_from_slice(sealed);
    item
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qualities_and_rates() {
        assert_eq!(quality("chuangmi.camera.046c04", true), 3);
        assert_eq!(quality("xiaomi.camera.c400", true), 2);
        assert_eq!(quality("xiaomi.camera.c400", false), 1);
        // go2rtc's flags: 1 0011 000 → 16 kHz; 100 00 01 0000 000 → 8 kHz
        // (the rate is bits 3 to 6).
        assert_eq!(sample_rate(0b1001_1000), 16_000);
        assert_eq!(sample_rate(0b10_0000_1000_0000), 8_000);
        let item = media_item(CODEC_PCMA, 7, 0, 1234, &[1, 2, 3]);
        assert_eq!(item.len(), HEADER + 3);
        assert_eq!(u32::from_le_bytes(item[4..8].try_into().unwrap()), CODEC_PCMA);
        assert_eq!(u64::from_le_bytes(item[16..24].try_into().unwrap()), 1234);
    }
}
