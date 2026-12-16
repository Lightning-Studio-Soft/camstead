//! What Cloud AI describes on a busy day (ADR 0123): four hours of a
//! doorbell that faces a street, invented (a fixed random seed), as seconds
//! and kinds, replayed through [`Scenes`].

use std::collections::BTreeMap;

use camstead_core::api::Detection;
use camstead_core::local_ai::AiDescribe;
use camstead_core::notify::{MOMENT_MS, Scenes, busy_kind};
use chrono::{DateTime, TimeDelta, Utc};

const DAY: &str = include_str!("data/street_doorbell.txt");

type Moment = Vec<(Detection, DateTime<Utc>)>;

/// The events as the hub folds them: a moment is open [`MOMENT_MS`] from its
/// first event.
fn moments(day: &str) -> Vec<Moment> {
    let start: DateTime<Utc> = "2026-01-01T00:00:00Z".parse().unwrap();
    let mut out: Vec<Moment> = Vec::new();
    for line in day.lines() {
        let (at, kind) = line.split_once(' ').unwrap();
        let at = start + TimeDelta::milliseconds((at.parse::<f64>().unwrap() * 1000.0) as i64);
        let event = (Detection::parse(kind).unwrap(), at);
        match out.last_mut() {
            Some(m) if (at - m[0].1).num_milliseconds() <= MOMENT_MS as i64 => m.push(event),
            _ => out.push(vec![event]),
        }
    }
    out
}

struct Day {
    events: u32,
    first: u32,
    busy: u32,
    /// Events whose caption was shared, and those only counted.
    also: u32,
    skipped: u32,
}

fn replay(day: &str, describe: AiDescribe) -> Day {
    let mut scenes = Scenes::default();
    let mut d = Day {
        events: 0,
        first: 0,
        busy: 0,
        also: 0,
        skipped: 0,
    };
    for m in moments(day) {
        d.events += m.len() as u32;
        if let Some(s) = scenes.moment("door", &m, describe) {
            *(if busy_kind(m[s.lead].0) { &mut d.busy } else { &mut d.first }) += 1;
            d.also += s.also.len() as u32;
            d.skipped += s.skipped.values().sum::<u32>();
        }
    }
    // What the next description would carry.
    let later = "2027-01-01T00:00:00Z".parse().unwrap();
    let next = scenes.moment("door", &[(Detection::Visitor, later)], describe).unwrap();
    d.skipped += next.skipped.values().sum::<u32>();
    d
}

#[test]
fn a_street_doorbells_day_is_a_tenth_of_its_events() {
    let d = replay(DAY, AiDescribe::Everything);
    println!("{} events: {} first kinds, {} busy ones described", d.events, d.first, d.busy);
    // Every event is described, shares a caption or is counted: none twice.
    assert_eq!(d.first + d.busy + d.also + d.skipped, d.events);
    let described = d.first + d.busy;
    assert!(described * 5 < d.events, "{described} of {}", d.events);
    assert!(described >= 4, "{described}");
}

#[test]
fn every_first_kind_is_described_or_within_30_seconds_of_one() {
    let mut scenes = Scenes::default();
    let mut last: BTreeMap<Detection, DateTime<Utc>> = BTreeMap::new();
    let mut seen = 0;
    for m in moments(DAY) {
        let described = scenes.moment("door", &m, AiDescribe::Everything).is_some();
        for (kind, at) in m.iter().filter(|(k, _)| !busy_kind(*k)) {
            seen += 1;
            assert!(described || (*at - last[kind]).num_seconds() < 30, "{kind:?} at {at}");
            if described {
                last.insert(*kind, *at);
            }
        }
    }
    assert!(seen >= 15, "the fixture has people, pets and a ring: {seen}");
}

#[test]
fn the_owners_choice_leaves_out_motion_then_cars_but_never_people() {
    let all = replay(DAY, AiDescribe::Everything);
    let vehicles = replay(DAY, AiDescribe::Vehicles);
    let people = replay(DAY, AiDescribe::People);
    assert_eq!((vehicles.first, people.first), (all.first, all.first));
    assert!(vehicles.busy > 0 && people.busy == 0);
    for d in [vehicles, people] {
        assert_eq!(d.first + d.busy + d.also + d.skipped, d.events);
    }
}
