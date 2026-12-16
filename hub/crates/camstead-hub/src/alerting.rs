//! Who a new event alerts, decided once for every output it has (ADR 0019,
//! 2026-12-13): the live updates' `notify` (`crate::access::LiveGrant`), the
//! pushes and the hub's alert mail (`crate::push`). The rules are
//! `camstead_core::notify`'s; each device is counted on its own, so what one
//! hears never holds another's alert.

use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};

use camstead_core::api::{Camera, Detection, Event, ModeKind};
use camstead_core::notify::{AlertCooldown, CameraKinds, Listener};
use camstead_core::sound_detection::AlertGate;
use camstead_store::Store;
use chrono::{DateTime, Utc};

use crate::access::Grant;
use crate::cloud_ai::CloudAi;
use crate::mail::HubMail;

/// The hub's alert mail among the listeners (devices have uuids).
const MAIL: &str = "mail";
/// Decisions kept for the outputs to read (a few moments' worth on every
/// camera).
const KEPT: usize = 256;

/// Who an event alerts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Told {
    /// Device ids, with or without push.
    pub devices: BTreeSet<String>,
    pub mail: bool,
}

impl Told {
    pub fn nobody(&self) -> bool {
        self.devices.is_empty() && !self.mail
    }
}

/// Decides, and keeps the decisions. One per hub, the camera manager's.
#[derive(Default)]
pub struct Alerting {
    cooldown: Mutex<AlertCooldown>,
    /// `sound` and `cry` alert a few times in a row (ADR 0117).
    gate: Mutex<AlertGate>,
    told: Mutex<VecDeque<(String, Arc<Told>)>>,
    mail: OnceLock<Arc<HubMail>>,
    /// Cloud AI, which describes the same moments (ADR 0123).
    ai: OnceLock<Arc<CloudAi>>,
}

impl std::fmt::Debug for Alerting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Alerting").finish_non_exhaustive()
    }
}

/// A camera as alert switches see it.
pub fn kinds_of(cam: &Camera) -> CameraKinds {
    CameraKinds::new(&cam.id, cam.capabilities.detections.iter().copied())
}

impl Alerting {
    /// The hub's alert mail, once it's there.
    pub fn set_mail(&self, mail: Arc<HubMail>) {
        let _ = self.mail.set(mail);
    }

    /// Cloud AI, once it's there.
    pub fn set_ai(&self, ai: Arc<CloudAi>) {
        let _ = self.ai.set(ai);
    }

    /// The events of one moment, as [`decide`](Self::decide) gets them, for
    /// Cloud AI: Home or Away, heard or not (ADR 0116), when the owner
    /// turned it on on this hub and for this camera.
    pub fn describe(&self, cam: &Camera, events: &[Event]) {
        if let Some(ai) = self.ai.get() {
            ai.moment(cam, events);
        }
    }

    /// Who the events of one moment on `cam` alert (a ring, crying or a
    /// sound: one event), each in `events`' order. Every event must come
    /// here once, heard or not: a busy spell is all of them.
    pub fn decide(&self, store: &Store, cam: &Camera, events: &[Event], mode: Option<ModeKind>, now: DateTime<Utc>) -> Vec<Arc<Told>> {
        let camera = kinds_of(cam);
        let kinds: BTreeSet<Detection> = events.iter().map(|e| e.kind).collect();
        let mut listeners = Vec::new();
        if let (Ok(devices), Ok(groups)) = (store.devices(), store.groups()) {
            for d in &devices {
                let grant = Grant::new(d, &groups, now);
                listeners.push(Listener {
                    id: d.id.clone(),
                    hears: kinds
                        .iter()
                        .copied()
                        .filter(|k| grant.alert(&d.notifications, &camera, *k, mode, now).is_some())
                        .collect(),
                });
            }
        }
        if let Some(mail) = self.mail.get() {
            listeners.push(Listener {
                id: MAIL.into(),
                hears: kinds
                    .iter()
                    .copied()
                    .filter(|k| mails_in(*k, mode) && mail.hears(&cam.id, *k, now))
                    .collect(),
            });
        }
        let at: Vec<(Detection, DateTime<Utc>)> = events.iter().map(|e| (e.kind, e.started_at)).collect();
        let alerts = self.cooldown.lock().expect("poisoned").alerts(&cam.id, &at, &listeners);
        let mut told = vec![Told::default(); events.len()];
        let mut gate = self.gate.lock().expect("poisoned");
        for (who, i) in alerts {
            let ev = &events[i];
            // A noisy room alerts a few times, not every event (ADR 0117);
            // a bucket per listener.
            if !gate.allow(&format!("{who}/{}", cam.id), ev.kind, &ev.id, ev.started_at) {
                continue;
            }
            if who == MAIL {
                told[i].mail = true;
            } else {
                told[i].devices.insert(who);
            }
        }
        drop(gate);
        let told: Vec<Arc<Told>> = told.into_iter().map(Arc::new).collect();
        let mut kept = self.told.lock().expect("poisoned");
        for (ev, t) in events.iter().zip(&told) {
            if kept.len() >= KEPT {
                kept.pop_front();
            }
            kept.push_back((ev.id.clone(), Arc::clone(t)));
        }
        told
    }

    /// Who `event_id` alerted, once decided.
    pub fn told(&self, event_id: &str) -> Option<Arc<Told>> {
        let kept = self.told.lock().expect("poisoned");
        kept.iter().rev().find(|(id, _)| id == event_id).map(|(_, t)| Arc::clone(t))
    }
}

/// Whether the hub's alert mail follows `kind` in `mode`: in Away, and rings
/// and crying in any mode. Its own settings then say which.
pub fn mails_in(kind: Detection, mode: Option<ModeKind>) -> bool {
    AlertCooldown::exempt(kind) || mode == Some(ModeKind::Away)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mail_follows_away_and_rings_and_crying_any_mode() {
        for mode in [None, Some(ModeKind::Home), Some(ModeKind::Away)] {
            assert!(mails_in(Detection::Visitor, mode) && mails_in(Detection::Cry, mode), "{mode:?}");
        }
        for kind in [Detection::Person, Detection::Sound] {
            assert!(mails_in(kind, Some(ModeKind::Away)));
            assert!(!mails_in(kind, Some(ModeKind::Home)) && !mails_in(kind, None));
        }
    }
}
