//! A fake bubble device (feature `fake`) for tests, the example and QA,
//! answering as go2rtc's `bubble` client expects (MIT): the HTTP answer,
//! the XML (padded with `#` to 1024 bytes, or not), the login (a wrong one
//! counted and answered `0`, then the connection closed), a stream opened
//! by channel and stream, then frames: the H.264 or H.265 test pattern
//! (`camstead_cloudkeys::testing`) at 10 a second and an A-law tone in
//! 40 ms pieces with the 36-byte sound header. Past `max_viewers`, the
//! "too many" frame, then the connection closed.

use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use camstead_cloudkeys::VideoCodec;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::proto;

#[derive(Debug, Clone)]
pub struct Options {
    pub user: String,
    pub password: String,
    /// The recorder's inputs (1: a camera).
    pub inputs: u32,
    /// The first input's main stream in H.265.
    pub h265_main: bool,
    pub sound: bool,
    /// The XML padded to 1024 bytes (some devices), or not (others).
    pub padded: bool,
    pub max_viewers: u32,
    /// ESeeCloud's newer stream instead (ADR 0090): `/livestream/11` and
    /// `/12` with Basic auth, `/snapshot?auth=`; `/bubble/live` is 404.
    pub livestream: bool,
    /// The newer stream's body in HTTP chunks.
    pub chunked: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            user: "admin".into(),
            password: "fake-bubble-0001".into(),
            inputs: 4,
            h265_main: false,
            sound: true,
            padded: true,
            max_viewers: 4,
            livestream: false,
            chunked: false,
        }
    }
}

/// The picture the newer stream's `/snapshot` answers.
pub const JPEG: &[u8] = &[
    0xff, 0xd8, 0xff, 0xe0, 0, 16, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0, 0xff, 0xd9,
];

#[derive(Debug, Default)]
pub struct Stats {
    pub sessions: AtomicU32,
    pub refused: AtomicU32,
    pub too_many: AtomicU32,
    pub viewers: AtomicU32,
    pub frames: AtomicU64,
    /// Every stream opened: (channel, stream).
    pub opened: Mutex<Vec<(u32, u32)>>,
    /// The newer stream's pictures served (ADR 0090).
    pub pictures: AtomicU32,
}

pub struct FakeBubble {
    pub addr: SocketAddr,
    pub stats: Arc<Stats>,
}

impl FakeBubble {
    pub async fn start(opts: Options) -> Self {
        Self::start_on(SocketAddr::new(IpAddr::from([127, 0, 0, 1]), 0), opts).await
    }

    pub async fn start_on(bind: SocketAddr, opts: Options) -> Self {
        let listener = TcpListener::bind(bind).await.expect("the fake's port");
        let addr = listener.local_addr().expect("bound");
        let stats = Arc::new(Stats::default());
        let opts = Arc::new(opts);
        {
            let stats = Arc::clone(&stats);
            tokio::spawn(async move {
                while let Ok((tcp, _)) = listener.accept().await {
                    let (stats, opts) = (Arc::clone(&stats), Arc::clone(&opts));
                    tokio::spawn(async move {
                        let _ = serve(tcp, &opts, &stats).await;
                    });
                }
            });
        }
        Self { addr, stats }
    }

    pub fn host(&self) -> String {
        format!("{}:{}", self.addr.ip(), self.addr.port())
    }

    pub fn opened(&self) -> Vec<(u32, u32)> {
        self.stats.opened.lock().expect("poisoned").clone()
    }
}

pub fn xml(o: &Options) -> String {
    let mut x = format!("<bubble version=\"1.0\" vin=\"{}\">", o.inputs);
    for i in 0..o.inputs {
        let main = if i == 0 && o.h265_main { "720p.265" } else { "720p.264" };
        x.push_str(&format!(
            "<vin{i} stream=\"2\"><stream0 name=\"{main}\" size=\"320x180\" x1=\"yes\" x2=\"yes\" x4=\"yes\" /><stream1 name=\"360p.264\" size=\"320x180\" x1=\"yes\" x2=\"yes\" x4=\"yes\" /><vin{i}>"
        ));
    }
    x.push_str("</bubble>");
    if o.padded {
        while x.len() < 1024 {
            x.push('#');
        }
    }
    x
}

async fn read_frame(tcp: &mut TcpStream) -> std::io::Result<(u8, Vec<u8>)> {
    let mut head = [0u8; 10];
    tcp.read_exact(&mut head).await?;
    if head[0] != proto::SYNC {
        return Err(std::io::Error::other("no sync byte"));
    }
    let len = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
    let mut payload = vec![0u8; len.saturating_sub(5).min(4096)];
    tcp.read_exact(&mut payload).await?;
    Ok((head[5], payload))
}

