//! The Camstead hub as a library, so the binary and the integration tests
//! build exactly the same thing.

pub mod access;
pub mod account;
pub mod addon;
// Camera administration and advanced network (2026-10-17, ADR 0041).
pub mod admin;
pub mod ai;
pub mod alerting;
pub mod api;
pub mod archive;
pub mod audit;
// Automations: "when this, do that" (ADR 0038).
pub mod automations;
pub mod backup;
// Camera time from the hub: zones, summer time and clocks (ADR 0043).
pub mod camera_time;
pub mod cameras;
pub mod claims;
// The camera's video codec, H.265 to H.264 (ADR 0051).
pub mod cloud;
pub mod cloud_ai;
pub mod cloud_alerts;
pub mod cloud_plan;
pub mod cloud_recording;
pub mod codec;
// Email alerts and FTP uploads over the API.
pub mod delivery;
pub mod dev;
pub mod disk;
pub mod error;
// Exports of continuous video (2026-10-17).
pub mod export;
pub mod groups;
pub mod history;
pub mod http;
pub mod hub_zones;
pub mod identity;
// One hub per data folder and per machine: `hub.lock`, the API port (ADR 0109).
pub mod instance;
pub mod local_recording;
// The hub's own alert mail (email for cameras without it).
pub mod mail;
// The camera's card and sounds (2026-10-17).
pub mod media;
pub mod modes;
pub mod mqtt;
pub mod net;
pub mod pair_requests;
pub mod pairing;
pub mod people;
// Pictures from a keyframe for cameras with none of their own (ADR 0106).
pub mod pictures;
// Brand presets: the catalog route, adding with a preset, discovery's brands (ADR 0052).
pub mod presets;
pub mod ptz;
pub mod push;
pub mod reach;
pub mod recorder;
pub mod relay;
pub mod remote;
pub mod seal;
pub mod segment;
// Sound alerts the hub hears itself (ADR 0117).
pub mod sound;
pub mod state;
pub mod talk;
// Time lapse from keyframes (ADR 0039).
pub mod timelapse;
pub mod webpush;
// The camera's Wi-Fi: its network, signal, a switch (ADR 0045).
pub mod wifi;

use std::collections::HashMap;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use camstead_core::clock::Clock;
use camstead_core::driver::DriverFactory;
use camstead_media::{EngineConfig, MediaEngine};
use camstead_store::Store;
use tokio::sync::broadcast;
use tracing::{info, warn};

use crate::cameras::{CameraDeps, CameraManager, Notifier};
use crate::identity::Identity;
use crate::state::AppState;

/// How long clips, events and their snapshots are kept until the owner picks
/// "Delete after" in Clip storage (the recorder's retention).
pub const EVENT_RETENTION_DAYS: i64 = 30;

