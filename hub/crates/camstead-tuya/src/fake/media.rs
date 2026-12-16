//! The fake's media server: RTSP over TLS as Tuya's media servers speak it
//! to a client with an allocated link (`rtsps://echo:<password>@…/v1/proxy/
//! echo/<device>/<token>?signInfo=…`), with a certificate from the fake's
//! own authority (`camstead_cloudkeys::testing::Authority`: the tests and
//! the QA hub trust it as they'd trust the web's roots), a Digest login
//! (`echo` and the link's password, RFC 2617 without `qop`, as many RTSP
//! servers ask), interleaved TCP, and a looped test pattern: ffmpeg's
//! testsrc2 H.264 (`camstead_cloudkeys::testing`) and a 1 kHz tone as
//! G.711 A-law at 8 kHz, 20 ms a packet. A link is played once, within
//! its wait; another, a lapsed one or a wrong login is refused.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use bytes::Bytes;
use md5::{Digest, Md5};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;

use camstead_cloudkeys::VideoCodec;
use camstead_cloudkeys::feed::{nal_type, nals};

/// The pattern's frame rate (`camstead_cloudkeys::testing::FPS`).
const FPS: u64 = camstead_cloudkeys::testing::FPS as u64;
const MTU: usize = 1200;
const REALM: &str = "tuya-fake";
/// G.711 at 8 kHz, 20 ms a packet.
const TONE_RATE: u32 = 8000;
const TONE_MS: u32 = 20;

/// What the media server saw.
#[derive(Debug, Default, Clone)]
pub struct MediaStats {
    /// Sessions playing now.
    pub playing: u32,
    pub plays: u32,
    /// Connections for a link the cloud never gave (or already played).
    pub refused: u32,
    /// Wrong logins.
    pub digest_refused: u32,
    /// Links that waited past their time.
    pub lapsed: u32,
    pub teardowns: u32,
    pub frames_sent: u64,
    pub audio_frames_sent: u64,
}

struct Allowed {
    device: String,
    password: String,
    sign: String,
    at: Instant,
}

pub(crate) struct Media {
    links: Mutex<HashMap<String, Allowed>>,
    pub stats: Mutex<MediaStats>,
    /// Bumped to drop every session (the cloud down).
    generation: AtomicU64,
    wait: Duration,
    access_units: Vec<Bytes>,
    sps: Vec<u8>,
    pps: Vec<u8>,
}

impl Media {
    pub fn new(wait: Duration) -> Self {
        let access_units = camstead_cloudkeys::testing::pattern(VideoCodec::H264);
        let first = nals(&access_units[0]);
        let sps = first.iter().find(|n| nal_type(VideoCodec::H264, n) == 7).expect("an SPS").to_vec();
        let pps = first.iter().find(|n| nal_type(VideoCodec::H264, n) == 8).expect("a PPS").to_vec();
        Self {
            links: Mutex::new(HashMap::new()),
            stats: Mutex::new(MediaStats::default()),
            generation: AtomicU64::new(0),
            wait,
            access_units,
            sps,
            pps,
        }
    }

    /// A link the cloud just gave: its token in the path, its login and
    /// its signed query.
    pub fn allow(&self, token: &str, device: &str, password: &str, sign: &str) {
        self.links.lock().unwrap().insert(
            token.to_string(),
            Allowed {
                device: device.to_string(),
                password: password.to_string(),
                sign: percent_encoding::percent_decode_str(sign).decode_utf8_lossy().into_owned(),
                at: Instant::now(),
            },
        );
    }

