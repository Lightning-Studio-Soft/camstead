//! The event stream (`eventManager.cgi?action=attach&codes=[All]&heartbeat=5`,
//! HTTP API §4.9.17): `multipart/x-mixed-replace`, each part one or more
//! `Code=<code>;action=Start|Stop|Pulse;index=<channel>;data={json}` lines,
//! and `Heartbeat` parts every few seconds.
//!
//! The framing ([`Parts`]) follows rroller/dahua's `_pop_complete_multipart_part`
//! (https://github.com/rroller/dahua, MIT License, Copyright (c) 2020 Joakim
//! Sørensen), whose quirks were measured on hardware: a part is complete at
//! its `Content-Length` (no waiting for the next boundary), a length that runs
//! into the next part loses to the boundary, and a part whose headers run
//! straight into its payload is delivered whole. Added here: a part cut at a
//! `Content-Length` that would leave its `data={` JSON unclosed waits for the
//! boundary instead, the boundary may arrive as `-- myboundary` (Scrypted's
//! notes, a fact), and stray `HTTP/1.1 200 OK` blocks between parts are
//! skipped.
//!
//! The mapping ([`kinds`]) to Camstead's detections derives person and
//! vehicle from tripwire and intrusion events' `Object.ObjectType` as
//! rroller/dahua does (`DERIVES_INTO`): many cameras never send
//! `SmartMotionHuman` and say `Human` there instead.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use camstead_core::api::Detection;
use camstead_core::hub_zones::Position;
use serde_json::Value;
use tokio::time::Instant;

/// One event line.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub code: String,
    pub action: Action,
    /// The channel, 0-based (absent on some codes).
    pub index: Option<u8>,
    pub data: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Start,
    Stop,
    Pulse,
    Other(String),
}

impl Action {
    fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "start" => Action::Start,
            "stop" => Action::Stop,
            "pulse" => Action::Pulse,
            other => Action::Other(other.to_string()),
        }
    }
}

/// The events in one part (`Heartbeat` and anything else: none).
pub fn parse_part(text: &str) -> Vec<Event> {
    // Each event starts with `Code=` at the start of a line (or of the part).
    let mut starts: Vec<usize> = Vec::new();
    let mut at = 0;
    while let Some(i) = text[at..].find("Code=") {
        let i = at + i;
        if i == 0 || text[..i].ends_with(['\n', '\r']) || text[..i].ends_with(char::is_whitespace) {
            starts.push(i);
        }
        at = i + 5;
    }
    starts
        .iter()
        .enumerate()
        .filter_map(|(n, &s)| {
            let end = starts.get(n + 1).copied().unwrap_or(text.len());
            parse_event(text[s..end].trim())
        })
        .collect()
}

fn parse_event(line: &str) -> Option<Event> {
    // `data=` comes last and its JSON holds `;` and `=` of its own.
    let (head, data) = match line.find(";data=") {
        Some(i) => (&line[..i], Some(line[i + 6..].trim())),
        None => (line, None),
    };
    let mut code = None;
    let mut action = Action::Other(String::new());
    let mut index = None;
    for pair in head.split(';') {
        let Some((k, v)) = pair.split_once('=') else { continue };
        match k.trim().to_ascii_lowercase().as_str() {
            "code" => code = Some(v.trim().to_string()),
            "action" => action = Action::parse(v),
            "index" => index = v.trim().parse().ok(),
            _ => {}
        }
    }
    Some(Event {
        code: code.filter(|c| !c.is_empty())?,
        action,
        index,
        data: data.and_then(|d| serde_json::from_str(d).ok()),
    })
}

/// A multipart body, cut into parts as the bytes come.
#[derive(Debug)]
pub struct Parts {
    boundary: Vec<u8>,
    buf: Vec<u8>,
}

/// What a part's buffer may grow to without a boundary before it's dropped.
const MAX_BUFFER: usize = 1 << 20;

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if from >= hay.len() || needle.is_empty() {
        return None;
    }
    hay[from..].windows(needle.len()).position(|w| w == needle).map(|i| i + from)
}

