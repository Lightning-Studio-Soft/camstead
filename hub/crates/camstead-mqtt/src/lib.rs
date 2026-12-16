//! The hub's MQTT bridge (ADR 0022, `contracts/mqtt.md`).
//!
//! It publishes the hub's cameras, their live detections, event pictures and
//! the Home/Away mode to an MQTT broker, with Home Assistant's MQTT discovery,
//! and takes commands back: the mode, privacy mode, floodlights and sirens.
//!
//! The bridge doesn't know the hub. It reads and acts through [`Hub`], hears
//! about changes as [`Update`]s, and never waits on the broker: a broker that
//! is down only means retries in the background. `camstead-hub` wires it in
//! (`src/mqtt.rs`).

mod bridge;
mod config;
pub mod ha;
mod tls;
pub mod topics;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_core::api::{Camera, Event, LightRequest, LightState, ModeKind};

pub use bridge::{Handle, spawn};
pub use config::{Config, ConfigError, DEFAULT_DISCOVERY_PREFIX, DEFAULT_PREFIX};

/// The hub, as the bridge shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubInfo {
    pub id: String,
    pub name: String,
    pub version: String,
}

/// A rule with an `mqtt` step: a Home Assistant device trigger (ADR 0042).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationInfo {
    pub id: String,
    pub name: String,
}

/// Something changed on the hub.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    /// A camera was added or changed (status, activity, name…): the bridge
    /// reads it again with [`Hub::camera`]; gone means removed.
    Camera(String),
    /// An event started or ended, or its snapshot was saved.
    Event(Event),
    Mode(ModeKind),
    /// Anything may have changed (a camera removed, updates missed): the
    /// bridge reads everything again.
    Resync,
    /// An automation's `mqtt` step ran (ADR 0038): its payload (JSON) goes
    /// to `<prefix>/automation/<id>`, not retained.
    Automation {
        id: String,
        payload: String,
    },
}

/// What the bridge needs from the hub. Commands come from the broker, so the
/// hub records them in its activity log as coming from MQTT. Errors are
/// messages for the hub's log.
#[async_trait]
pub trait Hub: Send + Sync + 'static {
    fn info(&self) -> HubInfo;
    fn mode(&self) -> ModeKind;
    fn cameras(&self) -> Vec<Camera>;
    fn camera(&self, id: &str) -> Option<Camera>;
    async fn set_mode(&self, mode: ModeKind) -> Result<(), String>;
    async fn set_privacy(&self, camera: &str, on: bool) -> Result<(), String>;
    async fn light(&self, camera: &str) -> Result<LightState, String>;
    async fn set_light(&self, camera: &str, req: LightRequest) -> Result<LightState, String>;
    /// On for `seconds`, or off.
    async fn siren(&self, camera: &str, on: bool, seconds: u32) -> Result<(), String>;
    /// The JPEG saved for an event, if any.
    async fn event_snapshot(&self, event_id: &str) -> Option<Bytes>;
    /// The rules that publish their runs (an `mqtt` step), for Home
    /// Assistant's device triggers (ADR 0042). Read again on each
    /// [`Update::Resync`].
    fn automations(&self) -> Vec<AutomationInfo> {
        Vec::new()
    }
}
