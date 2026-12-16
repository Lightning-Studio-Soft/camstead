//! A fake Kasa camera (feature `fake`) for tests, the example and QA, as
//! go2rtc's notes describe the KD110 and KC401 (MIT): HTTPS with its own
//! certificate, `GET /https/stream/mixed` behind Basic auth (the email and
//! the password in base64; `401` counted), one client at a time (`503`
//! for a second), an `HTTP/1.0` answer with `Transfer-Encoding: chunked`
//! (or plain, `chunked: false`), `--data-boundary--` parts: the H.264 test
//! pattern (`camstead_cloudkeys::testing`) and a tone in µ-law, each with
//! its `X-Timestamp`. And `get_sysinfo` on its info port, XOR autokey.

use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use crate::stream::authorization;
use crate::xor;

#[derive(Debug, Clone)]
pub struct Options {
    pub email: String,
    pub password: String,
    pub chunked: bool,
    pub sound: bool,
    pub model: String,
    pub alias: String,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            email: "owner@example.com".into(),
            password: "fake-tp-link-password-0001".into(),
            chunked: true,
            sound: true,
            model: "KC120(US)".into(),
            alias: "Nursery".into(),
        }
    }
}

#[derive(Debug, Default)]
pub struct Stats {
    pub refused: AtomicU32,
    pub busy: AtomicU32,
    pub streams: AtomicU32,
    pub sysinfo: AtomicU32,
    pub parts: AtomicU64,
}

pub struct FakeKasa {
    pub stream_port: u16,
    pub info_port: u16,
    pub fingerprint: String,
    pub stats: Arc<Stats>,
    opts: Arc<Mutex<Options>>,
}

impl FakeKasa {
    pub async fn start(opts: Options) -> Self {
        Self::start_on("127.0.0.1".parse().expect("an address"), 0, 0, opts).await
    }

    pub async fn start_on(ip: IpAddr, stream_port: u16, info_port: u16, opts: Options) -> Self {
        let stream = TcpListener::bind(SocketAddr::new(ip, stream_port)).await.expect("the stream port");
        let info = TcpListener::bind(SocketAddr::new(ip, info_port)).await.expect("the info port");
        let stream_port = stream.local_addr().expect("bound").port();
        let info_port = info.local_addr().expect("bound").port();
        let (acceptor, fingerprint) = camstead_bridge::testing::self_signed(&["localhost", &ip.to_string()]);
        let stats = Arc::new(Stats::default());
        let opts = Arc::new(Mutex::new(opts));
        let busy = Arc::new(AtomicBool::new(false));
        {
            let (stats, opts, busy) = (Arc::clone(&stats), Arc::clone(&opts), Arc::clone(&busy));
            tokio::spawn(async move {
                while let Ok((tcp, _)) = stream.accept().await {
                    let (acceptor, stats, opts, busy) = (acceptor.clone(), Arc::clone(&stats), Arc::clone(&opts), Arc::clone(&busy));
                    tokio::spawn(async move {
                        let Ok(Ok(tls)) = tokio::time::timeout(Duration::from_secs(5), acceptor.accept(tcp)).await else {
                            return;
                        };
                        serve(tls, &stats, &opts, &busy).await;
                    });
                }
            });
        }
        {
            let (stats, opts) = (Arc::clone(&stats), Arc::clone(&opts));
            tokio::spawn(async move {
                while let Ok((mut tcp, _)) = info.accept().await {
                    let (stats, opts) = (Arc::clone(&stats), Arc::clone(&opts));
                    tokio::spawn(async move {
                        let mut len = [0u8; 4];
                        if tcp.read_exact(&mut len).await.is_err() {
                            return;
                        }
                        let n = usize::try_from(u32::from_be_bytes(len)).unwrap_or(0).min(4096);
                        let mut body = vec![0u8; n];
                        if tcp.read_exact(&mut body).await.is_err() {
                            return;
                        }
                        stats.sysinfo.fetch_add(1, Ordering::Relaxed);
                        let o = opts.lock().expect("poisoned").clone();
                        let answer = serde_json::json!({ "system": { "get_sysinfo": {
                            "type": "IOT.IPCAMERA", "model": o.model, "alias": o.alias, "dev_name": "Kasa Cam",
                            "mac": "50:C7:BF:00:00:01", "deviceId": "8006FAKE0000000000000000000000000000000", "sw_ver": "2.3.6 Build 20221027", "err_code": 0 } } });
                        let _ = tcp.write_all(&xor::frame(&answer.to_string())).await;
                    });
                }
            });
        }
        Self {
            stream_port,
            info_port,
            fingerprint,
            stats,
            opts,
        }
    }

    pub fn set_password(&self, password: &str) {
        self.opts.lock().expect("poisoned").password = password.into();
    }
}

