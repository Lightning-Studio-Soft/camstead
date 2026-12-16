//! Home/Away automation (`camstead_core::modes`): the schedule is applied
//! when one of its rules starts or ends, the household rule when presence
//! changes. A manual change lasts until the next of those. What was last
//! applied is stored, so a restart neither repeats nor undoes anything.

use std::time::Duration;

use camstead_core::api::{DevicePresence, ModeAutomation, ModeKind};
use camstead_core::modes::{household_mode, scheduled_mode, validate};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::state::AppState;

const AUTOMATION_KEY: &str = "mode_automation";
const APPLIED_KEY: &str = "mode_automation_applied";
/// Schedules are minute-precise.
const TICK: Duration = Duration::from_secs(20);

/// The outcomes last acted on.
#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Applied {
    schedule: Option<ModeKind>,
    household: Option<ModeKind>,
}

impl AppState {
    pub fn automation(&self) -> ModeAutomation {
        self.store
            .meta(AUTOMATION_KEY)
            .ok()
            .flatten()
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    /// Save new automation settings and apply them at once (a rule active
    /// now, or presence just switched on).
    pub fn set_automation(&self, automation: ModeAutomation) -> Result<ModeAutomation, String> {
        validate(&automation)?;
        let json = serde_json::to_string(&automation).map_err(|e| e.to_string())?;
        self.store.set_meta(AUTOMATION_KEY, &json).map_err(|e| e.to_string())?;
        self.apply_automation(None).map_err(|e| e.to_string())?;
        Ok(automation)
    }

    /// Every device sharing its presence, by id.
    pub fn presences(&self) -> Vec<(String, DevicePresence)> {
        self.store
            .presences()
            .unwrap_or_default()
            .into_iter()
            .map(|(id, home, at)| (id, DevicePresence { home, at }))
            .collect()
    }

    /// Presence that counts for Home/Away: owners', admins' and members'
    /// (viewers and guests never count, even with an older report).
    pub fn household_presences(&self) -> Vec<DevicePresence> {
        let roles: std::collections::HashMap<String, camstead_core::api::Role> = self
            .store
            .devices()
            .unwrap_or_default()
            .into_iter()
            .map(|d| (d.id, d.role))
            .collect();
        self.presences()
            .into_iter()
            .filter(|(id, _)| roles.get(id).is_some_and(|r| r.controls()))
            .map(|(_, p)| p)
            .collect()
    }

    /// A device reports where it is (`None`: it stops sharing).
    pub fn set_presence(&self, device_id: &str, device_name: &str, home: Option<bool>) -> anyhow::Result<()> {
        match home {
            Some(home) => self.store.set_presence(device_id, home, &self.clock.now())?,
            None => {
                self.store.clear_presence(device_id)?;
            }
        }
        self.apply_automation(Some(device_name))
    }

    fn applied(&self) -> Applied {
        self.store
            .meta(APPLIED_KEY)
            .ok()
            .flatten()
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    /// Act on a schedule boundary or a household change since last time.
    /// `who` names the device whose report triggered this, for the mode's
    /// `changedBy`.
    pub fn apply_automation(&self, who: Option<&str>) -> anyhow::Result<()> {
        let _serial = self.mode_lock.lock().expect("poisoned");
        let automation = self.automation();
        let mut applied = self.applied();
        let household = if automation.presence {
            household_mode(self.household_presences().into_iter().map(|p| p.home))
        } else {
            None
        };

        let scheduled = scheduled_mode(&automation, self.clock.now());
        if scheduled != applied.schedule {
            applied.schedule = scheduled;
            // When a rule ends, the household decides; with nobody to ask, Home.
            let target = scheduled.or(household).unwrap_or(ModeKind::Home);
            self.switch_mode(target, "Schedule")?;
        }
        if household != applied.household {
            applied.household = household;
            if let Some(mode) = household {
                let by = match (mode, who) {
                    (ModeKind::Away, _) => "Everyone left".to_string(),
                    (ModeKind::Home, Some(name)) => format!("{name} is home"),
                    (ModeKind::Home, None) => "Someone is home".to_string(),
                };
                self.switch_mode(mode, &by)?;
            }
        }
        self.store.set_meta(APPLIED_KEY, &serde_json::to_string(&applied)?)?;
        Ok(())
    }

    fn switch_mode(&self, mode: ModeKind, by: &str) -> anyhow::Result<()> {
        if self.mode().mode != mode {
            self.set_mode(mode, Some(by.to_string()))?;
            self.audit(
                crate::audit::Actor::Hub(by),
                camstead_core::api::AuditAction::Mode,
                None,
                Some(mode.as_str()),
            );
            info!(?mode, by, "mode changed automatically");
        }
        Ok(())
    }
}

/// Check the schedule every few seconds.
pub fn spawn(state: AppState) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(TICK);
        loop {
            tick.tick().await;
            if let Err(e) = state.apply_automation(None) {
                warn!("mode automation: {e}");
            }
        }
    });
}
