//! Automations: "when this, do that", run by the hub for every camera and
//! driver (ADR 0038, `contracts/hub-api.md` → "Automations";
//! `camstead_core::automation` has the rules' types and checks).
//!
//! - **Where:** the rules are the `automations` table (backups carry it,
//!   webhook secrets included, like camera passwords). They're evaluated
//!   where every detection and mode change goes: the hub's live updates.
//!   An event's first message (it started) sets off the rules for its
//!   camera and kind; a mode message the rules for that mode.
//! - **When it runs:** a rule's conditions (Home/Away, hours in a time
//!   zone) at the hub's clock; then [`Gate`]: never while it runs (its
//!   delays, a floodlight still on) or within its cooldown, at most 30 runs
//!   a minute in all. A mode change an automation made sets off others at
//!   most [`MAX_DEPTH`] deep.
//! - **What it does:** each step in order through the same calls the API
//!   uses (privacy, light, PTZ, the siren, the mode), the alert pipeline's
//!   push client, the hub's mail, a clip from the recorder, a webhook, the
//!   MQTT bridge. Results become the rule's `lastRun` and an activity-log
//!   line; what changed the home (mode, privacy, light, siren) is logged
//!   as done by `Automation: <name>`.
//! - The hub inside the app (Phone only) runs them only while the app does.
//! - **v2 (ADR 0042):** a `combined` trigger runs on any one of its
//!   triggers, or on all of them within a window ([`Windows`], in memory,
//!   keyed by event id so one detection never counts twice); conditions on
//!   other cameras read their status and what the hub's events said they
//!   saw ([`facts`]). The rules with an `mqtt` step are Home Assistant
//!   device triggers ([`mqtt_rules`]; `changes` tells the bridge).

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use camstead_core::api::{
    AuditAction, Camera, CameraStatus, Detection, Event, LightRequest, Mode, ModeKind, PtzRequest, SirenRequest, WsMessage,
};
use camstead_core::automation::{
    Action, ActionKind, Automation, AutomationList, AutomationPatch, AutomationRequest, AutomationRun, CameraFacts, Cause,
    DEFAULT_SECRET_HEADER, Gate, Happened, Held, MAX_AUTOMATIONS, MAX_DEPTH, Outcome, Payload, PayloadAutomation, StepResult, Trigger,
    Windows, reason, targets,
};
use camstead_store::AutomationRecord;
use chrono::{DateTime, Utc};
use tokio::sync::{broadcast, watch};
use tokio::task::JoinHandle;
use tracing::{info, warn};

use crate::api::{Authed, Body};
use crate::audit::{Actor, on_off};
use crate::error::{ApiError, ApiResult};
use crate::push::PushClient;
use crate::recorder::Linked;
use crate::state::AppState;

/// The activity log's actor for a run.
pub const ACTOR: &str = "Automation";
/// What a run changes is logged as done by `Automation: <name>`, and a
/// mode it sets says so in `changedBy`.
const BY: &str = "Automation: ";
/// A webhook gets this long to answer.
const WEBHOOK_TIMEOUT: Duration = Duration::from_secs(10);
/// Events whose start already went through the rules.
const SEEN_EVENTS: usize = 256;
/// A camera's snapshot for an automation's clip picture.
const THUMB_WAIT: Duration = Duration::from_secs(8);

/// A rule as stored, with its secrets.
#[derive(Debug, Clone)]
struct Stored {
    id: String,
    rule: AutomationRequest,
    last_run: Option<AutomationRun>,
    created_at: DateTime<Utc>,
}

impl Stored {
    fn shown(&self) -> Automation {
        self.rule.shown(&self.id, self.created_at, self.last_run.clone())
    }
}

/// What the step that acts on "the camera that saw it" needs.
#[derive(Debug, Clone, Default)]
struct Context {
    camera: Option<Camera>,
    event: Option<Event>,
}

/// The hub's automations at run time.
pub struct Automations {
    gate: Mutex<Gate>,
    seen: Mutex<VecDeque<String>>,
    /// The mode the rules last saw (they fire on a change only).
    last_mode: Mutex<Option<ModeKind>>,
    /// Each camera's floodlight turned on by a run: a later run extends it.
    lights: Mutex<HashMap<String, u64>>,
    /// Runs for the MQTT bridge: (rule id, payload JSON).
    mqtt: broadcast::Sender<(String, String)>,
    mqtt_on: AtomicBool,
    /// The alert pipeline's client: pictures and the cloud alert history.
    push: Arc<PushClient>,
    http: reqwest::Client,
    // ---- automations v2 (2026-10-17, ADR 0042)
    /// What `all` of several triggers waits for, per rule.
    windows: Mutex<Windows>,
    /// When each camera was last seeing each kind (an event's start or
    /// end), for `seen` / `notSeen` conditions.
    last_seen: Mutex<HashMap<(String, Detection), DateTime<Utc>>>,
    /// Bumped when a rule is made, changed, switched or deleted (the MQTT
    /// bridge's device triggers follow it).
    changes: watch::Sender<u64>,
}

