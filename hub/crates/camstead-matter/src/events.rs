//! A Matter camera's events as detections. The hub reads them every second
//! (an interaction-model read with an event-number filter): rs-matter 0.4.1's
//! client establishes subscriptions but has no listener for the reports
//! that follow (ADR 0063).
//!
//! - Zone Management (0x0550) `ZoneTriggered` (0) starts motion in a zone,
//!   `ZoneStopped` (1) ends it; a zone that never says it stopped ends
//!   after 5 minutes.
//! - A Generic Switch's (0x003B) `InitialPress` (1): the Video Doorbell's
//!   button, a `visitor` for 5 s.
//! - Occupancy Sensing (0x0406) `OccupancyChanged` (0): occupied is motion.

use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

use camstead_core::api::Detection;
use tokio::time::Instant;

use crate::ops::{CLUSTER_OCCUPANCY, CLUSTER_SWITCH, CLUSTER_ZONES, RawEvent};

/// A doorbell press's length as a detection.
pub const RING_PULSE: Duration = Duration::from_secs(5);
/// A zone whose stop never came.
pub const ZONE_LIMIT: Duration = Duration::from_secs(300);

/// Which events a camera's detections come from.
pub fn paths(camera: Option<u16>, zones: bool, switches: &[u16], occupancy: &[u16]) -> Vec<(u16, u32)> {
    let mut p = Vec::new();
    if let (Some(c), true) = (camera, zones) {
        p.push((c, CLUSTER_ZONES));
    }
    p.extend(switches.iter().map(|e| (*e, CLUSTER_SWITCH)));
    p.extend(occupancy.iter().map(|e| (*e, CLUSTER_OCCUPANCY)));
    p
}

/// The detections the events so far add up to.
#[derive(Debug, Default)]
pub struct Tracker {
    /// Zones in motion, since.
    zones: HashMap<u64, Instant>,
    occupied: BTreeSet<u16>,
    ring_until: Option<Instant>,
}

fn field(e: &RawEvent, tag: u8) -> Option<u64> {
    e.fields.iter().find(|(t, _)| *t == tag).map(|(_, v)| *v)
}

impl Tracker {
    /// Takes one event; whether the detections changed.
    pub fn event(&mut self, e: &RawEvent, now: Instant) -> bool {
        let before = self.current();
        match (e.cluster, e.event) {
            (CLUSTER_ZONES, 0) => {
                self.zones.insert(field(e, 0).unwrap_or(0), now);
            }
            (CLUSTER_ZONES, 1) => {
                self.zones.remove(&field(e, 0).unwrap_or(0));
            }
            (CLUSTER_SWITCH, 1) => self.ring_until = Some(now + RING_PULSE),
            (CLUSTER_OCCUPANCY, 0) => {
                if field(e, 0).unwrap_or(0) & 1 == 1 {
                    self.occupied.insert(e.endpoint);
                } else {
                    self.occupied.remove(&e.endpoint);
                }
            }
            _ => {}
        }
        self.tick(now);
        self.current() != before
    }

    /// Takes one read's new events in order: each set of detections they
    /// pass through. A start and its end in the same read still give the
    /// start, so a short motion is recorded.
    pub fn states<'a>(&mut self, events: impl IntoIterator<Item = &'a RawEvent>, now: Instant) -> Vec<BTreeSet<Detection>> {
        let mut out = Vec::new();
        if self.tick(now) {
            out.push(self.current());
        }
        for e in events {
            if self.event(e, now) {
                out.push(self.current());
            }
        }
        out
    }

    /// Ends what ran out; whether the detections changed.
    pub fn tick(&mut self, now: Instant) -> bool {
        let before = self.current();
        self.zones.retain(|_, since| now.duration_since(*since) < ZONE_LIMIT);
        if self.ring_until.is_some_and(|u| now >= u) {
            self.ring_until = None;
        }
        self.current() != before
    }

    pub fn current(&self) -> BTreeSet<Detection> {
        let mut d = BTreeSet::new();
        if !self.zones.is_empty() || !self.occupied.is_empty() {
            d.insert(Detection::Motion);
        }
        if self.ring_until.is_some() {
            d.insert(Detection::Visitor);
        }
        d
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(cluster: u32, event: u32, fields: &[(u8, u64)]) -> RawEvent {
        RawEvent {
            number: 1,
            endpoint: 1,
            cluster,
            event,
            fields: fields.to_vec(),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn zones_rings_and_occupancy_become_detections() {
        let mut t = Tracker::default();
        let now = Instant::now();
        assert!(t.event(&ev(CLUSTER_ZONES, 0, &[(0, 1), (1, 0)]), now));
        assert_eq!(t.current(), BTreeSet::from([Detection::Motion]));
        assert!(
            !t.event(&ev(CLUSTER_ZONES, 0, &[(0, 2), (1, 0)]), now),
            "a second zone is the same motion"
        );
        assert!(!t.event(&ev(CLUSTER_ZONES, 1, &[(0, 1), (1, 0)]), now));
        assert!(t.event(&ev(CLUSTER_ZONES, 1, &[(0, 2), (1, 1)]), now));
        assert!(t.current().is_empty());

        assert!(t.event(&ev(CLUSTER_SWITCH, 1, &[(0, 1)]), now));
        assert_eq!(t.current(), BTreeSet::from([Detection::Visitor]));
        assert!(!t.event(&ev(CLUSTER_SWITCH, 3, &[(0, 1)]), now), "the release says nothing");
        assert!(!t.tick(now + Duration::from_secs(4)));
        assert!(t.tick(now + RING_PULSE));

        assert!(t.event(&ev(CLUSTER_OCCUPANCY, 0, &[(0, 1)]), now));
        assert!(t.event(&ev(CLUSTER_OCCUPANCY, 0, &[(0, 0)]), now));

        assert!(t.event(&ev(CLUSTER_ZONES, 0, &[(0, 1)]), now));
        assert!(t.tick(now + ZONE_LIMIT), "a zone that never stops ends");
        assert_eq!(
            paths(Some(1), true, &[2], &[3]),
            vec![(1, CLUSTER_ZONES), (2, CLUSTER_SWITCH), (3, CLUSTER_OCCUPANCY)]
        );
        assert!(paths(Some(1), false, &[], &[]).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_short_motion_in_one_read_still_starts() {
        let mut t = Tracker::default();
        let now = Instant::now();
        let read = [ev(CLUSTER_ZONES, 0, &[(0, 1)]), ev(CLUSTER_ZONES, 1, &[(0, 1)])];
        assert_eq!(
            t.states(&read, now),
            vec![BTreeSet::from([Detection::Motion]), BTreeSet::new()],
            "the start is reported, then the end"
        );
        assert!(t.current().is_empty());

        let read = [ev(CLUSTER_OCCUPANCY, 0, &[(0, 1)]), ev(CLUSTER_OCCUPANCY, 0, &[(0, 0)])];
        assert_eq!(t.states(&read, now), vec![BTreeSet::from([Detection::Motion]), BTreeSet::new()]);

        assert!(t.states(&[], now).is_empty(), "nothing new, nothing to say");
        assert!(t.event(&ev(CLUSTER_SWITCH, 1, &[(0, 1)]), now));
        assert_eq!(
            t.states(&[], now + RING_PULSE),
            vec![BTreeSet::new()],
            "a ring that ran out ends without an event"
        );
    }
}
