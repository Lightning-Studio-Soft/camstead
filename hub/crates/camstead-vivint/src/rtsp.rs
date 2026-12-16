//! A Vivint camera's video on the home network (ADR 0072): RTSP from the
//! camera itself (`rtsp://<camera>:554/stream1`, its own login, when Vivint
//! says it has one the LAN reaches) or from the panel's proxy
//! (`rtsp://<panel>:8554/Video-610`, the panel's login), as vivintpy names
//! them. **Only addresses on the home network are opened**: a private,
//! link-local or loopback address. Vivint's relay (`livevid.vivint.com`, the
//! `ceu` addresses) is never used.
//!
//! Read with retina's session (Digest or Basic, interleaved TCP); the
//! pictures through the media engine's own depacketizers (H.264, H.265),
//! the sound as it came (G.711, AAC-LC) or, for Opus (Vivint's
//! `audio=opus`, which the engine doesn't take), as G.711 A-law
//! (`camstead_cloudkeys::sound`).

use std::fmt;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use camstead_cloudkeys::sound::OpusToAlaw;
use camstead_cloudkeys::{AudioCodec, AudioFormat, FeedError, Unit, VideoCodec};
use camstead_media::h264::{AvcConfig, Depacketizer as H264};
use camstead_media::h265::Depacketizer as H265;
use futures::StreamExt;
use retina::client::{
    Credentials, PacketItem, PlayOptions, Session, SessionGroup, SessionOptions, SetupOptions, TcpTransportOptions, Transport,
};
use retina::codec::{ParametersRef, VideoParametersCodec};
use tracing::{debug, info};
use url::Url;

use crate::api::{Direct, PanelLogin};

/// DESCRIBE, SETUP and PLAY each.
const STEP: Duration = Duration::from_secs(10);
/// No picture for this long: the stream is gone.
const STALL: Duration = Duration::from_secs(8);

/// Which way a link reaches the camera.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Via {
    /// The camera's own stream.
    Camera,
    /// The panel's RTSP proxy.
    Panel,
}

impl Via {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Camera => "camera",
            Self::Panel => "panel",
        }
    }
}

/// An RTSP address on the home network and its login, never in the URL.
#[derive(Clone, PartialEq, Eq)]
pub struct Link {
    pub url: Url,
    pub user: String,
    pub password: String,
    pub via: Via,
}

impl fmt::Debug for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Link")
            .field("at", &origin(&self.url))
            .field("via", &self.via)
            .finish_non_exhaustive()
    }
}

/// The host and port only, for the log: no path (a panel names its cameras
/// there), no login.
pub fn origin(url: &Url) -> String {
    format!("{}:{}", url.host_str().unwrap_or_default(), url.port().unwrap_or(554))
}

/// A path without what Vivint's newer panels append (`,audio=opus`), which
/// RTSP clients take for part of the name.
fn clean(path: &str) -> &str {
    path.split(",audio=").next().unwrap_or(path).trim()
}

/// Whether `url` is on the home network: an IP address that is private
/// (RFC 1918, an IPv6 ULA), link-local or loopback. A name, or a public
/// address, isn't.
pub fn on_lan(url: &Url) -> bool {
    let Some(host) = url.host_str() else { return false };
    let Ok(ip) = host.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>() else {
        return false;
    };
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local(),
        IpAddr::V6(v6) => v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00 || (v6.segments()[0] & 0xffc0) == 0xfe80,
    }
}

/// The camera's own stream, HD (`main`) or SD.
pub fn camera_link(d: &Direct, hd: bool) -> Option<Link> {
    let path = clean(if hd { &d.hd } else { &d.sd }).trim_start_matches('/');
    let host = if d.ip.contains(':') { format!("[{}]", d.ip) } else { d.ip.clone() };
    let url = Url::parse(&format!("rtsp://{host}:{}/{path}", d.port)).ok()?;
    on_lan(&url).then(|| Link {
        url,
        user: d.user.clone(),
        password: d.password.clone(),
        via: Via::Camera,
    })
}

