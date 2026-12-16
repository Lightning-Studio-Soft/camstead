//! `camstead-driver-kit`: runs an external camera driver and checks that it
//! speaks the driver protocol (`contracts/driver-protocol.md`) the way the
//! hub needs. One line per check, a summary, exit code 0 only when nothing
//! failed. It talks to the driver with the hub's own client (the driver
//! SDK's `client`, which `camstead-extdriver` uses), and checks streams
//! with a DESCRIBE as the hub's RTSP client sends it (`describe.rs`).
//!
//! ```text
//! camstead-driver-kit --host 127.0.0.1 --username admin --password test-pattern \
//!   --options '{"mainUrl":"rtsp://127.0.0.1:8554/qa"}' -- target/debug/examples/sample
//! ```
//!
//! It never sounds a siren unless told to (`--allow-siren`), never moves a
//! camera (PTZ gets a stop), and only reads privacy mode and the light.

mod describe;

use std::collections::BTreeSet;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use camstead_driver_sdk::client::{CallError, Conn, DriverCommand, StderrSink, Warning, check_stream_url, timeouts};
use camstead_driver_sdk::protocol::{self, CameraInfo, ErrorKind, codes, methods};
use camstead_driver_sdk::{Detection, StreamId};
use clap::Parser;
use serde_json::{Value, json};

#[derive(Parser)]
#[command(
    name = "camstead-driver-kit",
    version,
    about = "Checks that a camera driver speaks the Camstead driver protocol",
    after_help = "Example: camstead-driver-kit --host 192.168.1.20 --password … -- python3 my_driver.py"
)]
struct Cli {
    /// A camera to test with. Without it only the driver itself is checked.
    #[arg(long)]
    host: Option<String>,
    #[arg(long, default_value = "admin")]
    username: String,
    /// The camera's password (or CAMSTEAD_KIT_PASSWORD).
    #[arg(long, env = "CAMSTEAD_KIT_PASSWORD", default_value = "", hide_env_values = true)]
    password: String,
    /// What the user would type besides the address, as JSON, e.g.
    /// '{"mainUrl":"rtsp://…"}'.
    #[arg(long, default_value = "{}")]
    options: String,
    /// Skip the wrong-password check (for cameras that lock you out after
    /// failed logins).
    #[arg(long)]
    skip_bad_password: bool,
    /// Sound the siren for one second. Never on a camera near people
    /// without asking them first.
    #[arg(long)]
    allow_siren: bool,
    /// Seconds to wait for an event after subscribe.
    #[arg(long, default_value_t = 15)]
    events_wait: u64,
    /// Print the driver's log (its stderr) as it comes.
    #[arg(long, short)]
    verbose: bool,
    /// The driver and its arguments, after `--`.
    #[arg(last = true, required = true)]
    command: Vec<String>,
}

/// Brands built into the hub (and ONVIF, coming): a driver can't use them.
const BUILT_IN: [&str; 3] = ["reolink", "rtsp", "onvif"];
const BAD_PASSWORD: &str = "camstead-kit-wrong-password";
/// Passwords shorter than this aren't searched for in the driver's output.
const MIN_SEARCHED: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Pass,
    Fail,
    Skip,
    Warn,
}

#[derive(Default)]
struct Report {
    counts: [usize; 4],
}

impl Report {
    fn line(&mut self, o: Outcome, check: &str, detail: impl AsRef<str>) {
        let (tag, i) = match o {
            Outcome::Pass => ("PASS", 0),
            Outcome::Fail => ("FAIL", 1),
            Outcome::Skip => ("SKIP", 2),
            Outcome::Warn => ("WARN", 3),
        };
        self.counts[i] += 1;
        println!("{tag}  {check:<22} {}", detail.as_ref());
    }
    fn pass(&mut self, check: &str, detail: impl AsRef<str>) {
        self.line(Outcome::Pass, check, detail)
    }
    fn fail(&mut self, check: &str, detail: impl AsRef<str>) {
        self.line(Outcome::Fail, check, detail)
    }
    fn skip(&mut self, check: &str, detail: impl AsRef<str>) {
        self.line(Outcome::Skip, check, detail)
    }
    fn warn(&mut self, check: &str, detail: impl AsRef<str>) {
        self.line(Outcome::Warn, check, detail)
    }
}

