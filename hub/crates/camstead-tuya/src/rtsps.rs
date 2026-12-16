//! A Tuya camera's live stream as it arrives (ADR 0067): RTSP over TLS from
//! Tuya's media servers, the link the stream allocation answers with
//! (`rtsps://<user>:<password>@<server>:443/v1/…?signInfo=…`: a login for
//! that view in the link, and a signed query), its certificate checked
//! against the web's roots and a name in Tuya's domains
//! (`camstead_cloudkeys::tls::MakerTrust`; never turned off), read with
//! retina on the loopback bridge (`camstead_rtsps::open_trusted_with_login`:
//! the link's login signs retina's answers for Tuya's URI and goes nowhere
//! else): H.264 or H.265 access units in Annex B with their parameter sets
//! before each keyframe, and the sound as it came, AAC-LC or G.711 (what
//! the media engine takes, ADR 0050, 0059).

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use camstead_cloudkeys::{AudioCodec, AudioFormat, FeedError, Unit, VideoCodec};
use futures::StreamExt;
use retina::client::{
    Credentials, Demuxed, PlayOptions, Session, SessionGroup, SessionOptions, SetupOptions, TcpTransportOptions, Transport,
};
use retina::codec::{CodecItem, FrameFormat, ParameterSetInsertion, ParametersRef};
use tracing::debug;

/// DESCRIBE, SETUP and PLAY each.
const STEP: Duration = Duration::from_secs(10);
/// No picture for this long: the stream is gone.
const STALL: Duration = Duration::from_secs(8);

/// A link as the allocation gives it, taken apart: the address without its
/// login, the login, and what must never reach a log.
pub struct Link {
    pub url: url::Url,
    pub username: String,
    pub password: String,
    secrets: Vec<String>,
}

impl Link {
    /// An `rtsps://` link with or without a login in it.
    pub fn parse(raw: &str) -> Result<Self, FeedError> {
        let mut url = url::Url::parse(raw.trim()).map_err(|_| FeedError::Camera("Tuya's stream link didn't read".into()))?;
        if !url.scheme().eq_ignore_ascii_case("rtsps") {
            return Err(FeedError::Unsupported("Tuya's stream link isn't RTSPS".into()));
        }
        let decode = |s: &str| percent_decode(s);
        let username = decode(url.username());
        let password = url.password().map(decode).unwrap_or_default();
        let _ = url.set_username("");
        let _ = url.set_password(None);
        let mut secrets: Vec<String> = Vec::new();
        if password.len() >= 3 {
            secrets.push(password.clone());
        }
        for (_, v) in url.query_pairs() {
            if v.len() >= 8 {
                secrets.push(v.to_string());
            }
        }
        for seg in url.path_segments().into_iter().flatten() {
            if seg.len() >= 16 {
                secrets.push(seg.to_string());
            }
        }
        Ok(Self {
            url,
            username,
            password,
            secrets,
        })
    }

    /// `text` without the link's login, query or long path parts.
    pub fn scrub(&self, text: &str) -> String {
        let s: Vec<&str> = self.secrets.iter().map(String::as_str).collect();
        camstead_cloudkeys::redact::scrub(text, &s, 200)
    }
}

fn percent_decode(s: &str) -> String {
    percent_encoding::percent_decode_str(s).decode_utf8_lossy().into_owned()
}

/// A playing stream.
pub struct RtspsStream {
    demuxed: Demuxed,
    video: usize,
    codec: VideoCodec,
    audio: Option<(usize, AudioFormat)>,
    /// Keeps the TLS bridge's task tied to this stream's life.
    _bridge: camstead_rtsps::Bridge,
}

