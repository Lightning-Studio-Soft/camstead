//! A test-pattern camera without ffmpeg (ADR 0049 QA, for the Mac's iOS
//! Simulator): serves Annex B files over RTSP (TCP interleaved, as the hub
//! asks), looping, in real time. Make the files where ffmpeg is
//! (`docs/qa/2026-10-18-h265/h265_qa.sh patterns <dir>`: `testsrc2` with
//! an access unit delimiter before each picture), then:
//!
//! `cargo run --release -p camstead-media --example pattern_rtsp -- 18575 h265=<dir>/h265.hevc:20 h264_sub=<dir>/sub.h264:10 h265_sub=<dir>/sub.hevc:10`
//!
//! Each `path=file:fps` is `rtsp://<host>:<port>/<path>`; the codec comes
//! from the extension (`.hevc`/`.h265`, else H.264). Test patterns only.

use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

const MTU: usize = 1400;

struct Pattern {
    path: String,
    h265: bool,
    fps: u32,
    /// Access units (Annex B), each from its delimiter.
    frames: Vec<Vec<Vec<u8>>>,
    /// The first keyframe's parameter sets (VPS, SPS, PPS / SPS, PPS).
    sprop: Vec<Vec<u8>>,
}

fn nals(data: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    starts
        .iter()
        .enumerate()
        .map(|(k, &s)| {
            let mut end = starts.get(k + 1).map_or(data.len(), |&n| n - 3);
            while end > s && data[end - 1] == 0 && k + 1 < starts.len() {
                end -= 1;
            }
            &data[s..end]
        })
        .filter(|n| !n.is_empty())
        .collect()
}

fn nal_type(h265: bool, n: &[u8]) -> u8 {
    if h265 { (n[0] >> 1) & 0x3f } else { n[0] & 0x1f }
}

fn load(spec: &str) -> Pattern {
    let (path, rest) = spec.split_once('=').expect("path=file:fps");
    let (file, fps) = rest.rsplit_once(':').expect("file:fps");
    let h265 = file.ends_with(".hevc") || file.ends_with(".h265");
    let data = std::fs::read(file).expect("the pattern's file");
    let aud = if h265 { 35 } else { 9 };
    let mut frames: Vec<Vec<Vec<u8>>> = Vec::new();
    for n in nals(&data) {
        if nal_type(h265, n) == aud || frames.is_empty() {
            frames.push(Vec::new());
        }
        if nal_type(h265, n) != aud {
            frames.last_mut().unwrap().push(n.to_vec());
        }
    }
    frames.retain(|f| !f.is_empty());
    let sets: &[u8] = if h265 { &[32, 33, 34] } else { &[7, 8] };
    let sprop = sets
        .iter()
        .filter_map(|t| frames.iter().flatten().find(|n| nal_type(h265, n) == *t).cloned())
        .collect();
    println!(
        "/{path}: {} frames of {} at {fps} fps",
        frames.len(),
        if h265 { "H.265" } else { "H.264" }
    );
    Pattern {
        path: path.to_string(),
        h265,
        fps: fps.parse().expect("fps"),
        frames,
        sprop,
    }
}

fn base64(data: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in data.chunks(3) {
        let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            out.push(if i <= c.len() { A[(n >> shift) as usize & 63] as char } else { '=' });
        }
    }
    out
}

fn sdp(p: &Pattern, host: &str) -> String {
    let fmtp = if p.h265 {
        let s = |i: usize| p.sprop.get(i).map(|n| base64(n)).unwrap_or_default();
        format!(
            "a=rtpmap:96 H265/90000\r\na=fmtp:96 sprop-vps={};sprop-sps={};sprop-pps={}\r\n",
            s(0),
            s(1),
            s(2)
        )
    } else {
        let sets: Vec<String> = p.sprop.iter().map(|n| base64(n)).collect();
        format!(
            "a=rtpmap:96 H264/90000\r\na=fmtp:96 packetization-mode=1;sprop-parameter-sets={}\r\n",
            sets.join(",")
        )
    };
    format!(
        "v=0\r\no=- 1 1 IN IP4 {host}\r\ns=Camstead test pattern\r\nc=IN IP4 0.0.0.0\r\nt=0 0\r\na=control:*\r\nm=video 0 RTP/AVP 96\r\n{fmtp}a=control:trackID=0\r\n"
    )
}

/// One access unit as RTP payloads: single NAL units, FU-A / FU fragments.
fn payloads(h265: bool, frame: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for n in frame {
        if n.len() <= MTU {
            out.push(n.clone());
            continue;
        }
        let body = if h265 { &n[2..] } else { &n[1..] };
        let t = nal_type(h265, n);
        let chunks: Vec<&[u8]> = body.chunks(MTU - 3).collect();
        for (i, c) in chunks.iter().enumerate() {
            let (s, e) = (i == 0, i + 1 == chunks.len());
            let mut p = Vec::with_capacity(c.len() + 3);
            if h265 {
                p.push((n[0] & 0x81) | (49 << 1));
                p.push(n[1]);
                p.push((u8::from(s) << 7) | (u8::from(e) << 6) | t);
            } else {
                p.push((n[0] & 0xe0) | 28);
                p.push((u8::from(s) << 7) | (u8::from(e) << 6) | t);
            }
            p.extend_from_slice(c);
            out.push(p);
        }
    }
    out
}