pub struct HubOptions {
    pub data_dir: PathBuf,
    /// Home network and VPN addresses for WebRTC candidates and pairing links.
    pub interfaces: net::Interfaces,
    /// Re-read the interfaces every 30 s (a VPN that comes up after the hub,
    /// a new DHCP lease). Off in tests, which pass fixed addresses.
    pub watch_network: bool,
    /// Free room on the hub's disk every minute (`disk::tend`). Off in
    /// tests: the machine running them isn't the hub's disk (a nearly full
    /// /tmp deleted their clips).
    pub watch_disk: bool,
    /// Extra `host:port` phones can try away from home (`--advertise`).
    pub advertise: Vec<String>,
    pub api_port: u16,
    pub udp_port: u16,
    pub clock: Arc<dyn Clock>,
    pub factories: Vec<Arc<dyn DriverFactory>>,
    /// Called for each new event (push notifications plug in here).
    pub notifier: Notifier,
    /// Rendezvous + push relay forced on the hub (`--cloud-url`, add-on
    /// option), locking the owner's choice; None = the owner chooses in the
    /// app (`crate::cloud`).
    pub cloud_url: Option<String>,
    /// `--no-cloud`: home network and VPN only, locked.
    pub no_cloud: bool,
    /// The hub inside the app in Phone only: home only, locked, but linked
    /// to the owner's account for what needs it ([`cloud::Locked::Home`]).
    pub this_phone: bool,
    /// What "Camstead cloud" points to (`cloud::CAMSTEAD_CLOUD_URL`).
    pub hosted_cloud_url: String,
    /// STUN servers for remote access (`host:port`).
    pub stun_servers: Vec<String>,
    /// TURN server for phones away from home (coturn with `use-auth-secret`).
    pub turn: Option<reach::Turn>,
    /// How old the relay status may be before the video rule asks the
    /// helper again (`relay::DEFAULT_STATUS_TTL`; shorter for QA).
    pub relay_status_ttl: Duration,
    /// Ranges that count as the home network besides the hub's own /24s, for
    /// rejoining as owner (`--home-network`; `contracts/homes.md` §2).
    pub home_networks: Vec<net::Cidr>,
    /// The hub can restart itself after a restore (`crate::backup`): the
    /// binary re-execs; the hub inside the app can't.
    pub can_restart: bool,
    /// Randomness for what the hub makes (camera passwords; rule 8):
    /// `admin::SystemRandom`, or a fixed stream in tests.
    pub random: Arc<dyn camstead_core::random::Random>,
    /// The hub inside the app: the key the phone's Keychain or Keystore
    /// holds, which seals camera passwords and the hub's other secrets in
    /// its database (ADR 0044). None on a home hub (plain, as before).
    pub secrets_key: Option<camstead_store::SecretsKey>,
}