impl RtspsStream {
    /// Connects to `link` and starts playing: video (H.264 or H.265) and,
    /// when the stream has it, its sound.
    pub async fn open(link: &Link, tls: Arc<rustls::ClientConfig>) -> Result<Self, FeedError> {
        let failed =
            |what: &str, e: &dyn std::fmt::Display| FeedError::Camera(format!("Tuya's stream: {what}: {}", link.scrub(&e.to_string())));
        let bridge = camstead_rtsps::open_trusted_with_login(&link.url, tls, &link.username, &link.password)
            .await
            .map_err(|e| match e {
                camstead_rtsps::Error::Unreachable(m) => FeedError::CloudDown(link.scrub(&m)),
                e => failed("TLS", &e),
            })?;
        let mut opts = SessionOptions::default()
            .user_agent("camstead-hub".to_string())
            .session_group(Arc::new(SessionGroup::default()));
        if !link.username.is_empty() {
            opts = opts.creds(Some(Credentials {
                username: link.username.clone(),
                password: link.password.clone(),
            }));
        }
        let mut session = tokio::time::timeout(STEP, Session::describe(bridge.url().clone(), opts))
            .await
            .map_err(|_| failed("describe", &"no answer in time"))?
            .map_err(|e| failed("describe", &e))?;
        let video = session
            .streams()
            .iter()
            .position(|s| s.media() == "video" && matches!(s.encoding_name(), "h264" | "h265"))
            .ok_or_else(|| FeedError::Unsupported("Tuya's stream has no H.264 or H.265 video".into()))?;
        let audio = session
            .streams()
            .iter()
            .position(|s| s.media() == "audio" && matches!(s.encoding_name(), "mpeg4-generic" | "pcma" | "pcmu"));
        let format = FrameFormat {
            h26x_framing: retina::codec::h26x::Framing::AnnexB,
            parameter_set_insertion: ParameterSetInsertion::EachKeyFrame,
            aac_framing: retina::codec::aac::Framing::Raw,
        };
        let setup = || {
            SetupOptions::default()
                .transport(Transport::Tcp(TcpTransportOptions::default()))
                .frame_format(format)
        };
        tokio::time::timeout(STEP, session.setup(video, setup()))
            .await
            .map_err(|_| failed("setup", &"no answer in time"))?
            .map_err(|e| failed("setup", &e))?;
        let audio = match audio {
            Some(i) => match tokio::time::timeout(STEP, session.setup(i, setup())).await {
                Ok(Ok(())) => Some(i),
                _ => {
                    debug!("Tuya's sound didn't set up; video goes on");
                    None
                }
            },
            None => None,
        };
        let playing = tokio::time::timeout(STEP, session.play(PlayOptions::default()))
            .await
            .map_err(|_| failed("play", &"no answer in time"))?
            .map_err(|e| failed("play", &e))?;
        let demuxed = playing.demuxed().map_err(|e| failed("demux", &e))?;
        let audio = audio.and_then(|i| {
            let s = &demuxed.streams()[i];
            let channels = s.channels().map(|c| c.get()).unwrap_or(1);
            match s.encoding_name() {
                "pcma" => Some((
                    i,
                    AudioFormat::g711(AudioCodec::Pcma, s.clock_rate_hz(), u8::try_from(channels).ok()?),
                )),
                "pcmu" => Some((
                    i,
                    AudioFormat::g711(AudioCodec::Pcmu, s.clock_rate_hz(), u8::try_from(channels).ok()?),
                )),
                _ => match s.parameters() {
                    Some(ParametersRef::Audio(a)) => aac_format(a.extra_data(), a.clock_rate(), a.channels().get()).map(|f| (i, f)),
                    _ => None,
                },
            }
        });
        let codec = match demuxed.streams()[video].encoding_name() {
            "h265" => VideoCodec::H265,
            _ => VideoCodec::H264,
        };
        debug!(codec = codec.as_str(), sound = ?audio.as_ref().map(|(_, f)| f.codec), "Tuya's stream plays");
        Ok(Self {
            demuxed,
            video,
            codec,
            audio,
            _bridge: bridge,
        })
    }

    /// The next picture or piece of sound.
    pub async fn next(&mut self) -> Result<Unit, FeedError> {
        loop {
            let item = tokio::time::timeout(STALL, self.demuxed.next())
                .await
                .map_err(|_| FeedError::Camera(format!("no frames from Tuya for {} s", STALL.as_secs())))?;
            match item {
                None => return Err(FeedError::Camera("Tuya's stream ended".into())),
                Some(Err(e)) => return Err(FeedError::Camera(format!("Tuya's stream: {e}"))),
                Some(Ok(CodecItem::VideoFrame(f))) if f.stream_id() == self.video => {
                    let keyframe = f.is_random_access_point();
                    let ts_ms = ms(f.timestamp());
                    return Ok(Unit::Video {
                        codec: self.codec,
                        data: Bytes::from(f.into_data()),
                        keyframe,
                        ts_ms,
                    });
                }
                Some(Ok(CodecItem::AudioFrame(f))) => {
                    if let Some((i, format)) = &self.audio
                        && f.stream_id() == *i
                    {
                        return Ok(Unit::Audio {
                            format: format.clone(),
                            data: Bytes::copy_from_slice(f.data()),
                            ts_ms: ms(f.timestamp()),
                        });
                    }
                }
                Some(Ok(_)) => {}
            }
        }
    }
}

/// A timestamp in milliseconds from the stream's start (never negative).
fn ms(t: retina::Timestamp) -> u64 {
    let rate = i64::from(t.clock_rate().get());
    (t.elapsed().max(0) * 1000 / rate.max(1)) as u64
}

/// AAC-LC from its AudioSpecificConfig (the SDP's `config=`).
fn aac_format(asc: &[u8], rate: u32, channels: u16) -> Option<AudioFormat> {
    if asc.len() < 2 || asc[0] >> 3 != 2 {
        return None;
    }
    let channels = u8::try_from(channels).ok()?;
    AudioFormat::aac_lc(rate, channels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_comes_apart_and_its_secrets_stay_out_of_messages() {
        let raw = "rtsps://echo:p%40ss-1234567890@tx-wework9.tuyaus.com:443/v1/proxy/echo/vdevo1/0123456789abcdef0123?signInfo=abcdefghijkl%2F%2Bmnop";
        let l = Link::parse(raw).unwrap();
        assert_eq!((l.username.as_str(), l.password.as_str()), ("echo", "p@ss-1234567890"));
        assert_eq!(l.url.username(), "");
        assert!(l.url.password().is_none());
        assert_eq!(l.url.host_str(), Some("tx-wework9.tuyaus.com"));
        assert!(l.url.query().unwrap().starts_with("signInfo="));
        let said = format!("401 for {} with p@ss-1234567890 and abcdefghijkl/+mnop", l.url);
        let clean = l.scrub(&said);
        assert!(
            !clean.contains("p@ss") && !clean.contains("abcdefghijkl") && !clean.contains("0123456789abcdef0123"),
            "{clean}"
        );
        assert!(Link::parse("rtsp://h/x").is_err());
        assert!(Link::parse("not a link").is_err());
    }

    #[test]
    fn aac_lc_only() {
        let f = aac_format(&[0x14, 0x08], 16000, 1).unwrap();
        assert_eq!((f.sample_rate, f.channels), (16000, 1));
        assert!(aac_format(&[0xf8, 0xe0], 16000, 1).is_none());
    }
}