/// Whether `data={…}` in a payload is still open (its braces don't balance).
fn json_unclosed(payload: &[u8]) -> bool {
    let Some(at) = find(payload, b"data={", 0) else {
        return false;
    };
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    for &b in &payload[at + 5..] {
        match (in_string, escaped, b) {
            (true, true, _) => escaped = false,
            (true, false, b'\\') => escaped = true,
            (true, false, b'"') => in_string = false,
            (false, _, b'"') => in_string = true,
            (false, _, b'{') => depth += 1,
            (false, _, b'}') => depth -= 1,
            _ => {}
        }
    }
    depth > 0
}

impl Parts {
    /// `content_type`: the answer's (`…; boundary=myboundary`).
    pub fn new(content_type: &str) -> Self {
        let b = content_type
            .split(';')
            .find_map(|p| p.trim().strip_prefix("boundary="))
            .map(|b| b.trim().trim_matches(['"', '\'']))
            .filter(|b| !b.is_empty())
            .unwrap_or("myboundary");
        let b = b.strip_prefix("--").unwrap_or(b);
        Self {
            boundary: format!("--{b}").into_bytes(),
            buf: Vec::new(),
        }
    }

    /// Adds bytes; answers each part they completed (headers included).
    pub fn push(&mut self, chunk: &[u8]) -> Vec<Vec<u8>> {
        self.buf.extend_from_slice(chunk);
        // `-- myboundary` (a space): Amcrest's, per Scrypted's notes.
        let spaced = {
            let mut s = b"-- ".to_vec();
            s.extend_from_slice(&self.boundary[2..]);
            s
        };
        while let Some(i) = find(&self.buf, &spaced, 0) {
            self.buf.drain(i + 2..i + 3);
        }
        let mut out = Vec::new();
        while let Some(part) = self.pop() {
            out.push(part);
        }
        if find(&self.buf, &self.boundary, 0).is_none() && self.buf.len() > MAX_BUFFER {
            let keep = self.buf.len() - 4096;
            self.buf.drain(..keep);
        }
        out
    }

    fn pop(&mut self) -> Option<Vec<u8>> {
        let b = self.boundary.len();
        let start = find(&self.buf, &self.boundary, 0)?;
        if start > 0 {
            // Bytes before a boundary (a stray HTTP block): not a part.
            self.buf.drain(..start);
        }
        let next = find(&self.buf, &self.boundary, b);
        let limit = next.unwrap_or(self.buf.len());
        let (header_end, sep) = match find(&self.buf[..limit], b"\r\n\r\n", b) {
            Some(i) => (i, 4),
            None => match find(&self.buf[..limit], b"\n\n", b) {
                Some(i) => (i, 2),
                None => {
                    // Headers running into the payload: the boundary frames it.
                    let n = next?;
                    return Some(self.buf.drain(..n).collect());
                }
            },
        };
        let payload = header_end + sep;
        let length = String::from_utf8_lossy(&self.buf[b..header_end]).lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim()
                .eq_ignore_ascii_case("content-length")
                .then(|| v.trim().parse::<usize>().ok())?
        });
        if let Some(len) = length {
            let end = payload.checked_add(len)?;
            let next = find(&self.buf, &self.boundary, payload);
            if let Some(n) = next
                && n < end
            {
                // The next part starts first: the length was too long.
                return Some(self.buf.drain(..n).collect());
            }
            if self.buf.len() < end {
                return None;
            }
            // More text after the length than the line break before the
            // next boundary, or `data={` left open: the length was too
            // short (the HTTP API's own example says 38 for a long one).
            // The boundary frames it.
            let tail = &self.buf[end..next.unwrap_or(self.buf.len())];
            if tail.iter().any(|b| !b.is_ascii_whitespace()) || json_unclosed(&self.buf[payload..end]) {
                let n = next?;
                return Some(self.buf.drain(..n).collect());
            }
            let part: Vec<u8> = self.buf.drain(..end).collect();
            if self.buf.starts_with(b"\r\n") {
                self.buf.drain(..2);
            } else if self.buf.starts_with(b"\n") {
                self.buf.drain(..1);
            }
            return Some(part);
        }
        let n = find(&self.buf, &self.boundary, payload)?;
        Some(self.buf.drain(..n).collect())
    }
}