/// Open everything and start the cameras. Doesn't bind the HTTPS API.
pub async fn start(opts: HubOptions) -> anyhow::Result<AppState> {
    std::fs::create_dir_all(&opts.data_dir)?;
    let store = Arc::new(Store::open_with(&opts.data_dir.join("hub.db"), opts.secrets_key.as_ref())?);
    match store.sealing() {
        camstead_store::Sealing::Plain | camstead_store::Sealing::Sealed => {}
        camstead_store::Sealing::Migrated { secrets } => {
            tracing::info!(secrets, "secrets sealed with the phone's key; the file was rewritten without them");
        }
        camstead_store::Sealing::KeyLost(loss) => tracing::warn!(
            cameras = loss.cameras,
            automations = loss.automations,
            settings = loss.settings,
            "secrets sealed with a key that's gone were dropped; cameras wait for their passwords"
        ),
    }
    // A restore staged before the restart goes in before anything reads
    // the identity or the cameras.
    let restored = backup::apply_staged(&opts.data_dir, &store, opts.clock.now());
    // A hub without an id yet is new: it starts in Away (ADR 0023,
    // amendment 2026-12-04).
    let new_hub = store.meta("hub_id")?.is_none();
    let identity = Arc::new(Identity::load_or_create(&opts.data_dir, &store)?);
    state::seed_mode(&store, new_hub, opts.clock.now())?;
    let snapshots = opts.data_dir.join("snapshots");
    std::fs::create_dir_all(&snapshots)?;
    store.close_open_events(&opts.clock.now())?;

    let locked = match (opts.no_cloud, &opts.cloud_url) {
        (true, _) => Some(cloud::Locked::Off),
        _ if opts.this_phone => Some(cloud::Locked::Home),
        (false, Some(u)) => Some(cloud::Locked::Url(u.clone())),
        (false, None) => None,
    };
    let cloud = cloud::Cloud::new(Arc::clone(&store), locked, opts.hosted_cloud_url.clone());
    let (tunnel_tx, tunnel_rx) = tokio::sync::mpsc::channel(256);
    let engine = Arc::new(
        MediaEngine::start(EngineConfig {
            host_ips: opts.interfaces.all(),
            udp_port: opts.udp_port,
            stun_servers: if cloud.effective().is_some() {
                opts.stun_servers.clone()
            } else {
                Vec::new()
            },
            tunnel: Some(tunnel_tx),
        })
        .await?,
    );
    // Streams that aren't RTSP go through their driver's protocol (Tapo's
    // `tapo://`, ADR 0059): registered before any camera starts.
    for source in opts.factories.iter().flat_map(|f| f.frame_sources()) {
        engine.add_frame_source(source);
    }
    let (ws, _) = broadcast::channel(256);
    // Continuous segments a hard stop left open keep what their file holds.
    local_recording::repair_open_segments(&store, &opts.data_dir);
    // The hub's own alert mail; the hub inside the app in Phone only sends none.
    let mail = mail::HubMail::new(
        Arc::clone(&store),
        Arc::clone(&opts.clock),
        !opts.this_phone,
        push::Snapshots::new(ws.clone(), Arc::clone(&store), snapshots.clone()),
    );
    let recorder = Arc::new(recorder::Recorder::new(
        Arc::clone(&store),
        Arc::clone(&opts.clock),
        ws.clone(),
        &opts.data_dir,
        EVENT_RETENTION_DAYS,
    ));
    let cameras = Arc::new(CameraManager::new(CameraDeps {
        store: Arc::clone(&store),
        engine: Arc::clone(&engine),
        clock: Arc::clone(&opts.clock),
        ws: ws.clone(),
        snapshots_dir: snapshots,
        notifier: opts.notifier,
        factories: opts.factories,
        recorder: Arc::clone(&recorder),
    }));
    // The free local AI (ADR 0113). Android and iOS get the phone tier by
    // their OS; `this_phone` only means Phone only, which a computer's app
    // runs too.
    let (ai, ai_outcomes) = ai::Ai::start(Arc::clone(&store), &opts.data_dir, false);
    cameras.set_ai(Arc::clone(&ai));
    cameras.load_all()?;
    let archive = archive::Archive::new(Arc::clone(&store), Arc::clone(&opts.clock), Arc::clone(&recorder));

    let reach = Arc::new(reach::Reach::new(
        reach::ReachConfig {
            api_port: opts.api_port,
            advertise: opts.advertise,
            helper_url: cloud.effective(),
            stun: opts.stun_servers.clone(),
            turn: opts.turn,
        },
        opts.interfaces,
    ));
    let relay = Arc::new(relay::RelayClient::new(
        cloud.subscribe(),
        Arc::clone(&identity),
        Arc::clone(&opts.clock),
        opts.relay_status_ttl,
    )?);
    let cloud_alerts = cloud_alerts::CloudAlerts::new(
        Arc::clone(&store),
        Arc::clone(&cameras),
        Arc::clone(&cloud),
        Arc::clone(&identity),
        Arc::clone(&opts.clock),
    )?;
    cloud_alerts.spawn(ws.subscribe());
    let homes = Arc::new(account::Homes::new(
        Arc::clone(&cloud),
        Arc::clone(&identity),
        Arc::clone(&opts.clock),
        Arc::clone(&store),
        opts.home_networks,
    )?);
    let notices = Arc::new(push::PushClient::following(
        cloud.subscribe(),
        Arc::clone(&identity),
        Arc::clone(&store),
        Arc::clone(&opts.clock),
    )?);
    let cloud_recording = cloud_recording::CloudRecording::new(
        Arc::clone(&store),
        Arc::clone(&cameras),
        Arc::clone(&engine),
        Arc::clone(&cloud),
        Arc::clone(&identity),
        Arc::clone(&opts.clock),
        &opts.data_dir,
    )?;
    cloud_recording.spawn(recorder.activity());
    // Recording to the hub (ADR 0036): event clips per camera, 24/7, schedules.
    let local_recording = local_recording::LocalRecorder::new(
        Arc::clone(&store),
        Arc::clone(&cameras),
        Arc::clone(&engine),
        Arc::clone(&recorder),
        Arc::clone(&opts.clock),
        &opts.data_dir,
    );
    local_recording.spawn();
    let history = Arc::new(history::History::new(Arc::clone(&homes)));
    // Automations (ADR 0038): their pushes go through the alert pipeline's
    // client (pictures, the cloud alert history).
    let automations = automations::Automations::new(
        push::PushClient::following(
            cloud.subscribe(),
            Arc::clone(&identity),
            Arc::clone(&store),
            Arc::clone(&opts.clock),
        )?
        .with_pictures(push::Snapshots::new(
            ws.clone(),
            Arc::clone(&store),
            opts.data_dir.join("snapshots"),
        ))
        .with_history(Arc::clone(&history)),
    )?;
    // Time lapse (ADR 0039).
    let timelapse = timelapse::Timelapses::new(
        Arc::clone(&store),
        Arc::clone(&cameras),
        Arc::clone(&engine),
        Arc::clone(&recorder),
        Arc::clone(&opts.clock),
        ws.clone(),
    );
    timelapse.spawn();
    let cloud_ai = Arc::new(cloud_ai::CloudAi::new(
        cloud.subscribe(),
        Arc::clone(&identity),
        Arc::clone(&opts.clock),
        push::Snapshots::new(ws.clone(), Arc::clone(&store), opts.data_dir.join("snapshots")),
        Arc::clone(&store),
    )?);
    let state = AppState {
        ai,
        cloud_ai,
        automations,
        timelapse,
        // Camera administration and advanced network (2026-10-17, ADR 0041).
        admin: Arc::new(admin::Admin::new(Arc::clone(&opts.random))),
        exports: export::Exports::new(&opts.data_dir, Arc::clone(&opts.clock)),
        // Camera time from the hub (ADR 0043).
        camera_time: Arc::new(camera_time::CameraTimes::new()),
        local_recording,
        mail,
        history,
        backups: Arc::new(backup::Backups::new(opts.can_restart)),
        homes,
        notices,
        cloud_recording,
        talk: Arc::new(talk::TalkManager::new(Arc::clone(&cameras), Arc::clone(&engine))),
        cloud_alerts,
        store,
        engine,
        cameras,
        recorder,
        archive,
        identity,
        clock: opts.clock,
        ws,
        data_dir: opts.data_dir,
        reach,
        cloud,
        relay,
        live: Arc::new(Mutex::new(HashMap::new())),
        mode_lock: Arc::new(Mutex::new(())),
        access: Arc::default(),
    };
    if let Some(r) = restored
        && let Ok(Some(device)) = state.store.device(&r.device.id)
    {
        let date = camstead_core::time::format(&r.backup.created_at);
        state.audit(
            audit::Actor::Device(&device),
            camstead_core::api::AuditAction::Restored,
            None,
            Some(&date),
        );
    }
    spawn_maintenance(state.clone());
    // A new camera password a stopped hub was setting (crate::admin).
    admin::resume(&state);
    account::spawn(state.clone());
    cloud_plan::spawn(state.clone());
    backup::spawn(state.clone());
    if opts.watch_disk {
        spawn_disk_watch(state.clone());
    }
    if opts.watch_network {
        spawn_network_watch(state.clone());
    }
    modes::spawn(state.clone());
    automations::spawn(state.clone());
    // Camera time from the hub (ADR 0043).
    camera_time::spawn(state.clone());
    access::spawn(state.clone());
    state.ai.resume();
    ai::spawn_outcomes(Arc::downgrade(&state.cameras), ai_outcomes);
    archive::spawn(Arc::clone(&state.archive));
    state.reach.follow(state.cloud.subscribe());
    spawn_cloud_follow(state.clone(), opts.stun_servers);
    remote::spawn(state.clone(), state.cloud.subscribe(), tunnel_rx);
    Ok(state)
}