struct Viewer<'a>(&'a Stats);

impl Drop for Viewer<'_> {
    fn drop(&mut self) {
        self.0.viewers.fetch_sub(1, Ordering::SeqCst);
    }
}

async fn serve(mut tcp: TcpStream, o: &Options, stats: &Stats) -> std::io::Result<()> {
    // The request: its head, whatever it asks.
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if tokio::time::timeout(Duration::from_secs(5), tcp.read_exact(&mut byte))
            .await
            .is_err()
            || head.len() > 4096
        {
            return Ok(());
        }
        head.push(byte[0]);
    }
    if o.livestream {
        return serve_livestream(tcp, &String::from_utf8_lossy(&head), o, stats).await;
    }
    if !head.starts_with(b"GET /bubble/live") {
        tcp.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").await?;
        return Ok(());
    }
    stats.sessions.fetch_add(1, Ordering::SeqCst);
    tcp.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: video/bubble\r\nConnection: close\r\n\r\n")
        .await?;
    tcp.write_all(xml(o).as_bytes()).await?;
    let (kind, payload) = read_frame(&mut tcp).await?;
    let right = kind == proto::AUTH && proto::login_fields(&payload) == Some((o.user.clone(), o.password.clone()));
    let mut answer = [0u8; 44];
    answer[..4].copy_from_slice(&40u32.to_be_bytes());
    answer[4] = 3;
    answer[8] = u8::from(right);
    tcp.write_all(&proto::frame(proto::AUTH, proto::LOGIN_TICKET, &answer)).await?;
    if !right {
        stats.refused.fetch_add(1, Ordering::SeqCst);
        return Ok(());
    }
    if stats.viewers.fetch_add(1, Ordering::SeqCst) >= o.max_viewers {
        stats.viewers.fetch_sub(1, Ordering::SeqCst);
        stats.too_many.fetch_add(1, Ordering::SeqCst);
        tcp.write_all(&proto::frame(proto::TOO_MANY, 0, &[0u8; 4])).await?;
        return Ok(());
    }
    let _viewer = Viewer(stats);
    let (kind, payload) = read_frame(&mut tcp).await?;
    if kind != proto::OPEN || payload.len() < 12 {
        return Ok(());
    }
    let channel = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
    let stream = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
    stats.opened.lock().expect("poisoned").push((channel, stream));
    let codec = if channel == 0 && stream == 0 && o.h265_main {
        VideoCodec::H265
    } else {
        VideoCodec::H264
    };
    let aus = camstead_cloudkeys::testing::pattern(codec);
    let fps = u64::from(camstead_cloudkeys::testing::FPS);
    let ch = u8::try_from(channel).unwrap_or(0);
    let mut tick = tokio::time::interval(Duration::from_millis(1000 / fps));
    let (mut frame, mut tone, mut audio_due) = (0u64, 0u64, 0u64);
    loop {
        tick.tick().await;
        let t_video = frame * 1000 / fps;
        while o.sound && audio_due <= t_video {
            let pcm = camstead_cloudkeys::testing::tone(8000, 40, tone);
            tone += pcm.len() as u64;
            let samples: Vec<u8> = pcm.into_iter().map(camstead_cloudkeys::sound::alaw).collect();
            let p = proto::audio_payload(ch, "g711a", 8000, audio_due * 1000, &samples);
            tcp.write_all(&proto::frame(proto::MEDIA, u32::try_from(audio_due).unwrap_or(0), &p))
                .await?;
            audio_due += 40;
        }
        let au = &aus[(frame as usize) % aus.len()];
        let keyframe = frame % 10 == 0;
        let p = proto::video_payload(ch, keyframe, au);
        tcp.write_all(&proto::frame(proto::MEDIA, u32::try_from(t_video).unwrap_or(0), &p))
            .await?;
        stats.frames.fetch_add(1, Ordering::Relaxed);
        frame += 1;
        if frame % 20 == 0 {
            tcp.write_all(&proto::frame(proto::HEARTBEAT, 0, &[])).await?;
        }
    }
}

/// A body part, in a chunk of its own when the fake sends chunks.
async fn send(tcp: &mut TcpStream, chunked: bool, b: &[u8]) -> std::io::Result<()> {
    if chunked {
        tcp.write_all(format!("{:x}\r\n", b.len()).as_bytes()).await?;
        tcp.write_all(b).await?;
        tcp.write_all(b"\r\n").await
    } else {
        tcp.write_all(b).await
    }
}

