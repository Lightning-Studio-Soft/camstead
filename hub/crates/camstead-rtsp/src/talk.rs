//! ONVIF RTSP audio backchannel. Camera credentials never leave this client.
//! Uses the standard Require header and RTP-over-TCP PCMU/PCMA transport,
//! over TLS for an `rtsps://` camera whose certificate the hub pinned (ADR
//! 0055).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use camstead_core::driver::{DriverError, TalkSink};
use md5::{Digest, Md5};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufStream};
use tokio::net::TcpStream;
use url::Url;

const TIMEOUT: Duration = Duration::from_secs(5);
const REQUIRE: &str = "www.onvif.org/ver20/backchannel";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum G711 {
    MuLaw,
    ALaw,
}

struct Reply {
    status: u16,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

/// The connection: plain TCP, or TLS for an `rtsps://` camera (ADR 0055).
trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

struct Client {
    io: BufStream<Box<dyn Io>>,
    username: String,
    password: String,
    challenge: BTreeMap<String, String>,
    sequence: u32,
    nonce_count: u32,
    cnonce: String,
    session: Option<String>,
}

fn failed() -> DriverError {
    DriverError::Offline("talk connection unavailable".into())
}
fn invalid() -> DriverError {
    DriverError::Other("invalid RTSP talk response".into())
}
fn md5(value: &str) -> String {
    Md5::digest(value.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}
fn quoted(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn digest_fields(value: &str) -> BTreeMap<String, String> {
    let mut result = BTreeMap::new();
    let mut remaining = value.trim().strip_prefix("Digest ").unwrap_or("");
    while let Some((key, after)) = remaining.trim_start_matches([',', ' ']).split_once('=') {
        let after = after.trim_start();
        let (value, rest) = if let Some(after) = after.strip_prefix('"') {
            let Some(end) = after.find('"') else { break };
            (&after[..end], &after[end + 1..])
        } else {
            after.split_once(',').unwrap_or((after, ""))
        };
        result.insert(key.trim().to_lowercase(), value.to_string());
        remaining = rest;
    }
    result
}

impl Client {
    /// `tls_pin`: an `rtsps://` camera's certificate (ADR 0055); without
    /// one, an `rtsps://` link is refused (no talk to a certificate the hub
    /// never trusted).
    async fn connect(uri: &Url, username: &str, password: &str, tls_pin: Option<&Arc<camstead_rtsps::Pin>>) -> Result<Self, DriverError> {
        if !uri.username().is_empty() || uri.password().is_some() || username.contains(['\r', '\n']) {
            return Err(invalid());
        }
        let io: Box<dyn Io> = match (uri.scheme(), tls_pin) {
            ("rtsp", _) => {
                let host = uri.host_str().ok_or_else(invalid)?;
                let tcp = tokio::time::timeout(TIMEOUT, TcpStream::connect((host, uri.port().unwrap_or(554))))
                    .await
                    .map_err(|_| failed())?
                    .map_err(|_| failed())?;
                tcp.set_nodelay(true).ok();
                Box::new(tcp)
            }
            ("rtsps", Some(pin)) => Box::new(camstead_rtsps::connect(uri, pin).await.map_err(|e| match e {
                camstead_rtsps::Error::CertificateChanged { .. } => DriverError::Offline("the camera's certificate changed".into()),
                _ => failed(),
            })?),
            _ => return Err(invalid()),
        };
        Ok(Self {
            io: BufStream::new(io),
            username: username.into(),
            password: password.into(),
            challenge: BTreeMap::new(),
            sequence: 0,
            nonce_count: 0,
            cnonce: format!("{:032x}", rand::random::<u128>()),
            session: None,
        })
    }

    fn authorization(&mut self, method: &str, uri: &str) -> Option<String> {
        let realm = self.challenge.get("realm")?;
        let nonce = self.challenge.get("nonce")?;
        let algorithm = self.challenge.get("algorithm").map_or("MD5", String::as_str);
        if !algorithm.eq_ignore_ascii_case("MD5") && !algorithm.eq_ignore_ascii_case("MD5-sess") {
            return None;
        }
        self.nonce_count += 1;
        let nc = format!("{:08x}", self.nonce_count);
        let mut h1 = md5(&format!("{}:{realm}:{}", self.username, self.password));
        if algorithm.eq_ignore_ascii_case("MD5-sess") {
            h1 = md5(&format!("{h1}:{nonce}:{}", self.cnonce));
        }
        let h2 = md5(&format!("{method}:{uri}"));
        let qop = self.challenge.get("qop").is_some_and(|v| v.split(',').any(|p| p.trim() == "auth"));
        let response = if qop {
            md5(&format!("{h1}:{nonce}:{nc}:{}:auth:{h2}", self.cnonce))
        } else {
            md5(&format!("{h1}:{nonce}:{h2}"))
        };
        let mut auth = format!(
            "Digest username=\"{}\", realm=\"{}\", nonce=\"{}\", uri=\"{}\", response=\"{response}\"",
            quoted(&self.username),
            quoted(realm),
            quoted(nonce),
            quoted(uri)
        );
        if self.challenge.contains_key("algorithm") {
            auth.push_str(&format!(", algorithm={algorithm}"));
        }
        if qop {
            auth.push_str(&format!(", qop=auth, nc={nc}, cnonce=\"{}\"", self.cnonce));
        }
        if let Some(opaque) = self.challenge.get("opaque") {
            auth.push_str(&format!(", opaque=\"{}\"", quoted(opaque)));
        }
        Some(auth)
    }

    async fn request(&mut self, method: &str, uri: &str, extra: &[(&str, String)]) -> Result<Reply, DriverError> {
        for attempt in 0..2 {
            self.sequence += 1;
            let mut message = format!("{method} {uri} RTSP/1.0\r\nCSeq: {}\r\nUser-Agent: Camstead\r\n", self.sequence);
            if let Some(auth) = self.authorization(method, uri) {
                message.push_str(&format!("Authorization: {auth}\r\n"));
            }
            if let Some(session) = &self.session {
                message.push_str(&format!("Session: {session}\r\n"));
            }
            for (name, value) in extra {
                message.push_str(&format!("{name}: {value}\r\n"));
            }
            message.push_str("\r\n");
            let reply = tokio::time::timeout(TIMEOUT, async {
                self.io.write_all(message.as_bytes()).await.map_err(|_| failed())?;
                self.io.flush().await.map_err(|_| failed())?;
                self.read_reply().await
            })
            .await
            .map_err(|_| failed())??;
            if std::env::var_os("CAMSTEAD_TALK_TRACE").is_some() {
                eprintln!("RTSP {method}: status {} (attempt {attempt})", reply.status);
            }
            if reply.status == 401 && attempt == 0 {
                self.challenge = digest_fields(reply.headers.get("www-authenticate").map_or("", String::as_str));
                if self.challenge.is_empty() {
                    return Err(DriverError::AuthFailed);
                }
                self.nonce_count = 0;
                continue;
            }
            if reply.status == 401 {
                return Err(DriverError::AuthFailed);
            }
            if reply.status != 200 {
                return Err(DriverError::Unsupported(format!("talk RTSP status {}", reply.status)));
            }
            return Ok(reply);
        }
        Err(failed())
    }

    async fn read_reply(&mut self) -> Result<Reply, DriverError> {
        // Ignore interleaved RTCP while waiting for keepalive/TEARDOWN.
        loop {
            let first = self
                .io
                .fill_buf()
                .await
                .map_err(|_| failed())?
                .first()
                .copied()
                .ok_or_else(failed)?;
            if first != b'$' {
                break;
            }
            let mut header = [0u8; 4];
            self.io.read_exact(&mut header).await.map_err(|_| failed())?;
            let length = usize::from(u16::from_be_bytes([header[2], header[3]]));
            let mut ignored = vec![0; length];
            self.io.read_exact(&mut ignored).await.map_err(|_| failed())?;
        }
        let mut line = String::new();
        (&mut self.io).take(32769).read_line(&mut line).await.map_err(|_| failed())?;
        if line.len() > 32768 || !line.starts_with("RTSP/1.0 ") {
            return Err(invalid());
        }
        let status = line.split_whitespace().nth(1).and_then(|v| v.parse().ok()).ok_or_else(invalid)?;
        let mut headers = BTreeMap::new();
        let mut header_len = line.len();
        loop {
            line.clear();
            if (&mut self.io).take(32769).read_line(&mut line).await.map_err(|_| failed())? == 0 {
                return Err(failed());
            }
            header_len += line.len();
            if header_len > 32768 {
                return Err(invalid());
            }
            if line == "\r\n" {
                break;
            }
            let (key, value) = line.trim_end().split_once(':').ok_or_else(invalid)?;
            let key = key.to_ascii_lowercase();
            let value = value.trim().to_string();
            // Some cameras offer Digest and Basic in separate headers.
            // Never let a later Basic challenge overwrite Digest.
            if key != "www-authenticate" || value.starts_with("Digest ") || !headers.contains_key(&key) {
                headers.insert(key, value);
            }
        }
        let length = headers.get("content-length").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
        if length > 65536 {
            return Err(invalid());
        }
        let mut body = vec![0; length];
        self.io.read_exact(&mut body).await.map_err(|_| failed())?;
        Ok(Reply { status, headers, body })
    }
}

/// The backchannel's first G.711 format, in the m-line's order: one an
/// `rtpmap` names `PCMU/8000` or `PCMA/8000`, or the static payload types 0
/// and 8 without one (RFC 3551; several ONVIF cameras leave it out). A
/// G.711 `rtpmap` the m-line doesn't list still counts, as it always did.
fn track(sdp: &str) -> Option<(u8, G711, String)> {
    let g711 = |codec: &str| {
        let codec = codec.trim().to_ascii_uppercase();
        if codec.starts_with("PCMU/8000") {
            Some(G711::MuLaw)
        } else if codec.starts_with("PCMA/8000") {
            Some(G711::ALaw)
        } else {
            None
        }
    };
    for media in sdp.split("\nm=").skip(1) {
        if !media.starts_with("audio ") || !media.lines().any(|l| l.trim() == "a=sendonly") {
            continue;
        }
        let control = media.lines().find_map(|l| l.trim().strip_prefix("a=control:"))?;
        let rtpmaps: Vec<(&str, &str)> = media
            .lines()
            .filter_map(|l| l.trim().strip_prefix("a=rtpmap:")?.split_once(' '))
            .collect();
        let formats = media.lines().next()?.split_whitespace().skip(3);
        for pt in formats {
            let codec = match (rtpmaps.iter().find(|(format, _)| *format == pt), pt) {
                (Some((_, codec)), _) => g711(codec),
                (None, "0") => Some(G711::MuLaw),
                (None, "8") => Some(G711::ALaw),
                _ => None,
            };
            if let Some(codec) = codec {
                return Some((pt.parse().ok()?, codec, control.into()));
            }
        }
        if let Some((pt, codec)) = rtpmaps.iter().find_map(|(pt, codec)| Some((pt.parse().ok()?, g711(codec)?))) {
            return Some((pt, codec, control.into()));
        }
    }
    None
}

/// A camera speaker accepting mono PCM at 8 kHz, packetized as G.711 RTP.
/// One caller owns this sink; closing always sends TEARDOWN before dropping TCP.
pub struct RtspTalk {
    client: Client,
    aggregate: String,
    channel: u8,
    pt: u8,
    codec: G711,
    seq: u16,
    timestamp: u32,
    ssrc: u32,
    last_keepalive: tokio::time::Instant,
}

impl RtspTalk {
    pub async fn supported(uri: &str, username: &str, password: &str) -> Result<bool, DriverError> {
        Self::supported_with(uri, username, password, None).await
    }

    /// [`Self::supported`] on an `rtsps://` link too, its certificate
    /// checked with `tls_pin` (ADR 0055).
    pub async fn supported_with(
        uri: &str,
        username: &str,
        password: &str,
        tls_pin: Option<&Arc<camstead_rtsps::Pin>>,
    ) -> Result<bool, DriverError> {
        let uri = Url::parse(uri).map_err(|_| invalid())?;
        let mut client = Client::connect(&uri, username, password, tls_pin).await?;
        let description = client
            .request(
                "DESCRIBE",
                uri.as_str(),
                &[("Accept", "application/sdp".into()), ("Require", REQUIRE.into())],
            )
            .await?;
        Ok(track(std::str::from_utf8(&description.body).map_err(|_| invalid())?).is_some())
    }

    pub async fn open(uri: &str, username: &str, password: &str) -> Result<Self, DriverError> {
        Self::open_with(uri, username, password, None).await
    }

    /// [`Self::open`] on an `rtsps://` link too, its certificate checked
    /// with `tls_pin` (ADR 0055).
    pub async fn open_with(
        uri: &str,
        username: &str,
        password: &str,
        tls_pin: Option<&Arc<camstead_rtsps::Pin>>,
    ) -> Result<Self, DriverError> {
        let uri = Url::parse(uri).map_err(|_| invalid())?;
        let mut client = Client::connect(&uri, username, password, tls_pin).await?;
        let description = client
            .request(
                "DESCRIBE",
                uri.as_str(),
                &[("Accept", "application/sdp".into()), ("Require", REQUIRE.into())],
            )
            .await?;
        let sdp = std::str::from_utf8(&description.body).map_err(|_| invalid())?;
        let (pt, codec, control) = track(sdp).ok_or_else(|| DriverError::Unsupported("no G.711 talk backchannel".into()))?;
        let base = description
            .headers
            .get("content-base")
            .cloned()
            .unwrap_or_else(|| format!("{}/", uri.as_str().trim_end_matches('/')));
        let track = Url::parse(&base).map_err(|_| invalid())?.join(&control).map_err(|_| invalid())?;
        let setup = client
            .request(
                "SETUP",
                track.as_str(),
                &[("Transport", "RTP/AVP/TCP;unicast;interleaved=0-1".into())],
            )
            .await?;
        client.session = Some(
            setup
                .headers
                .get("session")
                .ok_or_else(invalid)?
                .split(';')
                .next()
                .ok_or_else(invalid)?
                .to_string(),
        );
        let channel = setup
            .headers
            .get("transport")
            .and_then(|v| v.split("interleaved=").nth(1))
            .and_then(|v| v.split('-').next())
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        if let Err(error) = client.request("PLAY", uri.as_str(), &[("Require", REQUIRE.into())]).await {
            let _ = client.request("TEARDOWN", uri.as_str(), &[]).await;
            return Err(error);
        }
        Ok(Self {
            client,
            aggregate: uri.to_string(),
            channel,
            pt,
            codec,
            seq: rand::random(),
            timestamp: rand::random(),
            ssrc: rand::random(),
            last_keepalive: tokio::time::Instant::now(),
        })
    }
}

#[async_trait]
impl TalkSink for RtspTalk {
    fn sample_rate(&self) -> u32 {
        8000
    }

    async fn send_pcm(&mut self, samples: &[i16]) -> Result<(), DriverError> {
        if samples.len() > 960 {
            return Err(invalid());
        }
        if self.last_keepalive.elapsed() > Duration::from_secs(15) {
            self.client.request("GET_PARAMETER", &self.aggregate, &[]).await?;
            self.last_keepalive = tokio::time::Instant::now();
        }
        let mut packet = Vec::with_capacity(16 + samples.len());
        packet.extend_from_slice(&[b'$', self.channel]);
        packet.extend_from_slice(&((12 + samples.len()) as u16).to_be_bytes());
        packet.extend_from_slice(&[0x80, self.pt]);
        packet.extend_from_slice(&self.seq.to_be_bytes());
        packet.extend_from_slice(&self.timestamp.to_be_bytes());
        packet.extend_from_slice(&self.ssrc.to_be_bytes());
        packet.extend(samples.iter().map(|v| match self.codec {
            G711::MuLaw => mulaw(*v),
            G711::ALaw => alaw(*v),
        }));
        tokio::time::timeout(Duration::from_millis(500), async {
            self.client.io.write_all(&packet).await?;
            self.client.io.flush().await
        })
        .await
        .map_err(|_| failed())?
        .map_err(|_| failed())?;
        self.seq = self.seq.wrapping_add(1);
        self.timestamp = self.timestamp.wrapping_add(samples.len() as u32);
        Ok(())
    }

    async fn close(&mut self) {
        let _ = self.client.request("TEARDOWN", &self.aggregate, &[]).await;
        let _ = self.client.io.shutdown().await;
    }
}

fn mulaw(pcm: i16) -> u8 {
    let sign = if pcm < 0 { 0x7f } else { 0xff };
    let value = i32::from(pcm).abs().min(32635) as u32 + 132;
    let exponent = (31 - value.leading_zeros()).saturating_sub(7).min(7);
    let mantissa = (value >> (exponent + 3)) & 15;
    ((exponent << 4) as u8 | mantissa as u8) ^ sign
}

fn alaw(pcm: i16) -> u8 {
    let sign = if pcm < 0 { 0x55 } else { 0xd5 };
    let value = if pcm < 0 { -i32::from(pcm) - 1 } else { i32::from(pcm) } as u32;
    let segment = (31 - value.max(1).leading_zeros()).saturating_sub(7).min(7);
    let mantissa = if segment == 0 { value >> 4 } else { value >> (segment + 3) } & 15;
    ((segment << 4) as u8 | mantissa as u8) ^ sign
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selects_only_a_backchannel_audio_track() {
        let sdp = "v=0\r\nm=video 0 RTP/AVP 96\r\na=recvonly\r\na=control:v\r\nm=audio 0 RTP/AVP 97\r\na=rtpmap:97 MPEG4-GENERIC/16000\r\na=recvonly\r\na=control:a\r\nm=audio 0 RTP/AVP 0\r\na=rtpmap:0 PCMU/8000\r\na=sendonly\r\na=control:back\r\n";
        assert_eq!(track(sdp), Some((0, G711::MuLaw, "back".into())));
        assert_eq!(track(&sdp.replace("a=sendonly", "a=recvonly")), None);
    }
    /// Static payload types without an rtpmap (RFC 3551: 0 is PCMU, 8 is
    /// PCMA), and a backchannel whose first format isn't G.711 (ADR 0050).
    #[test]
    fn finds_g711_by_static_payload_type_and_in_the_m_lines_order() {
        let back = |m: &str, extra: &str| {
            format!(
                "v=0\r\nm=video 0 RTP/AVP 96\r\na=recvonly\r\na=control:v\r\nm=audio 0 RTP/AVP {m}\r\n{extra}a=sendonly\r\na=control:back\r\n"
            )
        };
        assert_eq!(track(&back("8", "")), Some((8, G711::ALaw, "back".into())));
        assert_eq!(track(&back("0", "")), Some((0, G711::MuLaw, "back".into())));
        assert_eq!(
            track(&back("97 8 0", "a=rtpmap:97 G726-32/8000\r\n")),
            Some((8, G711::ALaw, "back".into())),
            "G.726 first: the first G.711 one"
        );
        assert_eq!(
            track(&back("98 0", "a=rtpmap:0 PCMU/8000\r\na=rtpmap:98 PCMA/8000\r\n")),
            Some((98, G711::ALaw, "back".into())),
            "the m-line's order, not the rtpmaps'"
        );
        assert_eq!(track(&back("97", "a=rtpmap:97 PCMU/16000\r\n")), None, "the speaker is 8 kHz");
        assert_eq!(track(&back("97", "a=rtpmap:97 MPEG4-GENERIC/16000\r\n")), None);
        assert_eq!(
            track(&back("96", "a=rtpmap:0 PCMU/8000\r\n")),
            Some((0, G711::MuLaw, "back".into())),
            "an rtpmap the m-line doesn't list, as before"
        );
    }

    #[test]
    fn parses_quoted_digest_qop_and_preserves_g711_silence() {
        let fields = digest_fields("Digest realm=\"camera\", nonce=\"abc\", qop=\"auth,auth-int\"");
        assert_eq!(fields["qop"], "auth,auth-int");
        assert_eq!((mulaw(0), alaw(0)), (0xff, 0xd5));
        assert_eq!((mulaw(32124), mulaw(-32124)), (0x80, 0x00));
    }

    /// ITU-T G.711 compression of every 16-bit value: the code chosen is the
    /// one whose interval holds it (its level ± half its step, within the
    /// 13/14-bit grid's own rounding), and every level compresses back to
    /// its own code. The levels are libavcodec's expansion (ffmpeg `-f alaw`
    /// / `-f mulaw` of the bytes 0–255, made by
    /// `docs/qa/2026-10-18-g711/make_fixtures.sh`). libavcodec's encoders
    /// aren't the reference here: they pick the nearest level, not the
    /// interval, and differ by a step next to segment edges.
    #[test]
    fn encodes_g711_by_its_intervals() {
        let levels = |fixture: &[u8]| -> Vec<i32> {
            fixture
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| i32::from(i16::from_le_bytes(*b)))
                .collect()
        };
        // (name, encoder, levels, two zeros, the grid's step in 16-bit units:
        // A-law is 13-bit, µ-law 14-bit)
        for (name, encode, levels, two_zeros, grid) in [
            (
                "A-law",
                alaw as fn(i16) -> u8,
                levels(include_bytes!("../tests/fixtures/g711/alaw_codes.s16le")),
                false,
                8,
            ),
            (
                "µ-law",
                mulaw as fn(i16) -> u8,
                levels(include_bytes!("../tests/fixtures/g711/ulaw_codes.s16le")),
                true,
                4,
            ),
        ] {
            let top = levels.iter().map(|l| l.abs()).max().unwrap();
            for x in i16::MIN..=i16::MAX {
                let code = encode(x);
                let level = levels[usize::from(code)];
                // The step: to the code next to it in the same segment.
                let step = (levels[usize::from(code ^ 1)] - level).abs();
                let error = (i32::from(x) - level).abs();
                let clipped = i32::from(x).abs() > top;
                assert!(
                    clipped || error <= step / 2 + grid,
                    "{name}: {x} → {code:#04x} ({level}, step {step})"
                );
                assert!(!clipped || level.abs() == top, "{name}: {x} clips to the top level");
            }
            for code in 0..=255u8 {
                let back = encode(levels[usize::from(code)] as i16);
                // µ-law has two zeros (0x7f and 0xff); 0 compresses to 0xff.
                let zero = two_zeros && levels[usize::from(code)] == 0;
                assert!(back == code || zero && back == 0xff, "{name}: level of {code:#04x} → {back:#04x}");
            }
        }
    }

    /// One request from the fake camera's side: its first line and headers.
    async fn read_request(io: &mut BufStream<TcpStream>) -> Option<(String, BTreeMap<String, String>)> {
        let mut first = String::new();
        if io.read_line(&mut first).await.ok()? == 0 {
            return None;
        }
        let mut headers = BTreeMap::new();
        loop {
            let mut line = String::new();
            io.read_line(&mut line).await.ok()?;
            if line == "\r\n" {
                break;
            }
            let (k, v) = line.trim_end().split_once(':')?;
            headers.insert(k.to_ascii_lowercase(), v.trim().to_string());
        }
        Some((first.trim_end().to_string(), headers))
    }

    /// A camera with an ONVIF backchannel (PCMA, static payload type 8 and
    /// no rtpmap) and a Digest login: talk opens, the PCM arrives as
    /// G.711 RTP on the interleaved channel the camera chose, and closing
    /// sends TEARDOWN.
    #[tokio::test]
    async fn talks_to_an_onvif_backchannel() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let camera = tokio::spawn(async move {
            let mut seen = Vec::new();
            let mut packets: Vec<Vec<u8>> = Vec::new();
            for _ in 0..2 {
                let (tcp, _) = listener.accept().await.unwrap();
                let mut io = BufStream::new(tcp);
                loop {
                    if io.fill_buf().await.unwrap().first() == Some(&b'$') {
                        let mut h = [0u8; 4];
                        io.read_exact(&mut h).await.unwrap();
                        assert_eq!(h[1], 2, "the channel the camera chose");
                        let mut p = vec![0; usize::from(u16::from_be_bytes([h[2], h[3]]))];
                        io.read_exact(&mut p).await.unwrap();
                        packets.push(p);
                        continue;
                    }
                    let Some((line, headers)) = read_request(&mut io).await else {
                        break;
                    };
                    let method = line.split(' ').next().unwrap().to_string();
                    let cseq = headers["cseq"].clone();
                    let reply = match method.as_str() {
                        "DESCRIBE" if !headers.contains_key("authorization") => {
                            "401 Unauthorized\r\nWWW-Authenticate: Digest realm=\"cam\", nonce=\"n1\"\r\n".to_string()
                        }
                        "DESCRIBE" => {
                            assert_eq!(headers["require"], REQUIRE);
                            assert!(headers["authorization"].contains("username=\"admin\""));
                            let sdp = "v=0\r\nm=video 0 RTP/AVP 96\r\na=rtpmap:96 H264/90000\r\na=recvonly\r\na=control:track1\r\nm=audio 0 RTP/AVP 8\r\na=sendonly\r\na=control:track3\r\n";
                            format!(
                                "200 OK\r\nContent-Base: rtsp://127.0.0.1:{port}/onvif1/\r\nContent-Type: application/sdp\r\nContent-Length: {}\r\n\r\n{sdp}",
                                sdp.len()
                            )
                        }
                        "SETUP" => {
                            assert_eq!(line.split(' ').nth(1).unwrap(), format!("rtsp://127.0.0.1:{port}/onvif1/track3"));
                            "200 OK\r\nSession: 4321;timeout=60\r\nTransport: RTP/AVP/TCP;unicast;interleaved=2-3\r\n".into()
                        }
                        "PLAY" | "TEARDOWN" => {
                            assert_eq!(headers["session"], "4321");
                            "200 OK\r\n".into()
                        }
                        _ => "405 Method Not Allowed\r\n".into(),
                    };
                    seen.push(method.clone());
                    let reply = if reply.contains("\r\n\r\n") {
                        reply
                    } else {
                        format!("{reply}\r\n")
                    };
                    let reply = reply.replacen("\r\n", &format!("\r\nCSeq: {cseq}\r\n"), 1);
                    io.write_all(format!("RTSP/1.0 {reply}").as_bytes()).await.unwrap();
                    io.flush().await.unwrap();
                    if method == "TEARDOWN" {
                        break;
                    }
                }
            }
            (seen, packets)
        });
        let uri = format!("rtsp://127.0.0.1:{port}/onvif1");
        assert!(RtspTalk::supported(&uri, "admin", "pw").await.unwrap());
        let mut talk = RtspTalk::open(&uri, "admin", "pw").await.unwrap();
        assert_eq!((talk.pt, talk.codec, talk.channel), (8, G711::ALaw, 2));
        let tone: Vec<i16> = (0..160)
            .map(|n| ((n as f64 / 8.0 * std::f64::consts::TAU).sin() * 8000.0) as i16)
            .collect();
        talk.send_pcm(&tone).await.unwrap();
        talk.send_pcm(&tone).await.unwrap();
        talk.close().await;
        let (seen, packets) = camera.await.unwrap();
        assert_eq!(seen, ["DESCRIBE", "DESCRIBE", "DESCRIBE", "DESCRIBE", "SETUP", "PLAY", "TEARDOWN"]);
        assert_eq!(packets.len(), 2);
        for (i, p) in packets.iter().enumerate() {
            assert_eq!((p[0], p[1]), (0x80, 8), "RTP v2, payload type 8");
            assert_eq!(p.len(), 12 + 160);
            assert_eq!(&p[12..], &tone.iter().map(|v| alaw(*v)).collect::<Vec<_>>()[..], "packet {i}");
        }
        let seq = |p: &[u8]| u16::from_be_bytes([p[2], p[3]]);
        let ts = |p: &[u8]| u32::from_be_bytes([p[4], p[5], p[6], p[7]]);
        assert_eq!(seq(&packets[1]), seq(&packets[0]).wrapping_add(1));
        assert_eq!(ts(&packets[1]), ts(&packets[0]).wrapping_add(160));
    }
}
