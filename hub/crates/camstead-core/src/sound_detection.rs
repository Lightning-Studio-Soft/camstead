//! Sound alerts heard by the hub (ADR 0117, `contracts/hub-api.md` "Sound
//! detection"): a camera's choices, stored on the hub, and why it can't
//! listen when it can't. Works for every brand: the hub listens to the
//! camera's sound, not the camera.

use serde::{Deserialize, Serialize};

/// The sensitivity a camera starts at.
pub const DEFAULT_SENSITIVITY: u8 = 50;

/// `GET /v1/cameras/{id}/sound-detection`, and what its `PUT` returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SoundDetection {
    /// A loud sound (`sound` events).
    pub loud: bool,
    /// Crying (`cry` events).
    pub cry: bool,
    /// 1..=100: higher hears softer sounds and less certain crying.
    pub sensitivity: u8,
    /// Why the hub can't listen to this camera at all: `on_demand` (its
    /// video isn't kept connected: a battery camera, or a maker's
    /// session), `no_video` (none the hub can open). The choices are kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unavailable: Option<String>,
    /// Why crying isn't listened for on this hub: `slow` (one check takes
    /// too long here), `no_model` (a build without the classifier),
    /// `failed` (it didn't load). Loud sound still works.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cry_unavailable: Option<String>,
}

/// `PUT /v1/cameras/{id}/sound-detection`: each field given is changed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SoundDetectionPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loud: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cry: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sensitivity: Option<u8>,
}

/// What the hub stores per camera (`cameras.sound_json`): the choices
/// alone. Off for a camera that has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SoundChoices {
    #[serde(default)]
    pub loud: bool,
    #[serde(default)]
    pub cry: bool,
    #[serde(default = "default_sensitivity")]
    pub sensitivity: u8,
}

fn default_sensitivity() -> u8 {
    DEFAULT_SENSITIVITY
}

impl Default for SoundChoices {
    fn default() -> Self {
        Self {
            loud: false,
            cry: false,
            sensitivity: DEFAULT_SENSITIVITY,
        }
    }
}

impl SoundChoices {
    /// Listening for anything.
    pub fn any(&self) -> bool {
        self.loud || self.cry
    }

    /// The patch applied; a sensitivity outside 1..=100 is refused.
    pub fn apply(&self, patch: &SoundDetectionPatch) -> Result<Self, &'static str> {
        if patch.sensitivity.is_some_and(|s| !(1..=100).contains(&s)) {
            return Err("sensitivity is 1 to 100");
        }
        Ok(Self {
            loud: patch.loud.unwrap_or(self.loud),
            cry: patch.cry.unwrap_or(self.cry),
            sensitivity: patch.sensitivity.unwrap_or(self.sensitivity),
        })
    }

    pub fn view(&self, unavailable: Option<&str>, cry_unavailable: Option<&str>) -> SoundDetection {
        SoundDetection {
            loud: self.loud,
            cry: self.cry,
            sensitivity: self.sensitivity,
            unavailable: unavailable.map(str::to_string),
            cry_unavailable: cry_unavailable.map(str::to_string),
        }
    }
}

/// Pushes a camera's hub-heard kind may send in a row ([`AlertGate`]).
pub const ALERT_BURST: u32 = 3;
/// After those, one more each this long.
pub const ALERT_REFILL_MINUTES: i64 = 20;

/// Which `sound` and `cry` events alert (push, mail, the live update's
/// `notify`): at most [`ALERT_BURST`] in a row per camera and kind, then
/// one every [`ALERT_REFILL_MINUTES`] (a token bucket). A noisy room
/// (talk, a TV, someone clapping) sends three, then three an hour; a room
/// that was quiet for an hour has all three again for the next sound. The
/// events themselves are all kept. Other kinds aren't held here.
///
/// The answer for an event is kept, so the camera manager (the live
/// update) and the notifier (push and mail) can both ask and agree. Pure
/// function of the time it's given (rule 8).
#[derive(Debug, Default)]
pub struct AlertGate {
    buckets: std::collections::HashMap<(String, crate::api::Detection), Bucket>,
}

#[derive(Debug)]
struct Bucket {
    tokens: f64,
    at: chrono::DateTime<chrono::Utc>,
    /// The last event asked about, and its answer.
    last: (String, bool),
}

impl AlertGate {
    /// Whether `kind` is held here at all: what the hub hears (ADR 0117).
    pub fn gates(kind: crate::api::Detection) -> bool {
        matches!(kind, crate::api::Detection::Sound | crate::api::Detection::Cry)
    }

