//! The hub's side of the protocol (feature `client`): a driver process and
//! the JSON-RPC connection to it, requests out on its stdin, answers and
//! notifications in on its stdout, its stderr handed to a callback line by
//! line. The hub (`camstead-extdriver`, which supervises drivers with it)
//! and the test kit both use it, so the kit checks drivers with the hub's
//! own client, its time limits and its stream address rule.

use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, oneshot, watch};

use crate::DriverError;
use crate::protocol::{self, Line, Message, RpcError};

/// How long the hub lets each call take.
pub mod timeouts {
    use std::time::Duration;
    pub const INITIALIZE: Duration = Duration::from_secs(10);
    /// The app's discovery waits for every driver: keep it short.
    pub const DISCOVER: Duration = Duration::from_secs(4);
    pub const PROBE: Duration = Duration::from_secs(3);
    /// A camera that has to switch services on can take a while.
    pub const CONNECT: Duration = Duration::from_secs(30);
    pub const RESTORE: Duration = Duration::from_secs(15);
    pub const STREAM_SOURCE: Duration = Duration::from_secs(10);
    pub const SNAPSHOT: Duration = Duration::from_secs(10);
    /// A stop must land fast (the hub's PTZ loop retries).
    pub const PTZ: Duration = Duration::from_secs(3);
    pub const CONTROL: Duration = Duration::from_secs(10);
    pub const SUBSCRIBE: Duration = Duration::from_secs(15);
    pub const CLOSE: Duration = Duration::from_secs(5);
    pub const SHUTDOWN: Duration = Duration::from_secs(5);
}

/// An RTSP address the media engine can use: `rtsp(s)://host…`, with no
/// credentials in it.
pub fn check_stream_url(raw: &str) -> Result<(), DriverError> {
    let u = url::Url::parse(raw).map_err(|e| DriverError::Other(format!("the driver gave a stream address that isn't a URL: {e}")))?;
    if !matches!(u.scheme(), "rtsp" | "rtsps") {
        return Err(DriverError::Other(format!("streams must be RTSP, not {}://", u.scheme())));
    }
    if u.host_str().is_none_or(str::is_empty) {
        return Err(DriverError::Other("the stream address has no host".into()));
    }
    if !u.username().is_empty() || u.password().is_some() {
        return Err(DriverError::Other(
            "the stream address has credentials in it; return them as username and password".into(),
        ));
    }
    Ok(())
}

/// How a driver is started.
#[derive(Clone, PartialEq, Eq)]
pub struct DriverCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Added to the hub's environment (tests, QA).
    pub envs: Vec<(String, String)>,
}

impl DriverCommand {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            envs: Vec::new(),
        }
    }

    /// The program's file name, for logs before the driver names its brand.
    pub fn short_name(&self) -> String {
        self.program
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.program.display().to_string())
    }
}

impl fmt::Debug for DriverCommand {
    // Environment values may be secrets: names only.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DriverCommand")
            .field("program", &self.program)
            .field("args", &self.args)
            .field("envs", &self.envs.iter().map(|(k, _)| k).collect::<Vec<_>>())
            .finish()
    }
}

/// Why a call failed.
#[derive(Debug, Clone, PartialEq)]
pub enum CallError {
    /// The driver answered with an error.
    Rpc(RpcError),
    /// No answer in time.
    Timeout(Duration),
    /// The driver isn't running (or closed its stdout).
    Closed,
}

impl fmt::Display for CallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CallError::Rpc(e) => write!(f, "{e}"),
            CallError::Timeout(t) => write!(f, "no answer in {} s", t.as_secs_f32()),
            CallError::Closed => f.write_str("the driver isn't running"),
        }
    }
}

/// A protocol mistake the driver made (the hub carries on; the kit fails).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Warning {
    /// A stdout line that isn't a JSON-RPC message (its length; never its
    /// content, which could hold a secret).
    NotJson { bytes: usize },
    /// A stdout line over [`protocol::MAX_LINE`].
    TooLong,
    /// A message without `"jsonrpc": "2.0"`.
    Unversioned,
    /// An answer to a request the hub didn't send (or gave up on).
    UnknownId,
    /// A request from the driver (protocol 1 has none).
    DriverRequest(String),
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Warning::NotJson { bytes } => write!(f, "a {bytes}-byte stdout line that isn't a JSON-RPC message"),
            Warning::TooLong => write!(f, "a stdout line over {} MiB", protocol::MAX_LINE >> 20),
            Warning::Unversioned => f.write_str("a message without \"jsonrpc\": \"2.0\""),
            Warning::UnknownId => f.write_str("an answer to no pending request (late, or a wrong id)"),
            Warning::DriverRequest(m) => write!(f, "a request from the driver ({m}); protocol 1 has none"),
        }
    }
}

