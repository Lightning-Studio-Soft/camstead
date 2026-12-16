//! Push notifications (`contracts/push.md`): FCM through the helper's relay,
//! UnifiedPush straight to the phone's distributor (crate::webpush). Payloads are
//! encrypted to each phone, so neither the relay nor a distributor can read
//! them. An alert's picture, sealed, waits for the phones at the helper
//! (ADR 0019).

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use camstead_alerts::picture::{self, Picture};
use camstead_core::api::{Camera, Detection, Event, Group, ModeKind, PushProvider, WebPushKeys, WsMessage};
use camstead_core::clock::Clock;
use camstead_core::notify::{self, CameraKinds, Ring};
use camstead_store::{DeviceRecord, Store};
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::{broadcast, watch};
use tracing::{debug, info, warn};

use crate::access::{Alert, Grant};
use crate::alerting::{Alerting, Told};
use crate::cameras::Notifier;
use crate::cloud_ai::{self, CloudAi};
use crate::history::History;
use crate::identity::Identity;
use crate::state::AppState;
use crate::webpush::{self, Delivery};

/// How long an alert's picture may take to come from the camera.
const PICTURE_WAIT: Duration = Duration::from_secs(10);
/// How long the relay keeps trying an alert, and a doorbell ring.
const ALERT_TTL_SECS: u32 = 600;
const RING_TTL_SECS: u32 = 120;

/// Alerts to phones, as each chose per camera, mode and kind: the hub's
/// [`Notifier`].
/// The push client needs the store and identity that `crate::start` opens,
/// so [`AwayAlerts::connect`] adds it right after; events before that are
/// dropped.
#[derive(Default, Clone)]
pub struct AwayAlerts {
    client: Arc<OnceLock<(Arc<Store>, Arc<PushClient>)>>,
    /// The hub's own alert mail (`crate::mail`): the same alerts, by its
    /// own settings.
    mail: Arc<OnceLock<Arc<crate::mail::HubMail>>>,
    /// Who each event alerts (the camera manager's, `crate::alerting`).
    alerting: Arc<OnceLock<Arc<Alerting>>>,
}

/// Whether the live update that announces a new `kind` event may alert the
/// devices told about it (its `notify`, ADR 0109): not a doorbell press,
/// whose `ring` update alerts instead (a press that doesn't ring isn't
/// pushed either).
pub fn update_alerts(kind: Detection) -> bool {
    kind != Detection::Visitor
}

/// Who an alert goes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Audience {
    /// The devices the event was decided to alert (`crate::alerting`).
    Told(Arc<Told>),
    /// Every device that has the event's kind on in this mode.
    Own(Option<ModeKind>),
    /// An automation's Alert step in this mode: the devices that don't hear
    /// the event by themselves, so none gets it twice.
    Others(Option<ModeKind>),
    /// Every device whose settings allow it, whatever the mode (probes).
    Every,
}

impl Audience {
    /// How `d` gets the alert, if at all. Only devices that see the camera
    /// now: the rule the live updates' `notify` follows too (ADR 0109).
    fn reaches(&self, d: &DeviceRecord, groups: &[Group], camera: &CameraKinds, kind: Detection, now: DateTime<Utc>) -> Option<Alert> {
        let grant = Grant::new(d, groups, now);
        let s = &d.notifications;
        match self {
            Audience::Told(told) if !told.devices.contains(&d.id) => None,
            Audience::Told(_) if kind == Detection::Visitor => Some(Alert::Ring(notify::ring_at(s, now))),
            Audience::Told(_) => Some(Alert::Event),
            Audience::Own(mode) => grant.alert(s, camera, kind, *mode, now),
            Audience::Others(mode) if notify::switch(s, camera, kind, *mode) => None,
            Audience::Others(_) | Audience::Every => grant.alert_anyway(s, camera, kind, now),
        }
    }
}

