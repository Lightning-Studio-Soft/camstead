//! Async Baichuan client: one TCP connection to port 9000, request/response
//! matching by (cmd, message id), and a broadcast channel for pushes.
//!
//! Protocol behaviour ported from reolink_aio (MIT, see NOTICE):
//! `baichuan/baichuan.py` (`send`, `login`, `_get_nonce`, `_decrypt`,
//! `subscribe_events`, `_keepalive_loop`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use bytes::{Bytes, BytesMut};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::net::tcp::OwnedWriteHalf;
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::JoinHandle;
use tracing::{debug, warn};

use super::codec::{self, CH_HOST, CH_PUSH, Class, Frame};
use super::crypto::{AesKey, bc_xor, md5_modern};
use super::events::{AlarmState, PrivacyState, parse_alarm_list, parse_privacy_list};
use super::xml::{self, Element};
use crate::error::{Error, Result};

pub const DEFAULT_PORT: u16 = 9000;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// A PTZ command the camera hasn't answered by now is tried again (the E1
/// Pro answers in 40–150 ms; when it chokes, a stop must keep trying).
const PTZ_TIMEOUT: Duration = Duration::from_secs(3);
const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(30);

/// Something the camera sent without being asked.
#[derive(Debug, Clone)]
pub enum Push {
    /// Current detection state of one or more channels (cmd 33).
    Alarm(Vec<AlarmState>),
    /// Privacy mode of one or more channels (cmd 623, or an unrequested 574).
    Privacy(Vec<PrivacyState>),
    /// Any other push, decrypted.
    Other { cmd_id: u32, xml: String },
    /// The connection closed; no more pushes will come from this client.
    Disconnected,
}

/// Port states read with cmd 37.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ports {
    pub http: Option<PortState>,
    pub https: Option<PortState>,
    pub rtsp: Option<PortState>,
    pub rtmp: Option<PortState>,
    pub onvif: Option<PortState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortState {
    pub port: u16,
    pub enabled: bool,
}

/// What the camera says about itself at login.
#[derive(Debug, Clone, Default)]
pub struct LoginInfo {
    pub device_type: Option<String>,
    pub channels: Option<u32>,
}

#[derive(Clone)]
pub struct Credentials {
    pub username: String,
    pub password: String,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials")
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .finish()
    }
}

struct Inner {
    host: String,
    writer: tokio::sync::Mutex<OwnedWriteHalf>,
    pending: Mutex<HashMap<(u32, u32), oneshot::Sender<Frame>>>,
    /// Requests answered in several frames (a snapshot's picture).
    streams: Mutex<HashMap<(u32, u32), mpsc::UnboundedSender<Frame>>>,
    counter: AtomicU32,
    aes: RwLock<Option<AesKey>>,
    pushes: broadcast::Sender<Push>,
    closed: AtomicBool,
    last_recv: Mutex<Instant>,
    events_active: AtomicBool,
    /// The session subscribed to pushes (cmd 31) and keeps it alive.
    subscribed: AtomicBool,
}

/// A logged-in Baichuan session. Cheap to clone; the connection closes when
/// the last clone is dropped.
#[derive(Clone)]
pub struct BaichuanClient {
    inner: Arc<Inner>,
    _tasks: Arc<TaskGuard>,
    login: Arc<LoginInfo>,
}

struct TaskGuard(Mutex<Vec<JoinHandle<()>>>);

impl Drop for TaskGuard {
    fn drop(&mut self) {
        for t in self.0.lock().expect("task guard poisoned").drain(..) {
            t.abort();
        }
    }
}

impl BaichuanClient {
    /// Connect and log in.
    pub async fn connect(host: &str, port: u16, creds: &Credentials) -> Result<Self> {
        let stream = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect((host, port)))
            .await
            .map_err(|_| Error::Timeout(CONNECT_TIMEOUT))?
            .map_err(|source| Error::Connect {
                host: host.to_string(),
                port,
                source,
            })?;
        stream.set_nodelay(true).ok();
        let (mut reader, writer) = stream.into_split();

