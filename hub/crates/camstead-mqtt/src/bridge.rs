//! The bridge at run time. One task drives the MQTT connection and its
//! retries; another keeps the broker in step with the hub.
//!
//! The broker is kept in step by comparison: from what it knows (the hub's
//! info, mode and cameras, plus floodlight read-backs, sirens and event
//! pictures) the bridge builds every retained message that should be on the
//! broker (`ha.rs`), publishes the ones that differ from what it put there
//! on this connection, and clears the ones that should no longer be. After a
//! reconnect (a restarted broker may have lost everything) or Home Assistant's
//! birth message it publishes everything again. Configs this hub left on the
//! broker earlier (a camera removed while the bridge was away) come back on
//! subscription and are cleared.
//!
//! Nothing here waits on the broker: publishes are queued without waiting
//! (`try_publish`), and hub calls that reach a camera run in their own tasks.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use camstead_core::api::{Camera, LightRequest, LightState};
use rumqttc::{AsyncClient, Event as MqttEvent, EventLoop, LastWill, MqttOptions, Outgoing, Packet, QoS, SubscribeFilter};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::{Instant, interval_at};
use tracing::{debug, info, warn};

use crate::ha::{self, CameraState, Command, Retained};
use crate::topics::{Inbound, Topics};
use crate::{Config, ConfigError, Hub, HubInfo, Update};

/// Commands are small; Home Assistant's configs come back for the sweep.
const MAX_INCOMING: usize = 256 * 1024;
/// Event pictures are the largest messages.
const MAX_OUTGOING: usize = 8 * 1024 * 1024;
/// Requests the client queues for the connection.
const REQUESTS: usize = 1024;
/// A hub that vanishes shows as offline within 1.5× this (the broker's rule).
const KEEP_ALIVE: Duration = Duration::from_secs(30);
/// A publish that couldn't be queued is tried again this often.
const RETRY_PUBLISH: Duration = Duration::from_secs(5);
/// Events whose picture was already fetched (start and end both mention it).
const SEEN_EVENTS: usize = 64;

/// The running bridge. Dropping it stops the bridge at once, without a
/// goodbye: the broker then publishes the hub's last will (`offline`).
pub struct Handle {
    stop: Option<oneshot::Sender<()>>,
    bridge: JoinHandle<()>,
    net: JoinHandle<()>,
}

impl Handle {
    /// Say `offline` and disconnect, waiting at most `wait`.
    pub async fn shutdown(mut self, wait: Duration) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        let _ = tokio::time::timeout(wait, async {
            let _ = (&mut self.bridge).await;
            let _ = (&mut self.net).await;
        })
        .await;
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.bridge.abort();
        self.net.abort();
    }
}

/// Start the bridge. It connects in the background, retrying with backoff
/// for as long as it runs; `updates` come from the hub.
pub fn spawn(config: Config, hub: Arc<dyn Hub>, updates: mpsc::Receiver<Update>) -> Result<Handle, ConfigError> {
    let info = hub.info();
    let topics = Topics::new(&config.prefix, &config.discovery_prefix, &info.id);
    let mut options = MqttOptions::new(client_id(&info.id), config.host.clone(), config.port);
    options
        .set_keep_alive(KEEP_ALIVE)
        .set_clean_session(true)
        .set_max_packet_size(MAX_INCOMING, MAX_OUTGOING)
        .set_last_will(LastWill::new(topics.status(), ha::OFFLINE, QoS::AtLeastOnce, true));
    match (&config.username, &config.password) {
        (Some(user), password) => {
            options.set_credentials(user.clone(), password.clone().unwrap_or_default());
        }
        (None, Some(_)) => warn!("mqtt: a password needs a user name (mqtt://user@host); connecting without both"),
        (None, None) => {}
    }
    if config.tls {
        options.set_transport(rumqttc::Transport::tls_with_config(rumqttc::TlsConfiguration::Rustls(
            crate::tls::client_config()?,
        )));
    }
    let (client, eventloop) = AsyncClient::new(options, REQUESTS);
    let (net_tx, net_rx) = mpsc::channel(256);
    let (internal_tx, internal_rx) = mpsc::channel(256);
    let (stop_tx, stop_rx) = oneshot::channel();
    info!(
        broker = %config.broker(),
        prefix = %config.prefix,
        discovery = %config.discovery_prefix,
        "mqtt bridge on; anyone who can publish on this broker can change Home/Away, privacy mode, floodlights and sirens"
    );
    let net = tokio::spawn(drive(eventloop, net_tx, config.retry_min, config.retry_max, config.broker()));
    let bridge = Bridge {
        mode: hub.mode(),
        hub,
        client,
        topics,
        config,
        info,
        cameras: BTreeMap::new(),
        automations: Vec::new(),
        published: HashMap::new(),
        connected: false,
        dirty: false,
        reading_light: HashSet::new(),
        seen_events: VecDeque::new(),
        swept: HashSet::new(),
        siren_until: HashMap::new(),
        internal: internal_tx,
    };
    let bridge = tokio::spawn(bridge.run(net_rx, updates, internal_rx, stop_rx));
    Ok(Handle {
        stop: Some(stop_tx),
        bridge,
        net,
    })
}

