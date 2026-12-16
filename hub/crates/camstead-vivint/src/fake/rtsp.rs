//! The fake's RTSP servers on loopback: a Vivint panel's proxy
//! (`/Video-<id>`, `/Video-<id>_SD`, the panel's login) and a camera's own
//! stream (`/stream1`, `/stream2`, the camera's login), as vivintpy names
//! them. Plain RTSP over TCP with a Digest login (RFC 2617 without `qop`,
//! as many cameras ask) checked against the fake cloud's logins of the
//! moment, so a login it turned over is refused; interleaved RTP; ffmpeg's
//! testsrc2 H.264 (`camstead_cloudkeys::testing`) at 10 fps and a 1 kHz
//! tone as Opus (`opus/48000/2`, 20 ms packets), what Vivint's newer
//! cameras send (`audio=opus`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use bytes::Bytes;
use camstead_cloudkeys::VideoCodec;
use camstead_cloudkeys::feed::{nal_type, nals};
use md5::{Digest, Md5};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;

const FPS: u64 = camstead_cloudkeys::testing::FPS as u64;
const MTU: usize = 1200;
const REALM: &str = "vivint-fake";
/// Opus at 48 kHz, 20 ms a packet.
const OPUS_RATE: u32 = 48_000;
const OPUS_MS: u32 = 20;

/// What a server saw.
#[derive(Debug, Default, Clone)]
pub struct RtspStats {
    /// Sessions playing now.
    pub playing: u32,
    pub plays: u32,
    /// Wrong or missing logins.
    pub refused: u32,
    /// Paths it doesn't serve.
    pub not_found: u32,
    pub teardowns: u32,
    pub frames_sent: u64,
    pub audio_frames_sent: u64,
}

/// The login a path takes, or none for a path that isn't served.
pub type Logins = Arc<dyn Fn(&str) -> Option<(String, String)> + Send + Sync>;

pub(crate) struct Server {
    pub stats: Mutex<RtspStats>,
    /// Bumped to drop every session (the panel rebooting).
    pub generation: AtomicU64,
    logins: Logins,
    access_units: Vec<Bytes>,
    sps: Vec<u8>,
    pps: Vec<u8>,
    opus: Vec<Vec<u8>>,
}

impl Server {
    pub fn new(logins: Logins) -> Arc<Self> {
        let access_units = camstead_cloudkeys::testing::pattern(VideoCodec::H264);
        let first = nals(&access_units[0]);
        let sps = first.iter().find(|n| nal_type(VideoCodec::H264, n) == 7).expect("an SPS").to_vec();
        let pps = first.iter().find(|n| nal_type(VideoCodec::H264, n) == 8).expect("a PPS").to_vec();
        Arc::new(Self {
            stats: Mutex::new(RtspStats::default()),
            generation: AtomicU64::new(0),
            logins,
            access_units,
            sps,
            pps,
            opus: opus_tone(),
        })
    }

    fn stat(&self, f: impl FnOnce(&mut RtspStats)) {
        f(&mut self.stats.lock().unwrap());
    }
}

/// One second of a 1 kHz tone as Opus packets, stereo at 48 kHz.
fn opus_tone() -> Vec<Vec<u8>> {
    let mut enc = opus::Encoder::new(OPUS_RATE, opus::Channels::Stereo, opus::Application::Voip).expect("an Opus encoder");
    let per = (OPUS_RATE * OPUS_MS / 1000) as u64;
    (0..(1000 / OPUS_MS) as u64)
        .map(|k| {
            let mono = camstead_cloudkeys::testing::tone(OPUS_RATE, OPUS_MS, k * per);
            let stereo: Vec<i16> = mono.iter().flat_map(|s| [*s, *s]).collect();
            let mut packet = vec![0u8; 1500];
            let n = enc.encode(&stereo, &mut packet).expect("Opus");
            packet.truncate(n);
            packet
        })
        .collect()
}

pub(crate) async fn serve(listener: TcpListener, server: Arc<Server>) {
    while let Ok((tcp, _)) = listener.accept().await {
        let server = Arc::clone(&server);
        tokio::spawn(async move {
            tcp.set_nodelay(true).ok();
            session(tcp, server).await;
        });
    }
}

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

fn md5_hex(s: &str) -> String {
    hex::encode(Md5::digest(s.as_bytes()))
}