        let (pushes, _) = broadcast::channel(64);
        let inner = Arc::new(Inner {
            host: host.to_string(),
            writer: tokio::sync::Mutex::new(writer),
            pending: Mutex::new(HashMap::new()),
            streams: Mutex::new(HashMap::new()),
            counter: AtomicU32::new(0),
            aes: RwLock::new(None),
            pushes,
            closed: AtomicBool::new(false),
            last_recv: Mutex::new(Instant::now()),
            events_active: AtomicBool::new(false),
            subscribed: AtomicBool::new(false),
        });

        let reader_inner = Arc::clone(&inner);
        let reader_task = tokio::spawn(async move {
            let mut buf = BytesMut::with_capacity(16 * 1024);
            loop {
                match reader.read_buf(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                *reader_inner.last_recv.lock().expect("poisoned") = Instant::now();
                loop {
                    match codec::try_parse(&mut buf) {
                        Ok(Some(frame)) => reader_inner.dispatch(frame),
                        Ok(None) => break,
                        Err(e) => debug!(host = %reader_inner.host, "baichuan: {e}"),
                    }
                }
            }
            reader_inner.close();
        });

        let client = BaichuanClient {
            inner,
            _tasks: Arc::new(TaskGuard(Mutex::new(vec![reader_task]))),
            login: Arc::new(LoginInfo::default()),
        };
        let login = client.login(creds).await?;
        Ok(BaichuanClient {
            login: Arc::new(login),
            ..client
        })
    }

    pub fn host(&self) -> &str {
        &self.inner.host
    }

    pub fn login_info(&self) -> &LoginInfo {
        &self.login
    }

    pub fn is_closed(&self) -> bool {
        self.inner.closed.load(Ordering::SeqCst)
    }

    async fn login(&self, creds: &Credentials) -> Result<LoginInfo> {
        // 1. Ask for the nonce with an empty legacy-class message.
        let reply = self.exchange(1, CH_HOST, Class::Legacy, Vec::new(), Vec::new()).await?;
        let xml = self.decrypt(&reply, true)?;
        let root = xml::parse(&xml)?;
        let nonce = root
            .text_of("nonce")
            .ok_or_else(|| Error::Protocol("no nonce in login reply".into()))?
            .to_string();
        *self.inner.aes.write().expect("poisoned") = Some(AesKey::derive(&nonce, &creds.password));

        // 2. Log in with hashed credentials, XOR-encrypted.
        let body = xml::login(
            &md5_modern(&format!("{}{nonce}", creds.username)),
            &md5_modern(&format!("{}{nonce}", creds.password)),
        );
        let reply = match self
            .exchange(1, CH_HOST, Class::Modern, Vec::new(), bc_xor(body.as_bytes(), CH_HOST))
            .await
        {
            Err(Error::Status { status: 401, .. }) => return Err(Error::AuthFailed),
            other => other?,
        };
        let xml = self.decrypt(&reply, true)?;
        let root = xml::parse(&xml)?;
        let info = root.find("DeviceInfo");
        Ok(LoginInfo {
            device_type: info.and_then(|d| d.text_of("type")).map(str::to_string),
            channels: info.and_then(|d| d.int_of("channelNum")).and_then(|n| u32::try_from(n).ok()),
        })
    }

    /// Send an AES-encrypted command and return the decrypted XML reply ("" if none).
    pub async fn request(&self, cmd_id: u32, channel: Option<u8>, body: &str) -> Result<String> {
        let ch_id = channel.map_or(CH_HOST, |c| c + 1);
        self.request_on(cmd_id, ch_id, channel, body).await
    }

    /// [`Self::request`] with its own limit (PTZ: a stuck command must fail
    /// fast so a stop can be tried again).
    pub async fn request_within(&self, cmd_id: u32, channel: Option<u8>, body: &str, limit: Duration) -> Result<String> {
        let ch_id = channel.map_or(CH_HOST, |c| c + 1);
        self.request_on_within(cmd_id, ch_id, channel, body, limit).await
    }

    async fn request_on(&self, cmd_id: u32, ch_id: u8, channel: Option<u8>, body: &str) -> Result<String> {
        self.request_on_within(cmd_id, ch_id, channel, body, REQUEST_TIMEOUT).await
    }