impl AwayAlerts {
    pub fn notifier(&self) -> Notifier {
        let client = Arc::clone(&self.client);
        let mail = Arc::clone(&self.mail);
        let alerting = Arc::clone(&self.alerting);
        Arc::new(move |cam: &Camera, ev: &Event| {
            let Some((_, client)) = client.get() else { return };
            // Who it alerts, as the camera manager decided for the live
            // update too (ADR 0019): the mode, each device's switches, busy
            // and noisy spells.
            let Some(told) = alerting.get().and_then(|a| a.told(&ev.id)) else {
                return;
            };
            if told.mail
                && let Some(mail) = mail.get()
            {
                mail.alert(cam, ev);
            }
            if told.devices.is_empty() {
                return;
            }
            let (client, cam, ev) = (Arc::clone(client), cam.clone(), ev.clone());
            tokio::spawn(async move { client.notify(&cam, &ev, told).await });
        })
    }

    /// FCM through the helper the hub follows (`crate::cloud`); UnifiedPush
    /// always. Pictures from the event snapshots.
    pub fn connect(&self, state: &AppState) -> anyhow::Result<()> {
        let client = PushClient::following(
            state.cloud.subscribe(),
            Arc::clone(&state.identity),
            Arc::clone(&state.store),
            Arc::clone(&state.clock),
        )?
        .with_pictures(Snapshots::new(state.ws.clone(), Arc::clone(&state.store), state.snapshots_dir()))
        .with_history(Arc::clone(&state.history))
        .with_ai(Arc::clone(&state.cloud_ai));
        let _ = self.client.set((Arc::clone(&state.store), Arc::new(client)));
        let _ = self.mail.set(Arc::clone(&state.mail));
        let alerting = state.cameras.alerting();
        alerting.set_mail(Arc::clone(&state.mail));
        alerting.set_ai(Arc::clone(&state.cloud_ai));
        let _ = self.alerting.set(alerting);
        Ok(())
    }
}

/// An event's snapshot, once the camera handed it over (`crate::cameras`
/// saves it, then says so on the live updates).
#[derive(Clone)]
pub struct Snapshots {
    ws: broadcast::Sender<WsMessage>,
    store: Arc<Store>,
    dir: PathBuf,
}

impl Snapshots {
    pub fn new(ws: broadcast::Sender<WsMessage>, store: Arc<Store>, dir: PathBuf) -> Self {
        Self { ws, store, dir }
    }

    #[cfg(test)]
    pub(crate) fn dir(&self) -> &std::path::Path {
        &self.dir
    }

    /// The JPEG, waiting up to `within` for it.
    pub async fn wait(&self, event_id: &str, within: Duration) -> Option<Vec<u8>> {
        let mut updates = self.ws.subscribe();
        let ready = || self.store.event(event_id).ok().flatten().is_some_and(|e| e.has_snapshot);
        if !ready() {
            let deadline = tokio::time::Instant::now() + within;
            loop {
                match tokio::time::timeout_at(deadline, updates.recv()).await {
                    Err(_) | Ok(Err(broadcast::error::RecvError::Closed)) => return None,
                    Ok(Ok(WsMessage::Event { event, .. })) if event.id == event_id && event.has_snapshot => break,
                    Ok(Err(broadcast::error::RecvError::Lagged(_))) if ready() => break,
                    Ok(_) => {}
                }
            }
        }
        tokio::fs::read(self.dir.join(format!("{event_id}.jpg"))).await.ok()
    }
}

pub struct PushClient {
    http: reqwest::Client,
    /// The helper whose `/v1/relay/push` reaches FCM phones.
    relay: watch::Receiver<Option<String>>,
    identity: Arc<Identity>,
    store: Arc<Store>,
    clock: Arc<dyn Clock>,
    /// Where alert pictures come from; none: text only.
    snapshots: Option<Snapshots>,
    /// The cloud alert history every pushed alert also goes to
    /// (`crate::history`).
    history: Option<Arc<History>>,
    /// Cloud AI (ADR 0116): describes events when the home turned it on.
    ai: Option<Arc<CloudAi>>,
}

/// How long the relay keeps trying a notice, and its collapse key's prefix.
const NOTICE_TTL_SECS: u32 = 3600;

