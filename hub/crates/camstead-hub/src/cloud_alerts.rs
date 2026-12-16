//! Alerts through Camstead cloud (ADR 0018, `contracts/alerts.md`), for the
//! hub inside the app ("Phone only"), which runs only while the app does.
//!
//! Each camera that can post its own alerts (a webhook) gets a channel on
//! the cloud: a secret address the camera posts to, from which the cloud
//! pushes the alert to the phones, sealed as from this hub (push v1), so
//! they show like the hub's own. Like those, they follow Away mode: the
//! camera's webhook is set in Away and cleared at home. The cloud gets the
//! camera's name and the phones' push addresses and keys, never a password.
//!
//! [`CloudAlerts::sync`] makes it all match what's wanted (on or off, mode,
//! cameras, the phones' push addresses). It runs when any of them changes,
//! and every 15 minutes while on, so an offline camera or cloud is tried
//! again. Once a day it tells the cloud about a channel though nothing
//! changed: one that's never used expires there (400 days).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use camstead_core::api::{CloudAlertCamera, CloudAlertState, CloudAlerts as Status, ModeKind, PushProvider, WsMessage};
use camstead_core::clock::Clock;
use camstead_store::Store;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{Mutex, Notify, broadcast};
use tracing::{info, warn};

use crate::access::Grant;
use crate::cameras::CameraManager;
use crate::cloud::Cloud;
use crate::identity::Identity;

pub(crate) const META: &str = "cloud_alerts";
const RETRY: Duration = Duration::from_secs(15 * 60);
/// How often the cloud is told about a channel nothing changed on.
const RETELL_SECS: i64 = 86_400;

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    enabled: bool,
    #[serde(default)]
    cameras: BTreeMap<String, Entry>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    #[serde(default)]
    channel: Option<Channel>,
    /// The camera's webhook points at the channel (Away).
    #[serde(default)]
    armed: bool,
    /// Arming turned on a camera setting (Reolink's push) that was off:
    /// clearing turns it back off.
    #[serde(default)]
    restore: bool,
    state: CloudAlertState,
}

