//! One camera's detections from what its server says, as the set active
//! now (what `DriverEvent::Detections` carries). Servers say it in three
//! ways, and the tracker takes each:
//!
//! - an event with an id that starts and later ends ([`Tracker::begin`],
//!   [`Tracker::end`]; Frigate's, a Synology's, Blue Iris's alerts): kept
//!   by id, merged when the server adds kinds to it, ended at most once;
//! - a state that is on or off ([`Tracker::set`]; a Home Assistant
//!   binary sensor), the same with the sensor as its id;
//! - something with no length ([`Tracker::pulse`]; a doorbell press).
//!
//! Every detection counts for at least `pulse` (an event the server sends
//! already ended still shows, and the hub records it), and an event whose
//! end never comes ends by itself after `ttl`.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::time::Duration;

use camstead_core::api::Detection;
use tokio::time::Instant;

/// Ended events remembered, so a repeated end or a late update doesn't
/// start them again.
const REMEMBER: usize = 128;

#[derive(Debug, Clone)]
struct Open {
    kinds: BTreeSet<Detection>,
    since: Instant,
}

#[derive(Debug)]
pub struct Tracker {
    pulse: Duration,
    ttl: Duration,
    open: HashMap<String, Open>,
    /// What still shows after it ended (or pulsed), until when.
    tails: Vec<(Detection, Instant)>,
    ended: VecDeque<String>,
}

impl Tracker {
    pub fn new(pulse: Duration, ttl: Duration) -> Self {
        Self {
            pulse,
            ttl,
            open: HashMap::new(),
            tails: Vec::new(),
            ended: VecDeque::new(),
        }
    }

    /// Event `id` is on with `kinds` (added to what it had).
    pub fn begin(&mut self, id: &str, kinds: impl IntoIterator<Item = Detection>, now: Instant) {
        if self.ended.iter().any(|e| e == id) {
            return;
        }
        let open = self.open.entry(id.to_string()).or_insert_with(|| Open {
            kinds: BTreeSet::new(),
            since: now,
        });
        open.kinds.extend(kinds);
    }

    /// Event `id` ended. One the tracker never saw begin, with `kinds`,
    /// shows for `pulse`.
    pub fn end(&mut self, id: &str, kinds: impl IntoIterator<Item = Detection>, now: Instant) {
        if self.ended.iter().any(|e| e == id) {
            return;
        }
        let (mut set, since) = match self.open.remove(id) {
            Some(o) => (o.kinds, o.since),
            None => (BTreeSet::new(), now),
        };
        set.extend(kinds);
        let until = (since + self.pulse).max(now);
        self.tails.extend(set.into_iter().map(|d| (d, until)));
        self.ended.push_back(id.to_string());
        while self.ended.len() > REMEMBER {
            self.ended.pop_front();
        }
    }

    /// A state that is on or off: `id` (a sensor) on with `kinds`, or off.
    pub fn set(&mut self, id: &str, kinds: impl IntoIterator<Item = Detection>, on: bool, now: Instant) {
        if on {
            let open = self.open.entry(id.to_string()).or_insert_with(|| Open {
                kinds: BTreeSet::new(),
                since: now,
            });
            open.kinds = kinds.into_iter().collect();
        } else if let Some(o) = self.open.remove(id) {
            let until = (o.since + self.pulse).max(now);
            self.tails.extend(o.kinds.into_iter().map(|d| (d, until)));
        }
    }

    /// Something with no length (a press), shown for `pulse`.
    pub fn pulse(&mut self, kinds: impl IntoIterator<Item = Detection>, now: Instant) {
        let until = now + self.pulse;
        self.tails.extend(kinds.into_iter().map(|d| (d, until)));
    }

    /// Everything that was on ends (the server's feed dropped).
    pub fn clear(&mut self, now: Instant) {
        let ids: Vec<String> = self.open.keys().cloned().collect();
        for id in ids {
            if let Some(o) = self.open.remove(&id) {
                let until = (o.since + self.pulse).max(now);
                self.tails.extend(o.kinds.into_iter().map(|d| (d, until)));
            }
        }
    }

