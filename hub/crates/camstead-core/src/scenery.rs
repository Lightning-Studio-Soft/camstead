//! What the hub's AI sees that is part of a camera's scene (ADR 0113,
//! 2026-12-13): a bin at the edge of the picture the model takes for a
//! person, a parked car, a statue. It never counts, in raising events, in
//! labels or in alert words. Pure: the time is how long the hub has been
//! running, and it goes on when the clock is set.
//!
//! A place is a box of one kind that comes back nearly the same
//! ([`SAME_PLACE`]). Three things make it scenery:
//! - **Seen again and again, never surely**: something the model isn't sure
//!   of ([`SURE`]) in the same place [`TIMES`] times over [`LEARN`]. A real
//!   person there scores higher, and counts. Passing cars are often unsure
//!   in the same spot, so a vehicle must also be there in
//!   [`VEHICLE_SHARE`] of the looks.
//! - **A vehicle that stands still** for [`PARKED_AFTER`], however sure.
//! - **A statue**: anything that stays for [`STAYS`], however sure, seen in
//!   [`STAYS_LOOKS`] looks and never missing from [`GONE_LOOKS`] in a row. A
//!   visitor is gone from the looks that follow.

use std::time::Duration;

use crate::api::Detection;
use crate::hub_zones::Position;

/// Boxes overlapping this much (intersection over union) are one place.
pub const SAME_PLACE: f64 = 0.8;
/// From this score (percent) the model is sure enough that something in a
/// place learned as scenery still counts.
pub const SURE: u8 = 70;
/// A kind raises an event from this score (percent); a label needs only the
/// model's own threshold.
pub const RAISE: u8 = 60;
/// Sightings at least [`APART`] from each other that make a place scenery.
pub const TIMES: u32 = 3;
pub const APART: Duration = Duration::from_secs(30);
/// And at least this long from the first to the last.
pub const LEARN: Duration = Duration::from_secs(5 * 60);
/// For a vehicle, seen in at least this share of the looks since the first.
pub const VEHICLE_SHARE: f64 = 0.5;
pub const PARKED_AFTER: Duration = Duration::from_secs(60);
pub const STAYS: Duration = Duration::from_secs(6 * 3600);
pub const STAYS_LOOKS: u32 = 500;
/// Something is gone when it wasn't in this many looks in a row; a vehicle
/// also not for [`APART`] (less is a passer-by in front of it). Between busy
/// spells nobody looks, so it isn't missed.
const GONE_LOOKS: u32 = 3;
/// Places not seen for this long are forgotten.
pub const KEPT: Duration = Duration::from_secs(24 * 3600);
/// Places remembered for each kind.
const PLACES: usize = 48;

#[derive(Debug, Clone)]
struct Place {
    at: Position,
    first: Duration,
    last: Duration,
    /// Sightings [`APART`] from each other, and when the last of them was.
    times: u32,
    counted: Duration,
    /// Looks since the first, and those it was in.
    looks: u32,
    seen: u32,
    /// Looks in a row it wasn't in.
    missed: u32,
    /// Standing here without a break since, and in this many looks.
    since: Duration,
    stood: u32,
    /// Learned as something the model isn't sure of.
    learned: bool,
}

/// One camera's scenery.
#[derive(Debug, Clone, Default)]
pub struct Scenery {
    places: Vec<Place>,
}

fn overlap(a: &Position, b: &Position) -> f64 {
    let far = |p: &Position| (u32::from(p.x) + u32::from(p.width), u32::from(p.y) + u32::from(p.height));
    let ((ax2, ay2), (bx2, by2)) = (far(a), far(b));
    let w = f64::from(ax2.min(bx2).saturating_sub(u32::from(a.x.max(b.x))));
    let h = f64::from(ay2.min(by2).saturating_sub(u32::from(a.y.max(b.y))));
    let inter = w * h;
    let union = f64::from(a.width) * f64::from(a.height) + f64::from(b.width) * f64::from(b.height) - inter;
    if union <= 0.0 { 0.0 } else { inter / union }
}

/// A box with no score is taken as sure.
fn sure(b: &Position) -> bool {
    b.score.is_none_or(|s| s >= SURE)
}