async fn serve<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(mut s: S, stats: &Stats, opts: &Mutex<Options>, busy: &AtomicBool) {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        match s.read(&mut byte).await {
            Ok(1) => head.push(byte[0]),
            _ => return,
        }
        if head.len() > 8192 {
            return;
        }
    }
    let head = String::from_utf8_lossy(&head).to_string();
    let o = opts.lock().expect("poisoned").clone();
    if !head.starts_with(&format!("GET {} ", crate::stream::PATH)) {
        let _ = s.write_all(b"HTTP/1.0 404 Not Found\r\n\r\n").await;
        return;
    }
    let want = authorization(&o.email, &o.password);
    let auth_ok = head.lines().any(|l| {
        l.split_once(':')
            .is_some_and(|(k, v)| k.eq_ignore_ascii_case("authorization") && v.trim() == want)
    });
    if !auth_ok {
        stats.refused.fetch_add(1, Ordering::Relaxed);
        let _ = s
            .write_all(b"HTTP/1.0 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"camera\"\r\n\r\n")
            .await;
        return;
    }
    if busy.swap(true, Ordering::SeqCst) {
        stats.busy.fetch_add(1, Ordering::Relaxed);
        let _ = s.write_all(b"HTTP/1.0 503 Service Unavailable\r\n\r\n").await;
        return;
    }
    stats.streams.fetch_add(1, Ordering::Relaxed);
    let header = if o.chunked {
        "HTTP/1.0 200 OK\r\nContent-Type: multipart/x-mixed-replace;boundary=data-boundary--\r\nTransfer-Encoding: chunked\r\n\r\n"
    } else {
        "HTTP/1.0 200 OK\r\nContent-Type: multipart/x-mixed-replace;boundary=data-boundary--\r\n\r\n"
    };
    if s.write_all(header.as_bytes()).await.is_ok() {
        let _ = parts(&mut s, &o, stats).await;
    }
    busy.store(false, Ordering::SeqCst);
}

async fn parts<S: tokio::io::AsyncWrite + Unpin>(s: &mut S, o: &Options, stats: &Stats) -> std::io::Result<()> {
    let aus = camstead_cloudkeys::testing::pattern(camstead_cloudkeys::VideoCodec::H264);
    let fps = u64::from(camstead_cloudkeys::testing::FPS);
    let start = 1_792_700_000.0_f64;
    let mut frame = 0u64;
    let mut tone = 0u64;
    let mut tick = tokio::time::interval(Duration::from_millis(1000 / fps));
    let mut audio_due = 0u64;
    loop {
        tick.tick().await;
        // Video every frame's interval; sound in 40 ms parts in between.
        let t_video = frame * 1000 / fps;
        while o.sound && audio_due <= t_video {
            let pcm = camstead_cloudkeys::testing::tone(8000, 40, tone);
            tone += 320;
            let body: Vec<u8> = pcm.into_iter().map(mulaw).collect();
            write_part(s, o.chunked, "audio/g711u", start + audio_due as f64 / 1000.0, &body).await?;
            audio_due += 40;
        }
        let au = &aus[(frame as usize) % aus.len()];
        write_part(s, o.chunked, "video/x-h264", start + t_video as f64 / 1000.0, au).await?;
        stats.parts.fetch_add(1, Ordering::Relaxed);
        frame += 1;
    }
}

async fn write_part<S: tokio::io::AsyncWrite + Unpin>(s: &mut S, chunked: bool, kind: &str, ts: f64, body: &[u8]) -> std::io::Result<()> {
    let mut part = format!(
        "--data-boundary--\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nX-Timestamp: {ts:.3}\r\n\r\n",
        body.len()
    )
    .into_bytes();
    part.extend_from_slice(body);
    part.extend_from_slice(b"\r\n");
    if chunked {
        s.write_all(format!("{:x}\r\n", part.len()).as_bytes()).await?;
        s.write_all(&part).await?;
        s.write_all(b"\r\n").await?;
    } else {
        s.write_all(&part).await?;
    }
    s.flush().await
}

/// ITU G.711 µ-law of a 16-bit sample.
fn mulaw(pcm: i16) -> u8 {
    const BIAS: i32 = 0x84;
    let mut x = i32::from(pcm);
    let sign = if x < 0 {
        x = -x;
        0x80
    } else {
        0
    };
    x = (x + BIAS).min(32635 + BIAS);
    let mut exp = 7;
    let mut mask = 0x4000;
    while exp > 0 && x & mask == 0 {
        exp -= 1;
        mask >>= 1;
    }
    let mantissa = (x >> (exp + 3)) & 0x0f;
    !(sign | (exp << 4) | mantissa) as u8
}