/// The panel's proxy at `raw` (a `ciu` address) with the panel's login.
pub fn panel_link(raw: &str, login: &PanelLogin) -> Option<Link> {
    let mut url = Url::parse(raw.trim()).ok()?;
    if url.scheme() != "rtsp" {
        return None;
    }
    let _ = url.set_username("");
    let _ = url.set_password(None);
    let path = clean(url.path()).to_string();
    url.set_path(&path);
    on_lan(&url).then(|| Link {
        url,
        user: login.user.clone(),
        password: login.password.clone(),
        via: Via::Panel,
    })
}

enum Depack {
    H264(H264),
    H265(H265),
}

enum Sound {
    Opus(Box<OpusToAlaw>),
    G711(AudioFormat),
    Aac(AudioFormat),
}

/// A playing stream.
pub struct RtspStream {
    session: Session<retina::client::Playing>,
    video: usize,
    codec: VideoCodec,
    depack: Depack,
    audio: Option<(usize, u32, Sound)>,
    pending: std::collections::VecDeque<Unit>,
}

/// Whether an RTSP error is a refused login (retina says the status).
fn refused(e: &retina::Error) -> bool {
    let s = e.to_string();
    s.contains("401") || s.contains("Unauthorized")
}

impl RtspStream {
    /// Connects to `link` and starts playing: video (H.264 or H.265) and,
    /// when the stream has it, its sound. `Refused` when the login is
    /// refused (the caller fetches a new one from Vivint).
    pub async fn open(link: &Link) -> Result<Self, FeedError> {
        if !on_lan(&link.url) {
            return Err(FeedError::Unsupported("Vivint named an address off the home network".into()));
        }
        let at = origin(&link.url);
        let failed = |what: &str, e: &dyn fmt::Display| FeedError::Camera(format!("{}'s stream at {at}: {what}: {e}", link.via.as_str()));
        let opts = SessionOptions::default()
            .creds(Some(Credentials {
                username: link.user.clone(),
                password: link.password.clone(),
            }))
            .user_agent("camstead-hub".to_string())
            .session_group(Arc::new(SessionGroup::default()));
        let mut session = match tokio::time::timeout(STEP, Session::describe(link.url.clone(), opts)).await {
            Err(_) => return Err(failed("describe", &"no answer in time")),
            Ok(Err(e)) if refused(&e) => return Err(FeedError::Refused),
            Ok(Err(e)) => return Err(failed("describe", &scrub(&e.to_string(), link))),
            Ok(Ok(s)) => s,
        };
        let (video, codec) = session
            .streams()
            .iter()
            .enumerate()
            .find_map(|(i, s)| match (s.media(), s.encoding_name()) {
                ("video", "h264") => Some((i, VideoCodec::H264)),
                ("video", "h265") => Some((i, VideoCodec::H265)),
                _ => None,
            })
            .ok_or_else(|| FeedError::Unsupported("the stream has no H.264 or H.265 video".into()))?;
        let depack = match codec {
            VideoCodec::H264 => {
                let mut d = H264::new();
                if let Some(ParametersRef::Video(v)) = session.streams()[video].parameters()
                    && let Some(avc) = AvcConfig::parse(v.extra_data())
                    && let (Some(sps), Some(pps)) = (avc.sps.first(), avc.pps.first())
                {
                    d.set_parameters(sps.clone(), pps.clone());
                }
                Depack::H264(d)
            }
            VideoCodec::H265 => {
                let mut d = H265::new();
                if let Some(ParametersRef::Video(v)) = session.streams()[video].parameters()
                    && let VideoParametersCodec::H265 { vps, sps, pps } = v.codec_params()
                {
                    d.set_parameters(vps.to_vec(), sps.to_vec(), pps.to_vec());
                }
                Depack::H265(d)
            }
        };
        let audio = session.streams().iter().enumerate().find_map(|(i, s)| {
            if s.media() != "audio" {
                return None;
            }
            let rate = s.clock_rate_hz();
            let channels = s.channels().map_or(1, |c| u8::try_from(c.get()).unwrap_or(2));
            let sound = match s.encoding_name() {
                "opus" => Sound::Opus(Box::new(OpusToAlaw::new(2).ok()?)),
                "pcma" => Sound::G711(AudioFormat::g711(AudioCodec::Pcma, rate, channels)),
                "pcmu" => Sound::G711(AudioFormat::g711(AudioCodec::Pcmu, rate, channels)),
                "mpeg4-generic" => Sound::Aac(AudioFormat::aac_lc(rate, channels)?),
                _ => return None,
            };
            Some((i, rate, sound))
        });
        let setup = || SetupOptions::default().transport(Transport::Tcp(TcpTransportOptions::default()));
        tokio::time::timeout(STEP, session.setup(video, setup()))
            .await
            .map_err(|_| failed("setup", &"no answer in time"))?
            .map_err(|e| failed("setup", &scrub(&e.to_string(), link)))?;
        let audio = match audio {
            Some((i, rate, sound)) => match tokio::time::timeout(STEP, session.setup(i, setup())).await {
                Ok(Ok(())) => Some((i, rate, sound)),
                _ => {
                    debug!("the Vivint camera's sound didn't set up; video goes on");
                    None
                }
            },
            None => None,
        };
        let session = tokio::time::timeout(STEP, session.play(PlayOptions::default()))
            .await
            .map_err(|_| failed("play", &"no answer in time"))?
            .map_err(|e| failed("play", &scrub(&e.to_string(), link)))?;
        info!(at = %at, via = link.via.as_str(), codec = codec.as_str(), sound = audio.is_some(), "a Vivint camera's stream plays on the home network");
        Ok(Self {
            session,
            video,
            codec,
            depack,
            audio,
            pending: std::collections::VecDeque::new(),
        })
    }

