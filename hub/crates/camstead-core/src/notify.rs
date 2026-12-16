//! What a device hears about (`contracts/hub-api.md`, ADR 0019): a switch
//! per camera, mode and kind with their defaults, snoozes, quiet hours, the
//! lists older apps use instead, and which events of a busy camera alert
//! it. The hub applies them to its pushes and live updates; the cloud
//! applies the lists the hub gives it to the alerts cameras post while no
//! hub runs (`contracts/alerts.md`, [`allows`]). Pure functions of the time
//! they're given, so DST, midnight and snoozes are testable.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{DateTime, Utc};

use crate::access::{in_hours, validate_hours};
use crate::api::{CameraAlerts, Detection, ModeKind, NotificationSettings};
use crate::local_ai::AiDescribe;

/// More cameras than a hub has in any of a device's settings is a mistake.
pub const MAX_CAMERAS: usize = 256;
/// The longest a camera can be snoozed.
pub const MAX_SNOOZE_MINUTES: u32 = 7 * 24 * 60;

/// A camera as a device's alerts see it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CameraKinds {
    pub id: String,
    /// The kinds it reports (`capabilities.detections`); the defaults
    /// follow these.
    pub own: BTreeSet<Detection>,
    /// The kinds the hub's AI may add (ADR 0113): offered as switches, but
    /// they don't change the other kinds' defaults.
    pub by_hub: BTreeSet<Detection>,
}

impl CameraKinds {
    pub fn new(id: &str, own: impl IntoIterator<Item = Detection>) -> Self {
        Self {
            id: id.to_string(),
            own: own.into_iter().collect(),
            by_hub: BTreeSet::new(),
        }
    }

    /// Every kind it can be the cause of.
    pub fn all(&self) -> BTreeSet<Detection> {
        self.own.union(&self.by_hub).copied().collect()
    }
}

/// Rings and crying: on in both modes by default, and never held by a busy
/// spell.
fn always(kind: Detection) -> bool {
    matches!(kind, Detection::Visitor | Detection::Cry)
}

/// Whether `kind` alerts in `mode` on a camera that reports `own`, when the
/// device didn't choose (ADR 0019, 2026-12-13). Home: rings and crying, and
/// people at a doorbell. Away: everything, except plain motion where the
/// camera itself tells people, vehicles or pets apart, and vehicles at a
/// doorbell, which faces the street.
pub fn default_on(own: &BTreeSet<Detection>, kind: Detection, mode: ModeKind) -> bool {
    let doorbell = own.contains(&Detection::Visitor);
    match (mode, kind) {
        (_, Detection::Visitor | Detection::Cry) => true,
        (ModeKind::Home, Detection::Person) => doorbell,
        (ModeKind::Home, _) => false,
        (ModeKind::Away, Detection::Motion) => ![Detection::Person, Detection::Vehicle, Detection::Pet]
            .iter()
            .any(|k| own.contains(k)),
        (ModeKind::Away, Detection::Vehicle) => !doorbell,
        (ModeKind::Away, _) => true,
    }
}

fn of(a: &CameraAlerts, mode: ModeKind) -> &BTreeMap<Detection, bool> {
    match mode {
        ModeKind::Home => &a.home,
        ModeKind::Away => &a.away,
    }
}

/// An older app's lists speak for these settings: there are no switches,
/// and it chose something in a list.
fn by_lists(s: &NotificationSettings) -> bool {
    s.cameras.is_none()
        && !(s.muted_kinds.is_empty() && s.muted_cameras.is_empty() && s.home_cameras.is_empty() && s.camera_muted_kinds.is_empty())
}

/// Muted by the older lists: everywhere, or on this camera.
fn muted(s: &NotificationSettings, camera_id: &str, kind: Detection) -> bool {
    s.muted_kinds.contains(&kind)
        || s.muted_cameras.iter().any(|c| c == camera_id)
        || s.camera_muted_kinds.get(camera_id).is_some_and(|k| k.contains(&kind))
}

/// What the older lists say: on in Away unless muted, and at Home too for
/// rings, crying and the cameras in `homeCameras`.
fn listed_on(s: &NotificationSettings, camera_id: &str, kind: Detection, mode: ModeKind) -> bool {
    !muted(s, camera_id, kind) && (mode == ModeKind::Away || always(kind) || s.home_cameras.iter().any(|c| c == camera_id))
}

/// The switch for `kind` on `camera` while the home is in `mode` (no mode
/// known: Home): the device's choice, else the default.
pub fn switch(s: &NotificationSettings, camera: &CameraKinds, kind: Detection, mode: Option<ModeKind>) -> bool {
    let mode = mode.unwrap_or(ModeKind::Home);
    if by_lists(s) {
        return listed_on(s, &camera.id, kind, mode);
    }
    s.cameras
        .as_ref()
        .and_then(|c| c.get(&camera.id))
        .and_then(|a| of(a, mode).get(&kind).copied())
        .unwrap_or_else(|| default_on(&camera.own, kind, mode))
}

/// Until when the device snoozed the camera, while that's ahead of `at`.
pub fn snoozed_until(s: &NotificationSettings, camera_id: &str, at: DateTime<Utc>) -> Option<DateTime<Utc>> {
    s.cameras.as_ref()?.get(camera_id)?.snoozed_until.filter(|t| *t > at)
}

/// Quiet hours that can't be read (never saved that way) silence nothing.
fn quiet(s: &NotificationSettings, at: DateTime<Utc>) -> bool {
    s.quiet_hours.as_ref().is_some_and(|h| in_hours(h, at))
}

/// Whether the device's alerts are paused for `camera_id` at `at`: its quiet
/// hours, or a snooze. Rings go by [`ring`].
pub fn paused(s: &NotificationSettings, camera_id: &str, at: DateTime<Utc>) -> bool {
    quiet(s, at) || snoozed_until(s, camera_id, at).is_some()
}

/// Whether a `kind` event on `camera` alerts the device at `at` in `mode`:
/// switched on, outside its quiet hours and not snoozed. Rings go by
/// [`ring`].
pub fn hears(s: &NotificationSettings, camera: &CameraKinds, kind: Detection, mode: Option<ModeKind>, at: DateTime<Utc>) -> bool {
    switch(s, camera, kind, mode) && !paused(s, &camera.id, at)
}

/// Whether the device turned `kind` off on `camera` itself, in both modes:
/// an automation's alert respects that, and not a mere default.
pub fn turned_off(s: &NotificationSettings, camera: &CameraKinds, kind: Detection) -> bool {
    if by_lists(s) {
        return muted(s, &camera.id, kind);
    }
    let chose = s
        .cameras
        .as_ref()
        .and_then(|c| c.get(&camera.id))
        .is_some_and(|a| [&a.home, &a.away].iter().any(|m| m.get(&kind) == Some(&false)));
    chose && !switch(s, camera, kind, Some(ModeKind::Home)) && !switch(s, camera, kind, Some(ModeKind::Away))
}

/// For the cloud (`contracts/alerts.md`): whether an alert passes a
/// target's `mutedKinds` and quiet hours. The hub folds the phone's Away
/// switches into those kinds ([`away_muted`]).
pub fn allows(s: &NotificationSettings, camera_id: &str, kind: Detection, at: DateTime<Utc>) -> bool {
    !muted(s, camera_id, kind) && !quiet(s, at)
}

/// The kinds off in Away on `camera`, for a cloud target; `None` when
/// nothing it reports is on there (the phone isn't a target).
pub fn away_muted(s: &NotificationSettings, camera: &CameraKinds) -> Option<Vec<Detection>> {
    let on = |k: Detection| switch(s, camera, k, Some(ModeKind::Away));
    let reports = camera.all();
    if by_lists(s) && s.muted_cameras.contains(&camera.id) || (!reports.is_empty() && !reports.iter().any(|k| on(*k))) {
        return None;
    }
    Some(Detection::ALL.into_iter().filter(|k| !on(*k)).collect())
}

/// How a doorbell ring reaches a device (ADR 0023).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ring {
    /// It rings: sound, and on top of other alerts.
    Loud,
    /// In its quiet hours: the ring is listed, with no sound. Someone at
    /// the door is worth knowing about in the morning; a ring that's
    /// dropped can't be answered later.
    Quiet,
}

