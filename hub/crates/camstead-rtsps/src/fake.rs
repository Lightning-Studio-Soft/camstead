//! A fake RTSPS camera for tests (feature `fake`): TLS with a self-signed
//! certificate it can change, Digest logins checked as strictly as
//! mediamtx does (the `uri` must be the request's), interleaved TCP only,
//! and 10 frames a second of H.264 or H.265 test pictures (real parameter
//! sets, placeholder slices: nothing here decodes them), or a real H.264
//! stream it's given (`Options::h264`: a test pattern a decoder reads). It
//! can serve plain RTSP too, to compare.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use md5::Md5;
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use sha2::Digest as _;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;

use crate::digest::Authorization;
use crate::framing::{Framer, Message, Unit};

const REALM: &str = "fake-rtsps";

/// A stream the camera serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    H264,
    H265,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub username: String,
    pub password: String,
    /// Paths (`/stream0`) and what each sends.
    pub streams: Vec<(String, Codec)>,
    /// An AAC track in the SDP too (nothing is sent on it), so retina needs
    /// `RTP-Info` to match both tracks.
    pub audio: bool,
    /// Plain RTSP instead of TLS.
    pub plain: bool,
    /// The session timeout the camera announces (retina's keepalives come
    /// at about half of it).
    pub session_timeout: u32,
    /// An ONVIF back-channel (a `sendonly` PCMU track) for a DESCRIBE that
    /// asks for it (`Require: www.onvif.org/ver20/backchannel`).
    pub backchannel: bool,
    /// The H.264 streams send these access units (each its NAL units,
    /// parameter sets first on a keyframe) in a loop instead of
    /// placeholders, with the first SPS and PPS in the SDP: a real stream,
    /// such as ffmpeg's testsrc2 ([`access_units`]).
    pub h264: Option<Arc<[Vec<Vec<u8>>]>>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            username: "admin".into(),
            password: "Fake-rtsps-1".into(),
            streams: vec![("/stream0".into(), Codec::H264), ("/stream1".into(), Codec::H265)],
            audio: true,
            plain: false,
            session_timeout: 60,
            backchannel: false,
            h264: None,
        }
    }
}

/// What the camera saw.
#[derive(Debug, Default, Clone)]
pub struct Seen {
    /// Every request line, in order.
    pub requests: Vec<String>,
    pub describes: u32,
    /// Logins it refused (a Digest answer that didn't check out).
    pub refused: u32,
    /// `GET_PARAMETER` and `OPTIONS` while playing.
    pub keepalives: u32,
    pub teardowns: u32,
    pub plays: u32,
    /// TLS handshakes that finished.
    pub handshakes: u32,
    /// RTP packets that came on the back-channel (talk).
    pub talk_packets: u32,
}

struct Shared {
    options: Options,
    seen: Mutex<Seen>,
    tls: Mutex<(Arc<rustls::ServerConfig>, String)>,
    /// Bumped to drop every connection (the camera rebooting).
    generation: AtomicU64,
}

/// A running fake camera; stops when dropped.
pub struct FakeCamera {
    port: u16,
    shared: Arc<Shared>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for FakeCamera {
    fn drop(&mut self) {
        self.task.abort();
        self.shared.generation.fetch_add(1, Ordering::SeqCst);
    }
}

impl FakeCamera {
    pub async fn start(options: Options) -> Self {
        Self::start_on(options, 0).await
    }

