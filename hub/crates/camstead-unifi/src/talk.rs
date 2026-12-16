//! Talk-back through the integration API: `POST /v1/cameras/{id}/talkback-session`
//! answers where the camera listens (`rtp://<address>:7004`) and in which
//! codec. For Opus the hub sends RTP over UDP: payload type 97 and the
//! 48 kHz RTP clock, as libavformat's RTP muxer does (uiprotect, MIT, streams
//! talk-back with it), one 20 ms frame a packet. The hub hands over 8 kHz
//! PCM (`TalkSink::sample_rate`); Opus is encoded here from it, and the
//! camera decodes it at its own rate (`samplingRate`, 24 kHz on the models
//! uiprotect saw).
//!
//! A camera whose session asks for AAC or Vorbis has no talk-back here
//! (`unsupported`); not run against a real camera yet.

use std::net::SocketAddr;

use async_trait::async_trait;
use camstead_core::driver::{DriverError, TalkSink};
use tokio::net::UdpSocket;
use tracing::debug;

use crate::protect::Talkback;

/// The PCM rate the hub sends.
const PCM_RATE: u32 = 8000;
/// 20 ms of PCM.
const FRAME: usize = 160;
/// 20 ms on Opus's RTP clock (always 48 kHz, RFC 7587).
const TICKS: u32 = 960;
/// libavformat's payload type for Opus.
pub const PAYLOAD_TYPE: u8 = 97;
/// Where cameras listen when the URL names no port.
const DEFAULT_PORT: u16 = 7004;

/// Where a session's audio goes: `rtp://host:port` or `udp://host:port`.
pub fn target(url: &str) -> Result<(String, u16), DriverError> {
    let u = url::Url::parse(url).map_err(|_| DriverError::Other("the console's talk-back address isn't a URL".into()))?;
    if !matches!(u.scheme(), "rtp" | "udp") {
        return Err(DriverError::Unsupported(format!("talk-back over {}", u.scheme())));
    }
    let host = u
        .host_str()
        .ok_or_else(|| DriverError::Other("the console's talk-back address has no host".into()))?
        .trim_matches(['[', ']'])
        .to_string();
    Ok((host, u.port().unwrap_or(DEFAULT_PORT)))
}

/// One RTP packet's header.
pub fn rtp_header(marker: bool, seq: u16, ts: u32, ssrc: u32) -> [u8; 12] {
    let mut h = [0u8; 12];
    h[0] = 0x80;
    h[1] = (u8::from(marker) << 7) | PAYLOAD_TYPE;
    h[2..4].copy_from_slice(&seq.to_be_bytes());
    h[4..8].copy_from_slice(&ts.to_be_bytes());
    h[8..12].copy_from_slice(&ssrc.to_be_bytes());
    h
}

/// The speaker, as Opus over RTP.
pub struct OpusTalk {
    socket: UdpSocket,
    encoder: opus::Encoder,
    pending: Vec<i16>,
    seq: u16,
    ts: u32,
    ssrc: u32,
    first: bool,
    packets: u64,
}

impl OpusTalk {
    pub async fn open(session: &Talkback) -> Result<Self, DriverError> {
        if !session.codec.eq_ignore_ascii_case("opus") {
            return Err(DriverError::Unsupported(format!(
                "this camera's talk-back wants {}, which the hub doesn't send yet",
                session.codec
            )));
        }
        let (host, port) = target(&session.url)?;
        let to: SocketAddr = tokio::net::lookup_host((host.as_str(), port))
            .await
            .map_err(|e| DriverError::Offline(format!("talk-back address: {e}")))?
            .next()
            .ok_or_else(|| DriverError::Offline("talk-back address: nothing found".into()))?;
        let bind: SocketAddr = if to.is_ipv4() {
            ([0, 0, 0, 0], 0).into()
        } else {
            (std::net::Ipv6Addr::UNSPECIFIED, 0).into()
        };
        let socket = camstead_udp::bind(bind)
            .await
            .map_err(|e| DriverError::Offline(format!("talk-back socket: {e}")))?;
        socket
            .connect(to)
            .await
            .map_err(|e| DriverError::Offline(format!("talk-back socket: {e}")))?;
        let mut encoder = opus::Encoder::new(PCM_RATE, opus::Channels::Mono, opus::Application::Voip)
            .map_err(|e| DriverError::Other(format!("Opus encoder: {e}")))?;
        let _ = encoder.set_bitrate(opus::Bitrate::Bits(24_000));
        debug!(to = %to, rate = session.sampling_rate, "UniFi talk-back open");
        Ok(Self {
            socket,
            encoder,
            pending: Vec::with_capacity(FRAME * 4),
            seq: rand::random(),
            ts: rand::random(),
            ssrc: rand::random(),
            first: true,
            packets: 0,
        })
    }