impl Automations {
    pub fn new(push: PushClient) -> anyhow::Result<Arc<Self>> {
        let http = crate::http::client_builder()
            .timeout(WEBHOOK_TIMEOUT)
            .connect_timeout(WEBHOOK_TIMEOUT)
            // A redirect could carry the secret somewhere else.
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(format!("Camstead-Hub/{}", crate::state::VERSION))
            .build()?;
        Ok(Arc::new(Self {
            gate: Mutex::default(),
            seen: Mutex::default(),
            last_mode: Mutex::default(),
            lights: Mutex::default(),
            mqtt: broadcast::channel(64).0,
            mqtt_on: AtomicBool::new(false),
            push: Arc::new(push),
            http,
            windows: Mutex::default(),
            last_seen: Mutex::default(),
            changes: watch::Sender::new(0),
        }))
    }

    /// Rules were made, changed, switched or deleted.
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    /// A rule changed or went: what it waited for starts afresh, and the
    /// MQTT bridge hears of it.
    fn changed(&self, id: &str) {
        self.windows.lock().expect("poisoned").forget(id);
        self.changes.send_modify(|g| *g = g.wrapping_add(1));
    }

    /// An event's start or end: when its camera last saw its kind.
    fn saw(&self, ev: &Event, now: DateTime<Utc>) {
        let at = ev.ended_at.unwrap_or(now);
        let mut seen = self.last_seen.lock().expect("poisoned");
        let t = seen.entry((ev.camera_id.clone(), ev.kind)).or_insert(at);
        if at > *t {
            *t = at;
        }
    }

    /// Runs for the MQTT bridge to publish (`crate::mqtt`).
    pub fn mqtt_runs(&self) -> broadcast::Receiver<(String, String)> {
        self.mqtt.subscribe()
    }

    /// The bridge is on (`mqtt` steps publish).
    pub fn set_mqtt(&self, on: bool) {
        self.mqtt_on.store(on, Ordering::Relaxed);
    }

    pub fn mqtt(&self) -> bool {
        self.mqtt_on.load(Ordering::Relaxed)
    }

    /// Whether an event's start is new to the rules.
    fn first_time(&self, event_id: &str) -> bool {
        let mut seen = self.seen.lock().expect("poisoned");
        if seen.iter().any(|id| id == event_id) {
            return false;
        }
        seen.push_back(event_id.to_string());
        if seen.len() > SEEN_EVENTS {
            seen.pop_front();
        }
        true
    }
}

fn rules(state: &AppState) -> Vec<Stored> {
    let records = match state.store.automations() {
        Ok(r) => r,
        Err(e) => {
            warn!("automations: can't read the rules: {e}");
            return Vec::new();
        }
    };
    records.into_iter().filter_map(read).collect()
}

fn read(r: AutomationRecord) -> Option<Stored> {
    let rule = match serde_json::from_str::<AutomationRequest>(&r.rule) {
        Ok(rule) => rule,
        Err(e) => {
            warn!(automation = %r.id, "automations: a stored rule doesn't read: {e}");
            return None;
        }
    };
    Some(Stored {
        last_run: r.last_run.as_deref().and_then(|j| serde_json::from_str(j).ok()),
        id: r.id,
        rule,
        created_at: r.created_at,
    })
}

fn stored(state: &AppState, id: &str) -> ApiResult<Stored> {
    state
        .store
        .automation(id)?
        .and_then(read)
        .ok_or_else(|| ApiError::not_found("automation"))
}

/// The rules that publish their runs on MQTT (an `mqtt` step): their ids and
/// names, for Home Assistant's device triggers (ADR 0042).
pub fn mqtt_rules(state: &AppState) -> Vec<(String, String)> {
    rules(state)
        .into_iter()
        .filter(|s| s.rule.actions.iter().any(|a| matches!(a.action, Action::Mqtt)))
        .map(|s| (s.id, s.rule.name))
        .collect()
}

