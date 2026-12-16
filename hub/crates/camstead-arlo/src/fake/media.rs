//! The fake's media server: RTSP over TLS as Arlo's streaming servers
//! speak it to a client that has a `startStream` link (`rtsps://…:<port>/
//! <path>?egressToken=…`), with a certificate from the fake's own
//! authority (`camstead_cloudkeys::testing::Authority`: the tests and the
//! QA hub trust it as they'd trust the web's
//! roots), interleaved TCP, and a looped test pattern: ffmpeg's testsrc2
//! H.264 (`camstead_cloudkeys::testing`) and a 1 kHz AAC-LC tone
//! (`camstead-media`'s `tone.aac`), both real, decodable streams. A link
//! whose token the cloud never gave, or one stopped since, is refused.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use bytes::Bytes;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;

use camstead_cloudkeys::VideoCodec;
use camstead_cloudkeys::feed::{nal_type, nals};

/// The pattern's frame rate (`camstead_cloudkeys::testing::FPS`).
const FPS: u64 = camstead_cloudkeys::testing::FPS as u64;
/// The tone (camstead-media's fixture): AAC-LC in ADTS.
const TONE: &[u8] = include_bytes!("../../../camstead-media/tests/fixtures/tone.aac");
const MTU: usize = 1200;

/// What the media server saw.
#[derive(Debug, Default, Clone)]
pub struct MediaStats {
    /// Sessions playing now.
    pub playing: u32,
    pub plays: u32,
    /// Connections refused for a token the cloud didn't give (or stopped).
    pub refused: u32,
    pub teardowns: u32,
    pub frames_sent: u64,
    pub audio_frames_sent: u64,
}

pub(crate) struct Media {
    /// Tokens the cloud gave and hasn't stopped.
    pub tokens: Mutex<HashSet<String>>,
    pub stats: Mutex<MediaStats>,
    /// Bumped to drop every session (a stream stopped by the cloud).
    pub generation: AtomicU64,
    access_units: Vec<Bytes>,
    sps: Vec<u8>,
    pps: Vec<u8>,
    aac: Vec<Vec<u8>>,
    aac_rate: u32,
    aac_config: Vec<u8>,
}

impl Media {
    pub fn new() -> Self {
        let access_units = camstead_cloudkeys::testing::pattern(VideoCodec::H264);
        let first = nals(&access_units[0]);
        let sps = first.iter().find(|n| nal_type(VideoCodec::H264, n) == 7).expect("an SPS").to_vec();
        let pps = first.iter().find(|n| nal_type(VideoCodec::H264, n) == 8).expect("a PPS").to_vec();
        let (aac, aac_rate, aac_config) = adts_frames(TONE);
        Self {
            tokens: Mutex::new(HashSet::new()),
            stats: Mutex::new(MediaStats::default()),
            generation: AtomicU64::new(0),
            access_units,
            sps,
            pps,
            aac,
            aac_rate,
            aac_config,
        }
    }

    fn stat(&self, f: impl FnOnce(&mut MediaStats)) {
        f(&mut self.stats.lock().unwrap());
    }
}

