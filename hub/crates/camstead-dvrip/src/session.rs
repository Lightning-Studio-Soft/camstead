//! One DVRIP session: a TCP connection, logged in, kept alive.
//!
//! The login is the first thing on the connection (`LOGIN_REQ2`, message
//! 1000, with the Sofia hash); the device answers its session id and how
//! often it wants a keepalive (`AliveInterval`). Requests go one at a time
//! and each takes the next answer; alarms come unasked once the session
//! asked for them, so a reader task sorts what arrives. A request with no
//! answer in time ends the session (a late answer would be taken for the
//! next one's); so does a failed keepalive, the device closing it, or a
//! frame that isn't DVRIP. The next call logs in again.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::{broadcast, mpsc};
use tokio::task::AbortHandle;
use tracing::{debug, info, warn};

use crate::client::{Endpoint, Error, Guard, Timing, login_key};
use crate::events::Alarm;
use crate::frame::{Frame, MAX_PAYLOAD, msg, parse_session, read_frame, ret, ret_of, session_hex};
use crate::sofia;

/// What the login answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Login {
    pub session: u32,
    pub alive: Duration,
    /// `ChannelNum`.
    pub channels: Option<u32>,
    /// `DeviceType ` (sic, with a space): `IPC`, `NVR`, `DVR`, `HVR`…
    pub device_type: Option<String>,
}

impl Login {
    fn parse(v: &Value, header_session: u32) -> Self {
        let u = |k: &str| v[k].as_u64().and_then(|n| u32::try_from(n).ok());
        let device_type = ["DeviceType ", "DeviceType"]
            .iter()
            .find_map(|k| v[*k].as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        Self {
            session: parse_session(&v["SessionID"]).unwrap_or(header_session),
            alive: Duration::from_secs(u64::from(u("AliveInterval").filter(|n| *n > 0).unwrap_or(20).clamp(1, 60))),
            channels: u("ChannelNum"),
            device_type,
        }
    }
}

/// What the reader and the session share.
#[derive(Default)]
struct Shared {
    /// The request waiting for its answer.
    pending: Mutex<Option<mpsc::Sender<Frame>>>,
    /// Alarms to subscribers; `None` once the session ended.
    alarms: Mutex<Option<broadcast::Sender<Arc<Alarm>>>>,
    dead: AtomicBool,
}

impl Shared {
    fn end(&self, host: &str, why: &str) {
        if !self.dead.swap(true, Ordering::SeqCst) {
            info!(camera = %host, "DVRIP session ended ({why})");
        }
        self.alarms.lock().expect("poisoned").take();
        self.pending.lock().expect("poisoned").take();
    }
}

pub struct Conn {
    host: String,
    login: Login,
    seq: AtomicU32,
    writer: tokio::sync::Mutex<OwnedWriteHalf>,
    turn: tokio::sync::Mutex<()>,
    shared: Arc<Shared>,
    guarded: tokio::sync::Mutex<bool>,
    timing: Timing,
    tasks: Mutex<Vec<AbortHandle>>,
}

impl std::fmt::Debug for Conn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Conn")
            .field("host", &self.host)
            .field("session", &self.login.session)
            .finish_non_exhaustive()
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        for t in self.tasks.lock().expect("poisoned").drain(..) {
            t.abort();
        }
    }
}

/// The JSON login (python-dvr's `login`, go2rtc's `Login`).
fn login_body(username: &str, password: &str) -> Value {
    json!({ "EncryptType": "MD5", "LoginType": "DVRIP-Web", "PassWord": sofia::hash(password), "UserName": username })
}