/// Follow the hub's live updates: detections and mode changes set rules off.
pub fn spawn(state: AppState) {
    *state.automations.last_mode.lock().expect("poisoned") = Some(state.mode().mode);
    let mut ws = state.ws.subscribe();
    tokio::spawn(async move {
        loop {
            match ws.recv().await {
                Ok(WsMessage::Event { event, .. }) => {
                    state.automations.saw(&event, state.clock.now());
                    if event.ended_at.is_none() && state.automations.first_time(&event.id) {
                        on_event(&state, &event);
                    }
                }
                // An automation's own mode change is handled where it's
                // made, with how deep it is.
                Ok(WsMessage::Mode { mode }) if !mode.changed_by.as_deref().is_some_and(|b| b.starts_with(BY)) => {
                    mode_changed(&state, &mode, 0);
                }
                Ok(_) => {}
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    warn!(missed = n, "automations fell behind the hub's updates; some may not have run");
                }
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    });
}

/// How each camera is now, for conditions on cameras (ADR 0042).
fn facts(state: &AppState) -> impl Fn(&str) -> Option<CameraFacts> + '_ {
    let seen = state.automations.last_seen.lock().expect("poisoned").clone();
    move |id: &str| {
        let cam = state.cameras.get(id).ok()?;
        Some(CameraFacts {
            online: matches!(cam.status, CameraStatus::Online | CameraStatus::Privacy),
            privacy: cam.status == CameraStatus::Privacy,
            active: cam.activity.iter().filter(|(_, on)| **on).map(|(k, _)| *k).collect(),
            last_seen: seen.iter().filter(|((c, _), _)| c == id).map(|((_, k), t)| (*k, *t)).collect(),
        })
    }
}

/// Whether `what` (`key`: the event or mode change) sets rule `s` off now:
/// a single trigger at once, `all` of several when it completes them.
fn sets_off(state: &AppState, s: &Stored, what: Happened<'_>, key: &str, now: DateTime<Utc>) -> bool {
    let matched = s.rule.trigger.matches(what);
    if matched.is_empty() {
        return false;
    }
    match s.rule.trigger.window() {
        Some((n, within, in_order)) => {
            let done = state
                .automations
                .windows
                .lock()
                .expect("poisoned")
                .observe(&s.id, n, within, in_order, &matched, key, now);
            if !done {
                info!(automation = %s.rule.name, "automation: one of its triggers was met; it waits for the rest");
            }
            done
        }
        None => true,
    }
}

/// A detection started.
fn on_event(state: &AppState, ev: &Event) {
    let Ok(camera) = state.cameras.get(&ev.camera_id) else { return };
    let (mode, now) = (state.mode().mode, state.clock.now());
    let facts = facts(state);
    let what = Happened::Detection {
        camera: &ev.camera_id,
        kind: ev.kind,
    };
    for s in rules(state) {
        if !s.rule.enabled || !sets_off(state, &s, what, &ev.id, now) || !s.rule.conditions_hold(mode, now, &facts) {
            continue;
        }
        let cause = Cause::Detection {
            camera_id: camera.id.clone(),
            camera_name: camera.name.clone(),
            detection: ev.kind,
            event_id: Some(ev.id.clone()),
        };
        let ctx = Context {
            camera: Some(camera.clone()),
            event: Some(ev.clone()),
        };
        start(state, s, cause, ctx, 0);
    }
}

/// The hub switched to `mode.mode` (`depth`: how many automations led to it).
fn mode_changed(state: &AppState, mode: &Mode, depth: u8) {
    {
        let mut last = state.automations.last_mode.lock().expect("poisoned");
        if *last == Some(mode.mode) {
            return;
        }
        *last = Some(mode.mode);
    }
    if depth > MAX_DEPTH {
        warn!(
            depth,
            mode = mode.mode.as_str(),
            "automations: a chain of mode changes went too deep; stopping it"
        );
        return;
    }
    let now = state.clock.now();
    let facts = facts(state);
    let key = format!("mode:{}:{}", mode.mode.as_str(), camstead_core::time::format(&mode.since));
    for s in rules(state) {
        if !s.rule.enabled || !sets_off(state, &s, Happened::Mode(mode.mode), &key, now) || !s.rule.conditions_hold(mode.mode, now, &facts)
        {
            continue;
        }
        let cause = Cause::Mode {
            mode: mode.mode,
            changed_by: mode.changed_by.clone(),
        };
        start(state, s, cause, Context::default(), depth);
    }
}

