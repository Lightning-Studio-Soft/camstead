//! Tapo's own stream on TCP 8800 (go2rtc `pkg/tapo`, pytapo `media_stream`;
//! MIT, see `NOTICE`): what a battery camera, a camera behind an H200 or
//! H500 hub, and talk need, and what any Tapo camera serves.
//!
//! 1. `POST /stream` with a multipart body that never ends. The camera
//!    answers `401` with a Digest challenge; its `encrypt_type="3"` asks for
//!    the cloud password's SHA-256 (else MD5), as upper-case hex, as the
//!    Digest password of user `admin`. Some firmware asks for SHA-256 and
//!    takes only MD5 (pytapo): that's tried once on a fresh connection when
//!    the link names no hash. A camera behind a hub is the hub's stream
//!    with `?deviceId=` (and pytapo's `playerId`, `type=video`).
//! 2. `200` with `Key-Exchange: … nonce="…"`: every encrypted part is
//!    AES-128-CBC with key MD5(nonce ":" hash) and IV MD5(user ":" nonce)
//!    (`username="none"`: the camera's media encryption is off, and the key
//!    is TP-Link's fixed one, CVE-2022-37255, as go2rtc uses it).
//! 3. Requests and answers are JSON parts; `preview` starts the pictures and
//!    sound, `talk` opens the speaker. The camera's parts are MPEG-TS
//!    (`video/mp2t`): H.264 or H.265, G.711.
//!
//! The password never leaves the hub; the camera checks the hash.

use std::collections::VecDeque;
use std::time::Duration;

use bytes::Bytes;
use camstead_core::frames::{FrameCodec, FrameError, MediaUnit, SoundCodec, SoundFormat};
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tracing::debug;

use crate::client::{Guard, Timing, login_key};
use crate::crypto::{Cbc, Hash, md5_hex, nonce};
use crate::ts::{self, Demuxer, Unwrap, stream_type};

/// Links of this scheme go through [`crate::TapoStreams`].
pub const SCHEME: &str = "tapo";
const CLIENT_BOUNDARY: &str = "--client-stream-boundary--";
const DEVICE_BOUNDARY: &str = "--device-stream-boundary--";
/// The media key when a camera's media encryption is off (go2rtc).
const NO_ENCRYPTION_KEY: &str = "TPL075526460603";
/// A head or a part's headers longer than this is no camera's.
const HEAD_LIMIT: usize = 16 * 1024;
/// A part longer than this is no camera's either (a 4K keyframe is ~1 MB).
const PART_LIMIT: usize = 8 * 1024 * 1024;

/// Which of the camera's streams: `HD` (main) or `VGA` (sub).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    Hd,
    Vga,
}

impl Resolution {
    pub fn as_str(self) -> &'static str {
        match self {
            Resolution::Hd => "HD",
            Resolution::Vga => "VGA",
        }
    }
}

/// One stream's address: `tapo://host:8800/stream?channel=0&resolution=HD`,
/// with `&child=<device id>` for a camera behind a hub and `&hash=…` once
/// the hash the camera takes is known. Never a login.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub host: String,
    pub port: u16,
    /// The lens (0; a dual-lens camera's second is 1).
    pub channel: u8,
    pub resolution: Resolution,
    pub child: Option<String>,
    pub hash: Option<Hash>,
}

impl Link {
    pub fn url(&self) -> String {
        let mut q = format!("channel={}&resolution={}", self.channel, self.resolution.as_str());
        if let Some(c) = &self.child {
            q.push_str(&format!(
                "&child={}",
                percent_encoding::utf8_percent_encode(c, percent_encoding::NON_ALPHANUMERIC)
            ));
        }
        if let Some(h) = self.hash {
            q.push_str(&format!("&hash={}", h.as_str()));
        }
        format!("{SCHEME}://{}:{}/stream?{q}", self.host, self.port)
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let url = url::Url::parse(raw).ok()?;
        if url.scheme() != SCHEME || !url.username().is_empty() || url.password().is_some() {
            return None;
        }
        let mut link = Self {
            host: url.host_str()?.trim_start_matches('[').trim_end_matches(']').to_string(),
            port: url.port().unwrap_or(crate::client::Ports::default().stream),
            channel: 0,
            resolution: Resolution::Hd,
            child: None,
            hash: None,
        };
        for (k, v) in url.query_pairs() {
            match k.as_ref() {
                "channel" => link.channel = v.parse().ok()?,
                "resolution" => {
                    link.resolution = match v.as_ref() {
                        "VGA" => Resolution::Vga,
                        _ => Resolution::Hd,
                    }
                }
                "child" if !v.is_empty() => link.child = Some(v.into_owned()),
                "hash" => link.hash = Hash::parse(&v),
                _ => {}
            }
        }
        Some(link)
    }