impl Conn {
    /// Connects and logs in, unless the guard holds this login.
    pub async fn open(ep: &Endpoint, username: &str, password: &str, guard: &Guard, timing: Timing) -> Result<Arc<Conn>, Error> {
        let key = login_key(ep, username, password);
        let addr = ep.addr();
        if let Err(e) = guard.check(&key, &addr, timing.hold) {
            debug!(camera = %ep.host, "not logging in: {e}");
            return Err(e);
        }
        let stream = match tokio::time::timeout(timing.connect, TcpStream::connect(&addr)).await {
            Err(_) => return Err(Error::Offline("the camera didn't take the connection in time".into())),
            Ok(Err(e)) if e.kind() == std::io::ErrorKind::ConnectionRefused => return Err(Error::Unreachable(addr)),
            Ok(Err(e)) => return Err(Error::Offline(format!("connecting: {}", e.kind()))),
            Ok(Ok(s)) => s,
        };
        let _ = stream.set_nodelay(true);
        let (mut rd, mut wr) = stream.into_split();
        let frame = Frame::json(0, 0, msg::LOGIN, &login_body(username, password));
        let answer = tokio::time::timeout(timing.request, async {
            wr.write_all(&frame.encode()).await?;
            read_frame(&mut rd, MAX_PAYLOAD).await
        })
        .await
        .map_err(|_| Error::Offline("no answer to the login in time".into()))?
        .map_err(|e| Error::Offline(format!("the login: {}", e.kind())))?;
        let v = answer
            .json_body()
            .ok_or_else(|| Error::Bad("the login's answer isn't JSON".into()))?;
        let code = ret_of(&v).unwrap_or(-1);
        let minutes = timing.hold.as_secs() / 60;
        if ret::refuses_login(code) {
            guard.refuse(&key);
            warn!(
                camera = %ep.host,
                code,
                "the camera refused the login; not trying it again for {minutes} min (these boards lock logins out after a few wrong ones)"
            );
            return Err(Error::Refused);
        }
        if ret::locks(code) {
            guard.lock(&addr);
            warn!(
                camera = %ep.host,
                code,
                "the camera locked out logins from the hub (too many wrong ones); not trying any there for {minutes} min"
            );
            return Err(Error::Locked {
                left_secs: timing.hold.as_secs(),
            });
        }
        if !ret::is_ok(code) {
            return Err(Error::Declined(code));
        }
        guard.accepted(&key, &addr);
        let login = Login::parse(&v, answer.session);
        debug!(camera = %ep.host, session = login.session, alive = login.alive.as_secs(), "DVRIP logged in");
        let (alarms, _) = broadcast::channel(64);
        let shared = Arc::new(Shared {
            alarms: Mutex::new(Some(alarms)),
            ..Shared::default()
        });
        let conn = Arc::new(Conn {
            host: ep.host.clone(),
            login,
            seq: AtomicU32::new(1),
            writer: tokio::sync::Mutex::new(wr),
            turn: tokio::sync::Mutex::new(()),
            shared: Arc::clone(&shared),
            guarded: tokio::sync::Mutex::new(false),
            timing,
            tasks: Mutex::new(Vec::new()),
        });
        let reader = tokio::spawn(read_loop(rd, shared, ep.host.clone())).abort_handle();
        let keepalive = tokio::spawn(keep_alive(Arc::downgrade(&conn))).abort_handle();
        conn.tasks.lock().expect("poisoned").extend([reader, keepalive]);
        Ok(conn)
    }

    pub fn login(&self) -> &Login {
        &self.login
    }

    pub fn session_hex(&self) -> String {
        session_hex(self.login.session)
    }

    pub fn is_dead(&self) -> bool {
        self.shared.dead.load(Ordering::SeqCst)
    }

    /// Ends the session here (the device sees the connection close).
    pub fn kill(&self, why: &str) {
        self.shared.end(&self.host, why);
        for t in self.tasks.lock().expect("poisoned").drain(..) {
            t.abort();
        }
    }

    /// Sends `body` as `msg` and gathers the answer's frames until `done`
    /// says it's whole.
    pub async fn exchange(&self, msg: u16, body: &Value, mut done: impl FnMut(&[Frame]) -> bool) -> Result<Vec<Frame>, Error> {
        let _turn = self.turn.lock().await;
        if self.is_dead() {
            return Err(Error::Offline("the session ended".into()));
        }
        let (tx, mut rx) = mpsc::channel(16);
        *self.shared.pending.lock().expect("poisoned") = Some(tx);
        let frame = Frame::json(self.login.session, self.seq.fetch_add(1, Ordering::Relaxed), msg, body);
        let sent = tokio::time::timeout(self.timing.request, async {
            self.writer.lock().await.write_all(&frame.encode()).await
        })
        .await;
        if !matches!(sent, Ok(Ok(()))) {
            self.kill("a request couldn't be sent");
            return Err(Error::Offline("the connection to the camera failed".into()));
        }
        let deadline = tokio::time::Instant::now() + self.timing.request;
        let mut got = Vec::new();
        let result = loop {
            match tokio::time::timeout_at(deadline, rx.recv()).await {
                Ok(Some(f)) => {
                    if f.msg != msg.wrapping_add(1) {
                        debug!(camera = %self.host, asked = msg, answered = f.msg, "answered with another message id");
                    }
                    got.push(f);
                    if done(&got) {
                        break Ok(got);
                    }
                }
                Ok(None) => break Err(Error::Offline("the session ended".into())),
                Err(_) => {
                    self.kill(&format!("no answer to message {msg} in time"));
                    break Err(Error::Offline("the camera didn't answer in time".into()));
                }
            }
        };
        self.shared.pending.lock().expect("poisoned").take();
        result
    }