/// The ADTS file's raw frames, its rate and AudioSpecificConfig.
fn adts_frames(all: &[u8]) -> (Vec<Vec<u8>>, u32, Vec<u8>) {
    const RATES: [u32; 13] = [
        96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
    ];
    let mut out = Vec::new();
    let mut rest = all;
    let mut rate = 16000;
    let mut config = vec![0x14, 0x08];
    while rest.len() >= 7 {
        let len = (usize::from(rest[3] & 3) << 11) | (usize::from(rest[4]) << 3) | usize::from(rest[5] >> 5);
        if len < 7 || len > rest.len() {
            break;
        }
        let header = if rest[1] & 1 == 0 { 9 } else { 7 };
        let index = (rest[2] >> 2) & 0x0f;
        let channels = ((rest[2] & 1) << 2) | (rest[3] >> 6);
        rate = RATES[usize::from(index).min(12)];
        config = vec![(2 << 3) | (index >> 1), ((index & 1) << 7) | (channels << 3)];
        out.push(rest[header..len].to_vec());
        rest = &rest[len..];
    }
    (out, rate, config)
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

/// The token in a request's URI, and the URI without its query.
fn token_of(uri: &str) -> (Option<String>, String) {
    let Ok(url) = url::Url::parse(uri) else {
        return (None, uri.to_string());
    };
    let token = url.query_pairs().find(|(k, _)| k == "egressToken").map(|(_, v)| v.to_string());
    let mut base = url.clone();
    base.set_query(None);
    (token, base.to_string())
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
    let mut token: Option<String> = None;
    let mut base = String::new();
    let mut channels: Vec<(u8, u8)> = Vec::new();
    let mut sender: Option<tokio::task::JoinHandle<()>> = None;
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    let ended = loop {
        let n = tokio::select! {
            r = read.read(&mut chunk) => match r { Ok(0) | Err(_) => break "closed", Ok(n) => n },
            _ = tick.tick() => {
                let stopped = token.as_ref().is_some_and(|t| !media.tokens.lock().unwrap().contains(t));
                if media.generation.load(Ordering::SeqCst) != generation || stopped {
                    break "stopped";
                }
                continue;
            }
        };
        buf.extend_from_slice(&chunk[..n]);
        while let Some(req) = take_request(&mut buf) {
            let (t, b) = token_of(&req.uri);
            if token.is_none() && req.method != "OPTIONS" {
                match t.filter(|t| media.tokens.lock().unwrap().contains(t)) {
                    Some(t) => {
                        token = Some(t);
                        base = b.trim_end_matches('/').to_string();
                    }
                    None => {
                        media.stat(|s| s.refused += 1);
                        let _ = write.lock().await.write_all(&reply("401 Unauthorized", &req.cseq, &[], "")).await;
                        return;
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
                            ("Session", "6f1c2a;timeout=60".into()),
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
                        &[("Session", "6f1c2a".into()), ("RTP-Info", info.join(","))],
                        "",
                    );
                    if sender.is_none() {
                        media.stat(|s| {
                            s.plays += 1;
                            s.playing += 1;
                        });
                        let video = channels.iter().find(|(t, _)| *t == 0).map(|(_, c)| *c);
                        let audio = channels.iter().find(|(t, _)| *t == 1).map(|(_, c)| *c);
                        // The answer goes first; the frames after it.
                        {
                            let mut w = write.lock().await;
                            let _ = w.write_all(&r).await;
                        }
                        sender = Some(tokio::spawn(send(Arc::clone(&write), Arc::clone(&media), video, audio)));
                        continue;
                    }
                    r
                }
                "GET_PARAMETER" | "SET_PARAMETER" => reply("200 OK", &req.cseq, &[("Session", "6f1c2a".into())], ""),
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
    };
    let _ = ended;
    if let Some(t) = sender.take() {
        t.abort();
        media.stat(|s| s.playing = s.playing.saturating_sub(1));
    }
}

fn sdp(m: &Media) -> String {
    let sprop = format!("{},{}", B64.encode(&m.sps), B64.encode(&m.pps));
    let profile = hex::encode(&m.sps[1..4]);
    format!(
        "v=0\r\no=- 0 0 IN IP4 127.0.0.1\r\ns=Arlo\r\nc=IN IP4 0.0.0.0\r\nt=0 0\r\n\
         m=video 0 RTP/AVP 96\r\na=rtpmap:96 H264/90000\r\n\
         a=fmtp:96 packetization-mode=1;profile-level-id={profile};sprop-parameter-sets={sprop}\r\n\
         a=control:trackID=0\r\n\
         m=audio 0 RTP/AVP 97\r\na=rtpmap:97 mpeg4-generic/{rate}/1\r\n\
         a=fmtp:97 streamtype=5;profile-level-id=1;mode=AAC-hbr;sizelength=13;indexlength=3;indexdeltalength=3;config={config}\r\n\
         a=control:trackID=1\r\n",
        rate = m.aac_rate,
        config = hex::encode(&m.aac_config),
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
            out.extend(rtp(channel, 96, last_nal, *seq, ts, 0x0a71_0001, nal));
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
            out.extend(rtp(channel, 96, end && last_nal, *seq, ts, 0x0a71_0001, &payload));
            *seq = seq.wrapping_add(1);
            rest = &rest[take..];
            first = false;
        }
    }
    out
}

/// One AAC access unit, RFC 3640's AAC-hbr: one AU header.
fn aac_packet(channel: u8, au: &[u8], seq: u16, ts: u32) -> Vec<u8> {
    let mut payload = vec![0, 16];
    let size = (au.len() as u16) << 3;
    payload.extend_from_slice(&size.to_be_bytes());
    payload.extend_from_slice(au);
    rtp(channel, 97, true, seq, ts, 0x0a71_0002, &payload)
}

async fn send<W>(write: Arc<tokio::sync::Mutex<W>>, media: Arc<Media>, video: Option<u8>, audio: Option<u8>)
where
    W: AsyncWrite + Unpin,
{
    let start = tokio::time::Instant::now();
    let (mut vseq, mut aseq) = (1u16, 1u16);
    let (mut frame, mut sound) = (0u64, 0u64);
    let frame_ms = 1000 / FPS;
    loop {
        let video_at = Duration::from_millis(frame * frame_ms);
        let audio_at = Duration::from_millis(sound * 1024 * 1000 / u64::from(media.aac_rate));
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
            && !media.aac.is_empty()
        {
            let au = &media.aac[(sound as usize) % media.aac.len()];
            out.extend(aac_packet(ch, au, aseq, (sound * 1024) as u32));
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
    fn requests_and_interleaved_data_come_apart() {
        let mut buf = b"$\x01\x00\x02abOPTIONS rtsps://h/x RTSP/1.0\r\nCSeq: 2\r\n\r\nPLAY".to_vec();
        let r = take_request(&mut buf).unwrap();
        assert_eq!((r.method.as_str(), r.cseq.as_str()), ("OPTIONS", "2"));
        assert_eq!(buf, b"PLAY");
        assert!(take_request(&mut buf).is_none());
        let (t, base) = token_of("rtsps://127.0.0.1:1/live/7?egressToken=abc");
        assert_eq!((t.as_deref(), base.as_str()), (Some("abc"), "rtsps://127.0.0.1:1/live/7"));
    }

    #[test]
    fn the_tone_and_pattern_are_there() {
        let m = Media::new();
        assert!(m.aac.len() >= 5, "{}", m.aac.len());
        assert_eq!(m.aac_config[0] >> 3, 2, "AAC-LC");
        assert_eq!(m.sps[0] & 0x1f, 7);
        let packets = h264_packets(0, &m.access_units[0], &mut 1, 0);
        assert!(packets.len() > 12);
    }
}