/// Everything the driver said, to look for leaked passwords.
#[derive(Default)]
struct Heard {
    stderr: Vec<String>,
    payloads: Vec<String>,
    notes: Vec<(String, Value)>,
}

struct Kit {
    cli: Cli,
    conn: Arc<Conn>,
    heard: Arc<Mutex<Heard>>,
    report: Report,
}

fn ms(t: Instant) -> String {
    format!("{} ms", t.elapsed().as_millis())
}

/// Is this error "unsupported" (or "method not found")?
fn unsupported(e: &CallError) -> bool {
    matches!(e, CallError::Rpc(r) if r.kind() == Some(ErrorKind::Unsupported))
}

impl Kit {
    async fn call(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, CallError> {
        let r = self.conn.call(method, params, timeout).await;
        if let Ok(v) = &r {
            self.heard.lock().expect("poisoned").payloads.push(v.to_string());
        }
        r
    }

    fn redact(&self, text: &str) -> String {
        let mut t = text.to_string();
        for s in [self.cli.password.as_str(), BAD_PASSWORD] {
            if s.len() >= 3 {
                t = t.replace(s, "<password>");
            }
        }
        t
    }

    async fn run(&mut self, mut child: tokio::process::Child) -> bool {
        let about = self.handshake().await;
        let alive = about.is_some() && self.robustness().await;
        if alive {
            self.discovery().await;
            match self.cli.host.clone() {
                Some(host) => self.camera(&host, about.as_ref().expect("checked")).await,
                None => self
                    .report
                    .skip("camera checks", "no --host given: only the driver itself was checked"),
            }
        }
        self.protocol_hygiene();
        self.shutdown(&mut child).await;
        self.report.counts[1] == 0
    }

    async fn handshake(&mut self) -> Option<protocol::InitializeResult> {
        let t = Instant::now();
        let params = json!({ "protocol": protocol::PROTOCOL, "hub": "camstead-driver-kit" });
        let about = match self.call(methods::INITIALIZE, params, timeouts::INITIALIZE).await {
            Ok(v) => match serde_json::from_value::<protocol::InitializeResult>(v) {
                Ok(a) => a,
                Err(e) => {
                    self.report.fail("initialize", format!("malformed answer: {e}"));
                    return None;
                }
            },
            Err(e) => {
                self.report.fail("initialize", format!("{e}"));
                return None;
            }
        };
        let mut ok = true;
        if about.protocol != protocol::PROTOCOL {
            self.report.fail(
                "initialize",
                format!("protocol {}; the hub speaks {}", about.protocol, protocol::PROTOCOL),
            );
            ok = false;
        }
        if !protocol::valid_brand(&about.brand) {
            self.report.fail(
                "initialize",
                format!("brand {:?}: use 2-32 lowercase letters, digits, - and _", about.brand),
            );
            ok = false;
        } else if BUILT_IN.contains(&about.brand.as_str()) {
            self.report
                .fail("initialize", format!("brand {:?} is a built-in brand's id", about.brand));
            ok = false;
        }
        if about.name.trim().is_empty() {
            self.report.fail("initialize", "no display name");
            ok = false;
        }
        if ok {
            let port = about.discovery_port.map(|p| format!(", discovery port {p}")).unwrap_or_default();
            let version = about.version.as_deref().map(|v| format!(" {v}")).unwrap_or_default();
            self.report.pass(
                "initialize",
                format!(
                    "brand {:?}, {:?}{version}, protocol {}{port} ({})",
                    about.brand,
                    about.name,
                    about.protocol,
                    ms(t)
                ),
            );
        }
        ok.then_some(about)
    }

    /// Unknown methods and bad requests get errors, and the driver lives on.
    async fn robustness(&mut self) -> bool {
        match self.call("camstead.kitUnknownMethod", json!({}), Duration::from_secs(5)).await {
            Err(CallError::Rpc(e)) if e.code == codes::METHOD_NOT_FOUND => self.report.pass("unknown method", "method not found (-32601)"),
            Err(CallError::Rpc(e)) => self
                .report
                .fail("unknown method", format!("error {}; unknown methods must answer -32601", e.code)),
            Ok(_) => self.report.fail("unknown method", "answered as if it knew it"),
            Err(e) => self.report.fail("unknown method", format!("{e}")),
        }
        match self.call(methods::PROBE, json!({ "host": 42 }), Duration::from_secs(5)).await {
            Err(CallError::Rpc(e)) => self.report.pass("invalid params", format!("refused ({})", e.code)),
            Ok(_) => self.report.warn("invalid params", "accepted a host that is a number"),
            Err(e) => self.report.fail("invalid params", format!("{e}")),
        }
        self.conn.send_raw("{this isn't json");
        tokio::time::sleep(Duration::from_millis(200)).await;
        if self.conn.is_closed() {
            self.report.fail("bad line", "the driver exited after a line that isn't JSON");
            return false;
        }
        self.report.pass("bad line", "still running after a line that isn't JSON");
        true
    }

    async fn discovery(&mut self) {
        let t = Instant::now();
        match self.call(methods::DISCOVER, json!({}), timeouts::DISCOVER).await {
            Ok(v) => match serde_json::from_value::<protocol::DiscoverResult>(v) {
                Ok(r) => {
                    let found: Vec<String> = r
                        .devices
                        .iter()
                        .map(|d| format!("{}{}", d.host, d.name.as_deref().map(|n| format!(" ({n})")).unwrap_or_default()))
                        .collect();
                    if r.devices.iter().any(|d| d.host.trim().is_empty()) {
                        self.report.fail("discover", "a device with no host");
                    } else {
                        self.report
                            .pass("discover", format!("{} found: {} ({})", found.len(), found.join(", "), ms(t)));
                    }
                }
                Err(e) => self.report.fail("discover", format!("malformed answer: {e}")),
            },
            Err(e) if unsupported(&e) => self.report.skip("discover", "not supported"),
            Err(CallError::Timeout(_)) => self.report.fail(
                "discover",
                format!("no answer in {} s (the hub waits no longer)", timeouts::DISCOVER.as_secs()),
            ),
            Err(e) => self.report.fail("discover", format!("{e}")),
        }
        if let Some(host) = self.cli.host.clone() {
            let t = Instant::now();
            match self.call(methods::PROBE, json!({ "host": host }), timeouts::PROBE).await {
                Ok(v) => match v["match"].as_bool() {
                    Some(m) => self.report.pass(
                        "probe",
                        format!(
                            "{host} {} ({})",
                            if m { "is this brand's camera" } else { "isn't recognised" },
                            ms(t)
                        ),
                    ),
                    None => self.report.fail("probe", "the answer has no boolean \"match\""),
                },
                Err(e) if unsupported(&e) => self.report.skip("probe", "not supported"),
                Err(e) => self
                    .report
                    .fail("probe", format!("{e} (the hub waits {} s)", timeouts::PROBE.as_secs())),
            }
        }
    }

    fn connect_params(&self, camera: &str, host: &str, password: &str) -> Result<Value, String> {
        let options: Value = serde_json::from_str(&self.cli.options).map_err(|e| format!("--options isn't JSON: {e}"))?;
        Ok(json!({ "camera": camera, "host": host, "username": self.cli.username, "password": password, "options": options }))
    }

    async fn camera(&mut self, host: &str, _about: &protocol::InitializeResult) {
        if !self.cli.skip_bad_password {
            match self.connect_params("kit-wrong", host, BAD_PASSWORD) {
                Err(e) => return self.report.fail("connect", e),
                Ok(params) => match self.call(methods::CONNECT, params, timeouts::CONNECT).await {
                    Err(CallError::Rpc(e)) if e.kind() == Some(ErrorKind::AuthFailed) => self.report.pass("wrong password", "auth_failed"),
                    Err(CallError::Rpc(e)) => self.report.fail(
                        "wrong password",
                        format!("expected auth_failed, got {}", self.redact(&e.to_string())),
                    ),
                    Ok(_) => {
                        self.report.warn("wrong password", "the camera took a wrong password");
                        let _ = self.call(methods::CLOSE, json!({ "camera": "kit-wrong" }), timeouts::CLOSE).await;
                    }
                    Err(e) => self.report.fail("wrong password", format!("{e}")),
                },
            }
        } else {
            self.report.skip("wrong password", "--skip-bad-password");
        }

        let t = Instant::now();
        let params = match self.connect_params("kit-1", host, &self.cli.password.clone()) {
            Ok(p) => p,
            Err(e) => return self.report.fail("connect", e),
        };
        let raw = match self.call(methods::CONNECT, params, timeouts::CONNECT).await {
            Ok(v) => v,
            Err(e) => {
                return self
                    .report
                    .fail("connect", format!("{} (camera checks stop here)", self.redact(&e.to_string())));
            }
        };
        let info: CameraInfo = match serde_json::from_value(raw.clone()) {
            Ok(i) => i,
            Err(e) => return self.report.fail("connect", format!("malformed camera details: {e}")),
        };
        if !self.check_info(&raw, &info, t) {
            return;
        }

        let mut first_url = None;
        for s in &info.streams {
            let url = self.stream_source("kit-1", s.id).await;
            if first_url.is_none() {
                first_url = url;
            }
        }
        self.snapshots(&info).await;
        self.events(&info).await;
        self.controls(&info).await;
        self.restore(host, &raw, &info, first_url).await;
        self.close().await;
    }

    fn check_info(&mut self, raw: &Value, info: &CameraInfo, t: Instant) -> bool {
        if info.name.trim().is_empty() {
            self.report.fail("connect", "the camera has no name");
            return false;
        }
        if info.streams.is_empty() {
            self.report.fail("connect", "no streams: the hub needs at least one");
            return false;
        }
        let ids: BTreeSet<&str> = info.streams.iter().map(|s| s.id.as_str()).collect();
        if ids.len() != info.streams.len() {
            self.report.fail("connect", "a stream id appears twice");
            return false;
        }
        let c = &info.capabilities;
        let mut caps = Vec::new();
        if let Some(p) = &c.ptz {
            caps.push(format!(
                "ptz({})",
                [("pan", p.pan), ("tilt", p.tilt), ("zoom", p.zoom), ("presets", p.presets)]
                    .iter()
                    .filter(|(_, on)| *on)
                    .map(|(n, _)| *n)
                    .collect::<Vec<_>>()
                    .join("+")
            ));
        }
        for (name, on) in [
            ("siren", c.siren),
            ("light", c.light),
            ("snapshot", c.snapshot),
            ("privacy", c.privacy),
        ] {
            if on {
                caps.push(name.to_string());
            }
        }
        if !c.detections.is_empty() {
            caps.push(format!(
                "detections({})",
                c.detections.iter().map(|d| d.as_str()).collect::<Vec<_>>().join("+")
            ));
        }
        let streams: Vec<String> = info
            .streams
            .iter()
            .map(|s| format!("{} {} {}x{}", s.id.as_str(), s.codec, s.width, s.height))
            .collect();
        self.report.pass(
            "connect",
            format!(
                "{:?}{}; streams: {}; {} ({})",
                info.name,
                info.model.as_deref().map(|m| format!(" ({m})")).unwrap_or_default(),
                streams.join(", "),
                if caps.is_empty() {
                    "no capabilities".into()
                } else {
                    caps.join(", ")
                },
                ms(t)
            ),
        );
        for s in &info.streams {
            if !s.codec.eq_ignore_ascii_case("h264") && !s.codec.eq_ignore_ascii_case("h265") {
                self.report.fail(
                    "connect",
                    format!("stream {} is {}: the hub restreams H.264 and H.265 only", s.id.as_str(), s.codec),
                );
            }
        }
        let rc = &raw["capabilities"];
        let dropped: Vec<&str> = rc["detections"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .filter(|d| Detection::parse(d).is_none())
                    .collect()
            })
            .unwrap_or_default();
        if !dropped.is_empty() {
            self.report
                .warn("connect", format!("detection kinds the hub doesn't know: {}", dropped.join(", ")));
        }
        let extra = [("talk", "talk"), ("sdCard", "SD card"), ("alertWebhook", "alert webhooks")]
            .iter()
            .filter(|(k, _)| rc[*k].as_bool() == Some(true))
            .map(|(_, n)| *n)
            .collect::<Vec<_>>();
        if !extra.is_empty() {
            self.report
                .warn("connect", format!("protocol 1 has no {}: the hub turns them off", extra.join(", ")));
        }
        let pw = &self.cli.password;
        if pw.len() >= 3 && info.extra.to_string().contains(pw.as_str()) {
            self.report.fail(
                "connect",
                "extra holds the password: the hub keeps extra in plain JSON and passes the password itself",
            );
        }
        true
    }