async fn stream(mut w: tokio::net::tcp::OwnedWriteHalf, p: Arc<Pattern>, mut seq: u16, base: u32) {
    let ssrc = 0x5ca1_ab1e_u32;
    let tick = 90_000 / p.fps;
    let mut every = tokio::time::interval(Duration::from_micros(1_000_000 / u64::from(p.fps)));
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    for n in 0u64.. {
        every.tick().await;
        let frame = &p.frames[(n % p.frames.len() as u64) as usize];
        let ts = base.wrapping_add((n as u32).wrapping_mul(tick));
        let parts = payloads(p.h265, frame);
        for (i, payload) in parts.iter().enumerate() {
            let mut pkt = Vec::with_capacity(payload.len() + 16);
            pkt.extend_from_slice(&[b'$', 0]);
            pkt.extend_from_slice(&((payload.len() + 12) as u16).to_be_bytes());
            pkt.push(0x80);
            pkt.push((u8::from(i + 1 == parts.len()) << 7) | 96);
            pkt.extend_from_slice(&seq.to_be_bytes());
            pkt.extend_from_slice(&ts.to_be_bytes());
            pkt.extend_from_slice(&ssrc.to_be_bytes());
            pkt.extend_from_slice(payload);
            seq = seq.wrapping_add(1);
            if w.write_all(&pkt).await.is_err() {
                return;
            }
        }
    }
}

async fn session(sock: TcpStream, patterns: Arc<Vec<Arc<Pattern>>>) {
    let host = sock.local_addr().map(|a| a.ip().to_string()).unwrap_or_default();
    let (r, mut w) = sock.into_split();
    let mut r = BufReader::new(r);
    let mut chosen: Option<Arc<Pattern>> = None;
    loop {
        let mut head = Vec::new();
        loop {
            let mut line = String::new();
            match r.read_line(&mut line).await {
                Ok(0) | Err(_) => return,
                Ok(_) => {}
            }
            // RTCP from the client (interleaved `$`) is ignored.
            if line.starts_with('$') {
                continue;
            }
            if line.trim().is_empty() {
                if head.is_empty() {
                    continue;
                }
                break;
            }
            head.push(line.trim_end().to_string());
        }
        let mut words = head[0].split_whitespace();
        let (method, url) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
        let header = |name: &str| {
            head.iter().find_map(|l| {
                l.split_once(':')
                    .filter(|(k, _)| k.eq_ignore_ascii_case(name))
                    .map(|(_, v)| v.trim().to_string())
            })
        };
        let cseq = header("CSeq").unwrap_or_default();
        let path = url.split("://").nth(1).and_then(|r| r.split_once('/')).map_or("", |(_, p)| p);
        let name = path.split('/').next().unwrap_or("");
        let found = patterns.iter().find(|p| p.path == name).cloned();
        let (status, extra, body) = match (method, &found) {
            ("OPTIONS", _) => (
                "200 OK",
                "Public: OPTIONS, DESCRIBE, SETUP, PLAY, TEARDOWN, GET_PARAMETER\r\n".to_string(),
                String::new(),
            ),
            ("DESCRIBE", Some(p)) => {
                let base = format!("rtsp://{host}/{}/", p.path);
                let body = sdp(p, &host);
                ("200 OK", format!("Content-Type: application/sdp\r\nContent-Base: {base}\r\n"), body)
            }
            ("SETUP", Some(p)) => {
                chosen = Some(Arc::clone(p));
                let t = header("Transport").unwrap_or_default();
                if t.contains("TCP") {
                    (
                        "200 OK",
                        "Transport: RTP/AVP/TCP;unicast;interleaved=0-1\r\nSession: 7cam;timeout=60\r\n".into(),
                        String::new(),
                    )
                } else {
                    ("461 Unsupported Transport", String::new(), String::new())
                }
            }
            ("PLAY", _) => match chosen.take() {
                Some(p) => {
                    let (seq, base) = (1000u16, 90_000u32);
                    let info = format!(
                        "Session: 7cam\r\nRange: npt=0.000-\r\nRTP-Info: url=rtsp://{host}/{}/trackID=0;seq={seq};rtptime={base}\r\n",
                        p.path
                    );
                    let reply = format!("RTSP/1.0 200 OK\r\nCSeq: {cseq}\r\n{info}\r\n");
                    if w.write_all(reply.as_bytes()).await.is_err() {
                        return;
                    }
                    println!("playing /{}", p.path);
                    tokio::spawn(stream(w, p, seq, base));
                    // Keep reading (GET_PARAMETER keepalives, TEARDOWN)
                    // without answering: the writer is the stream's now.
                    let mut sink = Vec::new();
                    loop {
                        sink.clear();
                        match r.read_until(b'\n', &mut sink).await {
                            Ok(0) | Err(_) => return,
                            Ok(_) => {}
                        }
                    }
                }
                None => ("455 Method Not Valid in This State", String::new(), String::new()),
            },
            ("GET_PARAMETER" | "TEARDOWN", _) => ("200 OK", "Session: 7cam\r\n".into(), String::new()),
            _ => ("404 Not Found", String::new(), String::new()),
        };
        let reply = format!(
            "RTSP/1.0 {status}\r\nCSeq: {cseq}\r\n{extra}{}\r\n{body}",
            if body.is_empty() {
                String::new()
            } else {
                format!("Content-Length: {}\r\n", body.len())
            }
        );
        if w.write_all(reply.as_bytes()).await.is_err() {
            return;
        }
    }
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let port: u16 = args.next().and_then(|p| p.parse().ok()).expect("port");
    let patterns: Arc<Vec<Arc<Pattern>>> = Arc::new(args.map(|a| Arc::new(load(&a))).collect());
    let listener = TcpListener::bind(("0.0.0.0", port)).await?;
    println!("rtsp test patterns on :{port}");
    loop {
        let (sock, _) = listener.accept().await?;
        tokio::spawn(session(sock, Arc::clone(&patterns)));
    }
}