/// STUN only while a helper is in use: a home-only hub asks nothing outside.
fn spawn_cloud_follow(state: AppState, stun: Vec<String>) {
    let mut helper = state.cloud.subscribe();
    tokio::spawn(async move {
        loop {
            let on = helper.borrow_and_update().is_some();
            state.engine.set_stun_servers(if on { stun.clone() } else { Vec::new() });
            if helper.changed().await.is_err() {
                break;
            }
        }
    });
}

/// Hourly: drop old events and their snapshots, and expired pairing codes.
/// Every 30 s: re-read the interfaces, so pairing links, `GET /v1/hub` and
/// WebRTC candidates follow a VPN that came up late or a new DHCP lease.
fn spawn_network_watch(state: AppState) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(30));
        loop {
            tick.tick().await;
            if reread_interfaces(&state).await {
                // Back on the network, or on another one: the cameras too.
                state.cameras.network_changed();
            }
        }
    });
}

/// Reads the interfaces again; true when they changed (WebRTC listens on
/// the new addresses, a linked hub tells the cloud).
async fn reread_interfaces(state: &AppState) -> bool {
    let now = net::interfaces();
    if !state.reach.set_interfaces(now.clone()) {
        return false;
    }
    info!(lan = ?now.lan, vpn = ?now.vpn, "network addresses changed");
    if let Err(e) = state.engine.add_host_ips(&now.all()).await {
        warn!("can't listen for video on a new address: {e}");
    }
    // A linked hub's addresses are how a new phone finds it.
    account::changed(state);
    true
}