/// 21 characters, under MQTT 3.1.1's 23 that every broker must accept: the
/// random end of the hub's UUIDv7.
fn client_id(hub_id: &str) -> String {
    let hex: String = hub_id.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    format!("camstead-{}", &hex[hex.len().saturating_sub(12)..])
}

enum Net {
    Up,
    Down,
    Message { topic: String, payload: Bytes, retain: bool },
}

/// Poll the connection; after an error wait, doubling from `min` to `max`.
async fn drive(mut eventloop: EventLoop, tx: mpsc::Sender<Net>, min: Duration, max: Duration, broker: String) {
    let mut wait = min;
    let mut failures = 0u32;
    loop {
        match eventloop.poll().await {
            Ok(MqttEvent::Incoming(Packet::ConnAck(_))) => {
                if failures > 0 {
                    info!(%broker, failures, "mqtt broker reachable again");
                } else {
                    info!(%broker, "mqtt connected");
                }
                failures = 0;
                wait = min;
                if tx.send(Net::Up).await.is_err() {
                    return;
                }
            }
            Ok(MqttEvent::Incoming(Packet::Publish(p))) => {
                let message = Net::Message {
                    topic: p.topic,
                    payload: p.payload,
                    retain: p.retain,
                };
                if tx.send(message).await.is_err() {
                    return;
                }
            }
            // Our goodbye went out (`Handle::shutdown`).
            Ok(MqttEvent::Outgoing(Outgoing::Disconnect)) => return,
            Ok(_) => {}
            Err(e) => {
                failures += 1;
                if failures == 1 || failures.is_multiple_of(20) {
                    warn!(%broker, failures, "mqtt: {e}; retrying in the background");
                } else {
                    debug!(%broker, failures, "mqtt: {e}");
                }
                if tx.send(Net::Down).await.is_err() {
                    return;
                }
                tokio::time::sleep(wait).await;
                wait = (wait * 2).min(max);
            }
        }
    }
}

enum Internal {
    /// A floodlight read back (`None`: the read failed).
    Light(String, Option<LightState>),
    /// A siren command went through.
    Siren(String, bool),
    SirenEnds(String),
    Snapshot(String, Bytes),
}

struct Bridge {
    hub: Arc<dyn Hub>,
    client: AsyncClient,
    topics: Topics,
    config: Config,
    info: HubInfo,
    mode: camstead_core::api::ModeKind,
    cameras: BTreeMap<String, CameraState>,
    /// Rules with an `mqtt` step: Home Assistant device triggers (ADR 0042).
    automations: Vec<crate::AutomationInfo>,
    /// What this connection put on the broker, by topic.
    published: HashMap<String, Bytes>,
    connected: bool,
    /// A publish couldn't be queued: compare again soon.
    dirty: bool,
    reading_light: HashSet<String>,
    seen_events: VecDeque<String>,
    /// Removed cameras cleared on this connection.
    swept: HashSet<String>,
    siren_until: HashMap<String, Instant>,
    internal: mpsc::Sender<Internal>,
}