    async fn send_frame(&mut self, frame: &[i16]) -> Result<(), DriverError> {
        let mut out = [0u8; 1500];
        let header = rtp_header(self.first, self.seq, self.ts, self.ssrc);
        out[..12].copy_from_slice(&header);
        let n = self
            .encoder
            .encode(frame, &mut out[12..])
            .map_err(|e| DriverError::Other(format!("Opus: {e}")))?;
        self.socket
            .send(&out[..12 + n])
            .await
            .map_err(|e| DriverError::Offline(format!("talk-back: {e}")))?;
        self.first = false;
        self.seq = self.seq.wrapping_add(1);
        self.ts = self.ts.wrapping_add(TICKS);
        self.packets += 1;
        Ok(())
    }
}

#[async_trait]
impl TalkSink for OpusTalk {
    fn sample_rate(&self) -> u32 {
        PCM_RATE
    }

    async fn send_pcm(&mut self, samples: &[i16]) -> Result<(), DriverError> {
        self.pending.extend_from_slice(samples);
        while self.pending.len() >= FRAME {
            let frame: Vec<i16> = self.pending.drain(..FRAME).collect();
            self.send_frame(&frame).await?;
        }
        Ok(())
    }

    async fn close(&mut self) {
        if !self.pending.is_empty() {
            let mut frame = std::mem::take(&mut self.pending);
            frame.resize(FRAME, 0);
            let _ = self.send_frame(&frame).await;
        }
        debug!(packets = self.packets, "UniFi talk-back closed");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_the_audio_goes() {
        assert_eq!(target("rtp://192.168.1.30:7004").unwrap(), ("192.168.1.30".to_string(), 7004));
        assert_eq!(target("udp://10.0.0.9").unwrap(), ("10.0.0.9".to_string(), 7004));
        assert_eq!(target("rtp://[fd00::5]:7010").unwrap(), ("fd00::5".to_string(), 7010));
        assert!(matches!(target("wss://10.0.0.9/talk"), Err(DriverError::Unsupported(_))));
        assert!(target("nonsense").is_err());
    }

    #[test]
    fn rtp_headers() {
        let h = rtp_header(true, 0x1234, 0x0102_0304, 0xaabb_ccdd);
        assert_eq!(h, [0x80, 0x80 | 97, 0x12, 0x34, 1, 2, 3, 4, 0xaa, 0xbb, 0xcc, 0xdd]);
        assert_eq!(rtp_header(false, 0, 0, 0)[1], 97);
    }

    #[tokio::test]
    async fn pcm_goes_out_as_opus_packets_every_20_ms() {
        let listener = camstead_udp::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let session = Talkback {
            url: format!("rtp://127.0.0.1:{port}"),
            codec: "opus".into(),
            sampling_rate: 24000,
            bits_per_sample: 16,
        };
        let mut talk = OpusTalk::open(&session).await.unwrap();
        assert_eq!(talk.sample_rate(), 8000);
        let tone: Vec<i16> = (0..400).map(|i| ((i as f32 * 0.3).sin() * 8000.0) as i16).collect();
        talk.send_pcm(&tone).await.unwrap();
        talk.close().await;
        let mut buf = [0u8; 1500];
        let mut packets = Vec::new();
        for _ in 0..3 {
            let n = tokio::time::timeout(std::time::Duration::from_secs(2), listener.recv(&mut buf))
                .await
                .unwrap()
                .unwrap();
            packets.push(buf[..n].to_vec());
        }
        // 400 samples: two whole frames, then the rest padded.
        assert_eq!(packets[0][1], 0x80 | 97, "the first carries the marker");
        assert_eq!(packets[1][1], 97);
        let seq = |p: &[u8]| u16::from_be_bytes([p[2], p[3]]);
        let ts = |p: &[u8]| u32::from_be_bytes([p[4], p[5], p[6], p[7]]);
        assert_eq!(seq(&packets[1]), seq(&packets[0]).wrapping_add(1));
        assert_eq!(ts(&packets[2]).wrapping_sub(ts(&packets[1])), 960);
        let mut decoder = opus::Decoder::new(8000, opus::Channels::Mono).unwrap();
        let mut pcm = [0i16; 960];
        assert_eq!(decoder.decode(&packets[0][12..], &mut pcm, false).unwrap(), 160);
        assert!(
            OpusTalk::open(&Talkback {
                codec: "aac".into(),
                ..session
            })
            .await
            .is_err()
        );
    }
}