    /// The next picture or piece of sound.
    pub async fn next(&mut self) -> Result<Unit, FeedError> {
        loop {
            if let Some(u) = self.pending.pop_front() {
                return Ok(u);
            }
            let item = tokio::time::timeout(STALL, self.session.next())
                .await
                .map_err(|_| FeedError::Camera(format!("no frames for {} s", STALL.as_secs())))?;
            let pkt = match item {
                None => return Err(FeedError::Camera("the stream ended".into())),
                Some(Err(e)) => return Err(FeedError::Camera(format!("the stream: {e}"))),
                Some(Ok(PacketItem::Rtp(p))) => p,
                Some(Ok(_)) => continue,
            };
            let elapsed = u64::try_from(pkt.timestamp().elapsed().max(0)).unwrap_or(0);
            if pkt.stream_id() == self.video {
                let loss = pkt.loss() > 0;
                // The depacketizers tell pictures apart by their stamp.
                let rtp = elapsed as u32;
                let ts_ms = elapsed / 90;
                let units = match &mut self.depack {
                    Depack::H264(d) => d
                        .push(pkt.payload(), rtp, pkt.mark(), loss)
                        .into_iter()
                        .map(|a| (a.data, a.keyframe))
                        .collect::<Vec<_>>(),
                    Depack::H265(d) => d
                        .push(pkt.payload(), rtp, pkt.mark(), loss)
                        .into_iter()
                        .map(|a| (a.data, a.keyframe))
                        .collect(),
                };
                for (data, keyframe) in units {
                    self.pending.push_back(Unit::Video {
                        codec: self.codec,
                        data: Bytes::from(data),
                        keyframe,
                        ts_ms,
                    });
                }
                continue;
            }
            let Some((index, rate, sound)) = &mut self.audio else { continue };
            if pkt.stream_id() != *index {
                continue;
            }
            let ts_ms = elapsed * 1000 / u64::from((*rate).max(1));
            match sound {
                Sound::Opus(conv) => {
                    if let Some(data) = conv.convert(pkt.payload()) {
                        self.pending.push_back(Unit::Audio {
                            format: OpusToAlaw::format(),
                            data,
                            ts_ms,
                        });
                    }
                }
                Sound::G711(format) => self.pending.push_back(Unit::Audio {
                    format: format.clone(),
                    data: Bytes::copy_from_slice(pkt.payload()),
                    ts_ms,
                }),
                Sound::Aac(format) => {
                    let step = 1024 * 1000 / u64::from(format.sample_rate.max(1));
                    for (k, au) in aac_units(pkt.payload()).into_iter().enumerate() {
                        self.pending.push_back(Unit::Audio {
                            format: format.clone(),
                            data: Bytes::copy_from_slice(au),
                            ts_ms: ts_ms + k as u64 * step,
                        });
                    }
                }
            }
        }
    }
}