    async fn request_on_within(&self, cmd_id: u32, ch_id: u8, channel: Option<u8>, body: &str, limit: Duration) -> Result<String> {
        let key = self
            .inner
            .aes
            .read()
            .expect("poisoned")
            .clone()
            .ok_or_else(|| Error::Protocol("not logged in".into()))?;
        let ext = channel.map(xml::channel_extension).unwrap_or_default();
        let enc_ext = if ext.is_empty() { Vec::new() } else { key.encrypt(ext.as_bytes()) };
        let enc_body = if body.is_empty() {
            Vec::new()
        } else {
            key.encrypt(body.as_bytes())
        };
        let reply = self.exchange_within(cmd_id, ch_id, Class::Modern, enc_ext, enc_body, limit).await?;
        self.decrypt(&reply, false)
    }

    async fn exchange(&self, cmd_id: u32, ch_id: u8, class: Class, ext: Vec<u8>, body: Vec<u8>) -> Result<Frame> {
        self.exchange_within(cmd_id, ch_id, class, ext, body, REQUEST_TIMEOUT).await
    }

    async fn exchange_within(&self, cmd_id: u32, ch_id: u8, class: Class, ext: Vec<u8>, body: Vec<u8>, limit: Duration) -> Result<Frame> {
        if self.is_closed() {
            return Err(Error::Disconnected);
        }
        let counter = self.inner.counter.fetch_add(1, Ordering::SeqCst).wrapping_add(1) & 0x00ff_ffff;
        let mess_id = codec::full_mess_id(ch_id, counter);
        let (tx, rx) = oneshot::channel();
        self.inner.pending.lock().expect("poisoned").insert((cmd_id, mess_id), tx);

        let msg = codec::encode(cmd_id, ch_id, counter, class, &ext, &body);
        {
            let mut w = self.inner.writer.lock().await;
            if let Err(e) = w.write_all(&msg).await {
                self.inner.pending.lock().expect("poisoned").remove(&(cmd_id, mess_id));
                debug!(host = %self.inner.host, "baichuan write failed: {e}");
                self.inner.close();
                return Err(Error::Disconnected);
            }
        }

        let frame = match tokio::time::timeout(limit, rx).await {
            Ok(Ok(frame)) => frame,
            Ok(Err(_)) => return Err(Error::Disconnected),
            Err(_) => {
                self.inner.pending.lock().expect("poisoned").remove(&(cmd_id, mess_id));
                return Err(Error::Timeout(limit));
            }
        };
        if let Some(status) = frame.status()
            && !matches!(status, 200 | 201 | 300)
        {
            return Err(Error::Status { cmd: cmd_id, status });
        }
        Ok(frame)
    }

    fn decrypt(&self, frame: &Frame, expect_bc: bool) -> Result<String> {
        self.inner.decrypt(frame, expect_bc)
    }

    /// Subscribe to pushes (alarms etc.) and keep the subscription alive.
    /// The session subscribes once: later calls (an NVR's other channels)
    /// only get a receiver of their own.
    pub async fn subscribe(&self) -> Result<broadcast::Receiver<Push>> {
        let rx = self.inner.pushes.subscribe();
        if self.inner.subscribed.swap(true, Ordering::SeqCst) {
            return Ok(rx);
        }
        if let Err(e) = self.request_on(31, CH_PUSH, None, "").await {
            self.inner.subscribed.store(false, Ordering::SeqCst);
            return Err(e);
        }
        let inner = Arc::clone(&self.inner);
        let client = self.clone_weak();
        let task = tokio::spawn(async move {
            loop {
                let since = inner.last_recv.lock().expect("poisoned").elapsed();
                let wait = KEEPALIVE_INTERVAL.saturating_sub(since).max(Duration::from_millis(500));
                tokio::time::sleep(wait).await;
                if inner.closed.load(Ordering::SeqCst) {
                    break;
                }
                if inner.last_recv.lock().expect("poisoned").elapsed() < KEEPALIVE_INTERVAL {
                    continue;
                }
                let Some(client) = client.upgrade() else { break };
                let res = if inner.events_active.load(Ordering::SeqCst) {
                    client.request_on(93, CH_HOST, None, "").await // LinkType doubles as keepalive
                } else {
                    client.request_on(31, CH_PUSH, None, "").await
                };
                if let Err(e) = res {
                    debug!(host = %inner.host, "baichuan keepalive failed: {e}");
                }
            }
        });
        self._tasks.0.lock().expect("poisoned").push(task);
        Ok(rx)
    }