/// How a ring comes at `at` to a device that hears it.
pub fn ring_at(s: &NotificationSettings, at: DateTime<Utc>) -> Ring {
    if quiet(s, at) { Ring::Quiet } else { Ring::Loud }
}

/// Whether a doorbell ring on `camera` reaches the device at `at` in
/// `mode`, and how. None when it switched rings off there: a switch is a
/// choice, quiet hours are a time. A snooze doesn't hold rings.
pub fn ring(s: &NotificationSettings, camera: &CameraKinds, mode: Option<ModeKind>, at: DateTime<Utc>) -> Option<Ring> {
    switch(s, camera, Detection::Visitor, mode).then(|| ring_at(s, at))
}

// ---------------------------------------------------------------- settings

/// The wanted switches of `kinds`, as what differs from the defaults.
fn differences(
    camera: &CameraKinds,
    kinds: impl IntoIterator<Item = Detection>,
    want: impl Fn(Detection, ModeKind) -> bool,
) -> CameraAlerts {
    let mut a = CameraAlerts::default();
    for k in kinds {
        for (mode, map) in [(ModeKind::Home, &mut a.home), (ModeKind::Away, &mut a.away)] {
            let on = want(k, mode);
            if on != default_on(&camera.own, k, mode) {
                map.insert(k, on);
            }
        }
    }
    a
}

/// The kinds `s` says something about on `camera`: what it can report, and
/// what the device chose for it (a muted kind it may gain later).
fn spoken_for(s: &NotificationSettings, camera: &CameraKinds) -> BTreeSet<Detection> {
    let mut kinds = camera.all();
    if let Some(a) = s.cameras.as_ref().and_then(|c| c.get(&camera.id)) {
        kinds.extend(a.home.keys().chain(a.away.keys()).copied());
    }
    if s.cameras.is_none() {
        kinds.extend(Detection::ALL.into_iter().filter(|k| muted(s, &camera.id, *k)));
    }
    kinds
}

/// The stored form of `s` for the cameras the device sees.
fn stored_cameras(s: &NotificationSettings, cameras: &[CameraKinds]) -> BTreeMap<String, CameraAlerts> {
    cameras
        .iter()
        .map(|c| {
            let mut a = differences(c, spoken_for(s, c), |k, m| switch(s, c, k, Some(m)));
            a.snoozed_until = s.cameras.as_ref().and_then(|m| m.get(&c.id)).and_then(|a| a.snoozed_until);
            (c.id.clone(), a)
        })
        .filter(|(_, a)| *a != CameraAlerts::default())
        .collect()
}

/// `stored` as the API answers it: every camera the device sees with every
/// kind it can report, and the older lists as the closest they can say.
pub fn answer(stored: &NotificationSettings, cameras: &[CameraKinds], at: DateTime<Utc>) -> NotificationSettings {
    let mut full = NotificationSettings {
        cameras: Some(
            cameras
                .iter()
                .map(|c| {
                    let map = |m: ModeKind| c.all().into_iter().map(|k| (k, switch(stored, c, k, Some(m)))).collect();
                    let a = CameraAlerts {
                        home: map(ModeKind::Home),
                        away: map(ModeKind::Away),
                        snoozed_until: snoozed_until(stored, &c.id, at),
                    };
                    (c.id.clone(), a)
                })
                .collect(),
        ),
        quiet_hours: stored.quiet_hours.clone(),
        pictures: stored.pictures,
        ..NotificationSettings::default()
    };
    let mut spoken: Vec<(String, BTreeSet<Detection>, BTreeSet<Detection>)> = Vec::new();
    for c in cameras {
        let kinds = spoken_for(stored, c);
        let on = |k: Detection, m: ModeKind| switch(stored, c, k, Some(m));
        let nothing = |k: &Detection| !on(*k, ModeKind::Home) && !on(*k, ModeKind::Away);
        if !kinds.is_empty() && kinds.iter().all(nothing) {
            full.muted_cameras.push(c.id.clone());
            continue;
        }
        // Each way to say it ("Home and Away" or not), and how many
        // switches that gets wrong; a kind is muted when that's closer.
        let say = |home: bool| {
            let (mut off, mut wrong) = (BTreeSet::new(), 0);
            for k in &kinds {
                let (h, a) = (on(*k, ModeKind::Home), on(*k, ModeKind::Away));
                let if_muted = u32::from(h) + u32::from(a);
                let if_not = u32::from(!a) + u32::from(h != (home || always(*k)));
                if if_muted < if_not {
                    off.insert(*k);
                }
                wrong += if_muted.min(if_not);
            }
            (off, wrong)
        };
        let (at_home, away) = (say(true), say(false));
        let hears_home = kinds.iter().any(|k| !always(*k) && on(*k, ModeKind::Home));
        let off = if hears_home && at_home.1 <= away.1 {
            full.home_cameras.push(c.id.clone());
            at_home.0
        } else {
            away.0
        };
        spoken.push((c.id.clone(), kinds, off));
    }
    // A kind off wherever it can happen is off for every camera.
    full.muted_kinds = Detection::ALL
        .into_iter()
        .filter(|k| {
            let mut with = spoken.iter().filter(|(_, kinds, _)| kinds.contains(k)).peekable();
            with.peek().is_some() && with.all(|(_, _, off)| off.contains(k))
        })
        .collect();
    for (id, _, off) in spoken {
        let own: Vec<Detection> = off.into_iter().filter(|k| !full.muted_kinds.contains(k)).collect();
        if !own.is_empty() {
            full.camera_muted_kinds.insert(id, own);
        }
    }
    full.muted_kinds.sort();
    full.muted_cameras.sort();
    full.home_cameras.sort();
    full
}

/// What to store for a `PUT` of `body` over `stored`, or why it can't be.
/// `cameras`: those the device sees; others are dropped. With switches, each
/// camera named is replaced. Without (an older app), what its lists say
/// differently from the last [`answer`] changes, camera by camera.
pub fn replace(
    stored: &NotificationSettings,
    body: &NotificationSettings,
    cameras: &[CameraKinds],
    at: DateTime<Utc>,
) -> Result<NotificationSettings, String> {
    validate(body)?;
    let mut now = stored_cameras(stored, cameras);
    if let Some(named) = &body.cameras {
        for c in cameras {
            let Some(want) = named.get(&c.id) else { continue };
            if want
                .snoozed_until
                .is_some_and(|t| t > at + chrono::Duration::minutes(i64::from(MAX_SNOOZE_MINUTES)))
            {
                return Err("a camera can be snoozed for 7 days at most".into());
            }
            let mut a = differences(c, Detection::ALL, |k, m| {
                of(want, m).get(&k).copied().unwrap_or_else(|| default_on(&c.own, k, m))
            });
            a.snoozed_until = want.snoozed_until.filter(|t| *t > at);
            now.insert(c.id.clone(), a);
        }
    } else {
        let said = answer(stored, cameras, at);
        for c in cameras {
            let mut kinds = spoken_for(stored, c);
            kinds.extend(spoken_for(body, c));
            let mut a = differences(c, kinds, |k, m| {
                let (was, is) = (listed_on(&said, &c.id, k, m), listed_on(body, &c.id, k, m));
                if was == is { switch(stored, c, k, Some(m)) } else { is }
            });
            a.snoozed_until = snoozed_until(stored, &c.id, at);
            now.insert(c.id.clone(), a);
        }
    }
    now.retain(|_, a| *a != CameraAlerts::default());
    Ok(NotificationSettings {
        cameras: Some(now),
        quiet_hours: body.quiet_hours.clone(),
        pictures: body.pictures,
        ..NotificationSettings::default()
    })
}

/// What to store when the device snoozes `camera_id` for `minutes` from
/// `at` (0 ends it).
pub fn snooze(
    stored: &NotificationSettings,
    camera_id: &str,
    minutes: u32,
    cameras: &[CameraKinds],
    at: DateTime<Utc>,
) -> Result<NotificationSettings, String> {
    if minutes > MAX_SNOOZE_MINUTES {
        return Err(format!("minutes: 0\u{2013}{MAX_SNOOZE_MINUTES}"));
    }
    let mut now = stored_cameras(stored, cameras);
    now.entry(camera_id.to_string()).or_default().snoozed_until = (minutes > 0).then(|| at + chrono::Duration::minutes(i64::from(minutes)));
    now.retain(|_, a| *a != CameraAlerts::default());
    Ok(NotificationSettings {
        cameras: Some(now),
        quiet_hours: stored.quiet_hours.clone(),
        pictures: stored.pictures,
        ..NotificationSettings::default()
    })
}