/// Sealed to each phone (`camstead_alerts::push`, shared with the cloud).
pub use camstead_alerts::push::encrypt;

/// The push v1 plaintext for an event on `cam`.
pub fn plaintext(hub_id: &str, cam: &Camera, ev: &Event, picture: Option<&Picture>) -> String {
    camstead_alerts::push::plaintext(hub_id, &cam.name, ev, picture)
}

/// [`plaintext`], or a doorbell ring as `ring` says (ADR 0023).
pub fn alert(hub_id: &str, cam: &Camera, ev: &Event, picture: Option<&Picture>, ring: Option<Ring>) -> String {
    camstead_alerts::push::alert(hub_id, &cam.name, ev, picture, ring)
}

/// The alert with Cloud AI's `caption` (`push.md`; apps that predate it
/// show the camera's name as before).
pub fn with_caption(text: String, caption: Option<&str>) -> String {
    let Some(caption) = caption else { return text };
    match serde_json::from_str::<Value>(&text) {
        Ok(mut v) => {
            v["caption"] = json!(caption);
            v.to_string()
        }
        Err(_) => text,
    }
}

pub fn signing_input(timestamp: &str, body: &[u8]) -> String {
    format!("camstead-push:{timestamp}:{}", hex::encode(Sha256::digest(body)))
}

impl PushClient {
    /// `relay_url` is the helper for FCM; without one only UnifiedPush phones
    /// get alerts.
    pub fn new(relay_url: Option<&str>, identity: Arc<Identity>, store: Arc<Store>, clock: Arc<dyn Clock>) -> anyhow::Result<Self> {
        let (_, relay) = watch::channel(relay_url.map(str::to_string));
        Self::following(relay, identity, store, clock)
    }