impl Scenery {
    /// One look at the camera: everything the model found in a picture
    /// (nothing found is a look too), at `now`. For each box, whether it
    /// counts.
    pub fn look(&mut self, boxes: &[Position], now: Duration) -> Vec<bool> {
        self.places.retain(|p| now.saturating_sub(p.last) < KEPT);
        let mut found = vec![false; self.places.len()];
        let mut counts = Vec::with_capacity(boxes.len());
        for b in boxes {
            let best = self
                .places
                .iter()
                .enumerate()
                .filter(|(_, p)| p.at.kind == b.kind)
                .map(|(i, p)| (i, overlap(&p.at, b)))
                .filter(|(_, o)| *o >= SAME_PLACE)
                .max_by(|a, b| a.1.total_cmp(&b.1));
            let Some((i, _)) = best else {
                // New here: it counts.
                self.places.push(Place {
                    at: *b,
                    first: now,
                    last: now,
                    times: 1,
                    counted: now,
                    looks: 0,
                    seen: 0,
                    missed: 0,
                    since: now,
                    stood: 1,
                    learned: false,
                });
                found.push(true);
                counts.push(true);
                continue;
            };
            let p = &mut self.places[i];
            if !found[i] {
                found[i] = true;
                if p.missed >= GONE_LOOKS && (b.kind != Detection::Vehicle || now.saturating_sub(p.last) >= APART) {
                    p.since = now;
                    p.stood = 0;
                }
                p.stood += 1;
                p.missed = 0;
                p.last = now;
                // Only unsure sightings teach it: people who stand where
                // people stand are seen surely.
                if !sure(b) && now.saturating_sub(p.counted) >= APART {
                    p.times += 1;
                    p.counted = now;
                }
            }
            let stood = now.saturating_sub(p.since);
            let share = f64::from(p.seen + 1) / f64::from(p.looks + 1);
            p.learned |=
                p.times >= TIMES && now.saturating_sub(p.first) >= LEARN && (b.kind != Detection::Vehicle || share >= VEHICLE_SHARE);
            let parked = b.kind == Detection::Vehicle && stood >= PARKED_AFTER;
            let statue = stood >= STAYS && p.stood >= STAYS_LOOKS;
            counts.push(!((p.learned && !sure(b)) || parked || statue));
        }
        for (p, found) in self.places.iter_mut().zip(found) {
            p.looks += 1;
            if found {
                p.seen += 1;
            } else {
                p.missed += 1;
            }
        }
        self.make_room();
        counts
    }