    fn clone_weak(&self) -> WeakClient {
        WeakClient {
            inner: Arc::downgrade(&self.inner),
            login: Arc::clone(&self.login),
        }
    }

    /// cmd 37: which of HTTP/HTTPS/RTSP/RTMP/ONVIF are switched on.
    pub async fn ports(&self) -> Result<Ports> {
        let xml = self.request(37, None, "").await?;
        Ok(parse_ports(&xml::parse(&xml)?))
    }

    /// cmd 36: switch a service on or off (`"http"`, `"https"`, `"rtsp"`, `"rtmp"`, `"onvif"`).
    pub async fn set_port_enabled(&self, port: &str, enable: bool) -> Result<()> {
        self.request(36, None, &xml::set_port(port, enable)).await.map(|_| ())
    }

    /// cmd 263: siren. `times = Some(n)` plays n times; `None` with `on` keeps it going.
    pub async fn siren(&self, channel: u8, on: bool, times: Option<u32>) -> Result<()> {
        self.request(263, Some(channel), &xml::siren(channel, on, times)).await.map(|_| ())
    }

    /// cmd 18: pan/tilt (`Left`, `RightUp`, ... or `Stop`), as reolink_aio's
    /// `set_ptz_command`. Much faster than HTTPS on the E1 Pro, whose TLS
    /// handshakes can take seconds.
    pub async fn ptz(&self, channel: u8, command: &str, speed: Option<u8>) -> Result<()> {
        self.request_within(18, Some(channel), &xml::ptz_control(channel, command, speed), PTZ_TIMEOUT)
            .await
            .map(|_| ())
    }

    /// cmd 19: go to a saved preset.
    pub async fn ptz_preset(&self, channel: u8, preset: u32) -> Result<()> {
        self.request(19, Some(channel), &xml::ptz_preset(channel, preset)).await.map(|_| ())
    }

    /// cmd 433: the pan and tilt motor positions (`pPos`, `tPos`).
    pub async fn ptz_position(&self, channel: u8) -> Result<(i64, i64)> {
        let xml = self.request(433, Some(channel), "").await?;
        let root = xml::parse(&xml)?;
        match (root.int_of("pPos"), root.int_of("tPos")) {
            (Some(p), Some(t)) => Ok((p, t)),
            _ => Err(Error::Protocol("no position in the PTZ reply".into())),
        }
    }

    /// cmd 109: a JPEG of the current frame (`main` full size, else the
    /// sub stream's), as reolink_aio's `snapshot`. No TLS handshake: on the
    /// E1 Pro an HTTPS `Snap` can stall the camera's video for seconds.
    pub async fn snapshot(&self, channel: u8, main: bool) -> Result<Bytes> {
        let body = xml::snap(channel, if main { "main" } else { "sub" });
        let (reply, picture) = self.request_payload(109, Some(channel), &body).await?;
        let size = xml::parse(&reply)?
            .int_of("pictureSize")
            .ok_or_else(|| Error::Protocol("no pictureSize in the snapshot reply".into()))?;
        if usize::try_from(size).ok() != Some(picture.len()) {
            return Err(Error::Protocol(format!(
                "snapshot: {} bytes, the camera said {size}",
                picture.len()
            )));
        }
        Ok(picture)
    }