/// Why settings can't be saved (`Ok` when they can).
pub fn validate(s: &NotificationSettings) -> Result<(), String> {
    let sizes = [
        ("cameras", s.cameras.as_ref().map_or(0, BTreeMap::len)),
        ("muted cameras", s.muted_cameras.len()),
        ("cameras heard at home", s.home_cameras.len()),
        ("cameras with their own kinds", s.camera_muted_kinds.len()),
    ];
    for (what, n) in sizes {
        if n > MAX_CAMERAS {
            return Err(format!("at most {MAX_CAMERAS} {what}"));
        }
    }
    if let Some(h) = &s.quiet_hours {
        validate_hours(h)?;
    }
    Ok(())
}

// ---------------------------------------------------------------- busy cameras

/// A camera and kind alerts again once it was quiet this long: no event of
/// that camera and kind, alerted or not ([`AlertCooldown`]).
pub const ALERT_QUIET_SECS: i64 = 120;
/// While it keeps going, one reminder this long after its last alert.
pub const ALERT_REMINDER_MINUTES: i64 = 15;

/// Whoever may be alerted (a device, the hub's alert mail) and the kinds it
/// hears of a camera at this moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listener {
    pub id: String,
    pub hears: BTreeSet<Detection>,
}

/// Which events alert whom (pushes, the live update's `notify`, the hub's
/// alert mail): per camera and kind, an event alerts a listener when that
/// camera and kind was quiet for [`ALERT_QUIET_SECS`], or the listener had
/// no alert in this spell, or its last was at least
/// [`ALERT_REMINDER_MINUTES`] ago (ADR 0019, 2026-12-10, 2026-12-13). A
/// doorbell ring and crying always alert and don't count. The events
/// themselves, their pictures and clips are all kept; only the extra alerts
/// are skipped. A doorbell's motion every 9 s all night was ~500 pushes, and
/// the relay's daily limit then refused the rings too.
///
/// Spells see every event, heard or not. Alerts are counted per listener,
/// so what one hears never holds another's. In memory: a restart forgets
/// them. Pure function of the time it's given (rule 8).
#[derive(Debug, Default)]
pub struct AlertCooldown {
    spells: HashMap<(String, Detection), Spell>,
}

#[derive(Debug)]
struct Spell {
    /// When the camera and kind's last event started.
    event_at: DateTime<Utc>,
    /// Each listener's last alert for it in this spell.
    alerts: HashMap<String, DateTime<Utc>>,
}

impl AlertCooldown {
    /// Kinds that always alert and aren't counted: a doorbell ring (the
    /// ring gate holds presses, ADR 0023) and crying (ADR 0117).
    pub fn exempt(kind: Detection) -> bool {
        always(kind)
    }

    /// The events of one moment on `camera_id` (often just one), in the
    /// order they started, and who may hear them: for each listener it
    /// alerts, the index of its event, the most specific kind it hears
    /// ([`lead`]). The other kinds it hears count as alerted with that one
    /// (a "vehicle" a second after the person doesn't alert on its own). A
    /// clock that went back (the hub's time was set) counts as quiet.
    pub fn alerts(&mut self, camera_id: &str, events: &[(Detection, DateTime<Utc>)], listeners: &[Listener]) -> BTreeMap<String, usize> {
        let quiet = chrono::Duration::seconds(ALERT_QUIET_SECS);
        let reminder = chrono::Duration::minutes(ALERT_REMINDER_MINUTES);
        let counted = |k: Detection| !Self::exempt(k);
        if let Some((_, at)) = events.first() {
            // Spells quiet long enough are forgotten (bounded by the
            // cameras with events lately); one that's ahead of this event
            // only when it's its own (the clock went back: another camera's
            // moment may just have closed first).
            self.spells.retain(|(cam, kind), s| {
                if *at < s.event_at {
                    cam != camera_id || !events.iter().any(|(k, _)| k == kind)
                } else {
                    (*at - s.event_at) < quiet
                }
            });
        }
        for (kind, at) in events.iter().filter(|(k, _)| counted(*k)) {
            let spell = self.spells.entry((camera_id.to_string(), *kind)).or_insert_with(|| Spell {
                event_at: *at,
                alerts: HashMap::new(),
            });
            spell.event_at = *at;
        }
        let mut told = BTreeMap::new();
        for l in listeners {
            let Some(i) = lead(events.iter().map(|(k, _)| *k), |k| l.hears.contains(&k)) else {
                continue;
            };
            let (kind, at) = events[i];
            if !counted(kind) {
                told.insert(l.id.clone(), i);
                continue;
            }
            let last = self
                .spells
                .get(&(camera_id.to_string(), kind))
                .and_then(|s| s.alerts.get(&l.id).copied())
                .filter(|last| at >= *last && (at - *last) < reminder);
            if last.is_none() {
                told.insert(l.id.clone(), i);
            }
            for (k, _) in events.iter().filter(|(k, _)| counted(*k) && l.hears.contains(k)) {
                if let Some(s) = self.spells.get_mut(&(camera_id.to_string(), *k)) {
                    match last {
                        None => {
                            s.alerts.insert(l.id.clone(), at);
                        }
                        Some(last) => {
                            s.alerts.entry(l.id.clone()).or_insert(last);
                        }
                    }
                }
            }
        }
        told
    }
}

/// Events on one camera that start within this of each other are one
/// moment, with one alert a device (ADR 0019, 2026-12-10): a doorbell says
/// person, vehicle and motion within half a second.
pub const MOMENT_MS: u64 = 1500;

/// How specific a kind is in a moment (the most specific one a device has
/// on alerts it); `None`: never held or merged (a doorbell ring, crying, a
/// loud sound).
pub fn moment_rank(kind: Detection) -> Option<u8> {
    match kind {
        Detection::Person => Some(3),
        Detection::Vehicle => Some(2),
        Detection::Pet => Some(1),
        Detection::Motion => Some(0),
        Detection::Visitor | Detection::Cry | Detection::Sound => None,
    }
}

/// Which of a moment's `kinds` leads, of those `on`: the most specific, the
/// first of equals ([`moment_rank`]).
pub fn lead(kinds: impl IntoIterator<Item = Detection>, on: impl Fn(Detection) -> bool) -> Option<usize> {
    let mut best: Option<(usize, u8)> = None;
    for (i, kind) in kinds.into_iter().enumerate().filter(|(_, k)| on(*k)) {
        let rank = moment_rank(kind).unwrap_or(0);
        if best.is_none_or(|(_, b)| rank > b) {
            best = Some((i, rank));
        }
    }
    best.map(|(i, _)| i)
}

/// The moments open on each camera: its first event opens one, the caller
/// closes it [`MOMENT_MS`] later, and what started on that camera in
/// between joins it. `T` is what the caller needs to alert with.
#[derive(Debug)]
pub struct Moments<T> {
    open: HashMap<String, Vec<T>>,
}

impl<T> Default for Moments<T> {
    fn default() -> Self {
        Self { open: HashMap::new() }
    }
}

impl<T> Moments<T> {
    /// Adds an event to `camera_id`'s open moment, or opens one: true when
    /// it opened one (the caller closes it after the window).
    pub fn join(&mut self, camera_id: &str, event: T) -> bool {
        match self.open.get_mut(camera_id) {
            Some(events) => {
                events.push(event);
                false
            }
            None => {
                self.open.insert(camera_id.to_string(), vec![event]);
                true
            }
        }
    }

    /// Closes `camera_id`'s moment: its events in the order they joined.
    pub fn close(&mut self, camera_id: &str) -> Vec<T> {
        self.open.remove(camera_id).unwrap_or_default()
    }
}

// ------------------------------------------------------------ what AI describes

/// A first kind (a ring, a person, a pet, crying) is described again after
/// this long ([`Scenes`]).
pub const FIRST_KIND_GAP_SECS: i64 = 30;
/// Events that share a description's caption, beside its own (the cloud's
/// `also`).
pub const MAX_ALSO: usize = 4;