/// Through the gate, then in the background.
fn start(state: &AppState, s: Stored, cause: Cause, ctx: Context, depth: u8) {
    let now = state.clock.now();
    let held = state
        .automations
        .gate
        .lock()
        .expect("poisoned")
        .start(&s.id, s.rule.cooldown_seconds, now);
    match held {
        Ok(()) => {
            info!(automation = %s.rule.name, "automation runs");
            let state = state.clone();
            tokio::spawn(async move {
                let (run, lights) = run(&state, &s, cause, ctx, false, depth).await;
                finish(&state, &s, &run);
                // A floodlight still on holds the rule: its cooldown counts
                // from when it goes off.
                for l in lights {
                    let _ = l.await;
                }
                state.automations.gate.lock().expect("poisoned").finished(&s.id, state.clock.now());
            });
        }
        Err(Held::Running) => info!(automation = %s.rule.name, "automation held back: it's still running"),
        Err(Held::Cooldown) => info!(automation = %s.rule.name, "automation held back: its cooldown"),
        Err(Held::Rate) => warn!(automation = %s.rule.name, "automation held back: the hub ran 30 in the last minute"),
    }
}

/// Keeps the run with the rule and in the activity log.
fn finish(state: &AppState, s: &Stored, run: &AutomationRun) {
    if let Ok(json) = serde_json::to_string(run) {
        let _ = state.store.set_automation_run(&s.id, &json);
    }
    let detail = match (&run.cause, run.ok) {
        (Cause::Test, _) => "test",
        (_, true) => "ok",
        (_, false) => "failed",
    };
    state.audit(
        Actor::Hub(ACTOR),
        AuditAction::AutomationRan,
        Some((&s.id, &s.rule.name)),
        Some(detail),
    );
    let outcomes: Vec<String> = run
        .results
        .iter()
        .map(|r| {
            format!(
                "{:?}:{:?}{}",
                r.action,
                r.outcome,
                r.reason.as_deref().map(|x| format!("({x})")).unwrap_or_default()
            )
        })
        .collect();
    info!(automation = %s.rule.name, ok = run.ok, steps = %outcomes.join(" "), "automation ran");
}

/// Every step in order. The floodlights it turned on go off by themselves
/// later: their tasks come back so the rule stays held until then.
async fn run(state: &AppState, s: &Stored, cause: Cause, ctx: Context, test: bool, depth: u8) -> (AutomationRun, Vec<JoinHandle<()>>) {
    let at = state.clock.now();
    let payload = Payload {
        v: 1,
        hub_id: state.identity.hub_id.clone(),
        hub_name: state.hub_name(),
        automation: PayloadAutomation {
            id: s.id.clone(),
            name: s.rule.name.clone(),
        },
        at,
        cause: cause.clone(),
    };
    let mut results = Vec::with_capacity(s.rule.actions.len());
    let mut lights = Vec::new();
    for step in &s.rule.actions {
        if !test && step.delay_seconds > 0 {
            tokio::time::sleep(Duration::from_secs(u64::from(step.delay_seconds))).await;
        }
        let r = do_step(state, s, &step.action, &ctx, &payload, test, depth, &mut lights).await;
        results.push(r);
    }
    let ok = !results.iter().any(|r| r.outcome == Outcome::Failed);
    (AutomationRun { at, cause, ok, results }, lights)
}

/// An API error as a step's result.
fn from_api(kind: ActionKind, e: &ApiError) -> StepResult {
    match e.code {
        "unsupported" | "not_found" => StepResult::skipped(kind, reason::UNSUPPORTED),
        "privacy" => StepResult::skipped(kind, reason::PRIVACY),
        "camera_offline" => StepResult::failed(kind, reason::CAMERA_OFFLINE),
        "privacy_unchanged" => StepResult::failed(kind, reason::FAILED),
        _ => StepResult::failed(kind, reason::FAILED),
    }
}

/// One result for a step that acted on several cameras: failed if any
/// failed, ok if any went, else skipped.
fn combine(kind: ActionKind, each: Vec<StepResult>) -> StepResult {
    if let Some(f) = each.iter().find(|r| r.outcome == Outcome::Failed) {
        return f.clone();
    }
    if each.iter().any(|r| r.outcome == Outcome::Ok) {
        return StepResult::ok(kind);
    }
    each.into_iter()
        .next()
        .unwrap_or_else(|| StepResult::skipped(kind, reason::UNSUPPORTED))
}

/// The cameras a step acts on: the one named, the one that saw it, or
/// every camera that `can`.
fn cameras_for(state: &AppState, camera: &str, ctx: &Context, can: impl Fn(&Camera) -> bool) -> Vec<Camera> {
    let all = state.cameras.list();
    let able: Vec<String> = all.iter().filter(|c| can(c)).map(|c| c.id.clone()).collect();
    let trigger = ctx.camera.as_ref().map(|c| c.id.as_str());
    targets(camera, trigger, &able)
        .into_iter()
        .filter_map(|id| all.iter().find(|c| c.id == id).cloned())
        .collect()
}