    /// A request answered in several frames: the reply (XML), then binary
    /// payload frames, then an empty one. Returns the reply and the payload.
    async fn request_payload(&self, cmd_id: u32, channel: Option<u8>, body: &str) -> Result<(String, Bytes)> {
        if self.is_closed() {
            return Err(Error::Disconnected);
        }
        let key = self
            .inner
            .aes
            .read()
            .expect("poisoned")
            .clone()
            .ok_or_else(|| Error::Protocol("not logged in".into()))?;
        let ch_id = channel.map_or(CH_HOST, |c| c + 1);
        let ext = channel.map(xml::channel_extension).unwrap_or_default();
        let enc_ext = if ext.is_empty() { Vec::new() } else { key.encrypt(ext.as_bytes()) };
        let counter = self.inner.counter.fetch_add(1, Ordering::SeqCst).wrapping_add(1) & 0x00ff_ffff;
        let mess_id = codec::full_mess_id(ch_id, counter);
        let (tx, mut rx) = mpsc::unbounded_channel();
        self.inner.streams.lock().expect("poisoned").insert((cmd_id, mess_id), tx);
        let inner = Arc::clone(&self.inner);
        let _unregister = Unregister(move || {
            inner.streams.lock().expect("poisoned").remove(&(cmd_id, mess_id));
        });

        let msg = codec::encode(cmd_id, ch_id, counter, Class::Modern, &enc_ext, &key.encrypt(body.as_bytes()));
        {
            let mut w = self.inner.writer.lock().await;
            if let Err(e) = w.write_all(&msg).await {
                debug!(host = %self.inner.host, "baichuan write failed: {e}");
                self.inner.close();
                return Err(Error::Disconnected);
            }
        }
        let collect = async {
            let first = rx.recv().await.ok_or(Error::Disconnected)?;
            if let Some(status) = first.status()
                && !matches!(status, 200 | 201 | 300)
            {
                return Err(Error::Status { cmd: cmd_id, status });
            }
            let reply = self.decrypt(&first, false)?;
            let mut data = BytesMut::new();
            self.append_payload(&first, &mut data)?;
            loop {
                let frame = rx.recv().await.ok_or(Error::Disconnected)?;
                if frame.payload.is_empty() {
                    break; // the end
                }
                self.append_payload(&frame, &mut data)?;
            }
            Ok((reply, data.freeze()))
        };
        tokio::time::timeout(REQUEST_TIMEOUT, collect)
            .await
            .map_err(|_| Error::Timeout(REQUEST_TIMEOUT))?
    }

    /// A payload frame's bytes; its XML part may say the first `encryptLen`
    /// bytes are AES-encrypted.
    fn append_payload(&self, frame: &Frame, out: &mut BytesMut) -> Result<()> {
        if frame.payload.is_empty() {
            return Ok(());
        }
        let xml = self.decrypt(frame, false).unwrap_or_default();
        let encrypted = xml::parse(&xml.to_lowercase())
            .ok()
            .and_then(|root| root.int_of("encryptlen"))
            .and_then(|n| usize::try_from(n).ok())
            .map_or(0, |n| n.min(frame.payload.len()));
        if encrypted > 0 {
            let key = self
                .inner
                .aes
                .read()
                .expect("poisoned")
                .clone()
                .ok_or_else(|| Error::Protocol("not logged in".into()))?;
            out.extend_from_slice(&key.decrypt(&frame.payload[..encrypted]));
        }
        out.extend_from_slice(&frame.payload[encrypted..]);
        Ok(())
    }

    /// cmd 115: the camera's Wi-Fi signal, as reolink_aio's `get_wifi_signal`.
    pub async fn wifi_signal(&self, channel: u8) -> Result<i64> {
        let xml = self.request(115, Some(channel), "").await?;
        xml::parse(&xml)?
            .int_of("signal")
            .ok_or_else(|| Error::Protocol("no signal in the Wi-Fi reply".into()))
    }

    /// cmd 289: the floodlight's task (`FloodlightTask`: its mode, on-time
    /// after a detection, brightness and schedules), as reolink_aio's
    /// `get_floodlight`. The raw reply, for a read-modify-write.
    pub async fn floodlight_task(&self, channel: u8) -> Result<String> {
        self.request(289, Some(channel), "").await
    }

    /// cmd 290: a floodlight task, the camera's own reply with changes
    /// (reolink_aio's `set_floodlight`).
    pub async fn set_floodlight_task(&self, channel: u8, body: &str) -> Result<()> {
        self.request(290, Some(channel), body).await.map(|_| ())
    }

    /// cmd 23: reboot the device.
    pub async fn reboot(&self) -> Result<()> {
        self.request(23, None, "").await.map(|_| ())
    }