/// The network around the hub changed, as the phone it runs on saw it:
/// Wi-Fi back, another network, the app back in front
/// (`camstead_hub_network_changed`, ADR 0048). Reads the interfaces again
/// at once, then tries every camera that isn't online now. Returns how many
/// cameras were down.
pub async fn network_changed(state: &AppState) -> usize {
    reread_interfaces(state).await;
    state.cameras.network_changed()
}

/// Every minute: is the disk getting full? (`disk::tend`)
fn spawn_disk_watch(state: AppState) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(60));
        loop {
            tick.tick().await;
            let dir = state.data_dir.clone();
            disk::tend(&state.store, &state.recorder, state.archive.disk_policy(), &|| disk::space(&dir)).await;
        }
    });
}

fn spawn_maintenance(state: AppState) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(3600));
        loop {
            tick.tick().await;
            let now = state.clock.now();
            let _ = state.store.prune_pairing_codes(&now);
            let _ = state.store.prune_used_tokens(&now);
            let _ = state.store.prune_audit(&(now - chrono::Duration::days(audit::RETENTION_DAYS)));
            // Clips first, so their events can go in the same pass. Events
            // follow the same "Delete after" as clips; one whose clip is
            // saved stays with it.
            let clips = state.recorder.prune();
            if clips > 0 {
                info!(count = clips, "pruned old clips");
            }
            let days = state.recorder.retention_days();
            match state.store.prune_events(&(now - chrono::Duration::days(days))) {
                Ok(ids) => {
                    for (id, _clip) in &ids {
                        let _ = tokio::fs::remove_file(state.snapshots_dir().join(format!("{id}.jpg"))).await;
                    }
                    if !ids.is_empty() {
                        info!(count = ids.len(), "pruned old events");
                    }
                }
                Err(e) => warn!("pruning events: {e}"),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    /// Every `meta` value that holds a secret is one the store seals with
    /// the phone's key (ADR 0044): a new one has to be added there.
    #[test]
    fn secret_meta_keys_are_sealed() {
        for key in [
            crate::mail::META,
            crate::archive::SETTINGS_KEY,
            crate::cloud_alerts::META,
            crate::backup::KEY_META,
            crate::history::KEY_META,
            crate::seal::META_KEY,
        ] {
            assert!(camstead_store::SECRET_META.contains(&key), "{key} isn't sealed");
        }
    }
}
