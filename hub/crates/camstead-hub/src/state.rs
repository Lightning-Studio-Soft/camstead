use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use camstead_core::api::{Hub, IceConfig, Mode, ModeKind, WsMessage};
use camstead_core::clock::Clock;
use camstead_media::MediaEngine;
use camstead_store::{ModeRecord, Store};
use tokio::sync::broadcast;
use tracing::info;

use crate::cameras::CameraManager;
use crate::error::ApiError;
use crate::identity::Identity;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Live WebRTC sessions and who opened them.
#[derive(Debug, Clone)]
pub struct LiveSession {
    pub device_id: String,
    pub camera_id: String,
}

#[derive(Clone)]
pub struct AppState {
    /// The free local AI (ADR 0113).
    pub ai: Arc<crate::ai::Ai>,
    /// Cloud AI's side on the hub (ADR 0116, `crate::cloud_ai`).
    pub cloud_ai: Arc<crate::cloud_ai::CloudAi>,
    pub store: Arc<Store>,
    pub engine: Arc<MediaEngine>,
    pub cameras: Arc<CameraManager>,
    pub recorder: Arc<crate::recorder::Recorder>,
    /// Copies clips to the owner's NAS or bucket (crate::archive).
    pub archive: Arc<crate::archive::Archive>,
    pub talk: Arc<crate::talk::TalkManager>,
    pub identity: Arc<Identity>,
    pub clock: Arc<dyn Clock>,
    pub ws: broadcast::Sender<WsMessage>,
    pub data_dir: PathBuf,
    /// Addresses, helper and ICE servers phones use to reach the hub.
    pub reach: Arc<crate::reach::Reach>,
    /// How the hub is reached away from home (owner's choice, `crate::cloud`).
    pub cloud: Arc<crate::cloud::Cloud>,
    /// Camstead's TURN relay and the home's allowance (`crate::relay`).
    pub relay: Arc<crate::relay::RelayClient>,
    /// Alerts cameras post through Camstead cloud when no hub runs
    /// (`crate::cloud_alerts`, the hub inside the app).
    pub cloud_alerts: Arc<crate::cloud_alerts::CloudAlerts>,
    /// Cloud recording: plans, the spool, uploads, cloud clips
    /// (`crate::cloud_recording`, ADR 0029).
    pub cloud_recording: Arc<crate::cloud_recording::CloudRecording>,
    pub live: Arc<Mutex<HashMap<String, LiveSession>>>,
    /// One Home/Away automation step at a time (crate::modes).
    pub mode_lock: Arc<Mutex<()>>,
    /// Grants, remote sessions and pairing attempts (crate::access).
    pub access: Arc<crate::access::AccessState>,
    /// The hub's Camstead account and hub-signed calls to its cloud
    /// (`crate::account`, `contracts/homes.md`).
    pub homes: Arc<crate::account::Homes>,
    /// Cloud alert history (`crate::history`).
    pub history: Arc<crate::history::History>,
    /// Encrypted backups, restores and the restart they need (`crate::backup`).
    pub backups: Arc<crate::backup::Backups>,
    /// Notices to owners and admins (a rejoin), sealed like alerts.
    pub notices: Arc<crate::push::PushClient>,
    /// Recording to the hub: continuous video, event clips per camera, the
    /// timeline (`crate::local_recording`, ADR 0036).
    pub local_recording: Arc<crate::local_recording::LocalRecorder>,
    /// The hub's own alert mail (`crate::mail`).
    pub mail: Arc<crate::mail::HubMail>,
    /// Automations: "when this, do that" (`crate::automations`, ADR 0038).
    pub automations: Arc<crate::automations::Automations>,
    /// Time lapse per camera (`crate::timelapse`, ADR 0039).
    pub timelapse: Arc<crate::timelapse::Timelapses>,
    /// Camera administration: firmware checks and installs, cameras the hub
    /// follows to a new address (`crate::admin`, ADR 0041).
    pub admin: Arc<crate::admin::Admin>,
    /// Exports of continuous video being prepared or kept (`crate::export`).
    pub exports: Arc<crate::export::Exports>,
    /// Camera time from the hub: each camera's zone, summer time and clock
    /// kept in step with the hub's zone (`crate::camera_time`, ADR 0043).
    pub camera_time: Arc<crate::camera_time::CameraTimes>,
}

impl AppState {
    pub fn hub_name(&self) -> String {
        self.store.meta("hub_name").ok().flatten().unwrap_or_else(|| "Home".to_string())
    }

    pub fn mode(&self) -> Mode {
        match self.store.mode() {
            Ok(Some(m)) => Mode {
                mode: m.mode,
                since: m.since,
                changed_by: m.changed_by,
            },
            // `start` stores a mode (`seed_mode`); a store that can't say
            // falls back to a new home's Away.
            _ => Mode {
                mode: ModeKind::Away,
                since: self.clock.now(),
                changed_by: None,
            },
        }
    }

