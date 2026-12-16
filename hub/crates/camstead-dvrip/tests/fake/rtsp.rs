//! The fake device's RTSP server, for QA: it takes Xiongmai's path with the
//! login inside (`/user=…&password=…&channel=N&stream=S.sdp?real_stream`),
//! checks that login as the device would, and relays the session to a
//! test pattern on mediamtx (which can't serve such a path: `=` and `&`
//! aren't allowed in its path names). Requests are rewritten to
//! mediamtx's path, answers back to this server's address; interleaved
//! RTP (`$` frames) passes through as it is. A refused login is answered
//! `401` here and never reaches mediamtx.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

/// What the front saw.
#[derive(Debug, Clone, Default)]
pub struct FrontStats {
    /// DESCRIBEs whose path login was right, by `channel/stream`.
    pub good: Vec<String>,
    pub refused: u32,
    pub not_found: u32,
}

/// The login a path must carry, and where a channel's stream is upstream.
pub trait Paths: Send + Sync + 'static {
    fn login_ok(&self, user: &str, password: &str) -> bool;
    fn upstream(&self, channel: u32, stream: u32) -> Option<String>;
}

pub struct Front {
    pub port: u16,
    stats: Arc<Mutex<FrontStats>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Front {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Front {
    pub fn stats(&self) -> FrontStats {
        self.stats.lock().unwrap().clone()
    }
}

pub async fn start(port: u16, upstream: u16, paths: Arc<dyn Paths>) -> Front {
    let listener = TcpListener::bind(("127.0.0.1", port)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let stats = Arc::new(Mutex::new(FrontStats::default()));
    let task = {
        let stats = Arc::clone(&stats);
        tokio::spawn(async move {
            while let Ok((sock, _)) = listener.accept().await {
                let (stats, paths) = (Arc::clone(&stats), Arc::clone(&paths));
                tokio::spawn(async move {
                    let _ = relay(sock, port, upstream, paths, stats).await;
                });
            }
        })
    };
    Front { port, stats, task }
}

enum Msg {
    /// `$`, channel, length, data: as it came.
    Interleaved(Vec<u8>),
    /// A request or answer: its head (lines) and body.
    Text(String, Vec<u8>),
}

async fn read_msg<R: tokio::io::AsyncRead + Unpin>(r: &mut BufReader<R>) -> std::io::Result<Msg> {
    let first = r.fill_buf().await?;
    if first.is_empty() {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    if first[0] == b'$' {
        let mut h = [0u8; 4];
        r.read_exact(&mut h).await?;
        let len = usize::from(u16::from_be_bytes([h[2], h[3]]));
        let mut out = h.to_vec();
        out.resize(4 + len, 0);
        r.read_exact(&mut out[4..]).await?;
        return Ok(Msg::Interleaved(out));
    }
    let mut head = String::new();
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).await? == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        let blank = line.trim().is_empty();
        head.push_str(&line);
        if blank && !head.trim().is_empty() {
            break;
        }
    }
    let len = head
        .lines()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim()
                .eq_ignore_ascii_case("content-length")
                .then(|| v.trim().parse::<usize>().ok())?
        })
        .unwrap_or(0);
    let mut body = vec![0u8; len];
    r.read_exact(&mut body).await?;
    Ok(Msg::Text(head, body))
}