#[allow(clippy::too_many_arguments)]
async fn do_step(
    state: &AppState,
    s: &Stored,
    action: &Action,
    ctx: &Context,
    payload: &Payload,
    test: bool,
    depth: u8,
    lights: &mut Vec<JoinHandle<()>>,
) -> StepResult {
    let kind = action.kind();
    let by = format!("{BY}{}", s.rule.name);
    match action {
        Action::Push => push(state, s, ctx, test).await,
        Action::Email => {
            let what = what_happened(&payload.cause);
            let event = ctx.event.as_ref().map(|e| e.id.as_str());
            match state.mail.automation(&s.id, &s.rule.name, &what, event).await {
                Ok(()) => StepResult::ok(kind),
                Err(why @ (reason::NEEDS_HUB | reason::NOT_SET_UP | reason::RATE)) => StepResult::skipped(kind, why),
                Err(why) => StepResult::failed(kind, why),
            }
        }
        Action::Record { camera, seconds } => {
            let mut each = Vec::new();
            for cam in cameras_for(state, camera, ctx, |_| true) {
                each.push(record(state, &cam, u64::from(*seconds), &s.rule.name).await);
            }
            combine(kind, each)
        }
        Action::Light {
            camera,
            seconds,
            brightness,
        } => {
            let mut each = Vec::new();
            for cam in cameras_for(state, camera, ctx, |c| c.capabilities.light) {
                let req = LightRequest {
                    on: true,
                    brightness: *brightness,
                };
                each.push(match state.cameras.set_light(&cam.id, req).await {
                    Ok(_) => {
                        state.audit(Actor::Hub(&by), AuditAction::Light, Some((&cam.id, &cam.name)), Some(on_off(true)));
                        lights.push(light_off_later(state, &cam, u64::from(*seconds), &by));
                        StepResult::ok(kind)
                    }
                    Err(e) => from_api(kind, &e),
                });
            }
            combine(kind, each)
        }
        Action::Preset { camera, preset } => {
            let mut each = Vec::new();
            for cam in cameras_for(state, camera, ctx, |c| c.capabilities.ptz.is_some()) {
                each.push(match state.cameras.ptz(&cam.id, PtzRequest::Preset { preset: *preset }).await {
                    Ok(()) => StepResult::ok(kind),
                    Err(e) => from_api(kind, &e),
                });
            }
            combine(kind, each)
        }
        Action::Privacy { camera, on } => {
            let mut each = Vec::new();
            for cam in cameras_for(state, camera, ctx, |c| c.capabilities.privacy) {
                each.push(match state.cameras.set_privacy(&cam.id, *on).await {
                    Ok(_) => {
                        state.audit(Actor::Hub(&by), AuditAction::Privacy, Some((&cam.id, &cam.name)), Some(on_off(*on)));
                        StepResult::ok(kind)
                    }
                    Err(e) => from_api(kind, &e),
                });
            }
            combine(kind, each)
        }
        Action::Mode { mode } => {
            if state.mode().mode == *mode {
                return StepResult::skipped(kind, reason::UNCHANGED);
            }
            match state.set_mode(*mode, Some(by.clone())) {
                Ok(m) => {
                    state.audit(Actor::Hub(&by), AuditAction::Mode, None, Some(m.mode.as_str()));
                    info!(mode = m.mode.as_str(), by = %by, "mode changed");
                    mode_changed(state, &m, depth + 1);
                    StepResult::ok(kind)
                }
                Err(e) => {
                    warn!("automation: switching the mode: {e}");
                    StepResult::failed(kind, reason::FAILED)
                }
            }
        }
        Action::Webhook { url, header, secret, .. } => {
            let mut req = state.automations.http.post(url).json(payload);
            if let Some(secret) = secret.as_ref().filter(|s| !s.0.is_empty()) {
                req = req.header(header.as_deref().unwrap_or(DEFAULT_SECRET_HEADER), &secret.0);
            }
            // Only the host: the path or query may carry a token.
            let host = reqwest::Url::parse(url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_string))
                .unwrap_or_default();
            match req.send().await {
                Ok(r) if r.status().is_success() => {
                    info!(host, status = r.status().as_u16(), "automation webhook sent");
                    StepResult::ok(kind)
                }
                Ok(r) => {
                    warn!(host, status = r.status().as_u16(), "automation webhook refused");
                    StepResult::failed(kind, reason::REFUSED)
                }
                Err(e) if e.is_timeout() => {
                    warn!(host, "automation webhook timed out");
                    StepResult::failed(kind, reason::TIMEOUT)
                }
                Err(e) => {
                    warn!(host, connect = e.is_connect(), "automation webhook failed");
                    StepResult::failed(kind, reason::REFUSED)
                }
            }
        }
        Action::Mqtt => {
            if !state.automations.mqtt() {
                return StepResult::skipped(kind, reason::MQTT_OFF);
            }
            let json = serde_json::to_string(payload).unwrap_or_default();
            match state.automations.mqtt.send((s.id.clone(), json)) {
                Ok(_) => StepResult::ok(kind),
                Err(_) => StepResult::skipped(kind, reason::MQTT_OFF),
            }
        }
        Action::Siren { camera, seconds } => {
            // Never a sound from the Test button.
            if test {
                return StepResult::skipped(kind, reason::TEST);
            }
            let mut each = Vec::new();
            for cam in cameras_for(state, camera, ctx, |c| c.capabilities.siren) {
                let req = SirenRequest {
                    on: true,
                    duration_seconds: Some(*seconds),
                };
                each.push(match state.cameras.siren(&cam.id, req).await {
                    Ok(()) => {
                        state.audit(Actor::Hub(&by), AuditAction::Siren, Some((&cam.id, &cam.name)), Some(on_off(true)));
                        StepResult::ok(kind)
                    }
                    Err(e) => from_api(kind, &e),
                });
            }
            combine(kind, each)
        }
    }
}