    /// Follows the hub's cloud setting (`crate::cloud::Cloud::subscribe`).
    pub fn following(
        relay: watch::Receiver<Option<String>>,
        identity: Arc<Identity>,
        store: Arc<Store>,
        clock: Arc<dyn Clock>,
    ) -> anyhow::Result<Self> {
        let http = crate::http::client_builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(10))
            .build()?;
        Ok(Self {
            http,
            relay,
            identity,
            store,
            clock,
            snapshots: None,
            history: None,
            ai: None,
        })
    }

    /// Alerts carry pictures (left with the helper, for phones that want
    /// them).
    pub fn with_pictures(mut self, snapshots: Snapshots) -> Self {
        self.snapshots = Some(snapshots);
        self
    }

    /// Every alert also goes to the cloud alert history (when the hub is
    /// linked; `crate::history`).
    pub fn with_history(mut self, history: Arc<History>) -> Self {
        self.history = Some(history);
        self
    }

    /// Events are described by Cloud AI when the home has it on, and a
    /// caption back within [`cloud_ai::PUSH_BUDGET`] goes into the alert.
    pub fn with_ai(mut self, ai: Arc<CloudAi>) -> Self {
        self.ai = Some(ai);
        self
    }

    /// A notice (`push.md` → Notices) to `devices` (the owners and admins):
    /// sealed to each, FCM through the helper, UnifiedPush straight to the
    /// distributor. Returns how many took it.
    pub async fn notice(&self, devices: &[DeviceRecord], text: &str) -> usize {
        let hub_id = &self.identity.hub_id;
        let (mut messages, mut targets, mut direct) = (Vec::new(), Vec::new(), Vec::new());
        for d in devices {
            let Some(reg) = d.push.as_ref() else { continue };
            let (Some(provider), Some(token), Some(pk)) = (reg.provider, reg.token.as_ref(), reg.public_key.as_ref()) else {
                continue;
            };
            let ciphertext = match encrypt(pk, hub_id, text.as_bytes()) {
                Ok(c) => c,
                Err(e) => {
                    warn!(device = %d.name, "can't encrypt the notice: {e}");
                    continue;
                }
            };
            if provider == PushProvider::Unifiedpush {
                if let Some(keys) = reg.web_push.as_ref() {
                    direct.push((d.id.clone(), token.clone(), keys.clone(), ciphertext));
                }
                continue;
            }
            messages.push(json!({
                "provider": provider, "token": token, "priority": "high",
                "collapseKey": format!("notice-{hub_id}"), "ttlSeconds": NOTICE_TTL_SECS, "ciphertext": ciphertext,
            }));
            targets.push(d.id.clone());
        }
        let mut sent = self.send_direct(direct).await;
        if !messages.is_empty() {
            match self.helper() {
                Some(base) => match self.send_relay(&format!("{base}/v1/relay/push"), messages, &targets).await {
                    Ok(n) => sent += n,
                    Err(e) => warn!("notice: {e}"),
                },
                None => info!(count = messages.len(), "no helper configured: FCM phones not told"),
            }
        }
        sent
    }

    /// An automation's `push` step with no event (a mode change, a test;
    /// ADR 0038): a notice to the owners, admins and members with push,
    /// outside their quiet hours. Returns how many took it.
    pub async fn automation_notice(&self, rule: &str) -> anyhow::Result<usize> {
        let now = self.clock.now();
        let devices: Vec<DeviceRecord> = self
            .store
            .devices()?
            .into_iter()
            .filter(|d| d.push.is_some() && d.role.controls())
            .filter(|d| {
                !d.notifications
                    .quiet_hours
                    .as_ref()
                    .is_some_and(|h| camstead_core::access::in_hours(h, now))
            })
            .collect();
        if devices.is_empty() {
            return Ok(0);
        }
        let text = camstead_alerts::push::notice(&self.identity.hub_id, camstead_alerts::push::AUTOMATION, rule, &now);
        Ok(self.notice(&devices, &text).await)
    }

    /// Push `ev` to the devices it alerts.
    pub async fn notify(&self, cam: &Camera, ev: &Event, told: Arc<Told>) {
        if let Err(e) = self.send_to(cam, ev, Audience::Told(told)).await {
            warn!("push failed: {e}");
        }
    }

    /// Whether some phone has `ev`'s kind on in `mode`: its own alert (or a
    /// busy spell) speaks for it there.
    pub fn heard_by_some(&self, cam: &Camera, ev: &Event, mode: Option<ModeKind>) -> bool {
        let camera = crate::alerting::kinds_of(cam);
        self.store
            .devices()
            .is_ok_and(|d| d.iter().any(|d| notify::switch(&d.notifications, &camera, ev.kind, mode)))
    }

    /// The helper's base address, when the hub has one.
    fn helper(&self) -> Option<String> {
        self.relay.borrow().as_deref().map(|b| b.trim_end_matches('/').to_string())
    }

    /// [`PushClient::send_to`] every device whose settings allow it,
    /// whatever the mode.
    pub async fn send(&self, cam: &Camera, ev: &Event) -> anyhow::Result<usize> {
        self.send_to(cam, ev, Audience::Every).await
    }

    /// Returns how many devices accepted it; never prints their tokens or
    /// endpoints. With pictures on, the picture follows in the background.
    pub async fn send_to(&self, cam: &Camera, ev: &Event, audience: Audience) -> anyhow::Result<usize> {
        let hub_id = &self.identity.hub_id;
        let (groups, now) = (self.store.groups()?, self.clock.now());
        let helper = self.helper();
        // A visitor is a doorbell ring (ADR 0023): the camera manager only
        // hands over the presses that ring.
        let is_ring = ev.kind == Detection::Visitor;
        // The cloud alert history keeps it too, sealed (no picture: that
        // lasts an hour).
        if let Some(history) = &self.history {
            history.record(&ev.id, ev.started_at, alert(hub_id, cam, ev, None, is_ring.then_some(Ring::Loud)));
        }
        let mut camera = crate::alerting::kinds_of(cam);
        camera.id.clone_from(&ev.camera_id);
        let devices: Vec<_> = self
            .store
            .devices()?
            .into_iter()
            .filter(|d| d.push.is_some())
            .filter_map(|d| {
                let ring = match audience.reaches(&d, &groups, &camera, ev.kind, now)? {
                    Alert::Ring(ring) => Some(ring),
                    Alert::Event => None,
                };
                Some((d, ring))
            })
            .collect();
        // A picture needs a helper to wait at, and a phone that wants it.
        let picture = match (&helper, &self.snapshots) {
            (Some(_), Some(_)) if devices.iter().any(|(d, _)| d.notifications.pictures) => Some(Picture::new()?),
            _ => None,
        };
        // Cloud AI's caption, if it is back in time (never for a ring).
        let caption = match (&self.ai, is_ring, devices.is_empty()) {
            (Some(ai), false, false) => ai.caption_within(&ev.id, cloud_ai::PUSH_BUDGET).await,
            _ => None,
        };
        let mut messages = Vec::new();
        let mut targets = Vec::new();
        let mut direct = Vec::new();
        for (d, ring) in &devices {
            let Some(reg) = d.push.as_ref() else { continue };
            let (Some(provider), Some(token), Some(pk)) = (reg.provider, reg.token.as_ref(), reg.public_key.as_ref()) else {
                continue;
            };
            let picture = picture.as_ref().filter(|_| d.notifications.pictures);
            let text = with_caption(alert(hub_id, cam, ev, picture, *ring), caption.as_deref());
            let ciphertext = match encrypt(pk, hub_id, text.as_bytes()) {
                Ok(c) => c,
                Err(e) => {
                    warn!(device = %d.name, "can't encrypt push: {e}");
                    continue;
                }
            };
            if provider == PushProvider::Unifiedpush {
                if let Some(keys) = reg.web_push.as_ref() {
                    direct.push((d.id.clone(), token.clone(), keys.clone(), ciphertext));
                }
                continue;
            }
            // A ring that waited two minutes isn't ringing any more, and a
            // later alert on the camera mustn't replace it while the phone
            // is away.
            let (collapse, ttl) = if is_ring {
                (format!("ring-{}", ev.camera_id), RING_TTL_SECS)
            } else {
                (format!("camera-{}", ev.camera_id), ALERT_TTL_SECS)
            };
            messages.push(json!({
                "provider": provider, "token": token, "priority": "high",
                "collapseKey": collapse, "ttlSeconds": ttl, "ciphertext": ciphertext,
            }));
            targets.push(d.id.clone());
        }
        let mut sent = self.send_direct(direct).await;
        if !messages.is_empty() {
            match &helper {
                Some(base) => sent += self.send_relay(&format!("{base}/v1/relay/push"), messages, &targets).await?,
                None => info!(count = messages.len(), "no helper configured: FCM phones not notified"),
            }
        }
        info!(count = sent, kind = ev.kind.as_str(), "push sent");
        if let (Some(picture), Some(base), Some(snapshots), true) = (picture, helper, self.snapshots.clone(), sent > 0) {
            let (http, identity, clock, event_id) = (
                self.http.clone(),
                Arc::clone(&self.identity),
                Arc::clone(&self.clock),
                ev.id.clone(),
            );
            tokio::spawn(async move {
                leave_picture(&http, &base, &identity, clock.as_ref(), &snapshots, &event_id, &picture).await;
            });
        }
        Ok(sent)
    }

    /// UnifiedPush: Web Push straight to each phone's distributor, the same
    /// `{v, ciphertext}` data an FCM message carries, inside RFC 8291.
    async fn send_direct(&self, direct: Vec<(String, String, WebPushKeys, String)>) -> usize {
        let mut sent = 0;
        for (id, endpoint, keys, ciphertext) in direct {
            let content = json!({ "v": "1", "ciphertext": ciphertext }).to_string();
            let body = match webpush::encrypt(&keys.p256dh, &keys.auth, content.as_bytes()) {
                Ok(b) => b,
                Err(e) => {
                    warn!(device = id, "can't encrypt web push: {e}");
                    continue;
                }
            };
            match webpush::send(&self.http, &endpoint, body).await {
                Delivery::Sent => sent += 1,
                Delivery::Gone => {
                    info!(device = id, "push endpoint gone; dropping it");
                    let _ = self.store.set_device_push(&id, None);
                }
                Delivery::Failed => debug!(device = id, "web push failed"),
            }
        }
        sent
    }

    async fn send_relay(&self, url: &str, messages: Vec<Value>, targets: &[String]) -> anyhow::Result<usize> {
        let hub_id = &self.identity.hub_id;
        let body = serde_json::to_vec(&json!({ "messages": messages }))?;
        let ts = self.clock.now().timestamp().to_string();
        let sig = self.identity.sign(signing_input(&ts, &body).as_bytes());
        let resp = self
            .http
            .post(url)
            .header("content-type", "application/json")
            .header("X-Camstead-Hub", hub_id)
            .header("X-Camstead-Timestamp", &ts)
            .header("X-Camstead-Signature", sig)
            .body(body)
            .send()
            .await?;
        let status = resp.status();
        let v: Value = resp.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            anyhow::bail!("relay answered {status}");
        }
        let mut sent = 0;
        for (i, r) in v["results"].as_array().into_iter().flatten().enumerate() {
            match r["status"].as_str() {
                Some("sent") => sent += 1,
                Some("invalid_token") => {
                    if let Some(id) = targets.get(i) {
                        info!(device = id, "push token no longer valid; dropping it");
                        let _ = self.store.set_device_push(id, None);
                    }
                }
                other => debug!(?other, "push result"),
            }
        }
        Ok(sent)
    }
}