    /// cmd 574: whether privacy mode ("sleep") is on.
    pub async fn privacy(&self, channel: u8) -> Result<bool> {
        let xml = self.request(574, Some(channel), "").await?;
        xml::parse(&xml)?
            .int_of("sleep")
            .map(|sleep| sleep != 0)
            .ok_or_else(|| Error::Protocol("no sleep state in privacy reply".into()))
    }

    /// cmd 575: switch privacy mode, then read it back (as reolink_aio does).
    pub async fn set_privacy(&self, channel: u8, on: bool) -> Result<bool> {
        self.request(575, Some(channel), &xml::set_privacy(on)).await?;
        self.privacy(channel).await
    }
}

struct WeakClient {
    inner: std::sync::Weak<Inner>,
    login: Arc<LoginInfo>,
}

impl WeakClient {
    fn upgrade(&self) -> Option<BaichuanClient> {
        let inner = self.inner.upgrade()?;
        Some(BaichuanClient {
            inner,
            // Keepalive borrows the session only for one request; the owner keeps the tasks.
            _tasks: Arc::new(TaskGuard(Mutex::new(Vec::new()))),
            login: Arc::clone(&self.login),
        })
    }
}

impl Inner {
    fn dispatch(&self, frame: Frame) {
        let key = (frame.cmd_id, frame.mess_id);
        if let Some(tx) = self.pending.lock().expect("poisoned").remove(&key) {
            let _ = tx.send(frame);
            return;
        }
        if let Some(tx) = self.streams.lock().expect("poisoned").get(&key) {
            let _ = tx.send(frame);
            return;
        }
        // Unrequested: a push.
        let xml = match self.decrypt(&frame, false) {
            Ok(x) => x,
            Err(e) => {
                debug!(host = %self.host, cmd = frame.cmd_id, "baichuan push not decodable: {e}");
                return;
            }
        };
        if xml.is_empty() {
            return;
        }
        let push = if frame.cmd_id == 33 {
            match xml::parse(&xml) {
                Ok(root) => {
                    self.events_active.store(true, Ordering::SeqCst);
                    let states = parse_alarm_list(&root);
                    if states.is_empty() {
                        return; // e.g. a DayNightEvent list
                    }
                    Push::Alarm(states)
                }
                Err(e) => {
                    warn!(host = %self.host, "bad alarm push: {e}");
                    return;
                }
            }
        } else if let Some(states) = privacy_push(&frame, &xml) {
            debug!(host = %self.host, cmd = frame.cmd_id, ?states, "privacy push");
            Push::Privacy(states)
        } else {
            Push::Other { cmd_id: frame.cmd_id, xml }
        };
        let _ = self.pushes.send(push);
    }

    fn close(&self) {
        if self.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        self.pending.lock().expect("poisoned").clear(); // dropped senders fail waiting requests
        self.streams.lock().expect("poisoned").clear();
        let _ = self.pushes.send(Push::Disconnected);
    }

    fn decrypt(&self, frame: &Frame, expect_bc: bool) -> Result<String> {
        let enc = &frame.body[..];
        if enc.is_empty() {
            return Ok(String::new());
        }
        let offset = frame.ch_id();
        let marker = frame.marker;
        let is_bc_marker = frame.header_len == 20 && matches!(marker, [0x01, 0xdd] | [0x12, 0xdd]);
        let is_plain = marker == [0x00, 0xdd];

        let try_bc = || String::from_utf8(bc_xor(enc, offset)).ok();
        let try_aes = || {
            let key = self.aes.read().expect("poisoned").clone()?;
            String::from_utf8(key.decrypt(enc)).ok()
        };
        let try_plain = || String::from_utf8(enc.to_vec()).ok();

        let attempts: [&dyn Fn() -> Option<String>; 3] = if expect_bc || is_bc_marker {
            [&try_bc, &try_aes, &try_plain]
        } else if is_plain {
            [&try_plain, &try_aes, &try_bc]
        } else {
            [&try_aes, &try_bc, &try_plain]
        };
        for attempt in attempts {
            if let Some(text) = attempt()
                && text.trim_start().starts_with("<?xml")
            {
                return Ok(text);
            }
        }
        Err(Error::Protocol(format!(
            "can't decrypt cmd {} (marker {marker:02x?})",
            frame.cmd_id
        )))
    }
}