/// "Porch saw someone", "Away (Everyone left)", "A test".
fn what_happened(cause: &Cause) -> String {
    match cause {
        Cause::Detection {
            camera_name, detection, ..
        } => camstead_alerts::push::sentence(camera_name, *detection, None),
        Cause::Mode { mode, changed_by } => {
            let mode = match mode {
                ModeKind::Away => "Away",
                ModeKind::Home => "Home",
            };
            match changed_by {
                Some(by) => format!("{mode} ({by})"),
                None => mode.to_string(),
            }
        }
        Cause::Test => "A test".to_string(),
    }
}

/// The alert, through the alert pipeline (each phone's settings apply).
async fn push(state: &AppState, s: &Stored, ctx: &Context, test: bool) -> StepResult {
    let kind = ActionKind::Push;
    let sent = match (&ctx.camera, &ctx.event, test) {
        (Some(cam), Some(ev), false) => {
            // The phones that have its kind on in this mode hear it by
            // itself (and a doorbell press rings): only the others get this
            // one.
            let mode = Some(state.mode().mode);
            let push = &state.automations.push;
            match push.send_to(cam, ev, crate::push::Audience::Others(mode)).await {
                Ok(0) if push.heard_by_some(cam, ev, mode) => return StepResult::skipped(kind, reason::ALREADY_SENT),
                sent => sent,
            }
        }
        _ => state.automations.push.automation_notice(&s.rule.name).await,
    };
    match sent {
        Ok(0) => StepResult::skipped(kind, reason::NOBODY),
        Ok(_) => StepResult::ok(kind),
        Err(e) => {
            warn!("automation push: {e}");
            StepResult::failed(kind, reason::FAILED)
        }
    }
}

/// A clip on `cam`; a new one gets the camera's picture.
async fn record(state: &AppState, cam: &Camera, seconds: u64, title: &str) -> StepResult {
    let kind = ActionKind::Record;
    match state.recorder.record_for(&cam.id, seconds, title).await {
        None => StepResult::skipped(kind, reason::UNSUPPORTED),
        Some(Linked::Private) => StepResult::skipped(kind, reason::PRIVACY),
        Some(Linked::DiskFull) => StepResult::skipped(kind, reason::DISK_FULL),
        Some(Linked::Failed) => StepResult::failed(kind, reason::FAILED),
        Some(Linked::Recording { clip_id, new }) => {
            if new && cam.capabilities.snapshot {
                let (state, cam) = (state.clone(), cam.clone());
                tokio::spawn(async move {
                    let shot = tokio::time::timeout(THUMB_WAIT, state.cameras.snapshot(&cam.id, camstead_core::api::StreamId::Sub)).await;
                    if let Ok(Ok(jpeg)) = shot {
                        let path = state.recorder.thumb_path(&clip_id);
                        if !path.exists() {
                            let _ = tokio::fs::write(path, &jpeg).await;
                        }
                    }
                });
            }
            StepResult::ok(kind)
        }
    }
}