/// How telling a kind is in a moment, lowest first: what Cloud AI describes
/// it by (ADR 0123). Not [`moment_rank`]: an alert prefers a car to a pet.
fn telling(kind: Detection) -> u8 {
    match kind {
        Detection::Visitor => 0,
        Detection::Person => 1,
        Detection::Pet => 2,
        Detection::Cry => 3,
        Detection::Vehicle => 4,
        Detection::Motion => 5,
        Detection::Sound => 6,
    }
}

/// Kinds a street, the wind or a noisy room raises all day; the rest are
/// *first kinds*. The cloud's `busy_kind` says the same.
pub fn busy_kind(kind: Detection) -> bool {
    matches!(kind, Detection::Vehicle | Detection::Motion | Detection::Sound)
}

/// One description to ask for: indexes into the moment's events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scene {
    /// The event described: the moment's most telling one.
    pub lead: usize,
    /// Those that share its caption ([`MAX_ALSO`] at most).
    pub also: Vec<usize>,
    /// The camera's events by kind that no description covered since the
    /// last one.
    pub skipped: BTreeMap<Detection, u32>,
}

/// Which moments Cloud AI describes, a camera at a time (ADR 0123): scenes,
/// not events. A doorbell facing a street can raise over a thousand events a
/// day; this describes about a tenth of them, with every person, pet and ring.
///
/// - A moment with a *first kind* is described, unless that kind was within
///   [`FIRST_KIND_GAP_SECS`].
/// - A moment with only *busy kinds* is described when the camera had no
///   such moment for [`ALERT_QUIET_SECS`], or its last description is
///   [`ALERT_REMINDER_MINUTES`] old.
/// - What the owner left out for the camera ([`AiDescribe`]) never starts a
///   description nor keeps a busy spell going; in a moment described for
///   something else it shares the caption.
///
/// In memory: a restart forgets it. Pure function of the time it's given
/// (rule 8); a clock that went back counts as long ago.
#[derive(Debug, Default)]
pub struct Scenes {
    cameras: HashMap<String, CameraScenes>,
}

#[derive(Debug, Default)]
struct CameraScenes {
    /// When the last moment of busy kinds was.
    busy_at: Option<DateTime<Utc>>,
    described_at: Option<DateTime<Utc>>,
    /// Each first kind's last description.
    first_at: BTreeMap<Detection, DateTime<Utc>>,
    skipped: BTreeMap<Detection, u32>,
}

impl Scenes {
    /// The events of one moment on `camera_id`: what to describe, if
    /// anything. Every event of the camera comes here once.
    pub fn moment(&mut self, camera_id: &str, events: &[(Detection, DateTime<Utc>)], describe: AiDescribe) -> Option<Scene> {
        let at = events.first()?.1;
        let cam = self.cameras.entry(camera_id.to_string()).or_default();
        let past = |last: Option<DateTime<Utc>>, secs: i64| last.is_none_or(|t| at < t || (at - t).num_milliseconds() >= secs * 1000);
        let most_telling = |of: &dyn Fn(Detection) -> bool| {
            let wanted = events.iter().enumerate().filter(|(_, (k, _))| describe.wants(*k) && of(*k));
            wanted.min_by_key(|(_, (k, _))| telling(*k)).map(|(i, _)| i)
        };
        let has_first = most_telling(&|k| !busy_kind(k)).is_some();
        let lead = if has_first {
            most_telling(&|k| !busy_kind(k) && past(cam.first_at.get(&k).copied(), FIRST_KIND_GAP_SECS))
        } else {
            most_telling(&busy_kind).filter(|_| {
                let calm = past(cam.busy_at, ALERT_QUIET_SECS);
                cam.busy_at = Some(at);
                calm || past(cam.described_at, ALERT_REMINDER_MINUTES * 60)
            })
        };
        let Some(lead) = lead else {
            for (kind, _) in events {
                count(&mut cam.skipped, *kind, 1);
            }
            return None;
        };
        cam.described_at = Some(at);
        for (kind, _) in events.iter().filter(|(k, _)| !busy_kind(*k)) {
            cam.first_at.insert(*kind, at);
        }
        let mut skipped = std::mem::take(&mut cam.skipped);
        let mut also: Vec<usize> = (0..events.len()).filter(|i| *i != lead).collect();
        for i in also.split_off(also.len().min(MAX_ALSO)) {
            count(&mut skipped, events[i].0, 1);
        }
        Some(Scene { lead, also, skipped })
    }

    /// The description never got to the cloud: its events count as skipped
    /// in the next one, which needn't wait for a spell.
    pub fn undelivered(&mut self, camera_id: &str, kinds: impl IntoIterator<Item = Detection>, skipped: &BTreeMap<Detection, u32>) {
        let cam = self.cameras.entry(camera_id.to_string()).or_default();
        cam.described_at = None;
        cam.first_at.clear();
        for (kind, n) in kinds.into_iter().map(|k| (k, 1)).chain(skipped.iter().map(|(k, n)| (*k, *n))) {
            count(&mut cam.skipped, kind, n);
        }
    }

    /// Cloud AI is off for the camera: nothing to count.
    pub fn forget(&mut self, camera_id: &str) {
        self.cameras.remove(camera_id);
    }
}