/// Whether `header` (`Digest …`) answers `nonce` for the login.
fn digest_ok(header: &str, method: &str, nonce: &str, user: &str, password: &str) -> bool {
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
    if get("username") != user || get("nonce") != nonce || get("realm") != REALM {
        return false;
    }
    let ha1 = md5_hex(&format!("{user}:{REALM}:{password}"));
    let ha2 = md5_hex(&format!("{method}:{}", get("uri")));
    get("response") == md5_hex(&format!("{ha1}:{nonce}:{ha2}"))
}

/// The stream's path in a request's URI, without a track's part.
fn path_of(uri: &str) -> String {
    let path = url::Url::parse(uri)
        .map(|u| u.path().to_string())
        .unwrap_or_else(|_| uri.to_string());
    let path = path.trim_end_matches('/');
    path.rsplit_once("/trackID=").map_or(path, |(p, _)| p).to_string()
}

async fn session<S>(stream: S, server: Arc<Server>)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let generation = server.generation.load(Ordering::SeqCst);
    let (mut read, write) = tokio::io::split(stream);
    let write = Arc::new(tokio::sync::Mutex::new(write));
    let mut buf = Vec::new();
    let mut chunk = vec![0u8; 16 * 1024];
    let nonce = hex::encode(rand::random::<[u8; 12]>());
    let mut base = String::new();
    let mut channels: Vec<(u8, u8)> = Vec::new();
    let mut sender: Option<tokio::task::JoinHandle<()>> = None;
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    loop {
        let n = tokio::select! {
            r = read.read(&mut chunk) => match r { Ok(0) | Err(_) => break, Ok(n) => n },
            _ = tick.tick() => {
                if server.generation.load(Ordering::SeqCst) != generation {
                    break;
                }
                continue;
            }
        };
        buf.extend_from_slice(&chunk[..n]);
        while let Some(req) = take_request(&mut buf) {
            if req.method != "OPTIONS" {
                let path = path_of(&req.uri);
                let Some((user, password)) = (server.logins)(&path) else {
                    server.stat(|s| s.not_found += 1);
                    let _ = write.lock().await.write_all(&reply("404 Not Found", &req.cseq, &[], "")).await;
                    return;
                };
                // Each request carries its login (retina sends it on every one).
                let ok = req
                    .header("Authorization")
                    .is_some_and(|h| digest_ok(h, &req.method, &nonce, &user, &password));
                if !ok {
                    if req.header("Authorization").is_some() {
                        server.stat(|s| s.refused += 1);
                    }
                    let challenge = format!("Digest realm=\"{REALM}\", nonce=\"{nonce}\"");
                    let r = reply("401 Unauthorized", &req.cseq, &[("WWW-Authenticate", challenge)], "");
                    if write.lock().await.write_all(&r).await.is_err() {
                        return;
                    }
                    continue;
                }
                if base.is_empty() {
                    let u = url::Url::parse(&req.uri).ok();
                    base = u
                        .map(|u| format!("rtsp://{}:{}{}", u.host_str().unwrap_or("127.0.0.1"), u.port().unwrap_or(554), path))
                        .unwrap_or_default();
                }
            }
            let answer = match req.method.as_str() {
                "OPTIONS" => reply(
                    "200 OK",
                    &req.cseq,
                    &[("Public", "OPTIONS, DESCRIBE, SETUP, PLAY, GET_PARAMETER, TEARDOWN".into())],
                    "",
                ),
                "DESCRIBE" => reply(
                    "200 OK",
                    &req.cseq,
                    &[("Content-Type", "application/sdp".into()), ("Content-Base", format!("{base}/"))],
                    &sdp(&server),
                ),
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
                            ("Session", "7a1c3b;timeout=60".into()),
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
                        &[("Session", "7a1c3b".into()), ("RTP-Info", info.join(","))],
                        "",
                    );
                    if sender.is_none() {
                        server.stat(|s| {
                            s.plays += 1;
                            s.playing += 1;
                        });
                        let video = channels.iter().find(|(t, _)| *t == 0).map(|(_, c)| *c);
                        let audio = channels.iter().find(|(t, _)| *t == 1).map(|(_, c)| *c);
                        {
                            let mut w = write.lock().await;
                            let _ = w.write_all(&r).await;
                        }
                        sender = Some(tokio::spawn(send(Arc::clone(&write), Arc::clone(&server), video, audio)));
                        continue;
                    }
                    r
                }
                "GET_PARAMETER" | "SET_PARAMETER" => reply("200 OK", &req.cseq, &[("Session", "7a1c3b".into())], ""),
                "TEARDOWN" => {
                    server.stat(|s| s.teardowns += 1);
                    let _ = write.lock().await.write_all(&reply("200 OK", &req.cseq, &[], "")).await;
                    if let Some(t) = sender.take() {
                        t.abort();
                        server.stat(|s| s.playing = s.playing.saturating_sub(1));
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
        server.stat(|s| s.playing = s.playing.saturating_sub(1));
    }
}

fn sdp(s: &Server) -> String {
    let sprop = format!("{},{}", B64.encode(&s.sps), B64.encode(&s.pps));
    let profile = hex::encode(&s.sps[1..4]);
    format!(
        "v=0\r\no=- 0 0 IN IP4 127.0.0.1\r\ns=Vivint\r\nc=IN IP4 0.0.0.0\r\nt=0 0\r\n\
         m=video 0 RTP/AVP 96\r\na=rtpmap:96 H264/90000\r\n\
         a=fmtp:96 packetization-mode=1;profile-level-id={profile};sprop-parameter-sets={sprop}\r\n\
         a=control:trackID=0\r\n\
         m=audio 0 RTP/AVP 97\r\na=rtpmap:97 opus/48000/2\r\na=fmtp:97 sprop-stereo=1\r\n\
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
            out.extend(rtp(channel, 96, last_nal, *seq, ts, 0x0b1e_0001, nal));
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
            out.extend(rtp(channel, 96, end && last_nal, *seq, ts, 0x0b1e_0001, &payload));
            *seq = seq.wrapping_add(1);
            rest = &rest[take..];
            first = false;
        }
    }
    out
}