    /// On a given port (0: any), as a camera starting again would be.
    pub async fn start_on(options: Options, port: u16) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", port)).await.expect("a port for the fake camera");
        let port = listener.local_addr().unwrap().port();
        let shared = Arc::new(Shared {
            options,
            seen: Mutex::new(Seen::default()),
            tls: Mutex::new(server_config()),
            generation: AtomicU64::new(0),
        });
        let s = Arc::clone(&shared);
        let task = tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let s = Arc::clone(&s);
                tokio::spawn(async move {
                    tcp.set_nodelay(true).ok();
                    if s.options.plain {
                        serve(tcp, s).await;
                        return;
                    }
                    let config = Arc::clone(&s.tls.lock().unwrap().0);
                    let Ok(tls) = tokio_rustls::TlsAcceptor::from(config).accept(tcp).await else {
                        return;
                    };
                    s.seen.lock().unwrap().handshakes += 1;
                    serve(tls, s).await;
                });
            }
        });
        Self { port, shared, task }
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// `rtsps://127.0.0.1:<port><path>` (`rtsp://` when plain).
    pub fn url(&self, path: &str) -> String {
        let scheme = if self.shared.options.plain { "rtsp" } else { "rtsps" };
        format!("{scheme}://127.0.0.1:{}{path}", self.port)
    }

    /// The SHA-256 of the certificate it shows now.
    pub fn fingerprint(&self) -> String {
        self.shared.tls.lock().unwrap().1.clone()
    }

    /// A new certificate (a reset camera, or someone else at its address),
    /// and every open connection dropped. Returns its fingerprint.
    pub fn change_certificate(&self) -> String {
        let next = server_config();
        let fp = next.1.clone();
        *self.shared.tls.lock().unwrap() = next;
        self.drop_connections();
        fp
    }

    /// Ends every open connection (a camera rebooting).
    pub fn drop_connections(&self) {
        self.shared.generation.fetch_add(1, Ordering::SeqCst);
    }

    pub fn seen(&self) -> Seen {
        self.shared.seen.lock().unwrap().clone()
    }
}

fn server_config() -> (Arc<rustls::ServerConfig>, String) {
    let ck = rcgen::generate_simple_self_signed(vec!["localhost".to_string(), "127.0.0.1".to_string()]).expect("a certificate");
    let der = ck.cert.der().clone();
    let fp = crate::pin::fingerprint(der.as_ref());
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(ck.signing_key.serialize_der()));
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .expect("TLS versions")
        .with_no_client_auth()
        .with_single_cert(vec![der], key)
        .expect("the certificate");
    (Arc::new(config), fp)
}

fn md5(s: &str) -> String {
    hex::encode(Md5::digest(s.as_bytes()))
}

struct Session {
    /// The path's codec, once DESCRIBEd.
    codec: Option<Codec>,
    /// SETUP channels by track.
    channels: HashMap<u8, u8>,
    playing: bool,
    nonce: String,
}

async fn serve<S>(stream: S, s: Arc<Shared>)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let generation = s.generation.load(Ordering::SeqCst);
    let (mut read, write) = tokio::io::split(stream);
    let write = Arc::new(tokio::sync::Mutex::new(write));
    let mut framer = Framer::default();
    let mut buf = vec![0u8; 16 * 1024];
    let mut session = Session {
        codec: None,
        channels: HashMap::new(),
        playing: false,
        nonce: format!("{:016x}", rand_u64()),
    };
    let mut sender: Option<tokio::task::JoinHandle<()>> = None;
    let mut watch = tokio::time::interval(Duration::from_millis(50));
    let mut first_read = true;
    loop {
        let n = tokio::select! {
            r = read.read(&mut buf) => match r { Ok(0) | Err(_) => break, Ok(n) => n },
            _ = watch.tick() => {
                if s.generation.load(Ordering::SeqCst) != generation { break }
                continue;
            }
        };
        // A TLS hello to a plain camera: it closes, as a real one would.
        if std::mem::take(&mut first_read) && !buf[0].is_ascii_alphabetic() {
            break;
        }
        framer.push(&buf[..n]);
        while let Ok(Some(unit)) = framer.next() {
            let m = match unit {
                Unit::Message(m) => m,
                Unit::Data(d) => {
                    if session.channels.get(&2) == d.get(1) {
                        s.seen.lock().unwrap().talk_packets += 1;
                    }
                    continue;
                }
            };
            let reply = answer(&s, &mut session, &m);
            {
                let mut w = write.lock().await;
                if w.write_all(&reply.encode()).await.is_err() {
                    break;
                }
            }
            // Video only where it was set up (a talk session has none).
            if session.playing && sender.is_none() && session.channels.contains_key(&0) {
                sender = Some(tokio::spawn(send_frames(
                    Arc::clone(&write),
                    session.codec.unwrap_or(Codec::H264),
                    session.channels.get(&0).copied().unwrap_or(0),
                    s.options.h264.clone(),
                )));
            }
            if !session.playing
                && let Some(t) = sender.take()
            {
                t.abort();
            }
        }
    }
    if let Some(t) = sender {
        t.abort();
    }
    let mut w = write.lock().await;
    let _ = w.shutdown().await;
}