    pub fn drop_all(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    fn stat(&self, f: impl FnOnce(&mut MediaStats)) {
        f(&mut self.stats.lock().unwrap());
    }
}

/// Serves RTSPS on `listener` until the task is dropped.
pub(crate) async fn serve(listener: TcpListener, authority: Arc<rustls::ServerConfig>, media: Arc<Media>) {
    while let Ok((tcp, _)) = listener.accept().await {
        let media = Arc::clone(&media);
        let config = Arc::clone(&authority);
        tokio::spawn(async move {
            tcp.set_nodelay(true).ok();
            let Ok(tls) = tokio_rustls::TlsAcceptor::from(config).accept(tcp).await else {
                return;
            };
            session(tls, media).await;
        });
    }
}

/// One RTSP request.
struct Request {
    method: String,
    uri: String,
    cseq: String,
    headers: Vec<(String, String)>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// Takes one request off the front of `buf` (interleaved data the client
/// sends, its RTCP, is skipped).
fn take_request(buf: &mut Vec<u8>) -> Option<Request> {
    loop {
        if buf.first() == Some(&b'$') {
            if buf.len() < 4 {
                return None;
            }
            let len = usize::from(u16::from_be_bytes([buf[2], buf[3]]));
            if buf.len() < 4 + len {
                return None;
            }
            buf.drain(..4 + len);
            continue;
        }
        let end = buf.windows(4).position(|w| w == b"\r\n\r\n")?;
        let head = String::from_utf8_lossy(&buf[..end]).to_string();
        let mut lines = head.split("\r\n");
        let first = lines.next()?.to_string();
        let headers: Vec<(String, String)> = lines
            .filter_map(|l| l.split_once(':').map(|(k, v)| (k.trim().to_string(), v.trim().to_string())))
            .collect();
        let body = headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
            .and_then(|(_, v)| v.parse::<usize>().ok())
            .unwrap_or(0);
        if buf.len() < end + 4 + body {
            return None;
        }
        buf.drain(..end + 4 + body);
        let mut parts = first.split(' ');
        let method = parts.next().unwrap_or_default().to_string();
        let uri = parts.next().unwrap_or_default().to_string();
        let cseq = headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("cseq"))
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        return Some(Request {
            method,
            uri,
            cseq,
            headers,
        });
    }
}

fn reply(status: &str, cseq: &str, headers: &[(&str, String)], body: &str) -> Vec<u8> {
    let mut out = format!("RTSP/1.0 {status}\r\nCSeq: {cseq}\r\n");
    for (k, v) in headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    if !body.is_empty() {
        out.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    out.push_str("\r\n");
    out.push_str(body);
    out.into_bytes()
}

/// The link's token (the path's last part), its `signInfo`, and the URI
/// without its query.
fn link_of(uri: &str) -> (Option<String>, Option<String>, String) {
    let Ok(url) = url::Url::parse(uri) else {
        return (None, None, uri.to_string());
    };
    let token = url.path_segments().and_then(|mut s| s.next_back()).map(str::to_string);
    let sign = url.query_pairs().find(|(k, _)| k == "signInfo").map(|(_, v)| v.to_string());
    let mut base = url.clone();
    base.set_query(None);
    (token, sign, base.to_string())
}

fn md5_hex(s: &str) -> String {
    hex::encode(Md5::digest(s.as_bytes()))
}

/// Whether `header` (`Digest …`) answers `nonce` for `password`.
fn digest_ok(header: &str, method: &str, nonce: &str, password: &str) -> bool {
    let Some(rest) = header.strip_prefix("Digest ") else {
        return false;
    };
    let mut params: HashMap<String, String> = HashMap::new();
    for part in rest.split(',') {
        if let Some((k, v)) = part.trim().split_once('=') {
            params.insert(k.trim().to_ascii_lowercase(), v.trim().trim_matches('"').to_string());
        }
    }
    let get = |k: &str| params.get(k).map(String::as_str).unwrap_or_default();
    if get("username") != "echo" || get("nonce") != nonce || get("realm") != REALM {
        return false;
    }
    let ha1 = md5_hex(&format!("echo:{REALM}:{password}"));
    let ha2 = md5_hex(&format!("{method}:{}", get("uri")));
    get("response") == md5_hex(&format!("{ha1}:{nonce}:{ha2}"))
}

async fn session<S>(stream: S, media: Arc<Media>)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let generation = media.generation.load(Ordering::SeqCst);
    let (mut read, write) = tokio::io::split(stream);
    let write = Arc::new(tokio::sync::Mutex::new(write));
    let mut buf = Vec::new();
    let mut chunk = vec![0u8; 16 * 1024];
    let mut link: Option<(String, String)> = None;
    let mut authed = false;
    let nonce = hex::encode(rand::random::<[u8; 12]>());
    let mut base = String::new();
    let mut channels: Vec<(u8, u8)> = Vec::new();
    let mut sender: Option<tokio::task::JoinHandle<()>> = None;
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    loop {
        let n = tokio::select! {
            r = read.read(&mut chunk) => match r { Ok(0) | Err(_) => break, Ok(n) => n },
            _ = tick.tick() => {
                if media.generation.load(Ordering::SeqCst) != generation {
                    break;
                }
                continue;
            }
        };
        buf.extend_from_slice(&chunk[..n]);
        while let Some(req) = take_request(&mut buf) {
            if link.is_none() && req.method != "OPTIONS" {
                let (token, sign, b) = link_of(&req.uri);
                let allowed = token.and_then(|t| {
                    let links = media.links.lock().unwrap();
                    links
                        .get(&t)
                        .map(|a| (t.clone(), a.device.clone(), a.password.clone(), a.sign.clone(), a.at))
                });
                match allowed {
                    Some((t, device, password, want, at)) if sign.as_deref() == Some(want.as_str()) => {
                        if at.elapsed() > media.wait {
                            media.links.lock().unwrap().remove(&t);
                            media.stat(|s| s.lapsed += 1);
                            let _ = write.lock().await.write_all(&reply("404 Not Found", &req.cseq, &[], "")).await;
                            return;
                        }
                        let _ = device;
                        link = Some((t, password));
                        base = b.trim_end_matches('/').to_string();
                    }
                    _ => {
                        media.stat(|s| s.refused += 1);
                        let _ = write.lock().await.write_all(&reply("404 Not Found", &req.cseq, &[], "")).await;
                        return;
                    }
                }
            }
            if !authed
                && req.method != "OPTIONS"
                && let Some((token, password)) = &link
            {
                match req.header("Authorization") {
                    Some(h) if digest_ok(h, &req.method, &nonce, password) => {
                        authed = true;
                        // Played: the link is spent.
                        media.links.lock().unwrap().remove(token);
                    }
                    Some(_) => {
                        media.stat(|s| s.digest_refused += 1);
                        let _ = write.lock().await.write_all(&reply("401 Unauthorized", &req.cseq, &[], "")).await;
                        return;
                    }
                    None => {
                        let challenge = format!("Digest realm=\"{REALM}\", nonce=\"{nonce}\"");
                        let r = reply("401 Unauthorized", &req.cseq, &[("WWW-Authenticate", challenge)], "");
                        if write.lock().await.write_all(&r).await.is_err() {
                            return;
                        }
                        continue;
                    }
                }
            }
            let answer = match req.method.as_str() {
                "OPTIONS" => reply(
                    "200 OK",
                    &req.cseq,
                    &[("Public", "OPTIONS, DESCRIBE, SETUP, PLAY, GET_PARAMETER, TEARDOWN".into())],
                    "",
                ),
                "DESCRIBE" => {
                    let sdp = sdp(&media);
                    reply(
                        "200 OK",
                        &req.cseq,
                        &[("Content-Type", "application/sdp".into()), ("Content-Base", format!("{base}/"))],
                        &sdp,
                    )
                }
                "SETUP" => {
                    let track = if req.uri.contains("trackID=1") { 1 } else { 0 };
                    let interleaved = req
                        .header("Transport")
                        .and_then(|t| t.split(';').find_map(|p| p.trim().strip_prefix("interleaved=")))
                        .and_then(|p| p.split('-').next())
                        .and_then(|c| c.parse::<u8>().ok())
                        .unwrap_or(track * 2);
                    channels.retain(|(t, _)| *t != track);
                    channels.push((track, interleaved));
                    reply(
                        "200 OK",
                        &req.cseq,
                        &[
                            (
                                "Transport",
                                format!("RTP/AVP/TCP;unicast;interleaved={}-{}", interleaved, interleaved + 1),
                            ),
                            ("Session", "7a2b3c;timeout=60".into()),
                        ],
                        "",
                    )
                }
                "PLAY" => {
                    let mut info = vec![format!("url={base}/trackID=0;seq=1;rtptime=0")];
                    if channels.iter().any(|(t, _)| *t == 1) {
                        info.push(format!("url={base}/trackID=1;seq=1;rtptime=0"));
                    }
                    let r = reply(
                        "200 OK",
                        &req.cseq,
                        &[("Session", "7a2b3c".into()), ("RTP-Info", info.join(","))],
                        "",
                    );
                    if sender.is_none() {
                        media.stat(|s| {
                            s.plays += 1;
                            s.playing += 1;
                        });
                        let video = channels.iter().find(|(t, _)| *t == 0).map(|(_, c)| *c);
                        let audio = channels.iter().find(|(t, _)| *t == 1).map(|(_, c)| *c);
                        {
                            let mut w = write.lock().await;
                            let _ = w.write_all(&r).await;
                        }
                        sender = Some(tokio::spawn(send(Arc::clone(&write), Arc::clone(&media), video, audio)));
                        continue;
                    }
                    r
                }
                "GET_PARAMETER" | "SET_PARAMETER" => reply("200 OK", &req.cseq, &[("Session", "7a2b3c".into())], ""),
                "TEARDOWN" => {
                    media.stat(|s| s.teardowns += 1);
                    let _ = write.lock().await.write_all(&reply("200 OK", &req.cseq, &[], "")).await;
                    if let Some(t) = sender.take() {
                        t.abort();
                        media.stat(|s| s.playing = s.playing.saturating_sub(1));
                    }
                    return;
                }
                _ => reply("405 Method Not Allowed", &req.cseq, &[], ""),
            };
            if write.lock().await.write_all(&answer).await.is_err() {
                break;
            }
        }
    }
    if let Some(t) = sender.take() {
        t.abort();
        media.stat(|s| s.playing = s.playing.saturating_sub(1));
    }
}

fn sdp(m: &Media) -> String {
    let sprop = format!("{},{}", B64.encode(&m.sps), B64.encode(&m.pps));
    let profile = hex::encode(&m.sps[1..4]);
    format!(
        "v=0\r\no=- 0 0 IN IP4 127.0.0.1\r\ns=Tuya\r\nc=IN IP4 0.0.0.0\r\nt=0 0\r\n\
         m=video 0 RTP/AVP 96\r\na=rtpmap:96 H264/90000\r\n\
         a=fmtp:96 packetization-mode=1;profile-level-id={profile};sprop-parameter-sets={sprop}\r\n\
         a=control:trackID=0\r\n\
         m=audio 0 RTP/AVP 8\r\na=rtpmap:8 PCMA/{TONE_RATE}\r\n\
         a=control:trackID=1\r\n"
    )
}

fn rtp(channel: u8, pt: u8, marker: bool, seq: u16, ts: u32, ssrc: u32, payload: &[u8]) -> Vec<u8> {
    let len = 12 + payload.len();
    let mut p = Vec::with_capacity(4 + len);
    p.push(b'$');
    p.push(channel);
    p.extend_from_slice(&(len as u16).to_be_bytes());
    p.push(0x80);
    p.push(if marker { 0x80 | pt } else { pt });
    p.extend_from_slice(&seq.to_be_bytes());
    p.extend_from_slice(&ts.to_be_bytes());
    p.extend_from_slice(&ssrc.to_be_bytes());
    p.extend_from_slice(payload);
    p
}

/// One access unit's RTP packets (single NAL units, or FU-A).
fn h264_packets(channel: u8, au: &[u8], seq: &mut u16, ts: u32) -> Vec<u8> {
    let units = nals(au);
    let mut out = Vec::new();
    for (i, nal) in units.iter().enumerate() {
        let last_nal = i + 1 == units.len();
        if nal.len() <= MTU {
            out.extend(rtp(channel, 96, last_nal, *seq, ts, 0x7a11_0001, nal));
            *seq = seq.wrapping_add(1);
            continue;
        }
        let header = nal[0];
        let mut rest = &nal[1..];
        let mut first = true;
        while !rest.is_empty() {
            let take = rest.len().min(MTU);
            let end = take == rest.len();
            let mut payload = vec![
                (header & 0xe0) | 28,
                (header & 0x1f) | if first { 0x80 } else { 0 } | if end { 0x40 } else { 0 },
            ];
            payload.extend_from_slice(&rest[..take]);
            out.extend(rtp(channel, 96, end && last_nal, *seq, ts, 0x7a11_0001, &payload));
            *seq = seq.wrapping_add(1);
            rest = &rest[take..];
            first = false;
        }
    }
    out
}

/// 20 ms of the tone as A-law, from sample `at`.
fn tone_packet(at: u64) -> Vec<u8> {
    camstead_cloudkeys::testing::tone(TONE_RATE, TONE_MS, at)
        .into_iter()
        .map(camstead_cloudkeys::sound::alaw)
        .collect()
}

async fn send<W>(write: Arc<tokio::sync::Mutex<W>>, media: Arc<Media>, video: Option<u8>, audio: Option<u8>)
where
    W: AsyncWrite + Unpin,
{
    let start = tokio::time::Instant::now();
    let (mut vseq, mut aseq) = (1u16, 1u16);
    let (mut frame, mut sound) = (0u64, 0u64);
    let frame_ms = 1000 / FPS;
    let per_packet = u64::from(TONE_RATE * TONE_MS / 1000);
    loop {
        let video_at = Duration::from_millis(frame * frame_ms);
        let audio_at = Duration::from_millis(sound * u64::from(TONE_MS));
        let next = if audio.is_some() { video_at.min(audio_at) } else { video_at };
        tokio::time::sleep_until(start + next).await;
        let mut out = Vec::new();
        if let Some(ch) = video
            && video_at <= next
        {
            let au = &media.access_units[(frame as usize) % media.access_units.len()];
            out.extend(h264_packets(ch, au, &mut vseq, (frame * 90_000 / FPS) as u32));
            frame += 1;
            media.stat(|s| s.frames_sent += 1);
        }
        if let Some(ch) = audio
            && audio_at <= next
        {
            let at = sound * per_packet;
            out.extend(rtp(ch, 8, sound == 0, aseq, at as u32, 0x7a11_0002, &tone_packet(at)));
            aseq = aseq.wrapping_add(1);
            sound += 1;
            media.stat(|s| s.audio_frames_sent += 1);
        }
        if !out.is_empty() && write.lock().await.write_all(&out).await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_and_a_digest_answer() {
        let (t, s, base) = link_of("rtsps://127.0.0.1:1/v1/proxy/echo/dev1/fakelink9?signInfo=abc%2F%2B1");
        assert_eq!((t.as_deref(), s.as_deref()), (Some("fakelink9"), Some("abc/+1")));
        assert_eq!(base, "rtsps://127.0.0.1:1/v1/proxy/echo/dev1/fakelink9");
        let nonce = "n0nce";
        let uri = "rtsps://127.0.0.1:1/v1/proxy/echo/dev1/fakelink9?signInfo=abc%2F%2B1";
        let ha1 = md5_hex(&format!("echo:{REALM}:pw"));
        let ha2 = md5_hex(&format!("DESCRIBE:{uri}"));
        let resp = md5_hex(&format!("{ha1}:{nonce}:{ha2}"));
        let h = format!("Digest username=\"echo\", realm=\"{REALM}\", nonce=\"{nonce}\", uri=\"{uri}\", response=\"{resp}\"");
        assert!(digest_ok(&h, "DESCRIBE", nonce, "pw"));
        assert!(!digest_ok(&h, "DESCRIBE", nonce, "other"));
        assert!(!digest_ok("Basic ZWNobzpwdw==", "DESCRIBE", nonce, "pw"));
        assert_eq!(tone_packet(0).len(), 160);
    }
}
