//! The activity log (research §8, phase 2): who changed the mode, watched a
//! camera, sounded the siren, paired a phone… Owners read it with
//! `GET /v1/audit`. Writing never fails a request: a lost line is logged.

use camstead_core::api::{AuditAction, AuditEntry};
use camstead_store::DeviceRecord;
use tracing::warn;

use crate::state::AppState;

/// Entries older than this are dropped by the hourly maintenance.
pub const RETENTION_DAYS: i64 = 90;

/// Who did it.
pub enum Actor<'a> {
    Device(&'a DeviceRecord),
    /// The hub itself, named by why ("Schedule", "Everyone left").
    Hub(&'a str),
}

/// What it was done to: (id, name).
pub type Subject<'a> = Option<(&'a str, &'a str)>;

impl AppState {
    pub fn audit(&self, actor: Actor<'_>, action: AuditAction, subject: Subject<'_>, detail: Option<&str>) {
        let (name, device_id) = match actor {
            Actor::Device(d) => (d.name.clone(), Some(d.id.clone())),
            Actor::Hub(why) => (why.to_string(), None),
        };
        let entry = AuditEntry {
            id: camstead_core::ids::new_id(),
            at: self.clock.now(),
            actor: name,
            device_id,
            action,
            subject: subject.map(|(_, n)| n.to_string()),
            subject_id: subject.map(|(id, _)| id.to_string()),
            detail: detail.map(str::to_string),
        };
        if let Err(e) = self.store.insert_audit(&entry) {
            warn!(?action, "audit log: {e}");
        }
    }

    /// A camera as an audit subject: (id, its current name).
    pub fn camera_subject(&self, id: &str) -> (String, String) {
        let name = self.cameras.get(id).map(|c| c.name).unwrap_or_else(|_| id.to_string());
        (id.to_string(), name)
    }
}

pub fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}