type Pending = HashMap<u64, oneshot::Sender<Result<Value, RpcError>>>;

#[derive(Default)]
struct Health {
    last_heard: Option<Instant>,
    /// Calls that timed out since the driver last said anything.
    silent_timeouts: u32,
    warnings: Vec<Warning>,
}

/// The connection to one running driver process.
pub struct Conn {
    out: mpsc::UnboundedSender<Option<String>>,
    pending: Mutex<Pending>,
    next: AtomicU64,
    closed: watch::Sender<bool>,
    health: Mutex<Health>,
    started: Instant,
    pid: Option<u32>,
}

/// A started driver: its connection, the notifications it sends, and the
/// process (the caller waits on it and kills it).
pub struct Process {
    pub conn: Arc<Conn>,
    pub notifications: mpsc::UnboundedReceiver<(String, Value)>,
    pub child: Child,
}

/// Called with each line the driver writes to stderr.
pub type StderrSink = Arc<dyn Fn(&str) + Send + Sync>;

/// The longest stderr line passed on; the rest of it is dropped.
const MAX_LOG_LINE: usize = 4096;

/// A driver that has said nothing for this long while its calls time out
/// is hung (see [`Conn::hung`]).
const HUNG_AFTER: Duration = Duration::from_secs(60);

impl Conn {
    /// Starts the driver. Its stdin closing is its signal to exit.
    pub fn spawn(cmd: &DriverCommand, stderr: StderrSink) -> std::io::Result<Process> {
        let mut command = Command::new(&cmd.program);
        command
            .args(&cmd.args)
            .envs(cmd.envs.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        // Its own process group: Ctrl-C in the hub's terminal reaches the
        // hub, which then shuts the driver down in order.
        #[cfg(unix)]
        command.process_group(0);
        // Windows: CREATE_NEW_PROCESS_GROUP, which also leaves Ctrl+C out.
        #[cfg(windows)]
        command.creation_flags(0x0000_0200);
        let mut child = command.spawn()?;
        let stdin = child.stdin.take().expect("piped");
        let stdout = child.stdout.take().expect("piped");
        let child_err = child.stderr.take().expect("piped");
        let (out, mut lines) = mpsc::unbounded_channel::<Option<String>>();
        let (notes_tx, notifications) = mpsc::unbounded_channel();
        let conn = Arc::new(Conn {
            out,
            pending: Mutex::new(HashMap::new()),
            next: AtomicU64::new(1),
            closed: watch::Sender::new(false),
            health: Mutex::new(Health::default()),
            started: Instant::now(),
            pid: child.id(),
        });

        // Writer: one line at a time; `None` closes stdin.
        let w = Arc::clone(&conn);
        tokio::spawn(async move {
            let mut stdin = stdin;
            while let Some(Some(line)) = lines.recv().await {
                let ok =
                    stdin.write_all(line.as_bytes()).await.is_ok() && stdin.write_all(b"\n").await.is_ok() && stdin.flush().await.is_ok();
                if !ok {
                    w.mark_closed();
                    return;
                }
            }
        });

        // Reader: answers complete calls, notifications go to the channel.
        let r = Arc::clone(&conn);
        tokio::spawn(async move {
            let mut reader = BufReader::new(stdout);
            loop {
                match protocol::read_line(&mut reader, protocol::MAX_LINE).await {
                    Ok(Line::Text(t)) if t.trim().is_empty() => {}
                    Ok(Line::Text(t)) => r.received(&t, &notes_tx),
                    Ok(Line::TooLong) => r.warn(Warning::TooLong),
                    Ok(Line::Eof) | Err(_) => break,
                }
            }
            r.mark_closed();
        });

        // Stderr: the driver's log.
        tokio::spawn(async move {
            let mut reader = BufReader::new(child_err);
            loop {
                match protocol::read_line(&mut reader, MAX_LOG_LINE).await {
                    Ok(Line::Text(t)) => stderr(&t),
                    Ok(Line::TooLong) => stderr("(a log line over 4 KiB, dropped)"),
                    Ok(Line::Eof) | Err(_) => break,
                }
            }
        });

        Ok(Process {
            conn,
            notifications,
            child,
        })
    }

    fn received(&self, line: &str, notes: &mpsc::UnboundedSender<(String, Value)>) {
        {
            let mut h = self.health.lock().expect("poisoned");
            h.last_heard = Some(Instant::now());
            h.silent_timeouts = 0;
        }
        let (msg, versioned) = match Message::parse(line) {
            Ok(m) => m,
            Err(_) => return self.warn(Warning::NotJson { bytes: line.len() }),
        };
        if !versioned {
            self.warn(Warning::Unversioned);
        }
        match msg {
            // An error about a line the driver couldn't read has no id.
            Message::Response { id: Value::Null, .. } => {}
            Message::Response { id, outcome } => {
                let id = id.as_u64().or_else(|| id.as_str().and_then(|s| s.parse().ok()));
                let waiter = id.and_then(|id| self.pending.lock().expect("poisoned").remove(&id));
                match waiter {
                    Some(w) => {
                        let _ = w.send(outcome);
                    }
                    None => self.warn(Warning::UnknownId),
                }
            }
            Message::Notification { method, params } => {
                let _ = notes.send((method, params));
            }
            Message::Request { id, method, .. } => {
                self.warn(Warning::DriverRequest(method.chars().take(40).collect()));
                let _ = self.out.send(Some(
                    Message::Response {
                        id,
                        outcome: Err(RpcError::method_not_found(&method)),
                    }
                    .to_line(),
                ));
            }
        }
    }

    fn warn(&self, w: Warning) {
        let mut h = self.health.lock().expect("poisoned");
        if h.warnings.len() < 100 {
            h.warnings.push(w);
        }
    }

    fn mark_closed(&self) {
        self.closed.send_replace(true);
        // Waiting calls see the sender dropped: `Closed`.
        self.pending.lock().expect("poisoned").clear();
    }

    /// Sends `method` and waits up to `timeout` for the answer.
    pub async fn call(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, CallError> {
        if self.is_closed() {
            return Err(CallError::Closed);
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().expect("poisoned").insert(id, tx);
        if self.is_closed() || self.out.send(Some(Message::request(id, method, params).to_line())).is_err() {
            self.pending.lock().expect("poisoned").remove(&id);
            return Err(CallError::Closed);
        }
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(Ok(v))) => Ok(v),
            Ok(Ok(Err(e))) => Err(CallError::Rpc(e)),
            Ok(Err(_)) => Err(CallError::Closed),
            Err(_) => {
                self.pending.lock().expect("poisoned").remove(&id);
                self.health.lock().expect("poisoned").silent_timeouts += 1;
                Err(CallError::Timeout(timeout))
            }
        }
    }

    /// Writes a raw line (the kit sends broken ones on purpose).
    pub fn send_raw(&self, line: &str) -> bool {
        self.out.send(Some(line.to_string())).is_ok()
    }

    /// Closes the driver's stdin: it should exit.
    pub fn close_stdin(&self) {
        let _ = self.out.send(None);
    }

    pub fn is_closed(&self) -> bool {
        *self.closed.borrow()
    }

    /// Resolves once the driver closed its stdout (or stdin broke).
    pub async fn closed(&self) {
        let mut rx = self.closed.subscribe();
        let _ = rx.wait_for(|c| *c).await;
    }

    /// Three calls in a row timed out and the driver has said nothing for a
    /// minute: it's stuck, and the hub restarts it.
    pub fn hung(&self) -> bool {
        let h = self.health.lock().expect("poisoned");
        let quiet = h.last_heard.unwrap_or(self.started).elapsed();
        h.silent_timeouts >= 3 && quiet >= HUNG_AFTER
    }

    /// Protocol mistakes seen so far, cleared.
    pub fn take_warnings(&self) -> Vec<Warning> {
        std::mem::take(&mut self.health.lock().expect("poisoned").warnings)
    }

    pub fn pid(&self) -> Option<u32> {
        self.pid
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::protocol::codes;
    use serde_json::json;

    /// A POSIX shell for the scripted drivers: `sh` on the PATH, or Git for
    /// Windows' `bin\sh.exe` (which puts its own sed and printf on the
    /// PATH). None skips the test. (`camstead-extdriver`'s tests have a copy.)
    fn shell() -> Option<PathBuf> {
        let works = |p: &Path| {
            std::process::Command::new(p)
                .args(["-c", "exit 0"])
                .output()
                .is_ok_and(|o| o.status.success())
        };
        if works(Path::new("sh")) {
            return Some("sh".into());
        }
        #[cfg(windows)]
        for root in ["ProgramFiles", "ProgramW6432"].into_iter().filter_map(std::env::var_os) {
            let sh = PathBuf::from(root).join("Git").join("bin").join("sh.exe");
            if works(&sh) {
                return Some(sh);
            }
        }
        eprintln!("SKIPPED: no sh (on Windows, Git for Windows has one)");
        None
    }

    /// A "driver" written in sh: answers its first request with `answer`
    /// (`ID` replaced by the request's id), then whatever `then` does.
    fn sh(answer: &str, then: &str) -> Option<DriverCommand> {
        let script = format!(
            r#"read -r line; id=$(printf '%s' "$line" | sed 's/.*"id":\([0-9]*\).*/\1/'); printf '%s\n' '{answer}' | sed "s/ID/$id/"; {then}"#
        );
        Some(DriverCommand {
            program: shell()?,
            args: vec!["-c".into(), script],
            envs: vec![],
        })
    }

    fn quiet() -> StderrSink {
        Arc::new(|_| {})
    }

    #[tokio::test]
    async fn answers_errors_and_notifications() {
        let Some(cmd) = sh(
            r#"{"jsonrpc":"2.0","method":"event","params":{"camera":"c","detections":[]}}"#,
            r#"printf 'not json\n'; read -r l; printf '{"jsonrpc":"2.0","id":2,"error":{"code":-32000,"message":"bad password","data":{"kind":"auth_failed"}}}\n'; read -r l; printf '{"id":3,"result":{"match":true}}\n'; read -r l; exit 0"#,
        ) else {
            return;
        };
        let mut p = Conn::spawn(&cmd, quiet()).unwrap();
        // The first answer is a notification, so call 1 gets nothing yet.
        assert_eq!(
            p.conn.call("discover", json!({}), Duration::from_millis(300)).await,
            Err(CallError::Timeout(Duration::from_millis(300)))
        );
        let (method, params) = p.notifications.recv().await.unwrap();
        assert_eq!((method.as_str(), params), ("event", json!({ "camera": "c", "detections": [] })));
        match p.conn.call("connect", json!({}), Duration::from_secs(5)).await {
            Err(CallError::Rpc(e)) => assert_eq!(e.to_driver_error(), DriverError::AuthFailed),
            other => panic!("{other:?}"),
        }
        assert_eq!(
            p.conn.call("probe", json!({}), Duration::from_secs(5)).await,
            Ok(json!({ "match": true }))
        );
        assert_eq!(p.conn.take_warnings(), vec![Warning::NotJson { bytes: 8 }, Warning::Unversioned]);
        p.conn.close_stdin();
        assert!(p.child.wait().await.unwrap().success());
        p.conn.closed().await;
        assert_eq!(
            p.conn.call("probe", json!({}), Duration::from_secs(1)).await,
            Err(CallError::Closed)
        );
    }

    #[tokio::test]
    async fn a_dying_driver_fails_waiting_calls() {
        let Some(cmd) = sh("", "exit 3") else {
            return;
        };
        let mut p = Conn::spawn(&cmd, quiet()).unwrap();
        assert_eq!(
            p.conn.call("discover", json!({}), Duration::from_secs(5)).await,
            Err(CallError::Closed)
        );
        assert_eq!(p.child.wait().await.unwrap().code(), Some(3));
    }

    #[tokio::test]
    async fn requests_from_the_driver_are_refused() {
        let Some(cmd) = sh(
            r#"{"jsonrpc":"2.0","id":99,"method":"hello","params":{}}"#,
            r#"read -r reply; printf '%s\n' "$reply" >&2; read -r l"#,
        ) else {
            return;
        };
        let logged = Arc::new(Mutex::new(Vec::<String>::new()));
        let l = Arc::clone(&logged);
        let p = Conn::spawn(&cmd, Arc::new(move |line: &str| l.lock().unwrap().push(line.into()))).unwrap();
        let _ = p.conn.call("discover", json!({}), Duration::from_millis(200)).await;
        for _ in 0..100 {
            if !logged.lock().unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let reply: Value = serde_json::from_str(&logged.lock().unwrap()[0]).unwrap();
        assert_eq!(
            (reply["id"].clone(), reply["error"]["code"].clone()),
            (json!(99), json!(codes::METHOD_NOT_FOUND))
        );
        assert_eq!(p.conn.take_warnings(), vec![Warning::DriverRequest("hello".into())]);
    }

    #[test]
    fn env_values_stay_out_of_debug() {
        let cmd = DriverCommand {
            program: "/opt/acme".into(),
            args: vec![],
            envs: vec![("ACME_TOKEN".into(), "s3cret".into())],
        };
        let dbg = format!("{cmd:?}");
        assert!(dbg.contains("ACME_TOKEN") && !dbg.contains("s3cret"), "{dbg}");
        assert_eq!(cmd.short_name(), "acme");
    }

    #[test]
    fn stream_urls_are_rtsp_without_credentials() {
        assert!(check_stream_url("rtsp://10.0.0.2:554/live").is_ok());
        assert!(check_stream_url("rtsps://cam.local/live").is_ok());
        for bad in ["http://10.0.0.2/live", "rtsp://admin:pw@10.0.0.2/live", "rtsp:///x", "nope"] {
            assert!(check_stream_url(bad).is_err(), "{bad}");
        }
    }
}