impl Entry {
    /// The camera stops posting, with what arming turned on turned off.
    async fn disarm(&mut self, cameras: &CameraManager, camera_id: &str) -> crate::error::ApiResult<()> {
        cameras.clear_alert_webhook(camera_id, self.restore).await?;
        self.armed = false;
        self.restore = false;
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Channel {
    id: String,
    /// Where the camera posts (secret).
    url: String,
    /// Manages the channel (secret).
    key: String,
    /// The name and phones the cloud was last given.
    told: String,
    /// When (Unix seconds); 0: tell it again at the next sync.
    #[serde(default)]
    told_at: i64,
}

impl Channel {
    fn due(&self, now: i64) -> bool {
        // A clock set back counts too.
        !(0..RETELL_SECS).contains(&(now - self.told_at))
    }
}

pub struct CloudAlerts {
    store: Arc<Store>,
    cameras: Arc<CameraManager>,
    cloud: Arc<Cloud>,
    identity: Arc<Identity>,
    clock: Arc<dyn Clock>,
    http: reqwest::Client,
    /// One sync at a time.
    turn: Mutex<()>,
    poke: Notify,
}

impl CloudAlerts {
    pub fn new(
        store: Arc<Store>,
        cameras: Arc<CameraManager>,
        cloud: Arc<Cloud>,
        identity: Arc<Identity>,
        clock: Arc<dyn Clock>,
    ) -> anyhow::Result<Arc<Self>> {
        Ok(Arc::new(Self {
            store,
            cameras,
            cloud,
            identity,
            clock,
            http: crate::http::client_builder().timeout(Duration::from_secs(15)).build()?,
            turn: Mutex::new(()),
            poke: Notify::new(),
        }))
    }

    /// Syncs when the mode or a camera changes, when [`Self::changed`] is
    /// called, and every 15 minutes while on.
    pub fn spawn(self: &Arc<Self>, mut ws: broadcast::Receiver<WsMessage>) {
        let me = Arc::clone(self);
        tokio::spawn(async move {
            // The app is often open for less than a RETRY.
            if me.load().cameras.values().any(|e| me.due(e)) {
                me.changed();
            }
            loop {
                tokio::select! {
                    msg = ws.recv() => match msg {
                        Ok(WsMessage::Mode { .. } | WsMessage::Camera { .. }) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                        Ok(_) => continue,
                        Err(broadcast::error::RecvError::Closed) => return,
                    },
                    () = me.poke.notified() => {}
                    () = tokio::time::sleep(RETRY) => {}
                }
                // Let a burst of changes settle.
                tokio::time::sleep(Duration::from_secs(1)).await;
                if me.load().enabled {
                    me.sync().await;
                }
            }
        });
    }

    /// Something it depends on changed (a phone's push address, a camera
    /// removed).
    pub fn changed(&self) {
        self.poke.notify_one();
    }

    /// The cloud may have closed the channels (it does when the hub's account
    /// is deleted): it's asked at once, and what's gone is opened again.
    pub async fn recheck(&self) {
        {
            let _turn = self.turn.lock().await;
            let mut saved = self.load();
            for channel in saved.cameras.values_mut().filter_map(|e| e.channel.as_mut()) {
                channel.told_at = 0;
            }
            self.save(&saved);
        }
        self.changed();
    }

    fn due(&self, entry: &Entry) -> bool {
        let now = self.clock.now().timestamp();
        entry.channel.as_ref().is_some_and(|c| c.due(now))
    }

    pub fn status(&self) -> Status {
        let saved = self.load();
        Status {
            enabled: saved.enabled,
            cameras: saved
                .cameras
                .iter()
                .map(|(id, e)| CloudAlertCamera {
                    camera_id: id.clone(),
                    state: e.state,
                })
                .collect(),
        }
    }

    /// Switches it on or off and syncs at once.
    pub async fn set_enabled(&self, enabled: bool) -> Status {
        {
            let _turn = self.turn.lock().await;
            let mut saved = self.load();
            saved.enabled = enabled;
            self.save(&saved);
        }
        self.sync().await;
        self.status()
    }

    /// Before a camera is removed: its webhook is cleared (while its driver
    /// is still there) and its channel closed.
    pub async fn camera_removed(&self, camera_id: &str) {
        let _turn = self.turn.lock().await;
        let mut saved = self.load();
        if let Some(mut entry) = saved.cameras.remove(camera_id) {
            if entry.armed {
                let _ = entry.disarm(&self.cameras, camera_id).await;
            }
            if let Some(channel) = &entry.channel {
                self.close(channel).await;
            }
            self.save(&saved);
        }
    }

    pub async fn sync(&self) {
        let _turn = self.turn.lock().await;
        let mut saved = self.load();
        if !saved.enabled {
            for (camera_id, mut entry) in std::mem::take(&mut saved.cameras) {
                if entry.armed {
                    let _ = entry.disarm(&self.cameras, &camera_id).await;
                }
                if let Some(channel) = &entry.channel {
                    self.close(channel).await;
                }
            }
            self.save(&saved);
            return;
        }
        let away = matches!(self.store.mode(), Ok(Some(m)) if m.mode == ModeKind::Away);
        let cameras = self.cameras.list();
        let gone: Vec<String> = saved
            .cameras
            .keys()
            .filter(|id| !cameras.iter().any(|c| &c.id == *id))
            .cloned()
            .collect();
        for id in gone {
            if let Some(Entry {
                channel: Some(channel), ..
            }) = saved.cameras.remove(&id)
            {
                self.close(&channel).await;
            }
        }
        for camera in &cameras {
            let entry = saved.cameras.get(&camera.id).cloned();
            let next = self
                .sync_camera(&camera.id, &camera.name, camera.capabilities.alert_webhook, away, entry)
                .await;
            saved.cameras.insert(camera.id.clone(), next);
        }
        self.save(&saved);
    }

    async fn sync_camera(&self, camera_id: &str, name: &str, can: bool, away: bool, entry: Option<Entry>) -> Entry {
        let mut entry = entry.unwrap_or(Entry {
            channel: None,
            armed: false,
            restore: false,
            state: CloudAlertState::Failed,
        });
        if !can {
            if let Some(channel) = entry.channel.take() {
                self.close(&channel).await;
            }
            return Entry {
                channel: None,
                armed: false,
                restore: false,
                state: CloudAlertState::Unsupported,
            };
        }
        let targets = self.targets(camera_id);
        if targets.is_empty() {
            if entry.armed {
                let _ = entry.disarm(&self.cameras, camera_id).await;
            }
            entry.state = CloudAlertState::NoPhone;
            return entry;
        }
        let told = json!({"name": name, "targets": targets}).to_string();
        let now = self.clock.now().timestamp();
        let channel = match entry.channel.take() {
            Some(c) if c.told == told && !c.due(now) => Ok(c),
            Some(c) => match self.update(&c, name, &targets).await {
                Ok(true) => Ok(Channel { told, told_at: now, ..c }),
                // The cloud forgot it: a new one.
                Ok(false) => self.open(camera_id, name, &targets, told).await,
                // Nothing new to say: it works as it is, told again later.
                Err(e) if c.told == told => {
                    info!(camera = camera_id, "cloud alerts: the channel wasn't renewed: {e}");
                    Ok(c)
                }
                Err(e) => {
                    entry.channel = Some(c);
                    Err(e)
                }
            },
            None => self.open(camera_id, name, &targets, told).await,
        };
        let channel = match channel {
            Ok(c) => c,
            Err(e) => {
                warn!(camera = camera_id, "cloud alerts: the cloud didn't take the channel: {e}");
                entry.state = CloudAlertState::Failed;
                return entry;
            }
        };
        let replaced = entry.channel.as_ref().is_none_or(|c| c.url != channel.url);
        entry.channel = Some(channel.clone());
        // The camera posts in Away mode only.
        if away && (!entry.armed || replaced || entry.state == CloudAlertState::Failed) {
            let armed = async {
                // Kept across retries: only the first arming saw it off.
                entry.restore |= self.cameras.set_alert_webhook(camera_id, &channel.url).await?;
                self.cameras.test_alert_webhook(camera_id, &channel.url).await
            };
            match armed.await {
                Ok(true) => {
                    entry.armed = true;
                    entry.state = CloudAlertState::Armed;
                    info!(camera = camera_id, "cloud alerts armed");
                }
                Ok(false) => {
                    entry.armed = true;
                    entry.state = CloudAlertState::Failed;
                    warn!(camera = camera_id, "cloud alerts: the camera's test didn't reach the cloud");
                }
                Err(e) => {
                    entry.state = CloudAlertState::Failed;
                    warn!(
                        camera = camera_id,
                        "cloud alerts: the camera didn't take its webhook: {}", e.message
                    );
                }
            }
        } else if !away {
            if entry.armed {
                match entry.disarm(&self.cameras, camera_id).await {
                    Ok(()) => {}
                    Err(e) => {
                        warn!(
                            camera = camera_id,
                            "cloud alerts: couldn't clear the camera's webhook: {}", e.message
                        );
                        entry.state = CloudAlertState::Failed;
                        return entry;
                    }
                }
            }
            entry.state = CloudAlertState::Home;
        }
        entry
    }

    /// The phones that see this camera, hear something of it in Away and can
    /// take an FCM push, each with the kinds it has off and its quiet hours: the cloud
    /// applies them, since no hub runs when the camera posts.
    fn targets(&self, camera_id: &str) -> Vec<Value> {
        let (Ok(devices), Ok(groups)) = (self.store.devices(), self.store.groups()) else {
            return Vec::new();
        };
        let now = self.clock.now();
        let camera = self.cameras.alert_kinds(camera_id);
        devices
            .iter()
            .filter(|d| Grant::new(d, &groups, now).looks_back(camera_id))
            .filter_map(|d| {
                let push = d.push.as_ref()?;
                (push.provider == Some(PushProvider::Fcm)).then_some(())?;
                let mut target = json!({"provider": "fcm", "token": push.token.as_ref()?, "publicKey": push.public_key.as_ref()?});
                let n = &d.notifications;
                // The kinds it has off here in Away; with nothing on, it isn't
                // told at all.
                let muted = camstead_core::notify::away_muted(n, &camera)?;
                if !muted.is_empty() {
                    target["mutedKinds"] = json!(muted);
                }
                if let Some(h) = &n.quiet_hours {
                    target["quietHours"] = json!(h);
                }
                Some(target)
            })
            .collect()
    }

    fn base(&self) -> String {
        self.cloud.hosted().trim_end_matches('/').to_string()
    }

    async fn open(&self, camera_id: &str, name: &str, targets: &[Value], told: String) -> anyhow::Result<Channel> {
        let base = self.base();
        let resp = self
            .http
            .post(format!("{base}/v1/alerts/channels"))
            .json(&json!({"hubId": self.identity.hub_id, "cameraId": camera_id, "cameraName": name, "targets": targets}))
            .send()
            .await?;
        anyhow::ensure!(resp.status().is_success(), "the cloud answered {}", resp.status());
        let v: Value = resp.json().await?;
        let field = |k: &str| v[k].as_str().map(str::to_string).ok_or_else(|| anyhow::anyhow!("no {k}"));
        Ok(Channel {
            id: field("id")?,
            url: format!("{base}{}", field("path")?),
            key: field("key")?,
            told,
            told_at: self.clock.now().timestamp(),
        })
    }

    /// False when the cloud doesn't know the channel any more.
    async fn update(&self, channel: &Channel, name: &str, targets: &[Value]) -> anyhow::Result<bool> {
        let resp = self
            .http
            .put(format!("{}/v1/alerts/channels/{}", self.base(), channel.id))
            .bearer_auth(&channel.key)
            .json(&json!({"cameraName": name, "targets": targets}))
            .send()
            .await?;
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(false);
        }
        anyhow::ensure!(resp.status().is_success(), "the cloud answered {}", resp.status());
        Ok(true)
    }

    /// Best effort: an unreachable cloud keeps a channel nothing posts to.
    async fn close(&self, channel: &Channel) {
        let sent = self
            .http
            .delete(format!("{}/v1/alerts/channels/{}", self.base(), channel.id))
            .bearer_auth(&channel.key)
            .send()
            .await;
        if let Err(e) = sent {
            warn!("cloud alerts: couldn't close a channel: {e}");
        }
    }

    fn load(&self) -> Saved {
        self.store
            .meta(META)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    fn save(&self, saved: &Saved) {
        match serde_json::to_string(saved) {
            Ok(raw) => {
                if let Err(e) = self.store.set_meta(META, &raw) {
                    warn!("cloud alerts: not saved: {e}");
                }
            }
            Err(e) => warn!("cloud alerts: not saved: {e}"),
        }
    }
}