/// A privacy change pushed by the camera: cmd 623, or a 574 nobody asked for
/// (its channel is in the message id, as reolink_aio reads it).
fn privacy_push(frame: &Frame, xml: &str) -> Option<Vec<PrivacyState>> {
    let root = xml::parse(xml).ok()?;
    let states = match frame.cmd_id {
        623 => parse_privacy_list(&root),
        574 => {
            let channel = frame.ch_id().checked_sub(1).filter(|c| *c <= 100)?;
            vec![PrivacyState {
                channel,
                on: root.int_of("sleep")? != 0,
            }]
        }
        _ => return None,
    };
    (!states.is_empty()).then_some(states)
}

fn parse_ports(root: &Element) -> Ports {
    let mut ports = Ports::default();
    for proto in &root.children {
        let Some(base) = proto.name.strip_suffix("Port") else { continue };
        let key = base.to_lowercase();
        let port = proto
            .children
            .iter()
            .find(|c| c.name.to_lowercase().ends_with("port"))
            .and_then(|c| c.text.trim().parse().ok());
        let enabled = proto.child("enable").map(|e| e.text.trim() == "1");
        let (Some(port), Some(enabled)) = (port, enabled) else { continue };
        let state = Some(PortState { port, enabled });
        match key.as_str() {
            "http" => ports.http = state,
            "https" => ports.https = state,
            "rtsp" => ports.rtsp = state,
            "rtmp" => ports.rtmp = state,
            "onvif" => ports.onvif = state,
            _ => {}
        }
    }
    ports
}

/// Runs its closure when dropped (a request's cleanup on every exit path).
struct Unregister<F: FnMut()>(F);

impl<F: FnMut()> Drop for Unregister<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_port_states() {
        let xml = "<?xml version=\"1.0\" encoding=\"UTF-8\" ?><body><ServerPort version=\"1.1\"><serverPort>9000</serverPort><enable>0</enable></ServerPort><HttpPort version=\"1.1\"><httpPort>80</httpPort><enable>0</enable></HttpPort><HttpsPort version=\"1.1\"><httpsPort>443</httpsPort><enable>1</enable></HttpsPort><RtspPort version=\"1.1\"><rtspPort>554</rtspPort><enable>1</enable></RtspPort><OnvifPort version=\"1.1\"><onvifPort>8000</onvifPort><enable>1</enable></OnvifPort></body>";
        let p = parse_ports(&xml::parse(xml).unwrap());
        assert_eq!(p.https, Some(PortState { port: 443, enabled: true }));
        assert_eq!(p.http, Some(PortState { port: 80, enabled: false }));
        assert_eq!(p.rtsp.map(|s| s.port), Some(554));
        assert_eq!(p.rtmp, None);
    }

    fn frame(cmd_id: u32, ch_id: u8) -> Frame {
        Frame {
            cmd_id,
            mess_id: codec::full_mess_id(ch_id, 7),
            header_len: 24,
            marker: [200, 0],
            body: bytes::Bytes::new(),
            payload: bytes::Bytes::new(),
        }
    }

    #[test]
    fn classifies_privacy_pushes() {
        let sleep = |on: u8| {
            format!(
                "{}<body><sleepState version=\"1.1\"><sleep>{on}</sleep></sleepState></body>",
                xml::HEADER
            )
        };
        // An unrequested 574 carries its channel in the message id (channel + 1).
        assert_eq!(
            privacy_push(&frame(574, 1), &sleep(1)),
            Some(vec![PrivacyState { channel: 0, on: true }])
        );
        assert_eq!(privacy_push(&frame(574, CH_HOST), &sleep(1)), None);
        assert_eq!(
            privacy_push(&frame(623, CH_PUSH), &sleep(0)),
            Some(vec![PrivacyState { channel: 0, on: false }])
        );
        assert_eq!(privacy_push(&frame(33, CH_PUSH), &sleep(1)), None);
    }
}