    /// Drops what has run out: tails past their end, events past `ttl`.
    pub fn expire(&mut self, now: Instant) {
        self.tails.retain(|(_, until)| *until > now);
        let ttl = self.ttl;
        let stale: Vec<String> = self
            .open
            .iter()
            .filter(|(_, o)| now.saturating_duration_since(o.since) >= ttl)
            .map(|(id, _)| id.clone())
            .collect();
        for id in stale {
            self.open.remove(&id);
            self.ended.push_back(id);
        }
        while self.ended.len() > REMEMBER {
            self.ended.pop_front();
        }
    }

    /// The detections active at `now`.
    pub fn active(&self, now: Instant) -> BTreeSet<Detection> {
        let mut set: BTreeSet<Detection> = self
            .open
            .values()
            .filter(|o| now.saturating_duration_since(o.since) < self.ttl)
            .flat_map(|o| o.kinds.iter().copied())
            .collect();
        set.extend(self.tails.iter().filter(|(_, until)| *until > now).map(|(d, _)| *d));
        set
    }

    /// When the set next changes by itself (a tail or an event running
    /// out), if ever.
    pub fn next_deadline(&self) -> Option<Instant> {
        let tails = self.tails.iter().map(|(_, until)| *until);
        let ttls = self.open.values().map(|o| o.since + self.ttl);
        tails.chain(ttls).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Detection::*;

    fn set(v: &[Detection]) -> BTreeSet<Detection> {
        v.iter().copied().collect()
    }

    #[tokio::test(start_paused = true)]
    async fn events_by_id_merge_end_once_and_last_a_pulse() {
        let mut t = Tracker::new(Duration::from_secs(5), Duration::from_secs(300));
        let t0 = Instant::now();
        t.begin("e1", [Motion], t0);
        t.begin("e1", [Person], t0 + Duration::from_secs(1));
        assert_eq!(t.active(t0 + Duration::from_secs(1)), set(&[Motion, Person]));
        // Ended after 2 s: shown to its fifth second.
        t.end("e1", [], t0 + Duration::from_secs(2));
        assert_eq!(t.active(t0 + Duration::from_secs(4)), set(&[Motion, Person]));
        assert_eq!(t.next_deadline(), Some(t0 + Duration::from_secs(5)));
        t.expire(t0 + Duration::from_secs(5));
        assert!(t.active(t0 + Duration::from_secs(5)).is_empty());
        // A late update or a second end doesn't start it again.
        t.begin("e1", [Vehicle], t0 + Duration::from_secs(6));
        t.end("e1", [Vehicle], t0 + Duration::from_secs(6));
        assert!(t.active(t0 + Duration::from_secs(6)).is_empty());
        // Born ended: a pulse.
        t.end("e2", [Pet], t0 + Duration::from_secs(10));
        assert_eq!(t.active(t0 + Duration::from_secs(14)), set(&[Pet]));
        assert!(t.active(t0 + Duration::from_secs(15)).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn states_pulses_and_the_ttl() {
        let mut t = Tracker::new(Duration::from_secs(5), Duration::from_secs(60));
        let t0 = Instant::now();
        t.set("binary_sensor.door_motion", [Motion], true, t0);
        t.pulse([Visitor], t0);
        assert_eq!(t.active(t0), set(&[Motion, Visitor]));
        t.set("binary_sensor.door_motion", [Motion], false, t0 + Duration::from_secs(20));
        assert_eq!(t.active(t0 + Duration::from_secs(20)), set(&[]), "on for 20 s: no tail");
        t.expire(t0 + Duration::from_secs(20));
        t.begin("stuck", [Person], t0);
        assert_eq!(t.next_deadline(), Some(t0 + Duration::from_secs(60)));
        assert!(t.active(t0 + Duration::from_secs(60)).is_empty());
        t.expire(t0 + Duration::from_secs(60));
        assert_eq!(t.next_deadline(), None);
        t.begin("a", [Motion], t0 + Duration::from_secs(61));
        t.clear(t0 + Duration::from_secs(62));
        assert_eq!(t.active(t0 + Duration::from_secs(62)), set(&[Motion]));
        assert!(t.active(t0 + Duration::from_secs(66)).is_empty());
    }
}