    /// Returns the URL when it answered.
    async fn stream_source(&mut self, camera: &str, stream: StreamId) -> Option<String> {
        let check = format!("stream {}", stream.as_str());
        let t = Instant::now();
        let r = match self
            .call(
                methods::STREAM_SOURCE,
                json!({ "camera": camera, "stream": stream }),
                timeouts::STREAM_SOURCE,
            )
            .await
        {
            Ok(v) => match serde_json::from_value::<protocol::StreamSourceResult>(v) {
                Ok(r) => r,
                Err(e) => {
                    self.report.fail(&check, format!("malformed answer: {e}"));
                    return None;
                }
            },
            Err(e) => {
                self.report.fail(&check, self.redact(&e.to_string()));
                return None;
            }
        };
        if let Err(e) = check_stream_url(&r.url) {
            self.report.fail(&check, format!("{e}"));
            return None;
        }
        let url = url::Url::parse(&r.url).expect("checked");
        if url.scheme() == "rtsps" {
            self.report.skip(
                &check,
                format!("{}: the kit doesn't open RTSPS; the hub checks it when the camera is added", r.url),
            );
            return Some(r.url);
        }
        let user = r
            .username
            .clone()
            .filter(|u| !u.is_empty())
            .unwrap_or_else(|| self.cli.username.clone());
        let pass = r
            .password
            .clone()
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| self.cli.password.clone());
        match describe::probe(&url, &user, &pass).await {
            Ok(p) => {
                self.report.pass(
                    &check,
                    format!("{} answers DESCRIBE: {} {}x{} ({})", r.url, p.label, p.width, p.height, ms(t)),
                );
                Some(r.url)
            }
            Err(e) => {
                self.report.fail(&check, format!("{}: {}", r.url, self.redact(&e.to_string())));
                None
            }
        }
    }

    async fn snapshots(&mut self, info: &CameraInfo) {
        for s in &info.streams {
            let check = format!("snapshot {}", s.id.as_str());
            let t = Instant::now();
            match self
                .call(methods::SNAPSHOT, json!({ "camera": "kit-1", "stream": s.id }), timeouts::SNAPSHOT)
                .await
            {
                Ok(v) => {
                    let jpeg = v["jpeg"]
                        .as_str()
                        .and_then(|b| base64::engine::general_purpose::STANDARD.decode(b.trim()).ok());
                    match jpeg {
                        Some(j) if j.starts_with(&[0xff, 0xd8]) && j.ends_with(&[0xff, 0xd9]) => {
                            self.report.pass(&check, format!("{}-byte JPEG ({})", j.len(), ms(t)))
                        }
                        Some(_) => self.report.fail(&check, "not a JPEG (no FFD8 … FFD9)"),
                        None => self.report.fail(&check, "no base64 \"jpeg\" in the answer"),
                    }
                }
                Err(e) if unsupported(&e) && !info.capabilities.snapshot => self.report.skip(&check, "no snapshots (capabilities agree)"),
                Err(e) if unsupported(&e) => self.report.fail(&check, "capabilities say snapshot, the camera says unsupported"),
                Err(e) => self.report.fail(&check, self.redact(&e.to_string())),
            }
        }
    }

    async fn events(&mut self, info: &CameraInfo) {
        let detects = !info.capabilities.detections.is_empty();
        match self
            .call(methods::SUBSCRIBE, json!({ "camera": "kit-1" }), timeouts::SUBSCRIBE)
            .await
        {
            Ok(_) => self.report.pass("subscribe", "subscribed"),
            Err(e) if unsupported(&e) && detects => {
                return self
                    .report
                    .fail("subscribe", "capabilities list detections, subscribe says unsupported");
            }
            Err(e) if unsupported(&e) => return self.report.skip("subscribe", "no events (capabilities agree)"),
            Err(e) => return self.report.fail("subscribe", self.redact(&e.to_string())),
        }
        let t = Instant::now();
        let wait = Duration::from_secs(self.cli.events_wait);
        while t.elapsed() < wait {
            if self.heard.lock().expect("poisoned").notes.iter().any(|(m, _)| m == methods::EVENT) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let notes = self.heard.lock().expect("poisoned").notes.clone();
        let mut events = 0;
        let mut kinds = BTreeSet::new();
        let mut problems = Vec::new();
        let mut unknown = BTreeSet::new();
        for (method, params) in &notes {
            match method.as_str() {
                methods::EVENT => match serde_json::from_value::<protocol::EventParams>(params.clone()) {
                    Ok(ev) if ev.camera == "kit-1" => {
                        events += 1;
                        let (known, other) = ev.parse();
                        kinds.extend(known);
                        unknown.extend(other.into_iter().map(str::to_string));
                    }
                    Ok(ev) => problems.push(format!("an event for camera {:?}, which the kit never opened", ev.camera)),
                    Err(e) => problems.push(format!("a malformed event: {e}")),
                },
                methods::PRIVACY_CHANGED => {
                    if params["on"].as_bool().is_none() || params["camera"].as_str().is_none() {
                        problems.push("a privacy notification without camera and boolean on".into());
                    }
                }
                methods::EVENTS_ENDED => {
                    if params["camera"].as_str().is_none() {
                        problems.push("eventsEnded without a camera".into());
                    }
                }
                other => problems.push(format!("an unknown notification {other:?}")),
            }
        }
        for p in &problems {
            self.report.fail("events", p);
        }
        if !unknown.is_empty() {
            self.report.warn(
                "events",
                format!(
                    "kinds the hub doesn't know (ignored): {}",
                    unknown.into_iter().collect::<Vec<_>>().join(", ")
                ),
            );
        }
        if events > 0 {
            if problems.is_empty() {
                let seen: Vec<&str> = kinds.iter().map(|k| k.as_str()).collect();
                self.report.pass(
                    "events",
                    format!(
                        "{events} in {:.1} s, well formed (kinds seen: {})",
                        t.elapsed().as_secs_f32(),
                        seen.join(", ")
                    ),
                );
            }
        } else if detects {
            self.report.warn(
                "events",
                format!("none in {} s (walk past the camera, or raise --events-wait)", wait.as_secs()),
            );
        } else {
            self.report.skip("events", "none (the camera lists no detections)");
        }
    }

    async fn controls(&mut self, info: &CameraInfo) {
        let c = info.capabilities.clone();
        let t = Instant::now();
        match self
            .call(
                methods::PTZ,
                json!({ "camera": "kit-1", "request": { "action": "stop" } }),
                timeouts::PTZ,
            )
            .await
        {
            Ok(_) => self
                .report
                .pass("ptz", format!("stop answered ({}; the camera wasn't moved)", ms(t))),
            Err(e) if unsupported(&e) && c.ptz.is_none() => self.report.skip("ptz", "no PTZ (capabilities agree)"),
            Err(e) if unsupported(&e) => self.report.fail("ptz", "capabilities say PTZ, the camera says unsupported"),
            Err(CallError::Timeout(_)) => self
                .report
                .fail("ptz", format!("no answer in {} s: a stop must land fast", timeouts::PTZ.as_secs())),
            Err(e) => self.report.fail("ptz", self.redact(&e.to_string())),
        }
        if self.cli.allow_siren {
            let on = self
                .call(
                    methods::SIREN,
                    json!({ "camera": "kit-1", "on": true, "durationSeconds": 1 }),
                    timeouts::CONTROL,
                )
                .await;
            let off = self
                .call(methods::SIREN, json!({ "camera": "kit-1", "on": false }), timeouts::CONTROL)
                .await;
            match (on, off) {
                (Ok(_), Ok(_)) => self.report.pass("siren", "on for 1 s, then off"),
                (Err(e), _) if unsupported(&e) && !c.siren => self.report.skip("siren", "no siren (capabilities agree)"),
                (Err(e), _) if unsupported(&e) => self.report.fail("siren", "capabilities say siren, the camera says unsupported"),
                (Err(e), _) | (_, Err(e)) => self.report.fail("siren", self.redact(&e.to_string())),
            }
        } else {
            self.report.skip("siren", "not sounded (--allow-siren to try it)");
        }
        for (check, method, claimed) in [("privacy", methods::PRIVACY, c.privacy), ("light", methods::LIGHT, c.light)] {
            match self.call(method, json!({ "camera": "kit-1" }), timeouts::CONTROL).await {
                Ok(v) => match v["on"].as_bool() {
                    Some(on) => self
                        .report
                        .pass(check, format!("reads {} (not switched)", if on { "on" } else { "off" })),
                    None => self.report.fail(check, "the answer has no boolean \"on\""),
                },
                Err(e) if unsupported(&e) && !claimed => self.report.skip(check, "not supported (capabilities agree)"),
                Err(e) if unsupported(&e) => self.report.fail(check, "capabilities say yes, the camera says unsupported"),
                Err(e) => self.report.fail(check, self.redact(&e.to_string())),
            }
        }
    }

    async fn restore(&mut self, host: &str, raw: &Value, info: &CameraInfo, first_url: Option<String>) {
        let params = json!({
            "camera": "kit-2",
            "host": host,
            "username": self.cli.username,
            "password": self.cli.password,
            "extra": raw.get("extra").cloned().unwrap_or(Value::Null),
        });
        let t = Instant::now();
        match self.call(methods::RESTORE, params, timeouts::RESTORE).await {
            Ok(_) => {
                let stream = info.streams[0].id;
                let again = self
                    .call(
                        methods::STREAM_SOURCE,
                        json!({ "camera": "kit-2", "stream": stream }),
                        timeouts::STREAM_SOURCE,
                    )
                    .await;
                match (again.ok().and_then(|v| v["url"].as_str().map(str::to_string)), first_url) {
                    (Some(a), Some(b)) if a == b => self.report.pass("restore", format!("same stream from extra ({})", ms(t))),
                    (Some(a), Some(b)) => self.report.warn("restore", format!("restored stream {a} isn't {b}")),
                    (Some(_), None) => self.report.pass("restore", format!("restored ({})", ms(t))),
                    (None, _) => self.report.fail("restore", "the restored camera gives no stream"),
                }
                let _ = self.call(methods::CLOSE, json!({ "camera": "kit-2" }), timeouts::CLOSE).await;
            }
            Err(e) => self.report.fail("restore", self.redact(&e.to_string())),
        }
    }

    async fn close(&mut self) {
        match self.call(methods::CLOSE, json!({ "camera": "kit-1" }), timeouts::CLOSE).await {
            Ok(_) => self.report.pass("close", "closed"),
            Err(e) => return self.report.fail("close", self.redact(&e.to_string())),
        }
        match self
            .call(
                methods::STREAM_SOURCE,
                json!({ "camera": "kit-1", "stream": "sub" }),
                timeouts::STREAM_SOURCE,
            )
            .await
        {
            Err(CallError::Rpc(e)) if e.kind() == Some(ErrorKind::UnknownCamera) => {
                self.report.pass("closed camera", "refused (unknown_camera)")
            }
            Err(CallError::Rpc(e)) => self
                .report
                .warn("closed camera", format!("refused with {e}; unknown_camera lets the hub restore it")),
            Ok(_) => self.report.warn("closed camera", "the driver still answers for a closed camera"),
            Err(e) => self.report.fail("closed camera", format!("{e}")),
        }
    }

    fn protocol_hygiene(&mut self) {
        let warnings = self.conn.take_warnings();
        let mut kinds: Vec<String> = Vec::new();
        for w in &warnings {
            let s = w.to_string();
            if !kinds.contains(&s) {
                kinds.push(s);
            }
        }
        if warnings.iter().any(|w| !matches!(w, Warning::UnknownId)) {
            self.report.fail("stdout", format!("not only JSON-RPC 2.0: {}", kinds.join("; ")));
        } else if !warnings.is_empty() {
            self.report.warn("stdout", kinds.join("; "));
        } else {
            self.report.pass("stdout", "every line was a JSON-RPC 2.0 message");
        }
        let heard = self.heard.lock().expect("poisoned");
        let mut leaks = Vec::new();
        // Shorter ones match ordinary words in logs.
        for s in [self.cli.password.as_str(), BAD_PASSWORD] {
            if s.len() < MIN_SEARCHED {
                continue;
            }
            if heard.stderr.iter().any(|l| l.contains(s)) {
                leaks.push("its log (stderr)");
            }
            if heard.payloads.iter().any(|p| p.contains(s)) || heard.notes.iter().any(|(_, p)| p.to_string().contains(s)) {
                leaks.push("its answers");
            }
        }
        leaks.dedup();
        let lines = heard.stderr.len();
        drop(heard);
        if !leaks.is_empty() {
            self.report
                .fail("passwords", format!("a password shows in {}", leaks.join(" and ")));
        } else if self.cli.host.is_some() {
            let note = if self.cli.password.len() < MIN_SEARCHED {
                "; yours is too short to search for"
            } else {
                ""
            };
            self.report
                .pass("passwords", format!("none in its answers or its log ({lines} log lines{note})"));
        }
    }

    async fn shutdown(&mut self, child: &mut tokio::process::Child) {
        if self.conn.is_closed() {
            self.report.fail("shutdown", "the driver had already exited");
        } else {
            match self.call(methods::SHUTDOWN, json!({}), timeouts::SHUTDOWN).await {
                Ok(_) => self.report.pass("shutdown", "answered"),
                Err(e) => self.report.fail("shutdown", format!("{e}")),
            }
        }
        self.conn.close_stdin();
        match tokio::time::timeout(Duration::from_secs(5), child.wait()).await {
            Ok(Ok(s)) if s.success() => self.report.pass("exit", "exited with status 0"),
            Ok(Ok(s)) => self.report.warn("exit", format!("exited with {s}")),
            Ok(Err(e)) => self.report.fail("exit", format!("{e}")),
            Err(_) => {
                let _ = child.kill().await;
                self.report
                    .fail("exit", "still running 5 s after shutdown and stdin closing (killed)");
            }
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let cmd = DriverCommand {
        program: cli.command[0].clone().into(),
        args: cli.command[1..].to_vec(),
        envs: Vec::new(),
    };
    println!("camstead-driver-kit {}: {}", env!("CARGO_PKG_VERSION"), cli.command.join(" "));
    let heard = Arc::new(Mutex::new(Heard::default()));
    let (h, verbose) = (Arc::clone(&heard), cli.verbose);
    let secrets = [cli.password.clone(), BAD_PASSWORD.to_string()];
    let sink: StderrSink = Arc::new(move |line: &str| {
        if verbose {
            let mut shown = line.to_string();
            for s in secrets.iter().filter(|s| s.len() >= 3) {
                shown = shown.replace(s.as_str(), "<password>");
            }
            println!("      driver: {shown}");
        }
        h.lock().expect("poisoned").stderr.push(line.to_string());
    });
    let mut report = Report::default();
    let process = match Conn::spawn(&cmd, sink) {
        Ok(p) => {
            report.pass("start", format!("pid {}", p.conn.pid().unwrap_or(0)));
            p
        }
        Err(e) => {
            report.fail("start", format!("can't run {}: {e}", cmd.program.display()));
            println!("-- 0 passed, 1 failed");
            return ExitCode::FAILURE;
        }
    };
    let mut notes = process.notifications;
    let n = Arc::clone(&heard);
    tokio::spawn(async move {
        while let Some(note) = notes.recv().await {
            n.lock().expect("poisoned").notes.push(note);
        }
    });
    let mut kit = Kit {
        cli,
        conn: process.conn,
        heard,
        report,
    };
    let ok = kit.run(process.child).await;
    let [pass, fail, skip, warn] = kit.report.counts;
    println!("-- {pass} passed, {fail} failed, {skip} skipped, {warn} warnings");
    if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