fn count(counts: &mut BTreeMap<Detection, u32>, kind: Detection, n: u32) {
    let c = counts.entry(kind).or_default();
    *c = c.saturating_add(n);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::QuietHours;
    use crate::api::Weekday::*;
    use Detection::*;
    use ModeKind::{Away, Home};

    fn utc(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn noon() -> DateTime<Utc> {
        utc("2026-12-13T12:00:00Z")
    }

    /// The contract's three cameras: a doorbell, a smart camera, and one
    /// that only says motion.
    fn door() -> CameraKinds {
        CameraKinds::new("0192a8f0-0000-7000-8000-0000000000c1", [Motion, Person, Vehicle, Pet, Visitor])
    }
    fn drive() -> CameraKinds {
        CameraKinds::new("0192a8f0-0000-7000-8000-0000000000c2", [Motion, Person, Vehicle, Pet])
    }
    fn yard() -> CameraKinds {
        CameraKinds::new("0192a8f0-0000-7000-8000-0000000000c3", [Motion])
    }
    fn three() -> Vec<CameraKinds> {
        vec![door(), drive(), yard()]
    }

    fn fixture(name: &str) -> NotificationSettings {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../contracts/fixtures/hub")
            .join(name);
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    /// The kinds on for `c` in a mode.
    fn on(s: &NotificationSettings, c: &CameraKinds, mode: ModeKind) -> Vec<Detection> {
        c.all().into_iter().filter(|k| switch(s, c, *k, Some(mode))).collect()
    }

    fn nights(tz: &str) -> NotificationSettings {
        NotificationSettings {
            quiet_hours: Some(QuietHours {
                days: vec![Mon, Tue, Wed, Thu, Fri, Sat, Sun],
                start: "22:00".into(),
                end: "07:00".into(),
                time_zone: tz.into(),
            }),
            ..Default::default()
        }
    }

    // ---- defaults and switches

    #[test]
    fn the_defaults_of_a_doorbell_a_smart_camera_and_a_plain_one() {
        let s = NotificationSettings::default();
        assert_eq!(on(&s, &door(), Home), vec![Person, Visitor]);
        assert_eq!(on(&s, &door(), Away), vec![Person, Pet, Visitor]);
        assert_eq!(on(&s, &drive(), Home), vec![]);
        assert_eq!(on(&s, &drive(), Away), vec![Person, Vehicle, Pet]);
        assert_eq!(on(&s, &yard(), Home), vec![]);
        assert_eq!(on(&s, &yard(), Away), vec![Motion]);
        // No mode known is Home; crying in both, a loud sound like motion.
        assert!(switch(&s, &door(), Person, None) && !switch(&s, &drive(), Person, None));
        let nursery = CameraKinds::new("n", [Motion, Sound, Cry]);
        assert_eq!(on(&s, &nursery, Home), vec![Cry]);
        assert_eq!(on(&s, &nursery, Away), vec![Motion, Cry, Sound]);
        // What the hub's AI adds is offered, and the camera's motion still
        // alerts: the hub may miss what the camera saw.
        let mut watched = yard();
        watched.by_hub = [Person, Vehicle, Pet].into();
        assert_eq!(on(&s, &watched, Away), vec![Motion, Person, Vehicle, Pet]);
        assert_eq!(on(&s, &watched, Home), vec![]);
    }

    #[test]
    fn the_answer_has_every_camera_and_kind_as_the_fixtures_show() {
        let cams = three();
        assert_eq!(
            answer(&NotificationSettings::default(), &cams, noon()),
            fixture("notification_settings_alerts_default.json")
        );
        let full = fixture("notification_settings_alerts.json");
        let stored = replace(&NotificationSettings::default(), &full, &cams, noon()).unwrap();
        assert_eq!(answer(&stored, &cams, noon()), full, "what was put comes back");
        // Only what differs from the defaults is stored.
        let kept = &stored.cameras.as_ref().unwrap()[&door().id];
        assert_eq!((&kept.home, &kept.away), (&[(Vehicle, true)].into(), &BTreeMap::new()));
        assert!(stored.muted_cameras.is_empty() && stored.home_cameras.is_empty() && stored.camera_muted_kinds.is_empty());
        // Put again as the defaults: nothing left to store.
        let default = fixture("notification_settings_alerts_default.json");
        let back = replace(&stored, &default, &cams, noon()).unwrap();
        assert_eq!(back.cameras, Some(BTreeMap::new()));
    }

    #[test]
    fn a_put_replaces_the_cameras_it_names_and_drops_unseen_ones() {
        let cams = three();
        let put = |stored: &NotificationSettings, cameras: serde_json::Value| {
            let body = serde_json::from_value(serde_json::json!({ "cameras": cameras })).unwrap();
            replace(stored, &body, &cams, noon()).unwrap()
        };
        let a = put(
            &NotificationSettings::default(),
            serde_json::json!({ yard().id: { "home": { "motion": true }, "away": { "motion": false } } }),
        );
        assert_eq!((on(&a, &yard(), Home), on(&a, &yard(), Away)), (vec![Motion], vec![]));
        // Another camera: the yard keeps its own; a stranger is dropped.
        let b = put(
            &a,
            serde_json::json!({ drive().id: { "home": { "person": true } }, "nope": { "home": { "person": true } } }),
        );
        assert_eq!(on(&b, &yard(), Home), vec![Motion]);
        assert_eq!(on(&b, &drive(), Home), vec![Person]);
        assert_eq!(
            on(&b, &drive(), Away),
            vec![Person, Vehicle, Pet],
            "kinds left out follow the default"
        );
        assert_eq!(b.cameras.as_ref().unwrap().len(), 2);
        // Named with nothing: back to its defaults.
        assert_eq!(on(&put(&b, serde_json::json!({ yard().id: {} })), &yard(), Home), vec![]);
    }

    #[test]
    fn a_kind_gained_later_follows_its_default() {
        let body: NotificationSettings =
            serde_json::from_value(serde_json::json!({ "cameras": { yard().id: { "home": { "motion": true } } } })).unwrap();
        let s = replace(&NotificationSettings::default(), &body, &three(), noon()).unwrap();
        let mut gained = yard();
        gained.own.extend([Person, Visitor]);
        assert_eq!(on(&s, &gained, Home), vec![Motion, Person, Visitor]);
        assert_eq!(on(&s, &gained, Away), vec![Person, Visitor]);
    }

    // ---- snoozes

    #[test]
    fn a_snooze_holds_everything_but_rings_until_it_ends() {
        let cams = three();
        let s = snooze(&NotificationSettings::default(), &door().id, 60, &cams, noon()).unwrap();
        let at = |m: i64| noon() + chrono::Duration::minutes(m);
        assert!(!hears(&s, &door(), Person, Some(Away), at(0)));
        assert!(!hears(&s, &door(), Person, Some(Home), at(59)));
        assert!(hears(&s, &door(), Person, Some(Home), at(60)), "over at the hour");
        assert_eq!(ring(&s, &door(), Some(Home), at(1)), Some(Ring::Loud), "rings always come");
        assert!(hears(&s, &drive(), Person, Some(Away), at(1)), "only that camera");
        // Crying is held: only rings come through.
        assert!(!hears(&s, &door(), Cry, Some(Home), at(1)));
        // The answer says it while it lasts.
        let until = |s: &NotificationSettings, m: i64| answer(s, &cams, at(m)).cameras.unwrap()[&door().id].snoozed_until;
        assert_eq!(until(&s, 59), Some(at(60)));
        assert_eq!(until(&s, 60), None);
        // Ended early, and nothing is left behind.
        let ended = snooze(&s, &door().id, 0, &cams, at(5)).unwrap();
        assert!(hears(&ended, &door(), Person, Some(Home), at(5)));
        assert_eq!(ended.cameras, Some(BTreeMap::new()));
        // 7 days at most, here and in a PUT.
        assert!(snooze(&s, &door().id, MAX_SNOOZE_MINUTES, &cams, noon()).is_ok());
        assert!(snooze(&s, &door().id, MAX_SNOOZE_MINUTES + 1, &cams, noon()).is_err());
        let put = |t: DateTime<Utc>| {
            let body = NotificationSettings {
                cameras: Some(
                    [(
                        door().id,
                        CameraAlerts {
                            snoozed_until: Some(t),
                            ..Default::default()
                        },
                    )]
                    .into(),
                ),
                ..Default::default()
            };
            replace(&s, &body, &cams, noon())
        };
        assert!(put(at(7 * 24 * 60)).is_ok());
        assert!(put(at(7 * 24 * 60 + 1)).is_err());
        assert_eq!(put(at(-1)).unwrap().cameras, Some(BTreeMap::new()), "already over");
    }

    #[test]
    fn a_snooze_keeps_the_switches_whoever_saved_them() {
        let cams = three();
        let lists = NotificationSettings {
            muted_kinds: vec![Pet],
            home_cameras: vec![drive().id],
            ..Default::default()
        };
        let s = snooze(&lists, &drive().id, 30, &cams, noon()).unwrap();
        for c in &cams {
            for mode in [Home, Away] {
                assert_eq!(on(&s, c, mode), on(&lists, c, mode), "{} {mode:?}", c.id);
            }
        }
        // A PUT from an older app leaves the snooze.
        let older = replace(&s, &lists, &cams, noon()).unwrap();
        assert!(paused(&older, &drive().id, noon()));
    }

    // ---- the older lists

    #[test]
    fn stored_lists_keep_their_meaning() {
        let s = NotificationSettings {
            muted_kinds: vec![Pet],
            muted_cameras: vec![yard().id],
            home_cameras: vec![drive().id],
            camera_muted_kinds: [(drive().id, vec![Motion])].into(),
            ..Default::default()
        };
        // Away only, with the rings: no new default for a person at home.
        assert_eq!(on(&s, &door(), Home), vec![Visitor]);
        assert_eq!(on(&s, &door(), Away), vec![Motion, Person, Vehicle, Visitor]);
        assert_eq!(on(&s, &drive(), Home), vec![Person, Vehicle]);
        assert_eq!(on(&s, &drive(), Away), vec![Person, Vehicle]);
        assert_eq!((on(&s, &yard(), Home), on(&s, &yard(), Away)), (vec![], vec![]));
        // The answer says them back, and saving it changes nothing.
        let cams = three();
        let said = answer(&s, &cams, noon());
        assert_eq!(said.muted_kinds, vec![Pet]);
        assert_eq!(said.muted_cameras, vec![yard().id]);
        assert_eq!(said.home_cameras, vec![drive().id]);
        assert_eq!(said.camera_muted_kinds, [(drive().id, vec![Motion])].into());
        let saved = replace(&s, &said, &cams, noon()).unwrap();
        for c in &cams {
            for mode in [Home, Away] {
                assert_eq!(on(&saved, c, mode), on(&s, c, mode));
            }
        }
        // Only quiet hours saved: it never chose what alerts, so the defaults.
        assert_eq!(on(&nights("UTC"), &door(), Home), vec![Person, Visitor]);
    }

    #[test]
    fn an_older_apps_put_changes_only_what_it_says_differently() {
        let cams = three();
        let d = NotificationSettings::default();
        let mut lists = answer(&d, &cams, noon());
        lists.cameras = None;
        // Its quiet hours only: every switch stays a default.
        lists.quiet_hours = nights("UTC").quiet_hours;
        let s = replace(&d, &lists, &cams, noon()).unwrap();
        assert_eq!(s.cameras, Some(BTreeMap::new()));
        assert_eq!(s.quiet_hours, lists.quiet_hours);
        // The drive muted, pets off everywhere, the yard heard at Home too.
        lists.muted_cameras = vec![drive().id];
        lists.muted_kinds = vec![Pet];
        lists.home_cameras.push(yard().id);
        let s = replace(&s, &lists, &cams, noon()).unwrap();
        assert_eq!(on(&s, &door(), Home), vec![Person, Visitor]);
        assert_eq!(on(&s, &door(), Away), vec![Person, Visitor]);
        assert_eq!((on(&s, &drive(), Home), on(&s, &drive(), Away)), (vec![], vec![]));
        assert_eq!((on(&s, &yard(), Home), on(&s, &yard(), Away)), (vec![Motion], vec![Motion]));
        // A kind muted everywhere stays muted on a camera that gains it.
        let mut gained = yard();
        gained.own.insert(Pet);
        assert!(!switch(&s, &gained, Pet, Some(Away)));
        // Built from nothing (no read first): the lists' own meaning.
        let bare = NotificationSettings {
            muted_kinds: vec![Motion],
            ..Default::default()
        };
        let s = replace(&d, &bare, &cams, noon()).unwrap();
        assert_eq!(on(&s, &door(), Home), vec![Visitor]);
        assert_eq!(on(&s, &door(), Away), vec![Person, Vehicle, Pet, Visitor]);
        assert_eq!(on(&s, &yard(), Away), vec![]);
    }

    #[test]
    fn a_kind_off_in_both_modes_by_choice_is_turned_off() {
        let d = NotificationSettings::default();
        // Off by default isn't a choice: an automation may still alert.
        assert!(!turned_off(&d, &door(), Vehicle));
        let put = |json: serde_json::Value| {
            let body = serde_json::from_value(json).unwrap();
            replace(&d, &body, &three(), noon()).unwrap()
        };
        let s = put(serde_json::json!({ "cameras": { drive().id: { "away": { "vehicle": false } } } }));
        assert!(turned_off(&s, &drive(), Vehicle) && !turned_off(&s, &drive(), Person));
        let s = put(serde_json::json!({ "cameras": { drive().id: { "home": { "vehicle": true }, "away": { "vehicle": false } } } }));
        assert!(!turned_off(&s, &drive(), Vehicle), "on at Home");
        let lists = NotificationSettings {
            muted_kinds: vec![Vehicle],
            ..Default::default()
        };
        assert!(turned_off(&lists, &drive(), Vehicle) && !turned_off(&lists, &drive(), Person));
    }

    #[test]
    fn a_cloud_target_gets_the_kinds_off_in_away() {
        let d = NotificationSettings::default();
        assert_eq!(away_muted(&d, &door()), Some(vec![Motion, Vehicle]));
        assert_eq!(away_muted(&d, &yard()), Some(vec![]));
        let off: NotificationSettings = serde_json::from_value(
            serde_json::json!({ "cameras": { yard().id: { "home": { "motion": true }, "away": { "motion": false } } } }),
        )
        .unwrap();
        assert_eq!(away_muted(&off, &yard()), None, "nothing on in Away");
        // The cloud reads them back with its own check.
        let target = NotificationSettings {
            muted_kinds: vec![Motion, Vehicle],
            ..Default::default()
        };
        assert!(allows(&target, "c", Person, noon()) && !allows(&target, "c", Vehicle, noon()));
        assert!(allows(&d, "c", Motion, noon()), "no kinds: everything passes");
    }

    // ---- quiet hours

    fn heard(s: &NotificationSettings, at: &str) -> bool {
        let h = hears(s, &drive(), Person, Some(Away), utc(at));
        assert_eq!(allows(s, "c", Person, utc(at)), h, "the cloud agrees");
        h
    }

    #[test]
    fn quiet_hours_run_past_midnight_in_the_devices_time_zone() {
        // 22:00–07:00 in New York (UTC-4 in October).
        let s = nights("America/New_York");
        assert!(heard(&s, "2026-10-12T01:59:00Z"), "21:59");
        assert!(!heard(&s, "2026-10-12T02:00:00Z"), "22:00");
        assert!(!heard(&s, "2026-10-12T04:00:00Z"), "midnight");
        assert!(!heard(&s, "2026-10-12T10:59:00Z"), "06:59");
        assert!(heard(&s, "2026-10-12T11:00:00Z"), "07:00");
    }

    #[test]
    fn a_night_belongs_to_the_day_it_starts() {
        // Weeknights only: Friday 22:00 to Saturday 07:00 is quiet, Saturday
        // night isn't.
        let mut s = nights("UTC");
        s.quiet_hours.as_mut().unwrap().days = vec![Mon, Tue, Wed, Thu, Fri];
        assert!(!heard(&s, "2026-10-17T03:00:00Z"), "Fri night, Sat 03:00");
        assert!(heard(&s, "2026-10-17T23:00:00Z"), "Sat 23:00");
        assert!(heard(&s, "2026-10-18T03:00:00Z"), "Sat night, Sun 03:00");
        assert!(heard(&s, "2026-10-18T23:00:00Z"), "Sun 23:00: Sunday isn't listed");
        assert!(!heard(&s, "2026-10-19T23:00:00Z"), "Mon 23:00");
    }

    #[test]
    fn quiet_hours_keep_local_time_across_dst() {
        // Paris leaves summer time on 2026-10-25 (03:00 CEST → 02:00 CET).
        let s = nights("Europe/Paris");
        // The night before: 07:00 CEST is 05:00 UTC.
        assert!(!heard(&s, "2026-10-24T04:59:00Z"));
        assert!(heard(&s, "2026-10-24T05:00:00Z"));
        // The changeover night: 22:00 CEST is 20:00 UTC, 07:00 CET is 06:00 UTC.
        assert!(!heard(&s, "2026-10-24T20:00:00Z"));
        assert!(!heard(&s, "2026-10-25T05:59:00Z"));
        assert!(heard(&s, "2026-10-25T06:00:00Z"));
        // Spring forward, 2026-03-29 (02:00 CET → 03:00 CEST): 07:00 CEST is 05:00 UTC.
        assert!(!heard(&s, "2026-03-29T04:59:00Z"));
        assert!(heard(&s, "2026-03-29T05:00:00Z"));
    }

    #[test]
    fn rings_follow_their_switch_and_go_quiet_in_quiet_hours() {
        let at = utc("2026-10-12T03:00:00Z"); // 23:00 in New York
        let home = Some(Home);
        assert_eq!(ring(&NotificationSettings::default(), &door(), home, at), Some(Ring::Loud));
        // Quiet hours: listed without a sound, not dropped.
        let s = nights("America/New_York");
        assert_eq!(ring(&s, &door(), home, at), Some(Ring::Quiet));
        assert_eq!(ring(&s, &door(), home, utc("2026-10-12T15:00:00Z")), Some(Ring::Loud), "11:00");
        // Midnight and DST: the same hours as other alerts.
        assert_eq!(ring(&s, &door(), home, utc("2026-10-12T04:00:00Z")), Some(Ring::Quiet), "midnight");
        let paris = nights("Europe/Paris");
        assert_eq!(
            ring(&paris, &door(), home, utc("2026-10-25T05:59:00Z")),
            Some(Ring::Quiet),
            "06:59 CET"
        );
        assert_eq!(
            ring(&paris, &door(), home, utc("2026-10-25T06:00:00Z")),
            Some(Ring::Loud),
            "07:00 CET"
        );
        // Snoozed in quiet hours: still a quiet ring.
        let both = snooze(&s, &door().id, 60, &three(), at).unwrap();
        assert_eq!(ring(&both, &door(), home, at), Some(Ring::Quiet));
        // A switch like the others: off at Home, on in Away.
        let body = serde_json::from_value(serde_json::json!({ "cameras": { door().id: { "home": { "visitor": false } } } })).unwrap();
        let s = replace(&s, &body, &three(), at).unwrap();
        assert_eq!(ring(&s, &door(), home, at), None);
        assert_eq!(ring(&s, &door(), Some(Away), at), Some(Ring::Loud), "that PUT left quiet hours out");
        // The older mutes drop rings in any mode.
        for muted in [
            NotificationSettings {
                muted_kinds: vec![Visitor],
                ..Default::default()
            },
            NotificationSettings {
                muted_cameras: vec![door().id],
                ..Default::default()
            },
        ] {
            assert_eq!(ring(&muted, &door(), home, at), None);
            assert_eq!(ring(&muted, &door(), Some(Away), at), None);
        }
    }

    #[test]
    fn what_cant_be_saved() {
        assert_eq!(validate(&nights("America/New_York")), Ok(()));
        assert!(validate(&nights("Mars/Olympus")).unwrap_err().contains("time zone"));
        let mut same = nights("UTC");
        same.quiet_hours.as_mut().unwrap().end = "22:00".into();
        assert!(validate(&same).is_err());
        let ids = || (0..=MAX_CAMERAS).map(|i| i.to_string());
        let d = NotificationSettings::default;
        for many in [
            NotificationSettings {
                muted_cameras: ids().collect(),
                ..d()
            },
            NotificationSettings {
                home_cameras: ids().collect(),
                ..d()
            },
            NotificationSettings {
                camera_muted_kinds: ids().map(|i| (i, vec![Pet])).collect(),
                ..d()
            },
            NotificationSettings {
                cameras: Some(ids().map(|i| (i, CameraAlerts::default())).collect()),
                ..d()
            },
        ] {
            assert!(validate(&many).is_err());
        }
        // Unreadable hours never silence anything.
        let mut bad = nights("UTC");
        bad.quiet_hours.as_mut().unwrap().start = "late".into();
        assert!(heard(&bad, "2026-10-12T23:00:00Z"));
    }

    // ---- busy cameras

    fn who(id: &str, hears: &[Detection]) -> Listener {
        Listener {
            id: id.into(),
            hears: hears.iter().copied().collect(),
        }
    }

    /// The index each listener is alerted with, as (id, index).
    fn told(c: &mut AlertCooldown, cam: &str, events: &[(Detection, DateTime<Utc>)], l: &[Listener]) -> Vec<(String, usize)> {
        c.alerts(cam, events, l).into_iter().collect()
    }

    #[test]
    fn a_busy_camera_alerts_once_then_after_quiet_or_a_reminder() {
        let t0 = utc("2026-12-10T06:00:00Z");
        let at = |s: i64| t0 + chrono::Duration::seconds(s);
        let mut c = AlertCooldown::default();
        let me = [who("me", &Detection::ALL)];
        let mut ask = |cam: &str, kind: Detection, s: i64| !c.alerts(cam, &[(kind, at(s))], &me).is_empty();
        // The doorbell's motion every 9 s: the first alerts, the rest wait.
        assert!(ask("door", Motion, 0));
        for s in (9..900).step_by(9) {
            assert!(!ask("door", Motion, s), "{s}");
        }
        // Still going 15 minutes after its alert: one reminder, then quiet again.
        assert!(ask("door", Motion, 900));
        assert!(!ask("door", Motion, 909));
        // Another camera, and another kind on the same camera, are their own.
        assert!(ask("yard", Motion, 910));
        assert!(ask("door", Person, 911));
        // 119 s after the last event isn't quiet; 120 s is.
        assert!(!ask("door", Motion, 1028));
        assert!(ask("door", Motion, 1148));
        // Rings and crying always alert and don't count.
        for s in [1149, 1150, 1151] {
            assert!(ask("door", Visitor, s));
            assert!(ask("door", Cry, s));
        }
        assert!(!ask("door", Motion, 1160));
    }

    /// The night of 2026-12-10: motion about every 9 s for 8 hours, people
    /// and cars joining now and then, three devices with their own switches.
    /// Each gets one alert a spell and a reminder every 15 minutes a kind.
    #[test]
    fn a_whole_night_of_motion_is_a_few_alerts_a_device() {
        let t0 = utc("2026-12-10T22:00:00Z");
        let mut c = AlertCooldown::default();
        let devices = [
            who("all", &[Motion, Person, Vehicle]),
            who("motion", &[Motion]),
            who("people", &[Person]),
        ];
        let mut n: BTreeMap<String, u32> = BTreeMap::new();
        for i in 0..(8 * 3600 / 9) {
            let at = t0 + chrono::Duration::seconds(i * 9);
            let mut moment = vec![(Motion, at)];
            if i % 5 == 0 {
                moment.push((Vehicle, at + chrono::Duration::milliseconds(300)));
            }
            if i % 11 == 0 {
                moment.push((Person, at + chrono::Duration::milliseconds(700)));
            }
            for (id, _) in c.alerts("door", &moment, &devices) {
                *n.entry(id).or_default() += 1;
            }
        }
        // 32 quarter hours; a device with three kinds on hears at most each
        // kind's reminder, and a moment never counts twice.
        assert!(n["motion"] <= 33, "{n:?}");
        assert!(n["people"] <= 33, "{n:?}");
        assert!(n["all"] <= 3 * 33, "{n:?}");
        assert!(n["all"] >= 32);
    }

    #[test]
    fn one_devices_alerts_never_hold_anothers() {
        let t0 = utc("2026-12-13T12:00:00Z");
        let at = |s: i64| t0 + chrono::Duration::seconds(s);
        let mut c = AlertCooldown::default();
        let all = who("all", &[Motion, Person, Vehicle, Pet]);
        // At first only one device hears the camera (the other is at Home).
        assert_eq!(
            told(&mut c, "door", &[(Person, at(0))], std::slice::from_ref(&all)),
            [("all".into(), 0)]
        );
        // Then the other hears it too, in the middle of the spell: the first
        // event it can hear alerts it, and only it.
        let both = [all, who("late", &[Person])];
        assert_eq!(told(&mut c, "door", &[(Person, at(30))], &both), [("late".into(), 0)]);
        assert!(told(&mut c, "door", &[(Person, at(60))], &both).is_empty());
        // Events nobody hears keep the camera from being quiet, and aren't
        // alerts: whoever hears the next one is alerted.
        assert!(told(&mut c, "yard", &[(Motion, at(0))], &[]).is_empty());
        assert!(told(&mut c, "yard", &[(Motion, at(60))], &[who("me", &[Person])]).is_empty());
        assert_eq!(
            told(&mut c, "yard", &[(Motion, at(100))], &[who("me", &[Motion])]),
            [("me".into(), 0)]
        );
        assert!(told(&mut c, "yard", &[(Motion, at(200))], &[who("me", &[Motion])]).is_empty());
    }

    /// One moment (person, vehicle and motion within 0.4 s): each device is
    /// alerted once, with the most specific kind it has on, and the kinds
    /// folded in don't alert it on their own a second later.
    #[test]
    fn a_moment_alerts_each_device_once_with_the_kind_it_has_on() {
        let t0 = utc("2026-12-10T18:47:56Z");
        let ms = |m: i64| t0 + chrono::Duration::milliseconds(m);
        let mut moments = Moments::default();
        assert!(moments.join("door", (Vehicle, ms(0))));
        assert!(!moments.join("door", (Person, ms(378))));
        assert!(!moments.join("door", (Motion, ms(400))));
        // Another camera has its own moment.
        assert!(moments.join("yard", (Motion, ms(10))));
        let events = moments.close("door");
        assert_eq!(events.len(), 3);
        assert!(moments.close("door").is_empty());
        let devices = [
            who("all", &[Motion, Person, Vehicle]),
            who("cars", &[Motion, Vehicle]),
            who("none", &[Pet]),
            who("plain", &[Motion]),
        ];
        let mut c = AlertCooldown::default();
        assert_eq!(
            told(&mut c, "door", &events, &devices),
            [("all".into(), 1), ("cars".into(), 0), ("plain".into(), 2)]
        );
        // A second later, its own moment: nobody again.
        assert!(told(&mut c, "door", &[(Vehicle, ms(1600)), (Motion, ms(1700))], &devices).is_empty());
        // Someone walks up during the spell: whoever heard only the car's
        // kinds still isn't told of a person they have off.
        assert!(told(&mut c, "door", &[(Person, ms(20_000))], &devices).is_empty());
        // After the quiet, everyone again.
        let later = t0 + chrono::Duration::seconds(ALERT_QUIET_SECS + 21);
        assert_eq!(
            told(&mut c, "door", &[(Vehicle, later)], &devices),
            [("all".into(), 0), ("cars".into(), 0)]
        );
    }

    /// A held lead folds the rest in too: motion seconds after a person who
    /// is still there doesn't alert as motion.
    #[test]
    fn motion_beside_a_person_already_told_stays_folded() {
        let t0 = utc("2026-12-10T12:00:00Z");
        let at = |s: i64| t0 + chrono::Duration::seconds(s);
        let me = [who("me", &[Motion, Person])];
        let mut c = AlertCooldown::default();
        assert_eq!(told(&mut c, "door", &[(Person, at(0))], &me).len(), 1);
        assert!(told(&mut c, "door", &[(Person, at(9)), (Motion, at(9))], &me).is_empty());
        assert!(told(&mut c, "door", &[(Motion, at(18))], &me).is_empty());
    }

    #[test]
    fn the_lead_is_the_most_specific_kind_that_is_on() {
        let all = |_| true;
        assert_eq!(lead([Motion, Vehicle, Person, Pet], all), Some(2));
        assert_eq!(lead([Motion, Pet, Vehicle], all), Some(2));
        assert_eq!(lead([Pet, Motion], all), Some(0));
        assert_eq!(lead([Motion, Motion], all), Some(0));
        assert_eq!(lead([Person, Vehicle, Motion], |k| k != Person), Some(1));
        assert_eq!(lead([Person], |_| false), None);
        assert_eq!(moment_rank(Visitor), None);
        assert_eq!(moment_rank(Cry), None);
    }

    #[test]
    fn a_clock_that_went_back_counts_as_quiet() {
        let me = [who("me", &[Motion])];
        let mut c = AlertCooldown::default();
        let mut ask = |t: &str| !c.alerts("door", &[(Motion, utc(t))], &me).is_empty();
        assert!(ask("2026-12-10T06:00:00Z"));
        assert!(!ask("2026-12-10T06:00:30Z"));
        assert!(ask("2026-12-10T05:00:00Z"));
        // Across midnight it's just time.
        assert!(ask("2026-12-10T23:59:00Z"));
        assert!(!ask("2026-12-11T00:00:30Z"));
        assert!(ask("2026-12-11T00:02:30Z"));
        // Another camera's moment, a little earlier, forgets nothing here.
        assert_eq!(c.alerts("yard", &[(Motion, utc("2026-12-11T00:02:29Z"))], &me).len(), 1);
        assert!(c.alerts("door", &[(Motion, utc("2026-12-11T00:02:31Z"))], &me).is_empty());
    }

    // ---- what AI describes (ADR 0123)

    fn at(secs: i64) -> DateTime<Utc> {
        noon() + chrono::Duration::seconds(secs)
    }

    fn one(s: &mut Scenes, kind: Detection, secs: i64) -> Option<Scene> {
        s.moment("door", &[(kind, at(secs))], AiDescribe::Everything)
    }

    #[test]
    fn first_kinds_are_described_each_time_but_not_twice_in_30_seconds() {
        let mut s = Scenes::default();
        assert!(one(&mut s, Person, 0).is_some());
        assert!(one(&mut s, Person, 29).is_none());
        // Another first kind doesn't wait, nor does another camera.
        assert!(one(&mut s, Pet, 29).is_some());
        assert!(s.moment("yard", &[(Person, at(29))], AiDescribe::Everything).is_some());
        assert!(one(&mut s, Person, 30).is_some());
        assert!(one(&mut s, Visitor, 31).is_some());
        assert!(one(&mut s, Cry, 32).is_some());
        // A clock set back doesn't hold anything.
        assert!(one(&mut s, Person, -3600).is_some());
    }

    #[test]
    fn busy_kinds_wait_for_2_calm_minutes_or_15_since_the_last_description() {
        let mut s = Scenes::default();
        assert!(one(&mut s, Motion, 0).is_some());
        // A spell: each moment within 2 minutes of the last, cars and
        // sounds as much as motion.
        let mut t = 0;
        let mut described = Vec::new();
        while t < 45 * 60 {
            t += 60;
            if one(&mut s, [Motion, Vehicle, Sound][(t / 60 % 3) as usize], t).is_some() {
                described.push(t / 60);
            }
        }
        assert_eq!(described, [15, 30, 45]);
        // Calm: just under 2 minutes isn't.
        assert!(one(&mut s, Vehicle, t + 119).is_none());
        assert!(one(&mut s, Vehicle, t + 119 + 120).is_some());
        // A person described counts as a description, not as a busy moment.
        assert!(one(&mut s, Person, t + 600).is_some());
        assert!(one(&mut s, Motion, t + 601).is_some());
    }

    #[test]
    fn a_moment_is_one_description_by_its_most_telling_event() {
        let mut s = Scenes::default();
        let m = [(Motion, at(0)), (Vehicle, at(0)), (Pet, at(1)), (Person, at(1))];
        let scene = s.moment("door", &m, AiDescribe::Everything).unwrap();
        assert_eq!((scene.lead, scene.also), (3, vec![0, 1, 2]));
        assert!(scene.skipped.is_empty());
        // The person was just described; the pet with them was too.
        assert!(
            s.moment(
                "door",
                &m.map(|(k, t)| (k, t + chrono::Duration::seconds(10))),
                AiDescribe::Everything
            )
            .is_none()
        );
        // A pet before a car.
        let mut s = Scenes::default();
        let scene = s.moment("door", &[(Vehicle, at(0)), (Pet, at(0))], AiDescribe::Everything);
        assert_eq!(scene.unwrap().lead, 1);
        // No more than four share it; the rest are counted.
        let many = vec![(Motion, at(1000)); 7];
        let scene = s.moment("door", &many, AiDescribe::Everything).unwrap();
        assert_eq!((scene.lead, scene.also.len()), (0, MAX_ALSO));
        assert_eq!(scene.skipped, BTreeMap::from([(Motion, 2)]));
        assert!(s.moment("door", &[], AiDescribe::Everything).is_none());
    }

    #[test]
    fn skipped_events_are_counted_once_and_given_back() {
        let mut s = Scenes::default();
        assert!(one(&mut s, Motion, 0).is_some());
        assert!(one(&mut s, Motion, 10).is_none());
        assert!(one(&mut s, Vehicle, 20).is_none());
        assert!(one(&mut s, Motion, 30).is_none());
        let scene = one(&mut s, Person, 40).unwrap();
        assert_eq!(scene.skipped, BTreeMap::from([(Motion, 2), (Vehicle, 1)]));
        // It never got there: the person and the rest wait for the next,
        // which comes at once.
        s.undelivered("door", [Person], &scene.skipped);
        let scene = one(&mut s, Person, 45).unwrap();
        assert_eq!(scene.skipped, BTreeMap::from([(Motion, 2), (Person, 1), (Vehicle, 1)]));
        assert!(one(&mut s, Pet, 46).unwrap().skipped.is_empty());
        // Turned off: nothing is kept.
        assert!(one(&mut s, Motion, 47).is_none());
        assert!(one(&mut s, Motion, 48).is_none());
        s.forget("door");
        assert!(one(&mut s, Person, 100).unwrap().skipped.is_empty());
    }

    #[test]
    fn what_the_owner_left_out_is_counted_and_shares_captions() {
        let mut s = Scenes::default();
        let mut ask = |d, m: &[(Detection, DateTime<Utc>)]| s.moment("door", m, d);
        assert!(ask(AiDescribe::Vehicles, &[(Motion, at(0))]).is_none());
        assert!(ask(AiDescribe::Vehicles, &[(Sound, at(1))]).is_none());
        // Motion all along doesn't make the car part of a spell.
        let scene = ask(AiDescribe::Vehicles, &[(Motion, at(2)), (Vehicle, at(2))]).unwrap();
        assert_eq!((scene.lead, scene.also), (1, vec![0]));
        assert_eq!(scene.skipped, BTreeMap::from([(Motion, 1), (Sound, 1)]));
        assert!(ask(AiDescribe::People, &[(Vehicle, at(3600))]).is_none());
        let scene = ask(AiDescribe::People, &[(Vehicle, at(3700)), (Person, at(3700))]).unwrap();
        assert_eq!((scene.lead, scene.skipped), (1, BTreeMap::from([(Vehicle, 1)])));
        for kind in [Visitor, Person, Pet, Cry] {
            assert!(AiDescribe::ALL.iter().all(|d| d.wants(kind)), "{kind:?}");
        }
    }
}