    fn authority(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

/// Why a stream connection failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StreamError {
    #[error("the camera refused the TP-Link password")]
    Refused,
    /// Held by the guard (refused earlier, or blocked).
    #[error("{0}")]
    Held(crate::client::Error),
    #[error("camera unreachable: {0}")]
    Offline(String),
    /// The camera answered a request with an error (`-52407`: too many viewers).
    #[error("the camera declined ({0}: {what})", what = crate::client::describe(*.0))]
    Declined(i64),
    #[error("unexpected answer: {0}")]
    Bad(String),
    /// The camera ended the stream (a battery camera going back to sleep).
    #[error("the camera ended the stream")]
    Ended,
}

impl From<StreamError> for FrameError {
    fn from(e: StreamError) -> Self {
        match e {
            StreamError::Refused => FrameError::Refused("the camera refused the TP-Link password".into()),
            StreamError::Held(crate::client::Error::Locked { left_secs }) => {
                FrameError::LockedOut(Some(u32::try_from(left_secs).unwrap_or(u32::MAX)))
            }
            StreamError::Held(e) => FrameError::Refused(e.to_string()),
            e => FrameError::Failed(format!("tapo: {e}")),
        }
    }
}

impl From<StreamError> for camstead_core::driver::DriverError {
    fn from(e: StreamError) -> Self {
        use camstead_core::driver::DriverError;
        match e {
            StreamError::Refused => DriverError::AuthFailed,
            StreamError::Held(e) => e.into(),
            StreamError::Offline(m) => DriverError::Offline(m),
            e => DriverError::Other(e.to_string()),
        }
    }
}

/// An HTTP head: its status and headers.
#[derive(Debug)]
struct Head {
    status: u16,
    headers: Vec<(String, String)>,
}

impl Head {
    fn get(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// A status line, then headers. Some cameras put junk before the
    /// status line (`HTTP ERROR 401HTTP/1.0 200 OK`, pytapo).
    fn parse(raw: &[u8]) -> Option<Self> {
        let text = String::from_utf8_lossy(raw);
        let text = &text[text.find("HTTP/").unwrap_or(0)..];
        let mut lines = text.split("\r\n");
        let status = lines.next()?.split_whitespace().nth(1)?.parse().ok()?;
        let headers = lines
            .filter_map(|l| l.split_once(':'))
            .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
            .collect();
        Some(Self { status, headers })
    }
}

/// `key="value"` and `key=value` pairs of a header (a Digest challenge, a
/// key exchange), keys lower case.
pub fn params(header: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = header;
    while let Some(eq) = rest.find('=') {
        let key = rest[..eq]
            .rsplit(|c: char| c == ',' || c.is_whitespace())
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let after = &rest[eq + 1..];
        let (value, next) = if let Some(quoted) = after.strip_prefix('"') {
            match quoted.find('"') {
                Some(end) => (&quoted[..end], &quoted[end + 1..]),
                None => (quoted, ""),
            }
        } else {
            let end = after.find([',', ' ']).unwrap_or(after.len());
            (&after[..end], &after[end..])
        };
        if !key.is_empty() {
            out.push((key, value.to_string()));
        }
        rest = next;
    }
    out
}

fn param<'a>(list: &'a [(String, String)], key: &str) -> Option<&'a str> {
    list.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

/// The Digest answer to the stream's challenge: user `admin`, the hash as
/// the password, the URI `/stream` (pytapo signs it without the query).
pub fn digest(challenge: &[(String, String)], hashed: &str, cnonce: &str) -> Option<String> {
    let realm = param(challenge, "realm")?;
    let nonce = param(challenge, "nonce")?;
    let qop = param(challenge, "qop").unwrap_or("auth");
    let ha1 = md5_hex(format!("admin:{realm}:{hashed}").as_bytes());
    let ha2 = md5_hex(b"POST:/stream");
    let response = md5_hex(format!("{ha1}:{nonce}:00000001:{cnonce}:{qop}:{ha2}").as_bytes());
    let mut out = format!(
        "Digest username=\"admin\",realm=\"{realm}\",uri=\"/stream\",algorithm=MD5,nonce=\"{nonce}\",nc=00000001,cnonce=\"{cnonce}\",qop={qop},response=\"{response}\""
    );
    if let Some(opaque) = param(challenge, "opaque") {
        out.push_str(&format!(",opaque=\"{opaque}\""));
    }
    Some(out)
}

/// Reads a connection a piece at a time.
struct Reader {
    read: OwnedReadHalf,
    buf: Vec<u8>,
}

impl Reader {
    async fn fill(&mut self) -> Result<(), StreamError> {
        let mut chunk = [0u8; 16 * 1024];
        let n = self.read.read(&mut chunk).await.map_err(|e| StreamError::Offline(e.to_string()))?;
        if n == 0 {
            return Err(StreamError::Ended);
        }
        self.buf.extend_from_slice(&chunk[..n]);
        Ok(())
    }