    /// At most [`PLACES`] a kind: the least known go first.
    fn make_room(&mut self) {
        for kind in [Detection::Person, Detection::Vehicle, Detection::Pet] {
            while self.places.iter().filter(|p| p.at.kind == kind).count() > PLACES {
                let least = self
                    .places
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| p.at.kind == kind)
                    .min_by_key(|(_, p)| (p.learned, p.times.min(TIMES), p.last))
                    .map(|(i, _)| i);
                let Some(i) = least else { break };
                self.places.remove(i);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(kind: Detection, x: u16, y: u16, width: u16, height: u16, score: u8) -> Position {
        Position {
            kind,
            x,
            y,
            width,
            height,
            score: Some(score),
        }
    }
    fn s(n: u64) -> Duration {
        Duration::from_secs(n)
    }
    /// A bin at the picture's edge the model takes for a person, unsurely.
    fn bin(score: u8) -> Position {
        at(Detection::Person, 9300, 6000, 690, 2100, score)
    }

    #[test]
    fn a_thing_taken_for_a_person_stops_counting_for_good() {
        let mut c = Scenery::default();
        // First seen: it may be a person.
        assert_eq!(c.look(&[bin(44)], s(0)), [true]);
        // Looks a second apart in one busy spell aren't proof.
        for t in 1..20 {
            assert_eq!(c.look(&[bin(45)], s(t)), [true], "{t}");
        }
        // Again in the next spells, a little moved and with other scores.
        assert_eq!(c.look(&[at(Detection::Person, 9310, 5980, 680, 2120, 38)], s(200)), [true]);
        assert_eq!(c.look(&[bin(52)], s(400)), [false]);
        // It wavers around the model's threshold for hours, and hours pass
        // with no look: still scenery.
        for t in 0..200 {
            assert!(c.look(&[], s(500 + t * 30)).is_empty());
        }
        assert_eq!(c.look(&[bin(64)], s(7_000)), [false]);
        assert_eq!(c.look(&[bin(60)], s(7_000 + 20 * 3600)), [false]);
        // Someone standing right there is seen surely, and counts.
        assert_eq!(c.look(&[bin(82)], s(7_010 + 20 * 3600)), [true]);
        assert_eq!(c.look(&[bin(48)], s(7_020 + 20 * 3600)), [false]);
        // Not seen for a day: forgotten.
        assert_eq!(c.look(&[bin(48)], s(7_020 + 45 * 3600)), [true]);
    }

    #[test]
    fn people_who_stand_where_people_stand_keep_counting() {
        let mut c = Scenery::default();
        // The doorstep: many visits over two days, the same box each time.
        for visit in 0..40u64 {
            for look in 0..30 {
                let score = [74, 81, 88, 70][(visit as usize + look) % 4];
                let b = at(Detection::Person, 1200, 1500, 2600, 8400, score);
                assert_eq!(c.look(&[b], s(visit * 3600 + look as u64)), [true], "visit {visit}");
            }
            // The camera stays busy a little after they leave.
            for look in 30..34 {
                c.look(&[], s(visit * 3600 + look));
            }
        }
        // Someone who waits there for an hour, seen every second.
        let b = at(Detection::Person, 4000, 1500, 2600, 8400, 77);
        for t in 0..3600 {
            assert_eq!(c.look(&[b], s(200_000 + t)), [true]);
        }
    }

    #[test]
    fn a_statue_seen_surely_stops_counting_after_hours() {
        let mut c = Scenery::default();
        let b = at(Detection::Person, 4000, 2000, 1000, 4000, 80);
        for n in 0..720 {
            assert_eq!(c.look(&[b], s(n * 30)), [true]);
        }
        assert_eq!(c.look(&[b], STAYS), [false]);
        // Two looks six hours apart prove nothing.
        let mut c = Scenery::default();
        assert_eq!(c.look(&[b], s(0)), [true]);
        assert_eq!(c.look(&[b], STAYS), [true]);
    }

    #[test]
    fn a_parked_car_stops_counting_after_a_minute_and_an_arrival_counts() {
        let mut c = Scenery::default();
        let car = at(Detection::Vehicle, 1000, 4000, 3000, 2000, 88);
        assert_eq!(c.look(&[car], s(0)), [true], "it may be arriving");
        assert_eq!(c.look(&[car], s(30)), [true]);
        assert_eq!(c.look(&[car], s(60)), [false]);
        // A truck in front of it for two looks, then the next spell, hours on.
        c.look(&[], s(61));
        c.look(&[], s(62));
        assert_eq!(c.look(&[car], s(63)), [false]);
        assert_eq!(c.look(&[car], s(20_000)), [false]);
        // Another car drives in: only that one counts.
        let other = at(Detection::Vehicle, 6000, 4000, 3000, 2000, 80);
        assert_eq!(c.look(&[car, other], s(20_001)), [false, true]);
        // It leaves, and one parks there later: an arrival again.
        for t in 0..10 {
            c.look(&[], s(21_000 + t * 10));
        }
        assert_eq!(c.look(&[car], s(21_200)), [true]);
    }

    #[test]
    fn cars_passing_the_same_spot_keep_counting() {
        let mut c = Scenery::default();
        // A car every two minutes, unsure, in the same spot for one look of
        // each spell of five.
        for n in 0..200u64 {
            let t = n * 120;
            c.look(&[], s(t));
            assert_eq!(
                c.look(&[at(Detection::Vehicle, 5000, 5500, 1300, 800, 62)], s(t + 1)),
                [true],
                "{n}"
            );
            for k in 2..5 {
                c.look(&[], s(t + k * 10));
            }
        }
    }

    #[test]
    fn kinds_and_places_are_their_own_and_bounded() {
        let mut c = Scenery::default();
        for t in 0..3 {
            c.look(&[bin(40)], s(t * 200));
        }
        assert_eq!(c.look(&[bin(40)], s(700)), [false]);
        // The same place as another kind, and another place, count.
        let pet = Position {
            kind: Detection::Pet,
            ..bin(40)
        };
        assert_eq!(
            c.look(&[pet, at(Detection::Person, 100, 6000, 690, 2100, 40)], s(701)),
            [true, true]
        );
        // A street full of one-off boxes doesn't push out what was learned.
        for n in 0..2000u64 {
            let x = (n % 90 * 100) as u16;
            c.look(&[at(Detection::Person, x, (n % 37 * 120) as u16, 60, 160, 45)], s(800 + n));
        }
        assert!(c.places.len() <= PLACES * 3);
        assert_eq!(c.look(&[bin(40)], s(3000)), [false]);
    }
}