/// Turns `cam`'s floodlight off after `seconds`, unless a later run
/// turned it on again (that one turns it off).
fn light_off_later(state: &AppState, cam: &Camera, seconds: u64, by: &str) -> JoinHandle<()> {
    let generation = {
        let mut lights = state.automations.lights.lock().expect("poisoned");
        let g = lights.entry(cam.id.clone()).or_default();
        *g += 1;
        *g
    };
    let (state, cam, by) = (state.clone(), cam.clone(), by.to_string());
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(seconds)).await;
        let current = state.automations.lights.lock().expect("poisoned").get(&cam.id).copied();
        if current != Some(generation) {
            return;
        }
        match state
            .cameras
            .set_light(
                &cam.id,
                LightRequest {
                    on: false,
                    brightness: None,
                },
            )
            .await
        {
            Ok(_) => state.audit(Actor::Hub(&by), AuditAction::Light, Some((&cam.id, &cam.name)), Some(on_off(false))),
            Err(e) => warn!(camera = %cam.name, "automation: the floodlight didn't go off: {}", e.message),
        }
    })
}

/// A camera was removed: rules forget it. A rule whose trigger named only
/// it, or with nothing left to do, is switched off (an empty camera list
/// would mean "any camera").
pub fn forget_camera(state: &AppState, camera_id: &str) {
    for mut s in rules(state) {
        let before = s.rule.clone();
        let mut off = false;
        let mut forget = |t: &mut Trigger| {
            if let Trigger::Detection { cameras, .. } = t
                && cameras.iter().any(|c| c == camera_id)
            {
                cameras.retain(|c| c != camera_id);
                off |= cameras.is_empty();
            }
        };
        match &mut s.rule.trigger {
            Trigger::Combined { triggers, .. } => triggers.iter_mut().for_each(&mut forget),
            other => forget(other),
        }
        // A condition on it would never hold again; without it the rule
        // would run more than it did: off either way (ADR 0042).
        let conditions = s.rule.conditions.cameras.len();
        s.rule.conditions.cameras.retain(|c| c.camera != camera_id);
        off |= s.rule.conditions.cameras.len() != conditions;
        s.rule.actions.retain(|step| step.action.camera() != Some(camera_id));
        off |= s.rule.actions.is_empty();
        if s.rule == before {
            continue;
        }
        state.automations.changed(&s.id);
        if off {
            s.rule.enabled = false;
        }
        if let Ok(json) = serde_json::to_string(&s.rule) {
            let _ = state.store.update_automation(&s.id, &json);
        }
        info!(automation = %s.rule.name, off, "automation: a removed camera taken out");
    }
}

// ---- the API ----------------------------------------------------------------

/// The request's cameras are the hub's.
fn check(state: &AppState, rule: &AutomationRequest) -> ApiResult<()> {
    rule.validate().map_err(ApiError::bad_request)?;
    let known: Vec<String> = state.cameras.list().into_iter().map(|c| c.id).collect();
    if let Some(c) = rule.cameras_named().into_iter().find(|c| !known.iter().any(|k| k == c)) {
        return Err(ApiError::bad_request(format!("no camera {c}")));
    }
    Ok(())
}

fn save(state: &AppState, id: &str, rule: &AutomationRequest) -> ApiResult<()> {
    let json = serde_json::to_string(rule).map_err(ApiError::internal)?;
    if !state.store.update_automation(id, &json)? {
        return Err(ApiError::not_found("automation"));
    }
    state.automations.gate.lock().expect("poisoned").forget(id);
    state.automations.changed(id);
    Ok(())
}

/// `GET /v1/automations` (owner, admin).
pub async fn list(State(s): State<AppState>, auth: Authed) -> ApiResult<Json<AutomationList>> {
    auth.manages()?;
    Ok(Json(AutomationList {
        automations: rules(&s).iter().map(Stored::shown).collect(),
        mqtt: s.automations.mqtt(),
        email: s.mail.can_send(),
    }))
}

/// `POST /v1/automations` (owner, admin).
pub async fn create(
    State(s): State<AppState>,
    auth: Authed,
    Body(mut rule): Body<AutomationRequest>,
) -> ApiResult<(StatusCode, Json<Automation>)> {
    auth.manages()?;
    check(&s, &rule)?;
    if s.store.automation_count()? >= MAX_AUTOMATIONS {
        return Err(ApiError::bad_request(format!("at most {MAX_AUTOMATIONS} automations")));
    }
    rule.name = rule.name.trim().to_string();
    // A new rule's webhook secrets are whatever it says ("" is none).
    rule.keep_secrets(&AutomationRequest {
        actions: Vec::new(),
        ..rule.clone()
    });
    let record = AutomationRecord {
        id: camstead_core::ids::new_id(),
        rule: serde_json::to_string(&rule).map_err(ApiError::internal)?,
        last_run: None,
        created_at: s.clock.now(),
    };
    s.store.insert_automation(&record)?;
    s.automations.changed(&record.id);
    s.audit(
        Actor::Device(&auth.0),
        AuditAction::AutomationChanged,
        Some((&record.id, &rule.name)),
        Some("created"),
    );
    info!(automation = %rule.name, steps = rule.actions.len(), by = %auth.0.name, "automation created");
    Ok((StatusCode::CREATED, Json(rule.shown(&record.id, record.created_at, None))))
}