    /// Whether `event_id` (a `kind` event on `camera_id` that started at
    /// `at`) alerts. Asked again for the same event, the same answer. A
    /// kind this gate doesn't hold always alerts; a clock that went back
    /// (the hub's time was set) starts the camera's bucket full again.
    pub fn allow(&mut self, camera_id: &str, kind: crate::api::Detection, event_id: &str, at: chrono::DateTime<chrono::Utc>) -> bool {
        if !Self::gates(kind) {
            return true;
        }
        let refill = chrono::Duration::minutes(ALERT_REFILL_MINUTES);
        let full = f64::from(ALERT_BURST);
        // Buckets full again are forgotten (bounded by the cameras that
        // alerted lately).
        self.buckets
            .retain(|_, b| at < b.at || (at - b.at) < refill * ALERT_BURST as i32 || b.last.0 == event_id);
        let key = (camera_id.to_string(), kind);
        if let Some(b) = self.buckets.get(&key)
            && b.last.0 == event_id
        {
            return b.last.1;
        }
        let b = self.buckets.entry(key).or_insert_with(|| Bucket {
            tokens: full,
            at,
            last: (String::new(), true),
        });
        if at < b.at {
            b.tokens = full;
        } else {
            let gained = (at - b.at).num_milliseconds() as f64 / refill.num_milliseconds() as f64;
            b.tokens = (b.tokens + gained).min(full);
        }
        b.at = at;
        let allowed = b.tokens >= 1.0;
        if allowed {
            b.tokens -= 1.0;
        }
        b.last = (event_id.to_string(), allowed);
        allowed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_patch_changes_what_it_names_and_checks_the_range() {
        let c = SoundChoices::default();
        assert!(!c.any());
        let on = c
            .apply(&SoundDetectionPatch {
                loud: Some(true),
                cry: Some(true),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(
            on,
            SoundChoices {
                loud: true,
                cry: true,
                sensitivity: 50
            }
        );
        let softer = on
            .apply(&SoundDetectionPatch {
                sensitivity: Some(80),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(softer.sensitivity, 80);
        assert!(softer.loud && softer.cry);
        for bad in [0, 101] {
            assert!(
                on.apply(&SoundDetectionPatch {
                    sensitivity: Some(bad),
                    ..Default::default()
                })
                .is_err()
            );
        }
        // Older or partial stored JSON reads as off at 50.
        let stored: SoundChoices = serde_json::from_str(r#"{"cry":true}"#).unwrap();
        assert_eq!(
            stored,
            SoundChoices {
                loud: false,
                cry: true,
                sensitivity: 50
            }
        );
    }

    use crate::api::Detection;
    use chrono::{DateTime, Duration, Utc};

    fn t0() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-05T14:32:23Z").unwrap().with_timezone(&Utc)
    }

    /// When the Tapo C100 soak's 84 `sound` events started (seconds from
    /// the first; 2026-12-05, a room with talk, a TV and clapping): each one
    /// was pushed.
    const SOAK: [i64; 84] = [
        0, 151, 265, 280, 305, 323, 347, 371, 404, 430, 443, 456, 494, 506, 532, 557, 596, 607, 671, 691, 708, 784, 822, 860, 873, 886,
        911, 962, 987, 1012, 1076, 1126, 1139, 1164, 1202, 1290, 1316, 1366, 1391, 1442, 1481, 1494, 1517, 1531, 1544, 1659, 1690, 1747,
        1796, 1810, 1911, 1923, 1936, 1949, 1962, 2049, 2088, 2126, 2175, 2219, 2240, 2252, 2290, 2302, 2315, 2341, 2380, 2449, 2469, 2492,
        2531, 2542, 2581, 2607, 2656, 2707, 2720, 2732, 2781, 2823, 2884, 2897, 2909, 2935,
    ];

    #[test]
    fn the_soaks_84_sound_events_alert_a_few_times() {
        let mut gate = AlertGate::default();
        let alerted: Vec<i64> = SOAK
            .iter()
            .enumerate()
            .filter(|(i, s)| gate.allow("tapo", Detection::Sound, &format!("e{i}"), t0() + Duration::seconds(**s)))
            .map(|(_, s)| *s)
            .collect();
        // The first three, then one each 20 minutes: five in 49 minutes.
        assert_eq!(alerted, [0, 151, 265, 1202, 2449], "{alerted:?}");
    }

    #[test]
    fn each_camera_and_kind_has_its_own_bucket_and_other_kinds_pass() {
        let mut gate = AlertGate::default();
        for i in 0..3 {
            assert!(gate.allow("a", Detection::Sound, &format!("s{i}"), t0() + Duration::seconds(i)));
        }
        assert!(!gate.allow("a", Detection::Sound, "s3", t0() + Duration::seconds(3)));
        assert!(gate.allow("a", Detection::Cry, "c0", t0() + Duration::seconds(4)));
        assert!(gate.allow("b", Detection::Sound, "b0", t0() + Duration::seconds(5)));
        for i in 0..10 {
            assert!(gate.allow("a", Detection::Motion, &format!("m{i}"), t0() + Duration::seconds(6)));
        }
    }

    #[test]
    fn the_same_event_gets_the_same_answer() {
        let mut gate = AlertGate::default();
        for i in 0..3 {
            assert!(gate.allow("a", Detection::Sound, &format!("s{i}"), t0()));
            // The notifier asks after the camera manager: no second token.
            assert!(gate.allow("a", Detection::Sound, &format!("s{i}"), t0()));
        }
        assert!(!gate.allow("a", Detection::Sound, "s3", t0()));
        assert!(!gate.allow("a", Detection::Sound, "s3", t0()));
    }

    #[test]
    fn an_hour_of_quiet_gives_all_three_back() {
        let mut gate = AlertGate::default();
        for i in 0..4 {
            gate.allow("a", Detection::Sound, &format!("s{i}"), t0());
        }
        let later = t0() + Duration::minutes(60);
        for i in 0..3 {
            assert!(gate.allow("a", Detection::Sound, &format!("l{i}"), later));
        }
        assert!(!gate.allow("a", Detection::Sound, "l3", later));
        // A clock set back starts full rather than silent.
        assert!(gate.allow("a", Detection::Sound, "back", t0() - Duration::hours(2)));
    }
}