/// Seals the event's snapshot and leaves it at the helper (`PUT
/// /v1/relay/pictures/{id}`, signed like a push). Best effort: a phone that
/// finds nothing shows the alert without it.
async fn leave_picture(
    http: &reqwest::Client,
    base: &str,
    identity: &Identity,
    clock: &dyn Clock,
    snapshots: &Snapshots,
    event_id: &str,
    picture: &Picture,
) {
    let Some(jpeg) = snapshots.wait(event_id, PICTURE_WAIT).await else {
        debug!("no snapshot for the alert's picture");
        return;
    };
    let sealed = match picture.seal(&jpeg) {
        Ok(s) if s.len() <= picture::MAX_SEALED => s,
        Ok(s) => {
            info!(bytes = s.len(), "alert picture too large for the helper");
            return;
        }
        Err(e) => {
            warn!("can't seal the alert's picture: {e}");
            return;
        }
    };
    let body = json!({ "picture": URL_SAFE_NO_PAD.encode(&sealed) }).to_string();
    let ts = clock.now().timestamp().to_string();
    let sig = identity.sign(picture::signing_input(&ts, &picture.id, body.as_bytes()).as_bytes());
    let sent = http
        .put(format!("{base}/v1/relay/pictures/{}", picture.id))
        .header("content-type", "application/json")
        .header("X-Camstead-Hub", &identity.hub_id)
        .header("X-Camstead-Timestamp", &ts)
        .header("X-Camstead-Signature", sig)
        .body(body)
        .send()
        .await;
    match sent {
        Ok(r) if r.status().is_success() => info!(bytes = sealed.len(), "alert picture left"),
        Ok(r) => warn!(status = %r.status(), "the helper didn't take the alert's picture"),
        Err(e) => warn!("alert picture: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rings_own_update_alerts_not_its_event() {
        assert!(update_alerts(Detection::Person) && update_alerts(Detection::Cry));
        assert!(!update_alerts(Detection::Visitor), "the ring update alerts, not the event's");
    }

    #[test]
    fn a_caption_rides_in_the_alert_only_when_there_is_one() {
        let text = r#"{"v":1,"kind":"event","body":"Porch"}"#.to_string();
        assert_eq!(with_caption(text.clone(), None), text);
        let v: Value = serde_json::from_str(&with_caption(text, Some("A person at the door."))).unwrap();
        assert_eq!(v["caption"], "A person at the door.");
        assert_eq!(v["body"], "Porch");
    }

    #[test]
    fn signing_input_matches_the_relay() {
        // Same expected value as cloud/crates/domain/src/push.rs.
        assert_eq!(
            signing_input("1759608912", b"abc"),
            "camstead-push:1759608912:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