    /// Everything up to and with `pattern`.
    async fn until(&mut self, pattern: &[u8], limit: usize) -> Result<Vec<u8>, StreamError> {
        let mut from = 0;
        loop {
            if let Some(i) = find(&self.buf[from..], pattern) {
                let end = from + i + pattern.len();
                return Ok(self.buf.drain(..end).collect());
            }
            if self.buf.len() > limit {
                return Err(StreamError::Bad("no end in sight".into()));
            }
            from = self.buf.len().saturating_sub(pattern.len());
            self.fill().await?;
        }
    }

    async fn exactly(&mut self, n: usize) -> Result<Vec<u8>, StreamError> {
        while self.buf.len() < n {
            self.fill().await?;
        }
        Ok(self.buf.drain(..n).collect())
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// One part of the camera's multipart answer.
#[derive(Debug)]
pub struct Part {
    pub content_type: String,
    /// Decrypted.
    pub data: Vec<u8>,
}

/// One logged-in connection to the stream.
pub struct Session {
    reader: Reader,
    write: OwnedWriteHalf,
    cipher: Cbc,
    boundary: Vec<u8>,
    timing: Timing,
    /// The hash the camera took.
    pub hash: Hash,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session").field("hash", &self.hash).finish_non_exhaustive()
    }
}

/// What a connection is for, as a hub's stream asks it (pytapo's `type`):
/// pictures, or a download (a picture now).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Video,
    Download,
}

impl Purpose {
    fn as_str(self) -> &'static str {
        match self {
            Purpose::Video => "video",
            Purpose::Download => "sdvod",
        }
    }
}

/// What a try at the login gave.
enum Try {
    In(Session),
    /// Refused with this hash.
    Refused(Hash),
}

/// Logs in to the stream `link` names: the guard first, then one try (two
/// when the camera asks for SHA-256, the link names no hash and the camera
/// refuses it: the MD5 one some firmware wants). `player`: the hub's id
/// for a hub's camera (pytapo's `playerId`).
pub async fn connect(
    link: &Link,
    password: &str,
    player: &str,
    purpose: Purpose,
    timing: &Timing,
    guard: &Guard,
) -> Result<Session, StreamError> {
    let login = login_key(&link.host, password);
    guard.check(&login, &link.host, timing.hold).map_err(StreamError::Held)?;
    let mut hash = link.hash;
    for _ in 0..2 {
        match attempt(link, password, hash, player, purpose, timing, guard).await? {
            Try::In(session) => {
                guard.accepted(&login, &link.host);
                return Ok(session);
            }
            Try::Refused(Hash::Sha256) if link.hash.is_none() && hash.is_none() => hash = Some(Hash::Md5),
            Try::Refused(_) => break,
        }
    }
    guard.refuse(&login);
    Err(StreamError::Refused)
}