impl Bridge {
    async fn run(
        mut self,
        mut net: mpsc::Receiver<Net>,
        mut updates: mpsc::Receiver<Update>,
        mut internal: mpsc::Receiver<Internal>,
        mut stop: oneshot::Receiver<()>,
    ) {
        self.sync();
        let start = Instant::now();
        let mut resync = interval_at(start + self.config.resync, self.config.resync);
        let mut lights = interval_at(start + self.config.light_poll, self.config.light_poll);
        let mut retry = interval_at(start + RETRY_PUBLISH, RETRY_PUBLISH);
        loop {
            tokio::select! {
                _ = &mut stop => break,
                Some(n) = net.recv() => self.on_net(n),
                u = updates.recv() => match u {
                    Some(u) => self.on_update(u),
                    // The hub is going away.
                    None => break,
                },
                Some(i) = internal.recv() => self.on_internal(i),
                _ = resync.tick() => self.sync(),
                _ = lights.tick() => self.poll_lights(),
                _ = retry.tick(), if self.dirty => {
                    self.dirty = false;
                    self.reconcile();
                }
            }
        }
        if self.connected {
            let offline = ha::offline(&self.topics);
            let _ = self
                .client
                .try_publish(offline.topic, QoS::AtLeastOnce, true, Vec::from(offline.payload));
            let _ = self.client.try_disconnect();
        }
    }

    fn on_net(&mut self, n: Net) {
        match n {
            Net::Up => {
                self.connected = true;
                self.published.clear();
                self.swept.clear();
                let filters = [
                    self.topics.mode_set(),
                    self.topics.camera_commands(),
                    self.topics.ha_status(),
                    self.topics.configs(),
                ]
                .map(|path| SubscribeFilter::new(path, QoS::AtLeastOnce));
                if let Err(e) = self.client.try_subscribe_many(filters) {
                    warn!("mqtt: can't subscribe: {e}");
                }
                self.sync();
            }
            Net::Down => {
                self.connected = false;
                self.published.clear();
            }
            Net::Message { topic, payload, retain } => self.on_message(&topic, &payload, retain),
        }
    }

    fn on_message(&mut self, topic: &str, payload: &[u8], retain: bool) {
        let Some(inbound) = self.topics.parse(topic) else { return };
        match inbound {
            Inbound::HaStatus => {
                if !retain && payload == ha::ONLINE.as_bytes() {
                    info!("mqtt: Home Assistant started; publishing everything again");
                    self.published.clear();
                    self.reconcile();
                }
            }
            // Kept by the broker from before this connection: still wanted?
            Inbound::Config { object, .. } => {
                if retain && !payload.is_empty() {
                    self.sweep(topic, object);
                }
            }
            Inbound::ModeSet | Inbound::CameraSet { .. } => {
                // Someone clearing a retained command, not a command.
                if payload.is_empty() {
                    return;
                }
                if retain {
                    // It would run again on every reconnect.
                    warn!(topic, "mqtt: ignoring a retained command; clear it on the broker");
                    return;
                }
                match ha::command(inbound, payload) {
                    Ok(cmd) => self.command(cmd),
                    Err(why) => warn!(topic, "mqtt: command ignored: {why}"),
                }
            }
        }
    }

    fn on_update(&mut self, u: Update) {
        match u {
            Update::Camera(id) => {
                match self.hub.camera(&id) {
                    Some(cam) => self.upsert(cam),
                    None => {
                        self.cameras.remove(&id);
                    }
                }
                self.reconcile();
            }
            Update::Event(ev) => {
                let wants_picture = self.cameras.get(&ev.camera_id).is_some_and(|c| c.camera.capabilities.snapshot);
                if !ev.has_snapshot || !wants_picture || self.seen_events.contains(&ev.id) {
                    return;
                }
                self.seen_events.push_back(ev.id.clone());
                if self.seen_events.len() > SEEN_EVENTS {
                    self.seen_events.pop_front();
                }
                let (hub, tx) = (Arc::clone(&self.hub), self.internal.clone());
                tokio::spawn(async move {
                    if let Some(jpeg) = hub.event_snapshot(&ev.id).await {
                        let _ = tx.send(Internal::Snapshot(ev.camera_id, jpeg)).await;
                    }
                });
            }
            Update::Mode(mode) => {
                self.mode = mode;
                self.reconcile();
            }
            Update::Resync => self.sync(),
            // An event, not a state: never retained, and lost while the
            // broker is away (the rule's run says it went).
            Update::Automation { id, payload } => {
                if !self.connected {
                    warn!(automation = %id, "mqtt: an automation's message lost: the broker isn't connected");
                    return;
                }
                let topic = self.topics.automation(&id);
                if let Err(e) = self.client.try_publish(topic, QoS::AtLeastOnce, false, payload.into_bytes()) {
                    warn!(automation = %id, "mqtt: an automation's message wasn't queued: {e}");
                }
            }
        }
    }

