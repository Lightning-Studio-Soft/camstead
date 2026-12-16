//! Two-way audio over ISAPI (`/ISAPI/System/TwoWayAudio/channels/{id}`):
//! the channel's codec from the list (G.711 µ-law or A-law at 8 kHz; a
//! camera switched to AAC has no talk), `close` first (a device refuses a
//! new `open` while the last one wasn't closed), `open`, then a `PUT
//! audioData` with `Content-Length: 0` whose connection then carries raw
//! G.711 bytes, and `close` at the end. The sequence follows go2rtc's
//! `pkg/isapi` (MIT, see NOTICE). The hub sends 8 kHz PCM
//! (`TalkSink::sample_rate`); it's encoded here.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use camstead_core::driver::{DriverError, TalkSink};
use tokio::io::{AsyncReadExt, AsyncWriteExt, WriteHalf};
use tracing::debug;

use crate::client::{Isapi, RawIo};
use crate::xml;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum G711 {
    MuLaw,
    ALaw,
}

impl G711 {
    pub fn parse(codec: &str) -> Option<Self> {
        match codec.trim().to_ascii_lowercase().as_str() {
            "g.711ulaw" | "g711ulaw" | "g.711u" => Some(Self::MuLaw),
            "g.711alaw" | "g711alaw" | "g.711a" => Some(Self::ALaw),
            _ => None,
        }
    }

    pub fn encode(self, pcm: i16) -> u8 {
        match self {
            Self::MuLaw => mulaw(pcm),
            Self::ALaw => alaw(pcm),
        }
    }
}

/// ITU-T G.711 µ-law.
pub fn mulaw(pcm: i16) -> u8 {
    const BIAS: i32 = 0x84;
    let sign = if pcm < 0 { 0x80 } else { 0x00 };
    let magnitude = (i32::from(pcm).abs().min(32635) + BIAS) as u32;
    let exponent = (31 - magnitude.leading_zeros()).saturating_sub(7).min(7);
    let mantissa = (magnitude >> (exponent + 3)) & 0x0f;
    !((sign | (exponent << 4) | mantissa) as u8)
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

/// The two-way audio channel (`TwoWayAudioChannelList`): its id and codec,
/// if the camera can talk in a codec the hub sends.
pub fn parse_channels(text: &str) -> Option<(String, G711)> {
    let doc = xml::parse(text.trim()).ok()?;
    xml::find_all(doc.root_element(), "TwoWayAudioChannel").find_map(|c| {
        let id = xml::child_text(c, "id")?;
        let codec = G711::parse(xml::child_text(c, "audioCompressionType")?)?;
        Some((id.to_string(), codec))
    })
}

/// `open`'s answer may name a session the next calls carry.
fn session_of(open_reply: &str) -> Option<String> {
    let doc = xml::parse(open_reply.trim()).ok()?;
    xml::text(doc.root_element(), "sessionId").map(str::to_string)
}

fn with_session(path: String, session: &Option<String>) -> String {
    match session {
        Some(s) => format!("{path}?sessionId={s}"),
        None => path,
    }
}

/// An open talk session: what the hub sends goes to the camera's speaker.
pub struct Talk {
    isapi: Arc<Isapi>,
    close_path: String,
    codec: G711,
    writer: WriteHalf<Box<dyn RawIo>>,
    drain: tokio::task::JoinHandle<()>,
    closed: bool,
}

impl Talk {
    pub async fn open(isapi: Arc<Isapi>, channel: &str, codec: G711) -> Result<Self, DriverError> {
        let base = format!("/ISAPI/System/TwoWayAudio/channels/{channel}");
        // A session left open (another app, the camera's own test) blocks
        // a new one; closing one that isn't open is fine.
        if let Err(e) = isapi.put(&format!("{base}/close"), None).await {
            debug!("talk: close before open: {e}");
        }
        let opened = isapi.put(&format!("{base}/open"), None).await.map_err(DriverError::from)?;
        let session = session_of(&opened);
        let io = match isapi.raw_put(&with_session(format!("{base}/audioData"), &session)).await {
            Ok(io) => io,
            Err(e) => {
                let _ = isapi.put(&with_session(format!("{base}/close"), &session), None).await;
                return Err(e.into());
            }
        };
        let (mut reader, writer) = tokio::io::split(io);
        // The camera may send its own sound back on the connection: read
        // and drop it, so its buffer never fills.
        let drain = tokio::spawn(async move {
            let mut sink = [0u8; 2048];
            while matches!(reader.read(&mut sink).await, Ok(n) if n > 0) {}
        });
        Ok(Self {
            isapi,
            close_path: with_session(format!("{base}/close"), &session),
            codec,
            writer,
            drain,
            closed: false,
        })
    }
}

#[async_trait]
impl TalkSink for Talk {
    fn sample_rate(&self) -> u32 {
        8000
    }

    async fn send_pcm(&mut self, samples: &[i16]) -> Result<(), DriverError> {
        if self.closed {
            return Err(DriverError::Other("talk closed".into()));
        }
        let bytes: Vec<u8> = samples.iter().map(|s| self.codec.encode(*s)).collect();
        tokio::time::timeout(Duration::from_millis(500), async {
            self.writer.write_all(&bytes).await?;
            self.writer.flush().await
        })
        .await
        .map_err(|_| DriverError::Offline("the camera's speaker stopped taking audio".into()))?
        .map_err(|_| DriverError::Offline("the camera closed the talk connection".into()))
    }

    async fn close(&mut self) {
        if std::mem::replace(&mut self.closed, true) {
            return;
        }
        let _ = tokio::time::timeout(Duration::from_secs(1), self.writer.shutdown()).await;
        self.drain.abort();
        if let Err(e) = self.isapi.put(&self.close_path, None).await {
            debug!("talk: close: {e}");
        }
    }
}

impl Drop for Talk {
    fn drop(&mut self) {
        self.drain.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn g711_matches_the_reference_values() {
        // Silence, the extremes, and the values camstead-rtsp checks.
        assert_eq!((mulaw(0), alaw(0)), (0xff, 0xd5));
        assert_eq!((mulaw(32124), mulaw(-32124)), (0x80, 0x00));
        assert_eq!((mulaw(i16::MAX), mulaw(i16::MIN)), (0x80, 0x00));
        assert_eq!((alaw(i16::MAX), alaw(i16::MIN)), (0xaa, 0x2a));
        assert_eq!(mulaw(-1), 0x7f);
        assert_eq!(alaw(-1), 0x55);
        assert_eq!(G711::parse("G.711ulaw"), Some(G711::MuLaw));
        assert_eq!(G711::parse("G.711alaw"), Some(G711::ALaw));
        assert_eq!(G711::parse("AAC"), None);
    }

    #[test]
    fn the_talk_channel_and_its_session() {
        let list = include_str!("../tests/fixtures/two_way_audio_channels.xml");
        assert_eq!(parse_channels(list), Some(("1".into(), G711::MuLaw)));
        assert_eq!(parse_channels(&list.replace("G.711ulaw", "AAC")), None, "AAC has no talk");
        assert_eq!(
            session_of("<TwoWayAudioSession><sessionId>abc</sessionId></TwoWayAudioSession>").as_deref(),
            Some("abc")
        );
        assert_eq!(session_of("<ResponseStatus><statusCode>1</statusCode></ResponseStatus>"), None);
        assert_eq!(with_session("/a".into(), &Some("s".into())), "/a?sessionId=s");
    }
}