async fn attempt(
    link: &Link,
    password: &str,
    hash: Option<Hash>,
    player: &str,
    purpose: Purpose,
    timing: &Timing,
    guard: &Guard,
) -> Result<Try, StreamError> {
    let tcp = tokio::time::timeout(timing.connect, TcpStream::connect(link.authority()))
        .await
        .map_err(|_| StreamError::Offline(format!("{} didn't answer", link.authority())))?
        .map_err(|e| StreamError::Offline(format!("{}: {e}", link.authority())))?;
    let _ = tcp.set_nodelay(true);
    let (read, mut write) = tcp.into_split();
    let mut reader = Reader { read, buf: Vec::new() };
    let mut path = "/stream".to_string();
    if let Some(child) = &link.child {
        let enc = |s: &str| percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string();
        path.push_str(&format!(
            "?deviceId={}&playerId={}&type={}",
            enc(child),
            enc(player),
            purpose.as_str()
        ));
    }
    let request = |auth: Option<&str>| {
        let mut r = format!(
            "POST {path} HTTP/1.1\r\nHost: {}\r\nContent-Type: multipart/mixed;boundary={CLIENT_BOUNDARY}\r\nConnection: keep-alive\r\nContent-Length: -1\r\n",
            link.authority()
        );
        if link.child.is_some() {
            r.push_str(&format!("X-Client-UUID: {player}\r\n"));
        }
        if let Some(a) = auth {
            r.push_str(&format!("Authorization: {a}\r\n"));
        }
        r.push_str("\r\n");
        r
    };
    let io = |e: std::io::Error| StreamError::Offline(e.to_string());
    let wait = timing.request;
    let step = async {
        write.write_all(request(None).as_bytes()).await.map_err(io)?;
        let head = Head::parse(&reader.until(b"\r\n\r\n", HEAD_LIMIT).await?).ok_or_else(|| StreamError::Bad("not HTTP".into()))?;
        skip_body(&mut reader, &head).await?;
        let challenge = head
            .get("WWW-Authenticate")
            .filter(|_| head.status == 401)
            .ok_or_else(|| StreamError::Bad(format!("{} to an unsigned request", head.status)))?;
        let challenge = params(challenge.trim_start_matches("Digest").trim_start_matches("digest"));
        let hash = hash.unwrap_or(if param(&challenge, "encrypt_type") == Some("3") {
            Hash::Sha256
        } else {
            Hash::Md5
        });
        let hashed = hash.of(password);
        let answer = digest(&challenge, &hashed, &nonce(12).to_ascii_lowercase())
            .ok_or_else(|| StreamError::Bad("a challenge without a nonce".into()))?;
        guard.sending();
        write.write_all(request(Some(&answer)).as_bytes()).await.map_err(io)?;
        let head = Head::parse(&reader.until(b"\r\n\r\n", HEAD_LIMIT).await?).ok_or_else(|| StreamError::Bad("not HTTP".into()))?;
        Ok::<_, StreamError>((head, hash, hashed))
    };
    let (head, hash, hashed) = tokio::time::timeout(wait, step)
        .await
        .map_err(|_| StreamError::Offline("the camera's stream didn't answer in time".into()))??;
    match head.status {
        200 => {}
        401 => return Ok(Try::Refused(hash)),
        s => return Err(StreamError::Bad(format!("{s} to the login"))),
    }
    let exchange = head.get("Key-Exchange").ok_or_else(|| StreamError::Bad("no key exchange".into()))?;
    let exchange = params(exchange);
    let nonce = param(&exchange, "nonce").ok_or_else(|| StreamError::Bad("no nonce in the key exchange".into()))?;
    let user = param(&exchange, "username").unwrap_or("admin");
    let cipher = if user == "none" {
        // Media encryption off: the camera's fixed key (go2rtc).
        Cbc::stream("none", nonce, NO_ENCRYPTION_KEY)
    } else {
        Cbc::stream(user, nonce, &hashed)
    };
    let boundary = head
        .get("Content-Type")
        .and_then(|ct| ct.split(';').find_map(|p| p.trim().strip_prefix("boundary=")))
        .map(|b| b.trim_matches('"').to_string())
        .unwrap_or_else(|| DEVICE_BOUNDARY.into());
    Ok(Try::In(Session {
        reader,
        write,
        cipher,
        boundary: boundary.into_bytes(),
        timing: *timing,
        hash,
    }))
}