/// RFC 3640's AAC-hbr payload: the AU headers' length in bits, 16-bit
/// headers (a 13-bit size, a 3-bit index), then the access units.
fn aac_units(payload: &[u8]) -> Vec<&[u8]> {
    let Some(bits) = payload.get(..2).map(|b| usize::from(u16::from_be_bytes([b[0], b[1]]))) else {
        return Vec::new();
    };
    let headers = bits.div_ceil(8);
    let mut at = 2 + headers;
    let mut out = Vec::new();
    for h in payload.get(2..2 + headers).unwrap_or_default().as_chunks::<2>().0 {
        let size = usize::from(u16::from_be_bytes([h[0], h[1]]) >> 3);
        let Some(au) = at.checked_add(size).and_then(|end| payload.get(at..end)) else {
            break;
        };
        out.push(au);
        at += size;
    }
    out
}

/// `text` without the link's login.
fn scrub(text: &str, link: &Link) -> String {
    camstead_cloudkeys::redact::scrub(text, &[&link.password, &link.user], 200)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_home_network() {
        for (u, lan) in [
            ("rtsp://192.168.0.164:8554/Video-610", true),
            ("rtsp://10.1.2.3/stream1", true),
            ("rtsp://172.16.0.9/x", true),
            ("rtsp://127.0.0.1:19610/x", true),
            ("rtsp://169.254.3.4/x", true),
            ("rtsp://[fd00::5]:554/x", true),
            ("rtsp://[fe80::1]/x", true),
            ("rtsp://livevid.vivint.com:443/abc/8554/Video-610", false),
            ("rtsp://8.8.8.8/x", false),
            ("rtsp://[2001:db8::1]/x", false),
        ] {
            assert_eq!(on_lan(&Url::parse(u).unwrap()), lan, "{u}");
        }
    }

    #[test]
    fn links_lose_their_login_and_opus_suffix() {
        let login = PanelLogin {
            user: "panel".into(),
            password: "panel-secret".into(),
        };
        let l = panel_link("rtsp://old:pw@192.168.0.164:8554/Video-610,audio=opus", &login).unwrap();
        assert_eq!(l.url.as_str(), "rtsp://192.168.0.164:8554/Video-610");
        assert_eq!((l.user.as_str(), l.via), ("panel", Via::Panel));
        assert!(panel_link("rtsp://livevid.vivint.com:443/x/8554/Video-610", &login).is_none());
        assert!(panel_link("rtsps://192.168.0.164/x", &login).is_none());
        let d = Direct {
            ip: "192.168.0.194".into(),
            port: 554,
            hd: "stream1,audio=opus".into(),
            sd: "stream2,audio=opus".into(),
            user: "user".into(),
            password: "camera-secret".into(),
        };
        assert_eq!(camera_link(&d, true).unwrap().url.as_str(), "rtsp://192.168.0.194:554/stream1");
        assert_eq!(camera_link(&d, false).unwrap().url.as_str(), "rtsp://192.168.0.194:554/stream2");
        let shown = format!("{:?}", camera_link(&d, true).unwrap());
        assert!(!shown.contains("camera-secret") && !shown.contains("stream1"), "{shown}");
        assert_eq!(
            scrub("401 for user with camera-secret", &camera_link(&d, true).unwrap()),
            "401 for *** with ***"
        );
    }

    #[test]
    fn aac_hbr_payloads_come_apart() {
        // Two AUs of 3 and 2 bytes: 32 bits of headers.
        let p = [0x00, 0x20, 0x00, 0x18, 0x00, 0x10, 1, 2, 3, 4, 5];
        assert_eq!(aac_units(&p), vec![&[1, 2, 3][..], &[4, 5][..]]);
        assert!(aac_units(&[0x00]).is_empty());
        assert_eq!(aac_units(&[0x00, 0x10, 0x00, 0x50, 1]).len(), 0, "a size past the end");
    }
}