    /// A JSON request; its answer when `Ret` says it went.
    pub async fn request(&self, msg: u16, body: &Value) -> Result<Value, Error> {
        let frames = self.exchange(msg, body, |_| true).await?;
        let f = &frames[0];
        let v = f
            .json_body()
            .ok_or_else(|| Error::Bad(format!("the answer to message {msg} isn't JSON")))?;
        match ret_of(&v) {
            Some(c) if ret::is_ok(c) => Ok(v),
            Some(c) if ret::logged_out(c) => {
                self.kill("the camera says the session isn't logged in");
                Err(Error::Expired)
            }
            Some(c) if ret::forbidden(c) => Err(Error::Forbidden),
            Some(c) if ret::missing(c) => Err(Error::Missing(c)),
            Some(c) => Err(Error::Declined(c)),
            None => Err(Error::Bad(format!("the answer to message {msg} has no Ret"))),
        }
    }

    /// The device's alarms from now on (`AlarmSet` once per session). The
    /// receiver closes when the session ends.
    pub async fn alarms(&self) -> Result<broadcast::Receiver<Arc<Alarm>>, Error> {
        let mut guarded = self.guarded.lock().await;
        let rx = self
            .shared
            .alarms
            .lock()
            .expect("poisoned")
            .as_ref()
            .map(broadcast::Sender::subscribe)
            .ok_or_else(|| Error::Offline("the session ended".into()))?;
        if !*guarded {
            self.request(msg::GUARD, &json!({ "Name": "", "SessionID": self.session_hex() }))
                .await?;
            *guarded = true;
            info!(camera = %self.host, "DVRIP alarms: on");
        }
        Ok(rx)
    }

    /// Logs out (best effort) and closes.
    pub async fn logout(&self) {
        if !self.is_dead() {
            let body = json!({ "Name": "", "SessionID": self.session_hex() });
            let _ = tokio::time::timeout(Duration::from_secs(2), self.request(msg::LOGOUT, &body)).await;
        }
        self.kill("logged out");
    }
}

/// Sorts what arrives: alarms to subscribers, the rest to the request
/// waiting. Ends the session when the connection does.
async fn read_loop(mut rd: OwnedReadHalf, shared: Arc<Shared>, host: String) {
    let why = loop {
        match read_frame(&mut rd, MAX_PAYLOAD).await {
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break "the camera closed it".to_string(),
            Err(e) => break format!("{e}"),
            Ok(f) if f.msg == msg::ALARM => match f.json_body().as_ref().and_then(Alarm::parse) {
                Some(alarm) => {
                    if let Some(tx) = shared.alarms.lock().expect("poisoned").as_ref() {
                        let _ = tx.send(Arc::new(alarm));
                    }
                }
                None => debug!(camera = %host, "an alarm message without an alarm"),
            },
            Ok(f) => {
                let tx = shared.pending.lock().expect("poisoned").clone();
                match tx {
                    Some(tx) => {
                        let _ = tx.send(f).await;
                    }
                    None => debug!(camera = %host, msg = f.msg, "a message nobody asked for"),
                }
            }
        }
    };
    shared.end(&host, &why);
}

/// A keepalive every `AliveInterval`; one that fails ends the session.
async fn keep_alive(conn: Weak<Conn>) {
    loop {
        let Some(every) = conn.upgrade().map(|c| c.login.alive) else {
            return;
        };
        tokio::time::sleep(every).await;
        let Some(c) = conn.upgrade() else { return };
        if c.is_dead() {
            return;
        }
        let body = json!({ "Name": "KeepAlive", "SessionID": c.session_hex() });
        if let Err(e) = c.request(msg::KEEPALIVE, &body).await {
            c.kill(&format!("keepalive: {e}"));
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_login_answers() {
        let v =
            json!({ "AliveInterval": 21, "ChannelNum": 8, "DeviceType ": "NVR", "ExtraChannel": 0, "Ret": 100, "SessionID": "0x0000000B" });
        let l = Login::parse(&v, 0);
        assert_eq!(
            l,
            Login {
                session: 11,
                alive: Duration::from_secs(21),
                channels: Some(8),
                device_type: Some("NVR".into())
            }
        );
        let bare = Login::parse(&json!({ "Ret": 100, "AliveInterval": 0 }), 7);
        assert_eq!((bare.session, bare.alive), (7, Duration::from_secs(20)));
        assert!(
            !login_body("admin", "pw").to_string().contains("\"pw\""),
            "the hash, never the password"
        );
    }
}