async fn skip_body(reader: &mut Reader, head: &Head) -> Result<(), StreamError> {
    let n: usize = head.get("Content-Length").and_then(|v| v.parse().ok()).unwrap_or(0);
    if n > 0 && n < HEAD_LIMIT {
        reader.exactly(n).await?;
    }
    Ok(())
}

impl Session {
    /// One part of ours: a JSON request, or the talk's sound.
    async fn send_part(&mut self, content_type: &str, extra: &str, body: &[u8], trailing: bool) -> Result<(), StreamError> {
        let mut out = format!(
            "--{CLIENT_BOUNDARY}\r\nContent-Type: {content_type}\r\n{extra}Content-Length: {}\r\n\r\n",
            body.len()
        )
        .into_bytes();
        out.extend_from_slice(body);
        if trailing {
            out.extend_from_slice(b"\r\n");
        }
        self.write.write_all(&out).await.map_err(|e| StreamError::Offline(e.to_string()))
    }

    pub async fn request(&mut self, body: &Value) -> Result<(), StreamError> {
        let text = body.to_string();
        self.send_part("application/json", "", text.as_bytes(), true).await
    }

    /// The camera's next part, decrypted when it says so (go2rtc decrypts
    /// every `video/mp2t` part; pytapo reads `X-If-Encrypt`).
    pub async fn next_part(&mut self) -> Result<Part, StreamError> {
        self.reader.until(&self.boundary, PART_LIMIT).await?;
        let head = self.reader.until(b"\r\n\r\n", HEAD_LIMIT).await?;
        let text = String::from_utf8_lossy(&head);
        let header = |name: &str| {
            text.split("\r\n")
                .filter_map(|l| l.split_once(':'))
                .find(|(k, _)| k.trim().eq_ignore_ascii_case(name))
                .map(|(_, v)| v.trim().to_string())
        };
        let content_type = header("Content-Type").unwrap_or_default();
        let length: usize = header("Content-Length")
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| StreamError::Bad("a part without a length".into()))?;
        if length > PART_LIMIT {
            return Err(StreamError::Bad(format!("a part of {length} bytes")));
        }
        let data = self.reader.exactly(length).await?;
        let encrypted = match header("X-If-Encrypt").as_deref() {
            Some(v) => v.trim() == "1",
            None => content_type == "video/mp2t",
        };
        let data = if encrypted {
            self.cipher
                .decrypt(&data)
                .ok_or_else(|| StreamError::Bad("a part that doesn't decrypt (the password's hash?)".into()))?
        } else {
            data
        };
        Ok(Part { content_type, data })
    }

    /// Sends `body` and waits for the camera's answer: its `session_id`.
    async fn ask(&mut self, body: Value) -> Result<String, StreamError> {
        self.request(&body).await?;
        let wait = self.timing.request;
        tokio::time::timeout(wait, async {
            loop {
                let part = self.next_part().await?;
                if part.content_type != "application/json" {
                    continue;
                }
                let v: Value = serde_json::from_slice(&part.data).map_err(|e| StreamError::Bad(e.to_string()))?;
                if v["type"] != "response" {
                    continue;
                }
                let code = v["params"]["error_code"].as_i64().unwrap_or(0);
                if code != 0 {
                    return Err(StreamError::Declined(code));
                }
                let id = &v["params"]["session_id"];
                return Ok(id.as_str().map(str::to_string).unwrap_or_else(|| id.to_string()));
            }
        })
        .await
        .map_err(|_| StreamError::Offline("the camera didn't answer the request".into()))?
    }

    /// Starts the pictures and sound of `link`'s lens and resolution.
    pub async fn preview(&mut self, link: &Link) -> Result<String, StreamError> {
        self.ask(json!({
            "params": {
                "preview": {
                    "audio": ["default"],
                    "channels": [link.channel],
                    "resolutions": [link.resolution.as_str()],
                },
                "method": "get",
            },
            "seq": 1,
            "type": "request",
        }))
        .await
    }

    /// Opens the camera's speaker (go2rtc's talk request, echo cancelling).
    pub async fn talk(&mut self) -> Result<String, StreamError> {
        self.ask(json!({ "params": { "talk": { "mode": "aec" }, "method": "get" }, "seq": 3, "type": "request" }))
            .await
    }

    /// A picture of what the camera sees now: the download request with
    /// `media_type` 3 (pytapo's `getSnapshot`), answered with one
    /// `image/jpeg` part, then `stream_status` `finished`. `user`: the
    /// local API's `getUserID`.
    pub async fn picture(&mut self, channel: u8, user: &str, player: &str, now: i64) -> Result<Vec<u8>, StreamError> {
        self.request(&json!({
            "type": "request",
            "seq": 1,
            "params": {
                "download": {
                    "client_id": user.parse::<i64>().map(Value::from).unwrap_or_else(|_| Value::from(user)),
                    "channels": [channel],
                    "media_type": 3,
                    "start_time": now.to_string(),
                    "player_id": player,
                },
                "method": "get",
            },
        }))
        .await?;
        let wait = self.timing.request;
        tokio::time::timeout(wait, async {
            loop {
                let part = self.next_part().await?;
                match part.content_type.as_str() {
                    "image/jpeg" => return Ok(part.data),
                    "application/json" => {
                        let v: Value = serde_json::from_slice(&part.data).unwrap_or_default();
                        let code = v["params"]["error_code"].as_i64().unwrap_or(0);
                        if code != 0 {
                            return Err(StreamError::Declined(code));
                        }
                        if v["params"]["status"] == "finished" {
                            return Err(StreamError::Bad("no picture".into()));
                        }
                    }
                    _ => {}
                }
            }
        })
        .await
        .map_err(|_| StreamError::Offline("the camera sent no picture".into()))?
    }

    /// The speaker, while someone talks: the session the camera gave the
    /// `talk` request, and its sound as MPEG-TS with A-law in Tapo's stream
    /// type (go2rtc's backchannel). What the camera sends back meanwhile is
    /// read and dropped.
    pub fn into_talk(self, session: String) -> Talk {
        let Session { mut reader, write, .. } = self;
        let drain = tokio::spawn(async move {
            while reader.fill().await.is_ok() {
                reader.buf.clear();
            }
        });
        Talk {
            write,
            session,
            mux: ts::Muxer::new(&[stream_type::PCMA_TAPO]),
            started: false,
            pts: 0,
            drain,
        }
    }
}