/// A part's text without its boundary and headers.
pub fn payload(part: &[u8]) -> String {
    let text = String::from_utf8_lossy(part);
    match text.find("\r\n\r\n").map(|i| i + 4).or_else(|| text.find("\n\n").map(|i| i + 2)) {
        Some(i) => text[i..].to_string(),
        None => text.to_string(),
    }
}

/// How an event counts for the hub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Counts {
    /// Active from `Start` to its code's `Stop`.
    Held(BTreeSet<Detection>),
    /// Active for a moment ([`crate::Timing::pulse`]).
    Moment(BTreeSet<Detection>),
    /// Ends what its code (or `ends`) started.
    Ends(&'static [&'static str]),
    /// Not a detection (storage, logins, video loss…).
    Nothing,
}

fn one(d: Detection) -> BTreeSet<Detection> {
    BTreeSet::from([d])
}

/// What an object type is (`Object.ObjectType`: `Human`, `Vehicle`, …).
fn object_kind(t: &str) -> Detection {
    match t.trim().to_ascii_lowercase().as_str() {
        "human" | "person" | "people" | "face" => Detection::Person,
        "vehicle" | "motorvehicle" | "car" | "bus" | "truck" => Detection::Vehicle,
        "animal" | "dog" | "cat" | "pet" => Detection::Pet,
        _ => Detection::Motion,
    }
}

/// The kinds an IVS event's objects are; motion when it doesn't say.
fn objects(data: Option<&Value>) -> BTreeSet<Detection> {
    let mut out = BTreeSet::new();
    if let Some(d) = data {
        let mut types: Vec<&str> = Vec::new();
        if let Some(t) = d["Object"]["ObjectType"].as_str() {
            types.push(t);
        }
        for o in d["Objects"].as_array().into_iter().flatten() {
            if let Some(t) = o["ObjectType"].as_str() {
                types.push(t);
            }
        }
        out.extend(types.into_iter().map(object_kind));
    }
    if out.is_empty() {
        out.insert(Detection::Motion);
    }
    out
}

/// The doorbell codes a ring starts and a hang-up ends.
const RING_CODES: &[&str] = &["_DoTalkAction_", "CallNoAnswered", "BackKeyLight"];

/// What an event means for the hub.
pub fn kinds(e: &Event) -> Counts {
    let held_or_moment = |set: BTreeSet<Detection>| match e.action {
        Action::Start => Counts::Held(set),
        Action::Pulse => Counts::Moment(set),
        Action::Stop => Counts::Ends(&[]),
        Action::Other(_) => Counts::Nothing,
    };
    match e.code.as_str() {
        "VideoMotion" => held_or_moment(one(Detection::Motion)),
        "SmartMotionHuman" => held_or_moment(one(Detection::Person)),
        "SmartMotionVehicle" | "Vehicle" => held_or_moment(one(Detection::Vehicle)),
        "CrossLineDetection" | "CrossRegionDetection" => held_or_moment(objects(e.data.as_ref())),
        "FaceDetection" | "FaceRecognition" => held_or_moment(one(Detection::Person)),
        // Amcrest AD110 / AD410: a press is `_DoTalkAction_` with `Invite`
        // (as the action, or `data.Action`); `Hangup` ends it.
        "_DoTalkAction_" => {
            let what = match &e.action {
                Action::Other(a) => a.clone(),
                _ => e
                    .data
                    .as_ref()
                    .and_then(|d| d["Action"].as_str())
                    .unwrap_or("")
                    .to_ascii_lowercase(),
            };
            match what.as_str() {
                "invite" => Counts::Moment(one(Detection::Visitor)),
                "hangup" => Counts::Ends(RING_CODES),
                _ => Counts::Nothing,
            }
        }
        // Dahua VTOs: unanswered call, from the press to its end.
        "CallNoAnswered" => held_or_moment(one(Detection::Visitor)),
        "PassiveHungup" | "HungupPhone" => Counts::Ends(RING_CODES),
        // A VTO's button light: state 1 or 2 is a press (rroller/dahua's
        // README, measured), 5 answered, 8 the door.
        "BackKeyLight" => match e.data.as_ref().and_then(|d| d["State"].as_i64()) {
            Some(1 | 2) => Counts::Moment(one(Detection::Visitor)),
            _ => Counts::Nothing,
        },
        _ => Counts::Nothing,
    }
}