    pub fn set_mode(&self, mode: ModeKind, changed_by: Option<String>) -> anyhow::Result<Mode> {
        let rec = ModeRecord {
            mode,
            since: self.clock.now(),
            changed_by,
        };
        self.store.set_mode(&rec)?;
        let m = Mode {
            mode: rec.mode,
            since: rec.since,
            changed_by: rec.changed_by,
        };
        let _ = self.ws.send(WsMessage::Mode { mode: m.clone() });
        Ok(m)
    }

    pub fn hub(&self) -> Hub {
        Hub {
            id: self.identity.hub_id.clone(),
            name: self.hub_name(),
            version: VERSION.to_string(),
            time: self.clock.now(),
            camera_count: self.cameras.count(),
            mode: self.mode().mode,
            public_key: self.identity.public_key.clone(),
            lan_addresses: self.reach.lan_addresses(),
            vpn_addresses: self.reach.vpn_addresses(),
            helper_url: self.reach.helper_url(),
        }
    }

    /// `GET /v1/ice` for a device: the hub's own STUN/TURN and, unless the
    /// owner runs their own TURN, Camstead's relay for it with the home's
    /// status (`crate::relay`).
    pub async fn ice(&self, device_id: &str) -> IceConfig {
        let own = self.reach.ice(device_id, self.clock.now());
        if self.reach.has_turn() {
            return own;
        }
        let cloud = self.relay.ice(device_id).await;
        crate::relay::merge(own, cloud, self.relay.status())
    }

    /// The video rule (`hub-api.md` → `/v1/ice`): through a remote session
    /// running over a TURN relay, live video and video downloads wait while
    /// the home is `limited` or `paused`. HTTPS (home, VPN), direct remote
    /// sessions and the owner's own TURN are never limited.
    pub async fn video_allowed(&self, session: Option<&str>, device_id: &str) -> Result<(), ApiError> {
        let Some(session) = session else { return Ok(()) };
        if self.reach.has_turn() || !self.engine.remote_relayed(session) {
            return Ok(());
        }
        match self.relay.video_blocked(device_id).await {
            Some(status) => {
                info!(session, device = device_id, state = ?status.state, "relayed video refused: relay limit");
                Err(ApiError::relay_limit(&status))
            }
            None => Ok(()),
        }
    }

    pub fn snapshots_dir(&self) -> PathBuf {
        self.data_dir.join("snapshots")
    }
}

/// The mode a hub starts in, stored once at start (ADR 0023, amendment
/// 2026-12-04): Away for a new hub, so alerts come from the first camera;
/// Home for a hub that ran before without ever setting a mode, which
/// behaved as Home and keeps doing so. A stored mode is never changed.
pub fn seed_mode(store: &Store, new_hub: bool, now: chrono::DateTime<chrono::Utc>) -> anyhow::Result<()> {
    if store.mode()?.is_some() {
        return Ok(());
    }
    store.set_mode(&ModeRecord {
        mode: if new_hub { ModeKind::Away } else { ModeKind::Home },
        since: now,
        changed_by: None,
    })?;
    Ok(())
}

#[cfg(test)]
mod seed_mode_tests {
    use super::*;
    use chrono::TimeZone;

    fn at() -> chrono::DateTime<chrono::Utc> {
        chrono::Utc.with_ymd_and_hms(2026, 12, 4, 9, 0, 0).unwrap()
    }

    #[test]
    fn a_new_hub_starts_away() {
        let store = Store::open_in_memory().unwrap();
        seed_mode(&store, true, at()).unwrap();
        let m = store.mode().unwrap().unwrap();
        assert_eq!(m.mode, ModeKind::Away);
        assert_eq!(m.since, at());
        assert_eq!(m.changed_by, None);
    }

    #[test]
    fn a_hub_that_ran_before_without_a_mode_stays_home() {
        let store = Store::open_in_memory().unwrap();
        seed_mode(&store, false, at()).unwrap();
        assert_eq!(store.mode().unwrap().unwrap().mode, ModeKind::Home);
    }

    #[test]
    fn a_stored_mode_is_kept() {
        let store = Store::open_in_memory().unwrap();
        let earlier = at() - chrono::Duration::days(3);
        store
            .set_mode(&ModeRecord {
                mode: ModeKind::Home,
                since: earlier,
                changed_by: Some("Sam".into()),
            })
            .unwrap();
        seed_mode(&store, true, at()).unwrap();
        let m = store.mode().unwrap().unwrap();
        assert_eq!((m.mode, m.since, m.changed_by.as_deref()), (ModeKind::Home, earlier, Some("Sam")));
    }
}