/// The camera's speaker, through the stream ([`Session::into_talk`]).
pub struct Talk {
    write: OwnedWriteHalf,
    session: String,
    mux: ts::Muxer,
    started: bool,
    /// 90 kHz.
    pts: u64,
    drain: tokio::task::JoinHandle<()>,
}

impl Talk {
    /// A-law at 8 kHz, in one PES.
    pub async fn send(&mut self, alaw: &[u8]) -> Result<(), StreamError> {
        let mut ts = Vec::new();
        if !self.started {
            ts.extend(self.mux.tables());
            self.started = true;
        }
        ts.extend(self.mux.pes(0, self.pts, None, alaw, false));
        self.pts += alaw.len() as u64 * 90_000 / 8000;
        let head = format!(
            "--{CLIENT_BOUNDARY}\r\nContent-Type: audio/mp2t\r\nX-If-Encrypt: 0\r\nX-Session-Id: {}\r\nContent-Length: {}\r\n\r\n",
            self.session,
            ts.len()
        );
        let mut out = head.into_bytes();
        out.extend_from_slice(&ts);
        if self.drain.is_finished() {
            return Err(StreamError::Ended);
        }
        self.write.write_all(&out).await.map_err(|e| StreamError::Offline(e.to_string()))
    }

    pub async fn close(&mut self) {
        let _ = self.write.shutdown().await;
        self.drain.abort();
    }
}

impl Drop for Talk {
    fn drop(&mut self) {
        self.drain.abort();
    }
}

