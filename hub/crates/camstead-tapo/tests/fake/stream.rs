//! The fake's stream port: Digest with the password's hash, the key
//! exchange, then MPEG-TS parts in real time, a picture, or the talk's
//! sound.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use camstead_tapo::crypto::{Cbc, Hash, md5_hex, nonce};
use camstead_tapo::stream::params;
use camstead_tapo::ts::{Demuxer, Muxer, stream_type};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::OwnedWriteHalf;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;

use super::Shared;

const DEVICE_BOUNDARY: &str = "--device-stream-boundary--";
const CLIENT_BOUNDARY: &[u8] = b"--client-stream-boundary--";

pub async fn serve(shared: Arc<Shared>, bind: &str) -> SocketAddr {
    let listener = TcpListener::bind(bind).await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((sock, _)) = listener.accept().await {
            let s = Arc::clone(&shared);
            tokio::spawn(async move {
                let _ = connection(s, sock).await;
            });
        }
    });
    addr
}

struct Reader {
    read: tokio::net::tcp::OwnedReadHalf,
    buf: Vec<u8>,
}

impl Reader {
    async fn until(&mut self, pat: &[u8]) -> Option<Vec<u8>> {
        loop {
            if let Some(i) = self.buf.windows(pat.len()).position(|w| w == pat) {
                return Some(self.buf.drain(..i + pat.len()).collect());
            }
            let mut chunk = [0u8; 8192];
            let n = self.read.read(&mut chunk).await.ok()?;
            if n == 0 {
                return None;
            }
            self.buf.extend_from_slice(&chunk[..n]);
        }
    }

    async fn exactly(&mut self, n: usize) -> Option<Vec<u8>> {
        while self.buf.len() < n {
            let mut chunk = [0u8; 8192];
            let got = self.read.read(&mut chunk).await.ok()?;
            if got == 0 {
                return None;
            }
            self.buf.extend_from_slice(&chunk[..got]);
        }
        Some(self.buf.drain(..n).collect())
    }
}

fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.split("\r\n")
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case(name))
        .map(|(_, v)| v.trim())
}

/// The child a request's `deviceId` names ("" for the device itself).
fn child_of(head: &str) -> Option<String> {
    let line = head.lines().next()?;
    let path = line.split_whitespace().nth(1)?;
    let query = path.split_once('?')?.1;
    query.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        (k == "deviceId").then(|| percent_encoding::percent_decode_str(v).decode_utf8_lossy().into_owned())
    })
}

type Writer = Arc<Mutex<OwnedWriteHalf>>;

async fn part(w: &Writer, content_type: &str, body: &[u8], cipher: Option<&Cbc>) -> std::io::Result<()> {
    let (data, encrypted) = match cipher {
        Some(c) => (c.encrypt(body), 1),
        None => (body.to_vec(), 0),
    };
    let mut out = format!(
        "--{DEVICE_BOUNDARY}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nX-If-Encrypt: {encrypted}\r\nX-Session-Id: 1\r\n\r\n",
        data.len()
    )
    .into_bytes();
    out.extend_from_slice(&data);
    out.extend_from_slice(b"\r\n");
    w.lock().await.write_all(&out).await
}