/// ESeeCloud's newer stream (ADR 0090), as go2rtc's `eseecloud` source
/// reads it: the login as Basic auth, the description, `$` packets of RTP
/// with whole Annex B frames (the main stream H.265 when `h265_main`) and
/// A-law, stamped in microseconds.
async fn serve_livestream(mut tcp: TcpStream, head: &str, o: &Options, stats: &Stats) -> std::io::Result<()> {
    let path = head.split_whitespace().nth(1).unwrap_or_default().to_string();
    let auth = head.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case("authorization").then(|| v.trim().to_string())
    });
    let right = auth.as_deref() == Some(&format!("Basic {}", crate::livestream::basic(&o.user, &o.password)));
    let n = match path.as_str() {
        "/livestream/11" => 11,
        "/livestream/12" => 12,
        p if p.starts_with("/snapshot") => {
            let query_ok = p.contains(&format!(
                "auth={}",
                percent_encoding::utf8_percent_encode(&crate::livestream::basic(&o.user, &o.password), percent_encoding::NON_ALPHANUMERIC)
            ));
            if !(right && query_ok) {
                stats.refused.fetch_add(1, Ordering::SeqCst);
                return tcp.write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n").await;
            }
            stats.pictures.fetch_add(1, Ordering::SeqCst);
            tcp.write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n",
                    JPEG.len()
                )
                .as_bytes(),
            )
            .await?;
            return tcp.write_all(JPEG).await;
        }
        _ => return tcp.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").await,
    };
    if !right {
        stats.refused.fetch_add(1, Ordering::SeqCst);
        return tcp
            .write_all(b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"device\"\r\nContent-Length: 0\r\n\r\n")
            .await;
    }
    stats.sessions.fetch_add(1, Ordering::SeqCst);
    if stats.viewers.fetch_add(1, Ordering::SeqCst) >= o.max_viewers {
        stats.viewers.fetch_sub(1, Ordering::SeqCst);
        stats.too_many.fetch_add(1, Ordering::SeqCst);
        return tcp
            .write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n")
            .await;
    }
    let _viewer = Viewer(stats);
    stats.opened.lock().expect("poisoned").push((0, u32::from(n == 12)));
    let codec = if n == 11 && o.h265_main {
        VideoCodec::H265
    } else {
        VideoCodec::H264
    };
    let te = if o.chunked { "Transfer-Encoding: chunked\r\n" } else { "" };
    tcp.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\n{te}Connection: close\r\n\r\n").as_bytes())
        .await?;
    let name = if codec == VideoCodec::H265 { "H265" } else { "H264" };
    let mut desc = format!("v=0\r\ns=livestream\r\nm=video 96 {name}/90000\r\n");
    if o.sound {
        desc.push_str("m=audio 97 G711/8000\r\n");
    }
    desc.push_str("\r\n");
    send(&mut tcp, o.chunked, desc.as_bytes()).await?;
    let aus = camstead_cloudkeys::testing::pattern(codec);
    let fps = u64::from(camstead_cloudkeys::testing::FPS);
    let mut tick = tokio::time::interval(Duration::from_millis(1000 / fps));
    // The device's clock: microseconds from an arbitrary start, near its
    // 32-bit wrap so the client's unwrapping is exercised.
    let start_us: u64 = u64::from(u32::MAX) - 1_500_000;
    let (mut frame, mut tone, mut audio_due, mut seq) = (0u64, 0u64, 0u64, 0u16);
    loop {
        tick.tick().await;
        let t_video = frame * 1000 / fps;
        while o.sound && audio_due <= t_video {
            let pcm = camstead_cloudkeys::testing::tone(8000, 40, tone);
            tone += pcm.len() as u64;
            let samples: Vec<u8> = pcm.into_iter().map(camstead_cloudkeys::sound::alaw).collect();
            let ts = ((start_us + audio_due * 1000) & u64::from(u32::MAX)) as u32;
            seq = seq.wrapping_add(1);
            send(&mut tcp, o.chunked, &crate::livestream::packet(97, seq, ts, &samples)).await?;
            audio_due += 40;
        }
        let au = &aus[(frame as usize) % aus.len()];
        let ts = ((start_us + t_video * 1000) & u64::from(u32::MAX)) as u32;
        seq = seq.wrapping_add(1);
        send(&mut tcp, o.chunked, &crate::livestream::packet(96, seq, ts, au)).await?;
        stats.frames.fetch_add(1, Ordering::Relaxed);
        frame += 1;
    }
}