impl Session {
    /// The pictures and sound from here on, as the media engine takes them.
    pub fn units(self) -> BoxStream<'static, Result<MediaUnit, FrameError>> {
        struct State {
            session: Session,
            demux: Demuxer,
            clock: Unwrap,
            queue: VecDeque<MediaUnit>,
            done: bool,
            told: Vec<u8>,
        }
        let state = State {
            session: self,
            demux: Demuxer::new(),
            clock: Unwrap::default(),
            queue: VecDeque::new(),
            done: false,
            told: Vec::new(),
        };
        futures::stream::unfold(state, |mut s| async move {
            loop {
                if let Some(u) = s.queue.pop_front() {
                    return Some((Ok(u), s));
                }
                if s.done {
                    return None;
                }
                match s.session.next_part().await {
                    Err(StreamError::Ended) => return None,
                    Err(e) => {
                        s.done = true;
                        return Some((Err(e.into()), s));
                    }
                    Ok(part) if part.content_type == "video/mp2t" => {
                        for pes in s.demux.push(&part.data) {
                            if !units_of(&pes, &mut s.clock, &mut s.queue) && !s.told.contains(&pes.stream_type) {
                                s.told.push(pes.stream_type);
                                debug!(stream_type = pes.stream_type, "tapo: a stream left out");
                            }
                        }
                    }
                    Ok(part) if part.content_type == "application/json" => {
                        let v: Value = serde_json::from_slice(&part.data).unwrap_or_default();
                        if v["params"]["event_type"] == "stream_status" && v["params"]["status"] == "finished" {
                            debug!("tapo: the camera finished the stream");
                            return None;
                        }
                        let code = v["params"]["error_code"].as_i64().unwrap_or(0);
                        if code != 0 {
                            s.done = true;
                            return Some((Err(FrameError::from(StreamError::Declined(code))), s));
                        }
                    }
                    Ok(_) => {}
                }
            }
        })
        .boxed()
    }
}

/// The media units of one PES (false: a stream the hub doesn't take).
fn units_of(pes: &ts::Pes, clock: &mut Unwrap, out: &mut VecDeque<MediaUnit>) -> bool {
    let Some(t) = pes.decode_time() else { return true };
    let ts90k = clock.next(t);
    let data = || Bytes::copy_from_slice(&pes.data);
    match pes.stream_type {
        stream_type::H264 => out.push_back(MediaUnit::Video {
            codec: FrameCodec::H264,
            data: data(),
            ts90k,
        }),
        stream_type::H265 => out.push_back(MediaUnit::Video {
            codec: FrameCodec::H265,
            data: data(),
            ts90k,
        }),
        stream_type::PCMA_TAPO => out.push_back(MediaUnit::Audio {
            format: SoundFormat::g711(SoundCodec::Pcma, 8000),
            data: data(),
            ts90k,
        }),
        stream_type::PCMU_TAPO => out.push_back(MediaUnit::Audio {
            format: SoundFormat::g711(SoundCodec::Pcmu, 16000),
            data: data(),
            ts90k,
        }),
        stream_type::AAC => {
            let mut rest = &pes.data[..];
            let mut at = ts90k;
            while let Some((asc, unit)) = ts::adts(rest) {
                let length = (usize::from(rest[3] & 3) << 11) | (usize::from(rest[4]) << 3) | usize::from(rest[5] >> 5);
                let rate = [
                    96000u64, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
                ]
                .get(usize::from((rest[2] >> 2) & 0x0f))
                .copied()
                .unwrap_or(8000);
                out.push_back(MediaUnit::Audio {
                    format: SoundFormat {
                        codec: SoundCodec::Aac,
                        rate: rate as u32,
                        channels: ((rest[2] & 1) << 2) | (rest[3] >> 6),
                        asc,
                    },
                    data: Bytes::copy_from_slice(unit),
                    ts90k: at,
                });
                at += 1024 * 90_000 / rate;
                if length == 0 || length > rest.len() {
                    break;
                }
                rest = &rest[length..];
            }
        }
        _ => return false,
    }
    true
}