/// The boxes kept per code (a rule's Start each).
const MAX_BOXES: usize = 16;

/// Dahua's IVS boxes are on an 8192 × 8192 grid over the picture.
const BOX_GRID: f64 = 8192.0;

/// Where an IVS event's objects are (ADR 0112): `Object.BoundingBox` and
/// each of `Objects[].BoundingBox`, `[left, top, right, bottom]` on an
/// 8192 grid, with their kinds. Other codes, and objects with no box or a
/// box that isn't one: none.
pub fn boxes(e: &Event) -> Vec<Position> {
    if !matches!(e.code.as_str(), "CrossLineDetection" | "CrossRegionDetection") {
        return Vec::new();
    }
    let Some(d) = e.data.as_ref() else {
        return Vec::new();
    };
    let one = |o: &Value| -> Option<Position> {
        let b = o["BoundingBox"].as_array()?;
        let n: Vec<f64> = b.iter().filter_map(Value::as_f64).collect();
        let [l, t, r, bottom] = n[..] else { return None };
        if r <= l || bottom <= t {
            return None;
        }
        let kind = o["ObjectType"].as_str().map_or(Detection::Motion, object_kind);
        Position::from_fractions(kind, l / BOX_GRID, t / BOX_GRID, r / BOX_GRID, bottom / BOX_GRID).filter(Position::valid)
    };
    std::iter::once(&d["Object"])
        .chain(d["Objects"].as_array().into_iter().flatten())
        .filter_map(one)
        .collect()
}

/// A view blocked or turned (`VideoBlind`): Camstead has no tamper kind;
/// the driver logs it.
pub fn is_tampering(e: &Event) -> bool {
    e.code == "VideoBlind" && e.action == Action::Start
}

/// What's active on one camera, from its events.
#[derive(Debug, Default)]
pub struct Activity {
    held: BTreeMap<String, BTreeSet<Detection>>,
    moments: BTreeMap<Detection, Instant>,
    /// The boxes of what's held, by code (ADR 0112), the latest few.
    held_boxes: BTreeMap<String, Vec<Position>>,
    /// The boxes of moments, until they end.
    moment_boxes: Vec<(Instant, Position)>,
}

impl Activity {
    pub fn apply(&mut self, e: &Event, now: Instant, pulse: Duration) {
        match kinds(e) {
            Counts::Held(set) => {
                self.held.entry(e.code.clone()).or_default().extend(set);
                let held = self.held_boxes.entry(e.code.clone()).or_default();
                held.extend(boxes(e));
                let over = held.len().saturating_sub(MAX_BOXES);
                held.drain(..over);
            }
            Counts::Moment(set) => {
                for d in set {
                    self.moments.insert(d, now + pulse);
                }
                for b in boxes(e) {
                    self.moment_boxes.push((now + pulse, b));
                }
            }
            // Dahua sends one Start per rule and one Stop per code
            // (rroller/dahua): the Stop ends them all.
            Counts::Ends(also) => {
                self.held.remove(&e.code);
                self.held_boxes.remove(&e.code);
                for code in also {
                    self.held.remove(*code);
                    self.held_boxes.remove(*code);
                }
                if !also.is_empty() {
                    self.moments.remove(&Detection::Visitor);
                }
            }
            Counts::Nothing => {}
        }
    }

    pub fn active(&self, now: Instant) -> BTreeSet<Detection> {
        let mut out: BTreeSet<Detection> = self.held.values().flatten().copied().collect();
        out.extend(self.moments.iter().filter(|(_, until)| **until > now).map(|(d, _)| *d));
        out
    }

    /// Forgets moments that ended.
    pub fn expire(&mut self, now: Instant) {
        self.moments.retain(|_, until| *until > now);
        self.moment_boxes.retain(|(until, _)| *until > now);
    }