    fn on_internal(&mut self, i: Internal) {
        match i {
            Internal::Light(id, state) => {
                self.reading_light.remove(&id);
                if let (Some(state), Some(cam)) = (state, self.cameras.get_mut(&id)) {
                    cam.light = Some(state);
                }
            }
            Internal::Siren(id, on) => {
                let Some(cam) = self.cameras.get_mut(&id) else { return };
                cam.siren = on;
                if on {
                    let secs = Duration::from_secs(u64::from(self.config.siren_seconds));
                    self.siren_until.insert(id.clone(), Instant::now() + secs);
                    let tx = self.internal.clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(secs).await;
                        let _ = tx.send(Internal::SirenEnds(id)).await;
                    });
                } else {
                    self.siren_until.remove(&id);
                }
            }
            Internal::SirenEnds(id) => {
                // A later ON pushed the end back.
                if self.siren_until.get(&id).is_some_and(|until| *until > Instant::now()) {
                    return;
                }
                self.siren_until.remove(&id);
                if let Some(cam) = self.cameras.get_mut(&id) {
                    cam.siren = false;
                }
            }
            Internal::Snapshot(id, jpeg) => {
                if let Some(cam) = self.cameras.get_mut(&id) {
                    cam.snapshot = Some(jpeg);
                }
            }
        }
        self.reconcile();
    }

    /// Read everything from the hub again.
    fn sync(&mut self) {
        self.info = self.hub.info();
        self.mode = self.hub.mode();
        self.automations = self.hub.automations();
        let cameras = self.hub.cameras();
        let ids: HashSet<&str> = cameras.iter().map(|c| c.id.as_str()).collect();
        self.cameras.retain(|id, _| ids.contains(id.as_str()));
        for cam in cameras {
            self.upsert(cam);
        }
        self.reconcile();
    }

    fn upsert(&mut self, cam: Camera) {
        let id = cam.id.clone();
        match self.cameras.get_mut(&id) {
            Some(state) => state.update(cam),
            None => {
                self.cameras.insert(id.clone(), CameraState::new(cam));
            }
        }
        let state = &self.cameras[&id];
        // Its first read shows whether it dims; only ask a camera that answers.
        if state.camera.capabilities.light && state.light.is_none() && ha::available(state.camera.status) {
            self.read_light(&id);
        }
    }

    /// A change from the app arrives no other way.
    fn poll_lights(&mut self) {
        let ids: Vec<String> = self
            .cameras
            .values()
            .filter(|c| c.camera.capabilities.light && ha::available(c.camera.status))
            .map(|c| c.camera.id.clone())
            .collect();
        for id in ids {
            self.read_light(&id);
        }
    }

    fn read_light(&mut self, id: &str) {
        if !self.reading_light.insert(id.to_string()) {
            return;
        }
        let (hub, tx, id) = (Arc::clone(&self.hub), self.internal.clone(), id.to_string());
        tokio::spawn(async move {
            let state = match hub.light(&id).await {
                Ok(s) => Some(s),
                Err(e) => {
                    debug!(camera = %id, "mqtt: reading the floodlight: {e}");
                    None
                }
            };
            let _ = tx.send(Internal::Light(id, state)).await;
        });
    }

    fn command(&mut self, cmd: Command) {
        let (hub, tx) = (Arc::clone(&self.hub), self.internal.clone());
        let can = |camera: &str, f: fn(&CameraState) -> bool| match self.cameras.get(camera) {
            Some(c) if f(c) => true,
            Some(_) => {
                warn!(camera, "mqtt: this camera can't do that");
                false
            }
            None => {
                warn!(camera, "mqtt: no such camera (removed?)");
                false
            }
        };
        match cmd {
            Command::Mode { mode } => {
                if mode == self.hub.mode() {
                    // Show Home Assistant the mode again.
                    self.published.remove(&self.topics.mode());
                    self.reconcile();
                    return;
                }
                tokio::spawn(async move {
                    if let Err(e) = hub.set_mode(mode).await {
                        warn!("mqtt: changing the mode: {e}");
                    }
                });
            }
            Command::Privacy { camera, on } => {
                if !can(&camera, |c| c.camera.capabilities.privacy) {
                    return;
                }
                // The hub announces the camera's new status (an `Update`).
                tokio::spawn(async move {
                    if let Err(e) = hub.set_privacy(&camera, on).await {
                        warn!(camera, "mqtt: privacy mode: {e}");
                    }
                });
            }
            Command::Light { camera, on, brightness } => {
                if !can(&camera, |c| c.camera.capabilities.light) {
                    return;
                }
                tokio::spawn(async move {
                    match hub.set_light(&camera, LightRequest { on, brightness }).await {
                        Ok(state) => {
                            let _ = tx.send(Internal::Light(camera, Some(state))).await;
                        }
                        Err(e) => warn!(camera, "mqtt: floodlight: {e}"),
                    }
                });
            }
            Command::Siren { camera, on } => {
                if !can(&camera, |c| c.camera.capabilities.siren) {
                    return;
                }
                let seconds = self.config.siren_seconds;
                tokio::spawn(async move {
                    match hub.siren(&camera, on, seconds).await {
                        Ok(()) => {
                            let _ = tx.send(Internal::Siren(camera, on)).await;
                        }
                        Err(e) => warn!(camera, "mqtt: siren: {e}"),
                    }
                });
            }
        }
    }

    /// Every retained message that should be on the broker, `online` last.
    fn desired(&self) -> Vec<Retained> {
        let mut out = ha::hub_messages(&self.topics, &self.info, self.mode);
        for cam in self.cameras.values() {
            out.extend(ha::camera_messages(&self.topics, &self.info, cam));
        }
        for a in &self.automations {
            out.push(ha::automation_trigger(&self.topics, &self.info, a));
        }
        out.push(ha::online(&self.topics));
        out
    }

    /// Publish what changed since the last time, clear what's gone.
    fn reconcile(&mut self) {
        if !self.connected {
            return;
        }
        let desired = self.desired();
        let wanted: HashSet<&str> = desired.iter().map(|m| m.topic.as_str()).collect();
        let gone: Vec<String> = self.published.keys().filter(|t| !wanted.contains(t.as_str())).cloned().collect();
        for topic in gone {
            if self.publish(&topic, Bytes::new()) {
                self.published.remove(&topic);
            }
        }
        for m in desired {
            if self.published.get(&m.topic) == Some(&m.payload) {
                continue;
            }
            if self.publish(&m.topic, m.payload.clone()) {
                self.published.insert(m.topic, m.payload);
            }
        }
    }

    /// A config the broker kept from before: clear it unless it's still
    /// wanted, with the state of a camera the hub no longer has.
    fn sweep(&mut self, topic: &str, object: &str) {
        let desired = self.desired();
        let wanted = |t: &str| desired.iter().any(|m| m.topic == t);
        if wanted(topic) {
            return;
        }
        debug!(topic, "mqtt: clearing a config the hub no longer has");
        self.publish(topic, Bytes::new());
        // A rule's device trigger has no state of its own (ADR 0042).
        if object.starts_with(ha::AUTOMATION_OBJECT) {
            return;
        }
        let Some((camera, leaf)) = ha::split_object(object) else { return };
        if self.cameras.contains_key(camera) {
            let state = self.topics.camera(camera, leaf);
            if !wanted(&state) {
                self.publish(&state, Bytes::new());
            }
        } else if self.swept.insert(camera.to_string()) {
            info!(camera, "mqtt: clearing a removed camera");
            for t in ha::camera_topics(&self.topics, camera) {
                if t != topic {
                    self.publish(&t, Bytes::new());
                }
            }
        }
    }

    /// Queue a retained publish; false when it must be tried again.
    fn publish(&mut self, topic: &str, payload: Bytes) -> bool {
        if payload.len() + topic.len() + 16 > MAX_OUTGOING {
            warn!(topic, bytes = payload.len(), "mqtt: too large to publish");
            return true;
        }
        match self.client.try_publish(topic, QoS::AtLeastOnce, true, Vec::from(payload)) {
            Ok(()) => true,
            Err(e) => {
                debug!(topic, "mqtt: publish deferred: {e}");
                self.dirty = true;
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn client_ids_fit_every_broker() {
        let id = super::client_id("0192a8f0-0000-7000-8000-0000000000c1");
        assert_eq!(id, "camstead-0000000000c1");
        assert!(id.len() <= 23);
        assert_eq!(super::client_id("short"), "camstead-");
    }
}