/// How long a stream may take to start.
pub const OPEN_WAIT: Duration = Duration::from_secs(10);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_carry_no_login() {
        let link = Link {
            host: "192.168.1.30".into(),
            port: 8800,
            channel: 0,
            resolution: Resolution::Vga,
            child: Some("80 2A/3F".into()),
            hash: Some(Hash::Sha256),
        };
        let url = link.url();
        assert_eq!(
            url,
            "tapo://192.168.1.30:8800/stream?channel=0&resolution=VGA&child=80%202A%2F3F&hash=sha256"
        );
        assert_eq!(Link::parse(&url), Some(link));
        assert_eq!(Link::parse("tapo://admin:pw@h:8800/stream"), None, "never a login");
        assert_eq!(Link::parse("rtsp://h/stream1"), None);
        let plain = Link::parse("tapo://10.0.0.5/stream").unwrap();
        assert_eq!(
            (plain.port, plain.resolution, plain.child, plain.hash),
            (8800, Resolution::Hd, None, None)
        );
    }

    #[test]
    fn challenges_and_key_exchanges_are_read() {
        let c = params(r#"Digest realm="TP-LINK IP-CAM",qop="auth",nonce="7d1c0b3f",opaque="64943214", encrypt_type="3""#);
        assert_eq!(param(&c, "realm"), Some("TP-LINK IP-CAM"));
        assert_eq!(param(&c, "encrypt_type"), Some("3"));
        let k = params(r#"Digest username="admin" padding="PKCS7_16" algorithm="AES_128_CBC" nonce="ABCDEF0123""#);
        assert_eq!((param(&k, "username"), param(&k, "nonce")), (Some("admin"), Some("ABCDEF0123")));
        let answer = digest(&c, "5F4DCC3B5AA765D61D8327DEB882CF99", "0a1b2c").unwrap();
        // RFC 2617's sum, by hand.
        let ha1 = md5_hex(b"admin:TP-LINK IP-CAM:5F4DCC3B5AA765D61D8327DEB882CF99");
        let ha2 = md5_hex(b"POST:/stream");
        let want = md5_hex(format!("{ha1}:7d1c0b3f:00000001:0a1b2c:auth:{ha2}").as_bytes());
        assert!(answer.contains(&format!("response=\"{want}\"")), "{answer}");
        assert!(answer.contains("uri=\"/stream\"") && answer.ends_with("opaque=\"64943214\""));
    }

    #[test]
    fn heads_with_junk_in_front() {
        let h = Head::parse(b"HTTP ERROR 401HTTP/1.0 200 OK\r\nKey-Exchange: nonce=\"1\"\r\n\r\n").unwrap();
        assert_eq!(h.status, 200);
        assert_eq!(h.get("key-exchange"), Some("nonce=\"1\""));
    }

    #[test]
    fn sound_and_pictures_become_units() {
        let mut clock = Unwrap::default();
        let mut out = VecDeque::new();
        let pes = |stream_type, pts, data: &[u8]| ts::Pes {
            pid: 0x100,
            stream_type,
            pts: Some(pts),
            dts: None,
            data: data.to_vec(),
        };
        assert!(units_of(&pes(stream_type::H265, 100, &[0, 0, 0, 1, 0x26, 1]), &mut clock, &mut out));
        assert!(units_of(&pes(stream_type::PCMU_TAPO, 100, &[0xff; 320]), &mut clock, &mut out));
        assert!(!units_of(&pes(0x81, 100, &[1]), &mut clock, &mut out), "AC-3 isn't taken");
        let adts = [0xff, 0xf1, 0x60, 0x40, 0x01, 0x5f, 0xfc, 1, 2, 3];
        let two: Vec<u8> = adts.iter().chain(adts.iter()).copied().collect();
        assert!(units_of(&pes(stream_type::AAC, 200, &two), &mut clock, &mut out));
        let got: Vec<_> = out.into_iter().collect();
        assert!(matches!(
            &got[0],
            MediaUnit::Video {
                codec: FrameCodec::H265,
                ..
            }
        ));
        match &got[1] {
            MediaUnit::Audio { format, .. } => assert_eq!((format.codec, format.rate), (SoundCodec::Pcmu, 16000)),
            u => panic!("{u:?}"),
        }
        let stamps: Vec<u64> = got[2..]
            .iter()
            .map(|u| match u {
                MediaUnit::Audio { ts90k, .. } => *ts90k,
                _ => 0,
            })
            .collect();
        assert_eq!(
            stamps[1] - stamps[0],
            1024 * 90_000 / 16_000,
            "the second AAC frame after the first"
        );
    }
}