fn with_length(head: &str, body: &[u8]) -> Vec<u8> {
    let mut out = String::new();
    for line in head.split("\r\n").filter(|l| !l.is_empty()) {
        if line.to_ascii_lowercase().starts_with("content-length:") {
            continue;
        }
        out.push_str(line);
        out.push_str("\r\n");
    }
    if !body.is_empty() {
        out.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    out.push_str("\r\n");
    let mut bytes = out.into_bytes();
    bytes.extend_from_slice(body);
    bytes
}

fn cseq(head: &str) -> String {
    head.lines()
        .find_map(|l| {
            l.split_once(':')
                .filter(|(k, _)| k.trim().eq_ignore_ascii_case("cseq"))
                .map(|(_, v)| v.trim().to_string())
        })
        .unwrap_or_else(|| "0".into())
}

fn decode(s: &str) -> String {
    percent_encoding::percent_decode_str(s).decode_utf8_lossy().into_owned()
}

/// One client connection: logged in by a path, and which stream it chose.
#[derive(Default)]
struct Conn {
    authorized: AtomicBool,
    /// Channel, stream and the upstream path it went to.
    chosen: Mutex<Option<(u32, u32, String)>>,
}

/// What a request's URI becomes upstream, or the status to answer here.
fn rewrite(uri: &str, upstream: u16, conn: &Conn, paths: &dyn Paths, stats: &Mutex<FrontStats>, describe: bool) -> Result<String, u16> {
    let rest = uri
        .strip_prefix("rtsp://")
        .and_then(|r| r.split_once('/'))
        .map(|(_, p)| p)
        .unwrap_or("");
    if let Some(xm) = rest.strip_prefix("user=").map(|r| format!("user={r}")) {
        let (head, tail) = xm.split_once(".sdp").unwrap_or((xm.as_str(), ""));
        let mut kv = std::collections::HashMap::new();
        for pair in head.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                kv.insert(k.to_string(), decode(v));
            }
        }
        let get = |k: &str| kv.get(k).cloned().unwrap_or_default();
        if !paths.login_ok(&get("user"), &get("password")) {
            stats.lock().unwrap().refused += 1;
            return Err(401);
        }
        conn.authorized.store(true, Ordering::SeqCst);
        let (channel, stream) = (get("channel").parse().unwrap_or(0), get("stream").parse().unwrap_or(0));
        let Some(path) = paths.upstream(channel, stream) else {
            stats.lock().unwrap().not_found += 1;
            return Err(404);
        };
        if describe {
            stats.lock().unwrap().good.push(format!("{channel}/{stream}"));
        }
        *conn.chosen.lock().unwrap() = Some((channel, stream, path.clone()));
        let tail = tail.strip_prefix("?real_stream").unwrap_or(tail);
        return Ok(format!("rtsp://127.0.0.1:{upstream}/{path}{tail}"));
    }
    if !conn.authorized.load(Ordering::SeqCst) {
        stats.lock().unwrap().refused += 1;
        return Err(401);
    }
    Ok(format!("rtsp://127.0.0.1:{upstream}/{rest}"))
}

/// Resolves when the stream the connection chose goes elsewhere upstream:
/// the encoder changed (the codec switch), and a camera's RTSP session
/// ends with it.
async fn encoder_changed(conn: &Conn, paths: &dyn Paths) {
    loop {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        let chosen = conn.chosen.lock().unwrap().clone();
        if let Some((channel, stream, path)) = chosen
            && paths.upstream(channel, stream).as_deref() != Some(path.as_str())
        {
            return;
        }
    }
}

async fn relay(client: TcpStream, port: u16, upstream: u16, paths: Arc<dyn Paths>, stats: Arc<Mutex<FrontStats>>) -> std::io::Result<()> {
    let up = TcpStream::connect(("127.0.0.1", upstream)).await?;
    let (cr, cw) = client.into_split();
    let (ur, mut uw) = up.into_split();
    let cw = Arc::new(tokio::sync::Mutex::new(cw));
    let conn = Conn::default();
    let back = {
        let cw = Arc::clone(&cw);
        tokio::spawn(async move {
            let mut ur = BufReader::new(ur);
            let (ours, theirs) = (format!("127.0.0.1:{port}"), format!("127.0.0.1:{upstream}"));
            while let Ok(m) = read_msg(&mut ur).await {
                let bytes = match m {
                    Msg::Interleaved(b) => b,
                    Msg::Text(head, body) => {
                        let body = String::from_utf8_lossy(&body).replace(&theirs, &ours).into_bytes();
                        with_length(&head.replace(&theirs, &ours), &body)
                    }
                };
                if cw.lock().await.write_all(&bytes).await.is_err() {
                    break;
                }
            }
        })
    };
    let forward = async {
        let mut cr = BufReader::new(cr);
        while let Ok(m) = read_msg(&mut cr).await {
            match m {
                Msg::Interleaved(b) => uw.write_all(&b).await?,
                Msg::Text(head, body) => {
                    let first = head.lines().next().unwrap_or("").to_string();
                    let mut parts = first.split_whitespace();
                    let (method, uri, version) = (
                        parts.next().unwrap_or(""),
                        parts.next().unwrap_or(""),
                        parts.next().unwrap_or("RTSP/1.0"),
                    );
                    match rewrite(uri, upstream, &conn, paths.as_ref(), &stats, method == "DESCRIBE") {
                        Ok(to) => {
                            let rest = head.split_once("\r\n").map(|(_, r)| r).unwrap_or("");
                            uw.write_all(&with_length(&format!("{method} {to} {version}\r\n{rest}"), &body))
                                .await?;
                        }
                        Err(status) => {
                            let reason = if status == 401 { "Unauthorized" } else { "Not Found" };
                            let reply = format!("RTSP/1.0 {status} {reason}\r\nCSeq: {}\r\n\r\n", cseq(&head));
                            cw.lock().await.write_all(reply.as_bytes()).await?;
                        }
                    }
                }
            }
        }
        Ok::<(), std::io::Error>(())
    };
    let r = tokio::select! {
        r = forward => r,
        () = encoder_changed(&conn, paths.as_ref()) => Ok(()),
    };
    back.abort();
    r
}