async fn connection(s: Arc<Shared>, sock: TcpStream) -> Option<()> {
    let (read, write) = sock.into_split();
    let w: Writer = Arc::new(Mutex::new(write));
    let mut r = Reader { read, buf: Vec::new() };
    let cfg = s.cfg();
    // Unsigned first: the challenge.
    let head = String::from_utf8_lossy(&r.until(b"\r\n\r\n").await?).to_string();
    let child = child_of(&head).unwrap_or_default();
    if !child.is_empty() && s.camera(&child).is_none() {
        w.lock()
            .await
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
            .await
            .ok()?;
        return None;
    }
    let digest_nonce = nonce(12).to_ascii_lowercase();
    let challenge = format!(
        "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Digest realm=\"TP-Link IP-Camera\", qop=\"auth\", nonce=\"{digest_nonce}\", opaque=\"0123abcd\"{}\r\nContent-Length: 0\r\n\r\n",
        if cfg.stream_sha256 { ", encrypt_type=\"3\"" } else { "" }
    );
    w.lock().await.write_all(challenge.as_bytes()).await.ok()?;
    let head = String::from_utf8_lossy(&r.until(b"\r\n\r\n").await?).to_string();
    let auth = header(&head, "Authorization").unwrap_or("");
    let answer = params(auth.trim_start_matches("Digest"));
    let get = |k: &str| answer.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
    let taken = if cfg.md5_only || !cfg.stream_sha256 {
        Hash::Md5
    } else {
        Hash::Sha256
    };
    let hashed = taken.of(&cfg.password);
    let ha1 = md5_hex(format!("admin:TP-Link IP-Camera:{hashed}").as_bytes());
    let ha2 = md5_hex(format!("POST:{}", get("uri")).as_bytes());
    let want = md5_hex(format!("{ha1}:{digest_nonce}:{}:{}:{}:{ha2}", get("nc"), get("cnonce"), get("qop")).as_bytes());
    {
        let mut st = s.state.lock().unwrap();
        st.stream_logins += 1;
        st.password_tries += 1;
    }
    if s.blocked().is_some() || get("username") != "admin" || get("uri") != "/stream" || get("response") != want {
        s.state.lock().unwrap().stream_refusals += 1;
        s.failed();
        w.lock()
            .await
            .write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n")
            .await
            .ok()?;
        return None;
    }
    let key_nonce = nonce(8);
    let ok = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: multipart/mixed;boundary={DEVICE_BOUNDARY}\r\nConnection: keep-alive\r\nKey-Exchange: Digest username=\"admin\" padding=\"PKCS7_16\" algorithm=\"AES_128_CBC\" nonce=\"{key_nonce}\"\r\nServer: fake-tapo\r\n\r\n"
    );
    w.lock().await.write_all(ok.as_bytes()).await.ok()?;
    let cipher = Cbc::stream("admin", &key_nonce, &hashed);
    let mut sender: Option<tokio::task::JoinHandle<()>> = None;
    let mut talk = Demuxer::new();
    let result = async {
        loop {
            r.until(CLIENT_BOUNDARY).await?;
            let head = String::from_utf8_lossy(&r.until(b"\r\n\r\n").await?).to_string();
            let length: usize = header(&head, "Content-Length")?.parse().ok()?;
            let body = r.exactly(length).await?;
            let content_type = header(&head, "Content-Type").unwrap_or("");
            if content_type == "audio/mp2t" {
                for pes in talk.push(&body) {
                    if pes.stream_type == stream_type::PCMA_TAPO {
                        s.state.lock().unwrap().talk_bytes += pes.data.len();
                    }
                }
                continue;
            }
            let v: Value = serde_json::from_slice(&body).unwrap_or_default();
            let seq = v["seq"].clone();
            let params = &v["params"];
            if params["preview"].is_object() {
                s.woke(&child);
                {
                    let mut st = s.state.lock().unwrap();
                    st.previews += 1;
                    st.viewers += 1;
                }
                let reply = json!({ "type": "response", "seq": seq, "params": { "error_code": 0, "session_id": "1" } });
                part(&w, "application/json", reply.to_string().as_bytes(), None).await.ok()?;
                let h265 = s.camera(&child).is_some_and(|c| c.h265);
                let vga = params["preview"]["resolutions"][0] == "VGA";
                let (s2, w2, c2) = (Arc::clone(&s), Arc::clone(&w), cipher.clone());
                let wake = if s.camera(&child).is_some_and(|c| c.battery) {
                    cfg.wake
                } else {
                    Duration::ZERO
                };
                sender = Some(tokio::spawn(async move {
                    tokio::time::sleep(wake).await;
                    let _ = send_pattern(&s2, &w2, &c2, h265, vga).await;
                }));
            } else if params["talk"].is_object() {
                s.state.lock().unwrap().talks += 1;
                let reply = json!({ "type": "response", "seq": seq, "params": { "error_code": 0, "session_id": "2" } });
                part(&w, "application/json", reply.to_string().as_bytes(), None).await.ok()?;
            } else if params["download"]["media_type"] == 3 {
                s.woke(&child);
                s.state.lock().unwrap().pictures += 1;
                let reply = json!({ "type": "response", "seq": seq, "params": { "error_code": 0, "session_id": "3" } });
                part(&w, "application/json", reply.to_string().as_bytes(), None).await.ok()?;
                part(&w, "image/jpeg", &cfg.picture, Some(&cipher)).await.ok()?;
                let done = json!({ "type": "notification", "params": { "event_type": "stream_status", "status": "finished" } });
                part(&w, "application/json", done.to_string().as_bytes(), None).await.ok()?;
            } else {
                let reply = json!({ "type": "response", "seq": seq, "params": { "error_code": -40210 } });
                part(&w, "application/json", reply.to_string().as_bytes(), None).await.ok()?;
            }
        }
    }
    .await;
    if let Some(t) = sender {
        t.abort();
        let mut st = s.state.lock().unwrap();
        st.viewers = st.viewers.saturating_sub(1);
    }
    result
}

/// The fixture's frames in a loop, in real time, as Tapo packs them: the
/// tables before each keyframe, each PES in a part of its own.
async fn send_pattern(s: &Shared, w: &Writer, cipher: &Cbc, h265: bool, _vga: bool) -> std::io::Result<()> {
    let pattern = if h265 { &s.pattern265 } else { &s.pattern };
    let mut mux = Muxer::new(&[pattern.video_type, stream_type::PCMA_TAPO]);
    let start = tokio::time::Instant::now();
    // The camera's clock starts somewhere near the end of its 33 bits.
    let base: u64 = (1 << 33) - 90_000 * 2;
    let mut lap = 0u64;
    loop {
        for f in &pattern.frames {
            let at = lap * pattern.length + f.at;
            tokio::time::sleep_until(start + Duration::from_micros(at * 1_000_000 / 90_000)).await;
            let pts = (base + at) & ((1 << 33) - 1);
            let mut ts = Vec::new();
            if f.video {
                let key = keyframe(&f.data, h265);
                if key {
                    ts.extend(mux.tables());
                }
                ts.extend(mux.pes(0, pts, Some(pts), &f.data, key));
            } else {
                ts.extend(mux.pes(1, pts, None, &f.data, false));
            }
            part(w, "video/mp2t", &ts, Some(cipher)).await?;
        }
        lap += 1;
    }
}

fn keyframe(au: &[u8], h265: bool) -> bool {
    let mut i = 0;
    while i + 4 < au.len() {
        if au[i] == 0 && au[i + 1] == 0 && au[i + 2] == 1 {
            let t = if h265 { (au[i + 3] >> 1) & 0x3f } else { au[i + 3] & 0x1f };
            if (h265 && (16..=23).contains(&t)) || (!h265 && t == 5) {
                return true;
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    false
}
