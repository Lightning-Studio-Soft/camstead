//! Doorbell rings (ADR 0023). A camera that reports a `visitor` (its button
//! pressed) rings every phone that hears about it, in any mode. People
//! press a doorbell again and again, so a camera rings at most once every
//! [`RING_AGAIN_AFTER`]; the presses in between are still kept as events.
//! Pure functions of the time they're given, so the edges are testable.

use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};

/// After a ring, presses on the same camera ring again only this long later.
pub const RING_AGAIN_AFTER: Duration = Duration::seconds(30);

/// Which presses ring, per camera.
#[derive(Debug)]
pub struct RingGate {
    again_after: Duration,
    /// Each camera's last ring.
    last: HashMap<String, DateTime<Utc>>,
}

impl Default for RingGate {
    fn default() -> Self {
        Self::new(RING_AGAIN_AFTER)
    }
}

impl RingGate {
    pub fn new(again_after: Duration) -> Self {
        Self {
            again_after,
            last: HashMap::new(),
        }
    }

    /// Whether a press on `camera_id` at `at` rings; a ring starts a new
    /// quiet spell. The spell counts from the last ring, not the last
    /// press, so someone who keeps pressing rings again every
    /// `again_after`. A clock that went back (the hub's time was set) rings
    /// rather than staying silent until it catches up.
    pub fn ring(&mut self, camera_id: &str, at: DateTime<Utc>) -> bool {
        let again_after = self.again_after;
        // Cameras whose spell is over are forgotten (bounded by the cameras
        // that rang within one spell).
        self.last.retain(|_, t| at < *t || at - *t < again_after);
        if self.last.get(camera_id).is_some_and(|t| at >= *t) {
            return false;
        }
        self.last.insert(camera_id.to_string(), at);
        true
    }

    /// Cameras still in a quiet spell (tests).
    pub fn holding(&self) -> usize {
        self.last.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn five_presses_in_ten_seconds_ring_once() {
        let mut gate = RingGate::default();
        let start = t("2026-10-12T18:00:00Z");
        let rang: Vec<bool> = (0..5)
            .map(|i| gate.ring("door", start + Duration::milliseconds(2_400 * i)))
            .collect();
        assert_eq!(rang, [true, false, false, false, false]);
    }

    #[test]
    fn rings_again_once_the_spell_is_over() {
        let mut gate = RingGate::default();
        let start = t("2026-10-12T18:00:00Z");
        assert!(gate.ring("door", start));
        assert!(!gate.ring("door", start + Duration::milliseconds(29_999)), "just inside");
        assert!(gate.ring("door", start + RING_AGAIN_AFTER), "exactly 30 s later");
        assert!(!gate.ring("door", start + Duration::seconds(31)), "a new spell");
    }

    #[test]
    fn the_spell_counts_from_the_ring_not_the_last_press() {
        // Someone pressing every 10 s for a minute rings at 0, 30 and 60 s.
        let mut gate = RingGate::default();
        let start = t("2026-10-12T18:00:00Z");
        let rang: Vec<i64> = (0..=6)
            .map(|i| i * 10)
            .filter(|s| gate.ring("door", start + Duration::seconds(*s)))
            .collect();
        assert_eq!(rang, [0, 30, 60]);
    }

    #[test]
    fn cameras_ring_on_their_own() {
        let mut gate = RingGate::default();
        let at = t("2026-10-12T18:00:00Z");
        assert!(gate.ring("front", at));
        assert!(gate.ring("back", at + Duration::seconds(1)));
        assert!(!gate.ring("front", at + Duration::seconds(2)));
        assert!(!gate.ring("back", at + Duration::seconds(2)));
    }

    #[test]
    fn a_clock_that_went_back_still_rings() {
        let mut gate = RingGate::default();
        let at = t("2026-10-12T18:00:00Z");
        assert!(gate.ring("door", at));
        // The hub's clock was set back an hour: the next press rings, and
        // starts a spell from the new time.
        let back = at - Duration::hours(1);
        assert!(gate.ring("door", back));
        assert!(!gate.ring("door", back + Duration::seconds(5)));
    }

    #[test]
    fn rings_across_midnight_and_dst() {
        // Time is UTC instants: a press at 23:59:50 and one at 00:00:05 are
        // 15 s apart, and Paris's DST change (01:00 UTC on 2026-10-25)
        // changes nothing.
        let mut gate = RingGate::default();
        assert!(gate.ring("door", t("2026-10-12T23:59:50Z")));
        assert!(!gate.ring("door", t("2026-10-13T00:00:05Z")));
        assert!(gate.ring("door", t("2026-10-25T00:59:50Z")));
        assert!(!gate.ring("door", t("2026-10-25T01:00:10Z")));
    }

    #[test]
    fn forgets_cameras_whose_spell_is_over() {
        let mut gate = RingGate::default();
        let at = t("2026-10-12T18:00:00Z");
        for i in 0..100 {
            assert!(gate.ring(&format!("cam{i}"), at));
        }
        assert_eq!(gate.holding(), 100);
        assert!(gate.ring("door", at + Duration::minutes(5)));
        assert_eq!(gate.holding(), 1);
    }
}