/// `GET /v1/automations/{id}` (owner, admin).
pub async fn get(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<Automation>> {
    auth.manages()?;
    Ok(Json(stored(&s, &id)?.shown()))
}

/// `PUT /v1/automations/{id}` (owner, admin).
pub async fn put(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(mut rule): Body<AutomationRequest>,
) -> ApiResult<Json<Automation>> {
    auth.manages()?;
    let mut before = stored(&s, &id)?;
    check(&s, &rule)?;
    rule.name = rule.name.trim().to_string();
    rule.keep_secrets(&before.rule);
    save(&s, &id, &rule)?;
    s.audit(
        Actor::Device(&auth.0),
        AuditAction::AutomationChanged,
        Some((&id, &rule.name)),
        Some("changed"),
    );
    info!(automation = %rule.name, by = %auth.0.name, "automation changed");
    before.rule = rule;
    Ok(Json(before.shown()))
}

/// `PATCH /v1/automations/{id}` (owner, admin): on or off.
pub async fn patch(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(p): Body<AutomationPatch>,
) -> ApiResult<Json<Automation>> {
    auth.manages()?;
    let mut st = stored(&s, &id)?;
    if st.rule.enabled != p.enabled {
        st.rule.enabled = p.enabled;
        save(&s, &id, &st.rule)?;
        s.audit(
            Actor::Device(&auth.0),
            AuditAction::AutomationChanged,
            Some((&id, &st.rule.name)),
            Some(on_off(p.enabled)),
        );
    }
    Ok(Json(st.shown()))
}

/// `DELETE /v1/automations/{id}` (owner, admin).
pub async fn delete(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<StatusCode> {
    auth.manages()?;
    let st = stored(&s, &id)?;
    s.store.delete_automation(&id)?;
    s.automations.gate.lock().expect("poisoned").forget(&id);
    s.automations.changed(&id);
    s.audit(
        Actor::Device(&auth.0),
        AuditAction::AutomationChanged,
        Some((&id, &st.rule.name)),
        Some("deleted"),
    );
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /v1/automations/{id}/test` (owner, admin): the steps now, without
/// conditions, cooldown or delays, and never the siren.
pub async fn test(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<AutomationRun>> {
    auth.manages()?;
    let st = stored(&s, &id)?;
    if s.automations.gate.lock().expect("poisoned").start_test(&id).is_err() {
        return Err(ApiError::conflict(
            "automation_running",
            "the automation is running; try again when it's done",
        ));
    }
    // "The camera that saw it" is the rule's first camera (a combined
    // trigger's first detection's).
    let camera = st.rule.trigger.first_camera().and_then(|c| s.cameras.get(c).ok());
    let ctx = Context { camera, event: None };
    info!(automation = %st.rule.name, by = %auth.0.name, "automation test");
    let (run, lights) = run(&s, &st, Cause::Test, ctx, true, 0).await;
    finish(&s, &st, &run);
    if lights.is_empty() {
        s.automations.gate.lock().expect("poisoned").finished_test(&id);
    } else {
        // A floodlight it turned on holds the rule until it's off.
        let (state, rule_id) = (s.clone(), id.clone());
        tokio::spawn(async move {
            for l in lights {
                let _ = l.await;
            }
            state.automations.gate.lock().expect("poisoned").finished_test(&rule_id);
        });
    }
    Ok(Json(run))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_mail_says() {
        let c = Cause::Detection {
            camera_id: "c".into(),
            camera_name: "Porch".into(),
            detection: camstead_core::api::Detection::Person,
            event_id: None,
        };
        assert_eq!(what_happened(&c), "Porch saw someone");
        let m = Cause::Mode {
            mode: ModeKind::Away,
            changed_by: Some("Everyone left".into()),
        };
        assert_eq!(what_happened(&m), "Away (Everyone left)");
        assert_eq!(what_happened(&Cause::Test), "A test");
    }

    #[test]
    fn several_cameras_make_one_result() {
        let k = ActionKind::Privacy;
        assert_eq!(combine(k, vec![]), StepResult::skipped(k, reason::UNSUPPORTED));
        assert_eq!(
            combine(k, vec![StepResult::ok(k), StepResult::skipped(k, reason::PRIVACY)]),
            StepResult::ok(k)
        );
        assert_eq!(
            combine(k, vec![StepResult::ok(k), StepResult::failed(k, reason::CAMERA_OFFLINE)]),
            StepResult::failed(k, reason::CAMERA_OFFLINE)
        );
    }
}
