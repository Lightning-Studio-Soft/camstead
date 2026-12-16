//! The MQTT bridge on this hub (`camstead-mqtt`, ADR 0022): cameras,
//! detections, event pictures and Home/Away on the owner's broker, with
//! Home Assistant discovery (`--mqtt-url`, the add-on's `mqtt_url`).
//!
//! Commands from the broker go through the same calls as the API's handlers
//! and into the activity log as [`ACTOR`]. The broker has no devices or
//! roles: anyone who can publish on it can change the mode, switch privacy
//! mode and floodlights, and sound sirens.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_core::api::{AuditAction, Camera, LightRequest, LightState, ModeKind, SirenRequest, WsMessage};
use camstead_mqtt::{Hub, HubInfo, Update};
use tokio::sync::{broadcast, mpsc};
use tracing::info;

use crate::audit::{Actor, on_off};
use crate::state::{AppState, VERSION};

/// Who did it, in the activity log and the mode's `changedBy`.
pub const ACTOR: &str = "Home Assistant (MQTT)";

/// How long the bridge may take to say goodbye when the hub stops.
pub const SHUTDOWN_WAIT: Duration = Duration::from_secs(2);

struct Link(AppState);

#[async_trait]
impl Hub for Link {
    fn info(&self) -> HubInfo {
        HubInfo {
            id: self.0.identity.hub_id.clone(),
            name: self.0.hub_name(),
            version: VERSION.to_string(),
        }
    }

    fn mode(&self) -> ModeKind {
        self.0.mode().mode
    }

    fn cameras(&self) -> Vec<Camera> {
        self.0.cameras.list()
    }

    fn camera(&self, id: &str) -> Option<Camera> {
        self.0.cameras.get(id).ok()
    }

    async fn set_mode(&self, mode: ModeKind) -> Result<(), String> {
        let m = self.0.set_mode(mode, Some(ACTOR.to_string())).map_err(|e| e.to_string())?;
        self.0.audit(Actor::Hub(ACTOR), AuditAction::Mode, None, Some(m.mode.as_str()));
        info!(mode = ?m.mode, by = ACTOR, "mode changed");
        Ok(())
    }

    async fn set_privacy(&self, camera: &str, on: bool) -> Result<(), String> {
        info!(camera, on, by = ACTOR, "privacy mode");
        let cam = self.0.cameras.set_privacy(camera, on).await.map_err(|e| e.message)?;
        self.0.audit(
            Actor::Hub(ACTOR),
            AuditAction::Privacy,
            Some((&cam.id, &cam.name)),
            Some(on_off(on)),
        );
        Ok(())
    }

    async fn light(&self, camera: &str) -> Result<LightState, String> {
        self.0.cameras.light(camera).await.map_err(|e| e.message)
    }

    async fn set_light(&self, camera: &str, req: LightRequest) -> Result<LightState, String> {
        info!(camera, on = req.on, by = ACTOR, "floodlight");
        let state = self.0.cameras.set_light(camera, req).await.map_err(|e| e.message)?;
        let (cid, cname) = self.0.camera_subject(camera);
        self.0
            .audit(Actor::Hub(ACTOR), AuditAction::Light, Some((&cid, &cname)), Some(on_off(req.on)));
        Ok(state)
    }

    async fn siren(&self, camera: &str, on: bool, seconds: u32) -> Result<(), String> {
        info!(camera, on, by = ACTOR, "siren");
        let req = SirenRequest {
            on,
            duration_seconds: on.then_some(seconds),
        };
        self.0.cameras.siren(camera, req).await.map_err(|e| e.message)?;
        let (cid, cname) = self.0.camera_subject(camera);
        self.0
            .audit(Actor::Hub(ACTOR), AuditAction::Siren, Some((&cid, &cname)), Some(on_off(on)));
        Ok(())
    }

    async fn event_snapshot(&self, event_id: &str) -> Option<Bytes> {
        if !camstead_core::ids::is_id(event_id) {
            return None;
        }
        let path = self.0.snapshots_dir().join(format!("{event_id}.jpg"));
        tokio::fs::read(path).await.ok().map(Bytes::from)
    }

    /// Rules with an `mqtt` step, as Home Assistant device triggers (ADR 0042).
    fn automations(&self) -> Vec<camstead_mqtt::AutomationInfo> {
        crate::automations::mqtt_rules(&self.0)
            .into_iter()
            .map(|(id, name)| camstead_mqtt::AutomationInfo { id, name })
            .collect()
    }
}

/// Start the bridge for this hub. Keep the handle: dropping it stops the bridge.
pub fn spawn(state: &AppState, config: camstead_mqtt::Config) -> Result<camstead_mqtt::Handle, camstead_mqtt::ConfigError> {
    let (tx, rx) = mpsc::channel(256);
    let mut ws = state.ws.subscribe();
    // Removing a camera sends no WebSocket message, but every removal
    // changes who sees what.
    let mut access = state.access_updates();
    // Automations' `mqtt` steps publish through the bridge (ADR 0038).
    let mut automations = state.automations.mqtt_runs();
    state.automations.set_mqtt(true);
    // A rule made, renamed or deleted changes its device trigger (ADR 0042).
    let mut rules = state.automations.changes();
    tokio::spawn(async move {
        loop {
            let update = tokio::select! {
                r = rules.changed() => match r {
                    Ok(()) => Update::Resync,
                    Err(_) => break,
                },
                r = automations.recv() => match r {
                    Ok((id, payload)) => Update::Automation { id, payload },
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                },
                m = ws.recv() => match m {
                    Ok(WsMessage::Camera { camera }) => Update::Camera(camera.id),
                    Ok(WsMessage::Event { event, .. }) => Update::Event(event),
                    Ok(WsMessage::Mode { mode }) => Update::Mode(mode.mode),
                    Ok(_) => continue,
                    Err(broadcast::error::RecvError::Lagged(_)) => Update::Resync,
                    Err(broadcast::error::RecvError::Closed) => break,
                },
                r = access.changed() => match r {
                    Ok(()) => Update::Resync,
                    Err(_) => break,
                },
            };
            if tx.send(update).await.is_err() {
                break;
            }
        }
    });
    camstead_mqtt::spawn(config, Arc::new(Link(state.clone())), rx)
}