async fn send<W>(write: Arc<tokio::sync::Mutex<W>>, server: Arc<Server>, video: Option<u8>, audio: Option<u8>)
where
    W: AsyncWrite + Unpin,
{
    let start = tokio::time::Instant::now();
    let (mut vseq, mut aseq) = (1u16, 1u16);
    let (mut frame, mut sound) = (0u64, 0u64);
    let frame_ms = 1000 / FPS;
    loop {
        let video_at = Duration::from_millis(frame * frame_ms);
        let audio_at = Duration::from_millis(sound * u64::from(OPUS_MS));
        let next = if audio.is_some() { video_at.min(audio_at) } else { video_at };
        tokio::time::sleep_until(start + next).await;
        let mut out = Vec::new();
        if let Some(ch) = video
            && video_at <= next
        {
            let au = &server.access_units[(frame as usize) % server.access_units.len()];
            out.extend(h264_packets(ch, au, &mut vseq, (frame * 90_000 / FPS) as u32));
            frame += 1;
            server.stat(|s| s.frames_sent += 1);
        }
        if let Some(ch) = audio
            && audio_at <= next
        {
            let packet = &server.opus[(sound as usize) % server.opus.len()];
            let ts = (sound * u64::from(OPUS_RATE * OPUS_MS / 1000)) as u32;
            out.extend(rtp(ch, 97, true, aseq, ts, 0x0b1e_0002, packet));
            aseq = aseq.wrapping_add(1);
            sound += 1;
            server.stat(|s| s.audio_frames_sent += 1);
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
    fn paths_and_logins() {
        assert_eq!(path_of("rtsp://127.0.0.1:1/Video-28/trackID=1"), "/Video-28");
        assert_eq!(path_of("rtsp://127.0.0.1:1/Video-28_SD/"), "/Video-28_SD");
        let nonce = "n0nce";
        let uri = "rtsp://127.0.0.1/Video-28";
        let ha1 = md5_hex(&format!("panel:{REALM}:pw"));
        let ha2 = md5_hex(&format!("DESCRIBE:{uri}"));
        let resp = md5_hex(&format!("{ha1}:{nonce}:{ha2}"));
        let h = format!("Digest username=\"panel\", realm=\"{REALM}\", nonce=\"{nonce}\", uri=\"{uri}\", response=\"{resp}\"");
        assert!(digest_ok(&h, "DESCRIBE", nonce, "panel", "pw"));
        assert!(!digest_ok(&h, "DESCRIBE", nonce, "panel", "rotated"));
        assert_eq!(opus_tone().len(), 50);
    }
}