    /// Where what's active is, as far as the camera said (empty: no boxes).
    pub fn positions(&self, now: Instant) -> Vec<Position> {
        let mut out: Vec<Position> = self.held_boxes.values().flatten().copied().collect();
        out.extend(self.moment_boxes.iter().filter(|(until, _)| *until > now).map(|(_, p)| *p));
        out
    }

    /// When the next moment ends.
    pub fn next_end(&self) -> Option<Instant> {
        self.moments.values().min().copied()
    }
}

/// The event codes a camera says it has (`getExposureEvents`), as the kinds
/// it can detect; motion when it doesn't say.
pub fn detections_of(codes: &[String], doorbell: bool) -> Vec<Detection> {
    let mut out = BTreeSet::new();
    for c in codes {
        match c.as_str() {
            "VideoMotion" => {
                out.insert(Detection::Motion);
            }
            "SmartMotionHuman" | "FaceDetection" | "FaceRecognition" | "CrossLineDetection" | "CrossRegionDetection" => {
                out.insert(Detection::Person);
            }
            "SmartMotionVehicle" => {
                out.insert(Detection::Vehicle);
            }
            "_DoTalkAction_" | "CallNoAnswered" | "BackKeyLight" => {
                out.insert(Detection::Visitor);
            }
            _ => {}
        }
    }
    if doorbell {
        out.insert(Detection::Visitor);
    }
    out.insert(Detection::Motion);
    out.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(body: &str) -> Vec<u8> {
        format!(
            "--myboundary\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n{body}\r\n",
            body.len()
        )
        .into_bytes()
    }

    #[test]
    fn event_lines_with_and_without_data() {
        let e = parse_part("Code=VideoMotion;action=Start;index=0");
        assert_eq!(
            e,
            vec![Event {
                code: "VideoMotion".into(),
                action: Action::Start,
                index: Some(0),
                data: None
            }]
        );
        let ivs = parse_part(
            "Code=CrossRegionDetection;action=Start;index=2;data={\n \"Object\": { \"ObjectType\": \"Human\", \"BoundingBox\": [1,2,3,4] },\n \"Action\": \"Cross;Enter=1\"\n}",
        );
        assert_eq!(ivs.len(), 1);
        assert_eq!(ivs[0].index, Some(2));
        assert_eq!(ivs[0].data.as_ref().unwrap()["Object"]["ObjectType"], "Human");
        assert!(parse_part("Heartbeat").is_empty());
        let two = parse_part("Code=VideoMotion;action=Stop;index=0\r\nCode=VideoMotion;action=Stop;index=1\r\n");
        assert_eq!(two.len(), 2);
        assert_eq!(
            parse_part("Code=_DoTalkAction_;action=Invite;index=0")[0].action,
            Action::Other("invite".into())
        );
    }

    #[test]
    fn parts_complete_at_their_length_or_their_boundary() {
        let mut p = Parts::new("multipart/x-mixed-replace; boundary=myboundary");
        let whole = [part("Code=VideoMotion;action=Start;index=0"), part("Heartbeat")].concat();
        // Byte by byte: a boundary split across chunks still frames it.
        let mut got = Vec::new();
        for b in &whole {
            got.extend(p.push(std::slice::from_ref(b)));
        }
        assert_eq!(got.len(), 2);
        assert_eq!(payload(&got[0]).trim(), "Code=VideoMotion;action=Start;index=0");
        assert_eq!(payload(&got[1]).trim(), "Heartbeat");
    }

    #[test]
    fn quirks_seen_on_cameras_still_frame() {
        let mut p = Parts::new("multipart/x-mixed-replace; boundary=myboundary");
        // A heartbeat whose headers run into its payload (a DH-SD42A212TN-HNI,
        // rroller/dahua #995), then an event: the event arrives whole.
        let mut got = p.push(b"--myboundary\r\nContent-Type: text/plain\r\nContent-Length:9\r\nHeartbeat\r\n");
        got.extend(p.push(&part("Code=CrossLineDetection;action=Pulse;index=0")));
        got.extend(p.push(b"-- myboundary\r\n"));
        let texts: Vec<String> = got.iter().map(|g| payload(g)).collect();
        assert!(
            texts.iter().any(|t| t.contains("Code=CrossLineDetection;action=Pulse;index=0")),
            "{texts:?}"
        );
        // A stray HTTP block between parts, and a Content-Length too short
        // for its JSON (the HTTP API's own example says 38 for a long one).
        let mut q = Parts::new("multipart/x-mixed-replace; boundary=myboundary");
        let face = "Code=FaceDetection;action=Start;index=0;data={\n  \"Faces\": [ { \"Sex\": \"Man\" } ]\n}";
        let mut bytes = b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\n\r\n".to_vec();
        bytes.extend_from_slice(format!("--myboundary\r\nContent-Type: text/plain\r\nContent-Length: 38\r\n\r\n{face}\r\n\r\n").as_bytes());
        bytes.extend_from_slice(&part("Heartbeat"));
        let got = q.push(&bytes);
        let events: Vec<Event> = got.iter().flat_map(|g| parse_part(&payload(g))).collect();
        assert_eq!(events.len(), 1, "{got:?}");
        assert_eq!(events[0].data.as_ref().unwrap()["Faces"][0]["Sex"], "Man");
    }

    #[test]
    fn tripwires_say_who_crossed() {
        let e = |code: &str, action: Action, data: Option<Value>| Event {
            code: code.into(),
            action,
            index: Some(0),
            data,
        };
        let human = serde_json::json!({ "Object": { "ObjectType": "Human" } });
        let car = serde_json::json!({ "Objects": [ { "ObjectType": "Vehicle" }, { "ObjectType": "Unknown" } ] });
        assert_eq!(
            kinds(&e("CrossLineDetection", Action::Start, Some(human))),
            Counts::Held(one(Detection::Person))
        );
        assert_eq!(
            kinds(&e("CrossRegionDetection", Action::Pulse, Some(car))),
            Counts::Moment(BTreeSet::from([Detection::Motion, Detection::Vehicle]))
        );
        assert_eq!(
            kinds(&e("CrossLineDetection", Action::Pulse, None)),
            Counts::Moment(one(Detection::Motion))
        );
        assert_eq!(
            kinds(&e("SmartMotionHuman", Action::Start, None)),
            Counts::Held(one(Detection::Person))
        );
        assert_eq!(kinds(&e("SmartMotionVehicle", Action::Stop, None)), Counts::Ends(&[]));
        assert_eq!(kinds(&e("VideoBlind", Action::Start, None)), Counts::Nothing);
        assert!(is_tampering(&e("VideoBlind", Action::Start, None)));
        assert_eq!(kinds(&e("StorageFailure", Action::Start, None)), Counts::Nothing);
    }

    #[test]
    fn doorbells_ring() {
        let e = |code: &str, action: Action, data: Option<Value>| Event {
            code: code.into(),
            action,
            index: Some(0),
            data,
        };
        let invite = serde_json::json!({ "Action": "Invite" });
        assert_eq!(
            kinds(&e("_DoTalkAction_", Action::Pulse, Some(invite))),
            Counts::Moment(one(Detection::Visitor))
        );
        assert_eq!(
            kinds(&e("_DoTalkAction_", Action::Other("invite".into()), None)),
            Counts::Moment(one(Detection::Visitor))
        );
        assert_eq!(
            kinds(&e("_DoTalkAction_", Action::Other("hangup".into()), None)),
            Counts::Ends(RING_CODES)
        );
        assert_eq!(
            kinds(&e("CallNoAnswered", Action::Start, None)),
            Counts::Held(one(Detection::Visitor))
        );
        let press = serde_json::json!({ "State": 2 });
        let answered = serde_json::json!({ "State": 5 });
        assert_eq!(
            kinds(&e("BackKeyLight", Action::Pulse, Some(press))),
            Counts::Moment(one(Detection::Visitor))
        );
        assert_eq!(kinds(&e("BackKeyLight", Action::Pulse, Some(answered))), Counts::Nothing);
    }

    #[tokio::test(start_paused = true)]
    async fn activity_holds_starts_and_lets_moments_pass() {
        let pulse = Duration::from_secs(5);
        let mut a = Activity::default();
        let ev = |code: &str, action: Action| Event {
            code: code.into(),
            action,
            index: Some(0),
            data: None,
        };
        let t0 = Instant::now();
        a.apply(&ev("VideoMotion", Action::Start), t0, pulse);
        a.apply(&ev("SmartMotionHuman", Action::Start), t0, pulse);
        a.apply(&ev("CrossLineDetection", Action::Pulse), t0, pulse);
        assert_eq!(a.active(t0), BTreeSet::from([Detection::Motion, Detection::Person]));
        a.apply(&ev("VideoMotion", Action::Stop), t0, pulse);
        assert_eq!(
            a.active(t0),
            BTreeSet::from([Detection::Motion, Detection::Person]),
            "the tripwire's moment is motion too"
        );
        assert_eq!(a.next_end(), Some(t0 + pulse));
        let later = t0 + pulse;
        a.expire(later);
        assert_eq!(a.active(later), one(Detection::Person));
        a.apply(&ev("SmartMotionHuman", Action::Stop), later, pulse);
        assert!(a.active(later).is_empty());
        // A ring, then the doorbell hangs up.
        a.apply(&ev("CallNoAnswered", Action::Start), later, pulse);
        assert_eq!(a.active(later), one(Detection::Visitor));
        a.apply(&ev("PassiveHungup", Action::Start), later, pulse);
        assert!(a.active(later).is_empty());
    }

    #[test]
    fn what_a_camera_says_it_detects() {
        let codes: Vec<String> = ["VideoMotion", "CrossLineDetection", "SmartMotionVehicle", "StorageFailure"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            detections_of(&codes, false),
            vec![Detection::Motion, Detection::Person, Detection::Vehicle]
        );
        assert_eq!(detections_of(&[], true), vec![Detection::Motion, Detection::Visitor]);
    }

    #[test]
    fn ivs_boxes_become_positions() {
        let ivs =
            |action: &str, data: &str| parse_part(&format!("Code=CrossRegionDetection;action={action};index=0;data={data}"))[0].clone();
        let start = ivs(
            "Start",
            r#"{ "Object": { "ObjectType": "Human", "BoundingBox": [2048, 2048, 4096, 8192] },
                 "Objects": [ { "ObjectType": "Vehicle", "BoundingBox": [4096, 4096, 8192, 6144] },
                              { "ObjectType": "Human", "BoundingBox": [10, 10, 5, 20] },
                              { "ObjectType": "Human" } ] }"#,
        );
        let b = boxes(&start);
        assert_eq!(b.len(), 2, "a reversed box and a missing one are dropped: {b:?}");
        assert_eq!(
            (b[0].kind, b[0].x, b[0].y, b[0].width, b[0].height),
            (Detection::Person, 2500, 2500, 2500, 7500)
        );
        assert_eq!((b[1].kind, b[1].x, b[1].width), (Detection::Vehicle, 5000, 5000));
        // Motion codes give none.
        assert!(boxes(&parse_part("Code=VideoMotion;action=Start;index=0")[0]).is_empty());

        // Held until the code's Stop.
        let now = Instant::now();
        let pulse = Duration::from_secs(2);
        let mut a = Activity::default();
        a.apply(&start, now, pulse);
        assert_eq!(a.positions(now).len(), 2);
        assert_eq!(a.active(now), BTreeSet::from([Detection::Person, Detection::Vehicle]));
        a.apply(&ivs("Stop", "{}"), now, pulse);
        assert!(a.positions(now).is_empty());
        // A pulse's boxes end with it.
        a.apply(
            &ivs(
                "Pulse",
                r#"{ "Object": { "ObjectType": "Human", "BoundingBox": [0, 0, 100, 100] } }"#,
            ),
            now,
            pulse,
        );
        assert_eq!(a.positions(now).len(), 1);
        assert!(a.positions(now + pulse).is_empty());
        a.expire(now + pulse);
        assert!(a.moment_boxes.is_empty());
    }
}