fn rand_u64() -> u64 {
    let mut b = [0u8; 8];
    let _ = rustls::crypto::aws_lc_rs::default_provider().secure_random.fill(&mut b);
    u64::from_le_bytes(b)
}

fn reply(cseq: &str, status: &str) -> Message {
    Message {
        start: format!("RTSP/1.0 {status}"),
        headers: vec![("CSeq".into(), cseq.into())],
        body: bytes::Bytes::new(),
    }
}

fn answer(s: &Shared, session: &mut Session, m: &Message) -> Message {
    let cseq = m.header("CSeq").unwrap_or("0").to_string();
    let method = m.method().unwrap_or_default().to_string();
    let uri = m.uri().unwrap_or_default().to_string();
    s.seen.lock().unwrap().requests.push(m.start.clone());
    if method == "OPTIONS" || method == "GET_PARAMETER" || method == "SET_PARAMETER" {
        if session.playing {
            s.seen.lock().unwrap().keepalives += 1;
        }
        let mut r = reply(&cseq, "200 OK");
        r.headers
            .push(("Public".into(), "OPTIONS, DESCRIBE, SETUP, PLAY, TEARDOWN, GET_PARAMETER".into()));
        return r;
    }
    // Every other request carries the login, checked as mediamtx does.
    let ok = m.header("Authorization").and_then(Authorization::parse).is_some_and(|a| {
        a.get("username") == Some(s.options.username.as_str())
            && a.get("nonce") == Some(session.nonce.as_str())
            && a.get("uri") == Some(uri.as_str())
            && a.get("response")
                == Some(
                    md5(&format!(
                        "{}:{}:{}",
                        md5(&format!("{}:{REALM}:{}", s.options.username, s.options.password)),
                        session.nonce,
                        md5(&format!("{method}:{uri}"))
                    ))
                    .as_str(),
                )
    });
    if !ok {
        if m.header("Authorization").is_some() {
            s.seen.lock().unwrap().refused += 1;
        }
        let mut r = reply(&cseq, "401 Unauthorized");
        r.headers.push((
            "WWW-Authenticate".into(),
            format!("Digest realm=\"{REALM}\", nonce=\"{}\"", session.nonce),
        ));
        return r;
    }
    let path_of = |u: &str| {
        let after = u.split_once("://").map_or(u, |(_, r)| r);
        after.find('/').map_or("/".to_string(), |i| after[i..].to_string())
    };
    match method.as_str() {
        "DESCRIBE" => {
            s.seen.lock().unwrap().describes += 1;
            let path = path_of(&uri);
            let Some((_, codec)) = s.options.streams.iter().find(|(p, _)| *p == path) else {
                return reply(&cseq, "404 Not Found");
            };
            session.codec = Some(*codec);
            let mut sdp = sdp(*codec, s.options.audio, s.options.h264.as_deref());
            if s.options.backchannel && m.header("Require").is_some_and(|r| r.contains("backchannel")) {
                sdp.push_str("m=audio 0 RTP/AVP 0\r\na=rtpmap:0 PCMU/8000\r\na=sendonly\r\na=control:trackID=2\r\n");
            }
            let mut r = reply(&cseq, "200 OK");
            r.headers.push(("Content-Base".into(), format!("{uri}/")));
            r.headers.push(("Content-Type".into(), "application/sdp".into()));
            r.headers.push(("Content-Length".into(), sdp.len().to_string()));
            r.body = bytes::Bytes::from(sdp);
            r
        }
        "SETUP" => {
            let transport = m.header("Transport").unwrap_or_default().to_string();
            let Some(interleaved) = transport.split(';').find_map(|p| p.strip_prefix("interleaved=")) else {
                return reply(&cseq, "461 Unsupported Transport");
            };
            let first: u8 = interleaved.split('-').next().and_then(|c| c.parse().ok()).unwrap_or(0);
            let track = if uri.ends_with("trackID=2") {
                2
            } else if uri.ends_with("trackID=1") {
                1
            } else {
                0
            };
            session.channels.insert(track, first);
            let mut r = reply(&cseq, "200 OK");
            r.headers.push(("Transport".into(), transport));
            r.headers
                .push(("Session".into(), format!("12345678;timeout={}", s.options.session_timeout)));
            r
        }
        "PLAY" => {
            s.seen.lock().unwrap().plays += 1;
            session.playing = true;
            let base = uri.trim_end_matches('/');
            let mut info = format!("url={base}/trackID=0;seq=1;rtptime=0");
            if session.channels.contains_key(&1) {
                info.push_str(&format!(",url={base}/trackID=1;seq=1;rtptime=0"));
            }
            let mut r = reply(&cseq, "200 OK");
            r.headers.push(("Session".into(), "12345678".into()));
            r.headers.push(("RTP-Info".into(), info));
            r
        }
        "TEARDOWN" => {
            s.seen.lock().unwrap().teardowns += 1;
            session.playing = false;
            reply(&cseq, "200 OK")
        }
        _ => reply(&cseq, "405 Method Not Allowed"),
    }
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

/// A 640×360 H.264 High SPS and a PPS (x264).
const H264_SPS: &str = "67640016acd940a02ff97011000003000100000300140f162d96";
const H264_PPS: &str = "68ce3c80";
/// libx265's 640×360, 10 fps parameter sets (`camstead-media`'s h265 tests).
const H265_VPS: &str = "40010c01ffff01600000030090000003000003003fba0240";
const H265_SPS: &str = "42010101600000030090000003000003003fa005020171f2e5ba4a4c2f0168080000030008000003005040";
const H265_PPS: &str = "4401c0718312";

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in data.chunks(3) {
        let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

fn sdp(codec: Codec, audio: bool, h264: Option<&[Vec<Vec<u8>>]>) -> String {
    // A real stream's own parameter sets, else the placeholders'.
    let set = |kind: u8, or: &str| {
        h264.and_then(|units| units.iter().flatten().find(|n| n.first().map(|b| b & 0x1f) == Some(kind)).cloned())
            .unwrap_or_else(|| hex(or))
    };
    let mut s = String::from("v=0\r\no=- 0 0 IN IP4 127.0.0.1\r\ns=Fake RTSPS camera\r\nc=IN IP4 0.0.0.0\r\nt=0 0\r\n");
    match codec {
        Codec::H264 => s.push_str(&format!(
            "m=video 0 RTP/AVP 96\r\na=rtpmap:96 H264/90000\r\na=fmtp:96 packetization-mode=1;sprop-parameter-sets={},{}\r\na=control:trackID=0\r\n",
            base64(&set(7, H264_SPS)),
            base64(&set(8, H264_PPS))
        )),
        Codec::H265 => s.push_str(&format!(
            "m=video 0 RTP/AVP 96\r\na=rtpmap:96 H265/90000\r\na=fmtp:96 sprop-vps={};sprop-sps={};sprop-pps={}\r\na=control:trackID=0\r\n",
            base64(&hex(H265_VPS)),
            base64(&hex(H265_SPS)),
            base64(&hex(H265_PPS))
        )),
    }
    if audio {
        s.push_str("m=audio 0 RTP/AVP 97\r\na=rtpmap:97 MPEG4-GENERIC/16000/1\r\na=fmtp:97 streamtype=5;profile-level-id=1;mode=AAC-hbr;sizelength=13;indexlength=3;indexdeltalength=3;config=1408\r\na=control:trackID=1\r\n");
    }
    s
}

/// One access unit's NAL units: a keyframe every 10 frames.
fn access_unit(codec: Codec, frame: u64) -> Vec<Vec<u8>> {
    let key = frame.is_multiple_of(10);
    match (codec, key) {
        (Codec::H264, true) => vec![hex(H264_SPS), hex(H264_PPS), vec![0x65, 0x88, 0x84, 0x00, 0x33, 0xff]],
        (Codec::H264, false) => vec![vec![0x41, 0x9a, 0x02, (frame % 251) as u8]],
        (Codec::H265, true) => vec![
            hex(H265_VPS),
            hex(H265_SPS),
            hex(H265_PPS),
            vec![19 << 1, 1, 0xaf, 0x08, 0x40, 0x33],
        ],
        (Codec::H265, false) => vec![vec![1 << 1, 1, 0xd0, (frame % 251) as u8]],
    }
}

/// The access units of an Annex B H.264 stream, each its NAL units:
/// parameter sets and SEI go with the picture after them. For
/// [`Options::h264`].
pub fn access_units(annexb: &[u8]) -> Vec<Vec<Vec<u8>>> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= annexb.len() {
        if annexb[i..i + 3] == [0, 0, 1] {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut units = Vec::new();
    let mut cur = Vec::new();
    for (k, &s) in starts.iter().enumerate() {
        let mut end = starts.get(k + 1).map_or(annexb.len(), |&n| n - 3);
        // A 4-byte start code leaves a zero on the NAL before it.
        while end > s && annexb[end - 1] == 0 && k + 1 < starts.len() {
            end -= 1;
        }
        let nal = annexb[s..end].to_vec();
        let picture = matches!(nal.first().map(|b| b & 0x1f), Some(1 | 5));
        cur.push(nal);
        if picture {
            units.push(std::mem::take(&mut cur));
        }
    }
    units
}

async fn send_frames<W>(write: Arc<tokio::sync::Mutex<W>>, codec: Codec, channel: u8, h264: Option<Arc<[Vec<Vec<u8>>]>>)
where
    W: AsyncWrite + Unpin,
{
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    let mut seq: u16 = 1;
    for frame in 0u64.. {
        tick.tick().await;
        let nals = match &h264 {
            Some(units) if codec == Codec::H264 && !units.is_empty() => {
                // u64 → usize: the remainder is below the length.
                units[(frame % units.len() as u64) as usize].clone()
            }
            _ => access_unit(codec, frame),
        };
        let mut out = Vec::new();
        let last = nals.len() - 1;
        for (i, nal) in nals.iter().enumerate() {
            let mut rtp = Vec::with_capacity(12 + nal.len());
            rtp.push(0x80);
            rtp.push(96 | if i == last { 0x80 } else { 0 });
            rtp.extend_from_slice(&seq.to_be_bytes());
            rtp.extend_from_slice(&((frame * 9000) as u32).to_be_bytes());
            rtp.extend_from_slice(&0x1234_5678u32.to_be_bytes());
            rtp.extend_from_slice(nal);
            seq = seq.wrapping_add(1);
            out.push(b'$');
            out.push(channel);
            out.extend_from_slice(&(rtp.len() as u16).to_be_bytes());
            out.extend_from_slice(&rtp);
        }
        let mut w = write.lock().await;
        if w.write_all(&out).await.is_err() || w.flush().await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_as_rfc_4648_says() {
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }
}
