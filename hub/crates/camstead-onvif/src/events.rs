//! Events (`ver10/events`) through a pull point: the hub asks the camera
//! for what changed, so nothing has to reach the hub from outside (no
//! notification server, no open port).
//!
//! Each message names a topic and carries `Source` and `Data` items
//! (`SimpleItem` name and value). Brands put what was seen in different
//! places, so a message is read three ways, first match wins (ADR 0051):
//!
//! 1. **Item names** that name a kind: Tapo's `IsPeople`, `IsVehicle`,
//!    `IsPet` (on `TPSmartEvent`, `CellMotionDetector/People`…), `IsMotion`.
//!    `IsNot…` items are never a kind.
//! 2. **Class items**: `ClassTypes`, `ObjectType`, `Class` with values like
//!    `Human Vehicle` (Ajax, i-PRO, Dahua IVS, Axis Object Analytics): each
//!    listed class is on while the message's state is.
//! 3. **Topic words**, the state from the message's boolean (`State`,
//!    `IsMotion`, `IsInside`, `active`…): `…/PeopleDetect` a person,
//!    `…/MotionAlarm`, `FieldDetector`, `LineDetector`, `VMD` motion…
//!    A message with no boolean at all (`LineDetector/Crossed` carries an
//!    `ObjectId`) is a moment: on for [`PULSE`], then off by itself.
//!
//! Topics and item names come from documented examples and from
//! onvif-parsers and Home Assistant's ONVIF integration (both Apache-2.0;
//! `NOTICE`): which topics mean what, not their code.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use camstead_core::api::Detection;
use tokio::time::Instant;

use crate::soap::{self, Client, EVENTS, SoapError};

/// How long a subscription lives unless renewed.
pub const TERMINATION: &str = "PT60S";
/// How long the camera may hold a pull open waiting for news.
pub const PULL_WAIT: Duration = Duration::from_secs(10);
/// The first pull at setup only reads the states the camera starts with.
pub const FIRST_PULL_WAIT: Duration = Duration::from_secs(3);
/// How long a moment (a line crossed, a ring) stays on.
pub const PULSE: Duration = Duration::from_secs(5);
/// Past the wait, how long to give the answer.
const PULL_SLACK: Duration = Duration::from_secs(5);

const PULL_ACTION: &str = "http://www.onvif.org/ver10/events/wsdl/PullPointSubscription/PullMessagesRequest";
const RENEW_ACTION: &str = "http://docs.oasis-open.org/wsn/bw-2/SubscriptionManager/RenewRequest";
const UNSUBSCRIBE_ACTION: &str = "http://docs.oasis-open.org/wsn/bw-2/SubscriptionManager/UnsubscribeRequest";

/// The topic's parts, lower case and without namespace prefixes
/// (`tns1:RuleEngine/tnsaxis:VMD3` → `ruleengine`, `vmd3`).
fn parts(topic: &str) -> Vec<String> {
    topic
        .split('/')
        .map(|p| p.rsplit_once(':').map_or(p, |(_, local)| local).to_ascii_lowercase())
        .filter(|p| !p.is_empty())
        .collect()
}

/// The hub's kind for a topic, by the words its parts start with (none: not
/// a detection). Parts, so `Device/Location` isn't a cat.
pub fn kind_of(topic: &str) -> Option<Detection> {
    let parts = parts(topic);
    let has = |words: &[&str]| parts.iter().any(|p| words.iter().any(|w| p.starts_with(w)));
    if has(&[
        "tamper",
        "defocus",
        "scenechange",
        "globalscenechange",
        "imagetoo",
        "videoloss",
        "storage",
        "package",
    ]) {
        // Something happened to the camera, or a parcel: not one of the
        // hub's kinds.
        return None;
    }
    if has(&["people", "person", "human", "face", "pedestrian"]) {
        Some(Detection::Person)
    } else if has(&["vehicle", "car", "licenseplate", "lpr"]) {
        Some(Detection::Vehicle)
    } else if has(&["dogcat", "pet", "animal", "dog", "cat"]) {
        Some(Detection::Pet)
    } else if has(&["visitor", "doorbell", "ring", "callbutton"]) {
        Some(Detection::Visitor)
    } else if has(&["cry", "babycry"]) {
        Some(Detection::Cry)
    } else if has(&[
        "motion",
        "cellmotion",
        "vmd",
        "pir",
        // Something entered a zone or crossed a line (Hikvision, Dahua IVS,
        // Bosch, i-PRO, Hanwha, Tapo): movement, the class comes from the data.
        "fielddetector",
        "linedetector",
        "linecross",
        "crossline",
        "linecrossing",
        "intrusion",
        "loitering",
        "objectsinside",
        "objectanalytics",
        "objectdetection",
        "smartmotion",
    ]) {
        Some(Detection::Motion)
    } else {
        None
    }
}

/// The kind a `Data` item's name says (`IsPeople`, `IsVehicle`…).
pub fn kind_of_item(name: &str) -> Option<Detection> {
    let n = name.to_ascii_lowercase();
    let word = n.strip_prefix("is").unwrap_or(&n);
    if word.starts_with("not") {
        return None;
    }
    match word {
        "people" | "person" | "human" | "face" | "humanshape" => Some(Detection::Person),
        "vehicle" | "car" => Some(Detection::Vehicle),
        "pet" | "animal" | "dogcat" => Some(Detection::Pet),
        "visitor" | "doorbell" | "ring" => Some(Detection::Visitor),
        "babycry" | "cry" => Some(Detection::Cry),
        "motion" => Some(Detection::Motion),
        _ => None,
    }
}

/// The kind an object class names (`Human`, `Vehicle`, `Bicycle`…).
pub fn kind_of_class(class: &str) -> Option<Detection> {
    match class.to_ascii_lowercase().as_str() {
        "human" | "person" | "people" | "face" | "pedestrian" | "humanface" => Some(Detection::Person),
        "vehicle" | "car" | "bus" | "truck" | "bike" | "bicycle" | "motorcycle" | "motorvehicle" | "nonmotorvehicle" | "othervehicle"
        | "licenseplate" => Some(Detection::Vehicle),
        "animal" | "pet" | "dog" | "cat" => Some(Detection::Pet),
        _ => None,
    }
}

/// Item names that carry object classes.
fn is_class_item(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "classtypes" | "classtype" | "objecttype" | "class" | "objectclass"
    )
}

/// Item names that say whether the message's own thing is on: ONVIF's
/// (`IsMotion`, `State`, `IsInside`), Axis's `active`, Ajax's `Detected`,
/// Tapo's `IsLineCross` and `IsIntrusion`. Not `IsTamper`, not
/// `IsPackageDeliver`: those aren't movement.
fn is_state_item(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    let generic = matches!(
        n.as_str(),
        "state" | "value" | "active" | "logicalstate" | "detected" | "alarm" | "alarmstate" | "status" | "triggered"
    );
    generic
        || n.strip_prefix("is").is_some_and(|w| {
            matches!(
                w,
                "motion" | "inside" | "linecross" | "linecrossed" | "crossed" | "intrusion" | "loitering" | "detected" | "alarm" | "active"
            )
        })
}

/// A boolean as cameras write one.
fn boolean(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "active" | "on" | "yes" => Some(true),
        "false" | "0" | "inactive" | "off" | "no" => Some(false),
        _ => None,
    }
}

/// One notification, as read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Message {
    pub topic: String,
    /// `Initialized`, `Changed`, `Deleted`, or empty.
    pub operation: String,
    /// `Source` items: which video source and rule it is about.
    pub source: Vec<(String, String)>,
    /// `Data` items: what it says.
    pub data: Vec<(String, String)>,
}

/// What a message says about one kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reading {
    On,
    Off,
    /// A moment: on, and off again by itself.
    Pulse,
}

impl Message {
    /// Where this state lives: its topic and source (two rules on one topic
    /// are two states).
    pub fn key(&self) -> String {
        let mut key = self.topic.clone();
        for (k, v) in &self.source {
            key.push_str(&format!("|{k}={v}"));
        }
        key
    }

    /// The message's own on or off ([`is_state_item`]).
    fn state(&self) -> Option<bool> {
        self.data.iter().filter(|(n, _)| is_state_item(n)).find_map(|(_, v)| boolean(v))
    }

    /// It has a data item that is a state of something else (`IsTamper`,
    /// `IsPackageDeliver`): not a moment of the topic's kind.
    fn other_state(&self) -> bool {
        self.data.iter().any(|(n, v)| {
            !is_state_item(n) && kind_of_item(n).is_none() && boolean(v).is_some() && n.to_ascii_lowercase().starts_with("is")
        })
    }

    /// The kinds it speaks of and what it says of each.
    pub fn readings(&self) -> Vec<(Detection, Reading)> {
        let on = |b: bool| if b { Reading::On } else { Reading::Off };
        // 1. Items that name a kind.
        let named: Vec<(Detection, Reading)> = self
            .data
            .iter()
            .filter_map(|(n, v)| Some((kind_of_item(n)?, boolean(v)?)))
            .map(|(k, b)| (k, on(b)))
            .collect();
        if !named.is_empty() {
            return named;
        }
        // 2. Classes in the data.
        if let Some((_, classes)) = self.data.iter().find(|(n, _)| is_class_item(n)) {
            let seen: BTreeSet<Detection> = classes
                .split(|c: char| c.is_whitespace() || c == ',')
                .filter_map(kind_of_class)
                .collect();
            let state = self.state();
            if !seen.is_empty() || state.is_some() || classes.trim().is_empty() {
                let still = state.unwrap_or(true);
                let mut out: Vec<(Detection, Reading)> = [Detection::Person, Detection::Vehicle, Detection::Pet]
                    .into_iter()
                    .map(|k| (k, on(still && seen.contains(&k))))
                    .collect();
                // An object of no known class still moved (none listed:
                // nothing there now).
                if seen.is_empty() && kind_of(&self.topic).is_some() {
                    let moved = match state {
                        Some(b) => on(b),
                        None if classes.trim().is_empty() => Reading::Off,
                        None => Reading::Pulse,
                    };
                    out.push((Detection::Motion, moved));
                }
                return out;
            }
        }
        // 3. The topic, and the message's boolean.
        let Some(kind) = kind_of(&self.topic) else {
            return Vec::new();
        };
        match self.state() {
            Some(b) => vec![(kind, on(b))],
            // A moment; an `Initialized` one is old news.
            None if !self.other_state() && self.operation != "Initialized" && self.operation != "Deleted" => {
                vec![(kind, Reading::Pulse)]
            }
            None => Vec::new(),
        }
    }
}

fn items(node: Option<roxmltree::Node>) -> Vec<(String, String)> {
    node.map(|n| {
        n.children()
            .filter(|c| c.is_element() && c.tag_name().name() == "SimpleItem")
            .filter_map(|c| Some((c.attribute("Name")?.to_string(), c.attribute("Value").unwrap_or("").to_string())))
            .collect()
    })
    .unwrap_or_default()
}

/// The notifications in a `PullMessagesResponse`.
pub fn parse_notifications(xml: &str) -> Result<Vec<Message>, SoapError> {
    let doc = soap::parse(xml)?;
    let mut out = Vec::new();
    for m in soap::find_all(doc.root(), "NotificationMessage") {
        let Some(topic) = soap::text(m, "Topic") else {
            tracing::debug!("ONVIF notification without a topic: skipped");
            continue;
        };
        // The inner `tt:Message` (inside `wsnt:Message`).
        let Some(inner) = m
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "Message")
            .find(|n| {
                n.children()
                    .any(|c| c.is_element() && matches!(c.tag_name().name(), "Data" | "Source"))
            })
        else {
            tracing::debug!(topic, "ONVIF notification without Source or Data: skipped");
            continue;
        };
        let part = |name: &str| inner.children().find(|c| c.is_element() && c.tag_name().name() == name);
        let message = Message {
            topic: topic.to_string(),
            operation: inner.attribute("PropertyOperation").unwrap_or("").to_string(),
            source: items(part("Source")),
            data: items(part("Data")),
        };
        // Every topic a camera sends, mapped or not, so a missing event
        // shows whether the camera sent it (2026-12-05, the Tapo C100).
        tracing::debug!(
            topic = %message.topic,
            operation = %message.operation,
            source = ?message.source,
            data = ?message.data,
            readings = ?message.readings(),
            "ONVIF notification"
        );
        out.push(message);
    }
    Ok(out)
}

/// `(topic, on)` for each notification that says on or off about its
/// topic's own kind (the first reading), as the driver read them before
/// ADR 0051. Kept for logs and probes.
pub fn parse_messages(xml: &str) -> Result<Vec<(String, bool)>, SoapError> {
    Ok(parse_notifications(xml)?
        .into_iter()
        .filter_map(|m| {
            let on = match m.readings().first()?.1 {
                Reading::On | Reading::Pulse => true,
                Reading::Off => false,
            };
            Some((m.topic, on))
        })
        .collect())
}

/// Which kinds are on, state by state: a kind is on while any of its states
/// is (motion has two on the E1 Pro), or until a moment's end.
#[derive(Debug, Default)]
pub struct Activity {
    states: BTreeMap<(String, Detection), State>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    On,
    Off,
    Until(Instant),
}

impl Activity {
    /// Takes messages read at `now`; the active kinds when they changed.
    pub fn apply(&mut self, messages: &[Message], now: Instant) -> Option<BTreeSet<Detection>> {
        let before = self.active(now);
        for m in messages {
            let key = m.key();
            for (kind, reading) in m.readings() {
                let state = match reading {
                    Reading::On => State::On,
                    Reading::Off => State::Off,
                    Reading::Pulse => State::Until(now + PULSE),
                };
                self.states.insert((key.clone(), kind), state);
            }
        }
        let after = self.active(now);
        (after != before).then_some(after)
    }

    /// Moments over by `now`; the active kinds when that changed something.
    pub fn expire(&mut self, now: Instant) -> Option<BTreeSet<Detection>> {
        let mut changed = false;
        for state in self.states.values_mut() {
            if let State::Until(end) = *state
                && end <= now
            {
                *state = State::Off;
                changed = true;
            }
        }
        changed.then(|| self.active(now))
    }

    /// When the next moment ends, if one is on.
    pub fn next_end(&self) -> Option<Instant> {
        self.states
            .values()
            .filter_map(|s| match s {
                State::Until(t) => Some(*t),
                _ => None,
            })
            .min()
    }

    pub fn active(&self, now: Instant) -> BTreeSet<Detection> {
        self.states
            .iter()
            .filter(|(_, s)| match s {
                State::On => true,
                State::Off => false,
                State::Until(end) => *end > now,
            })
            .map(|((_, kind), _)| *kind)
            .collect()
    }

    /// The kinds the camera has spoken of (seen so far).
    pub fn kinds(&self) -> BTreeSet<Detection> {
        self.states.keys().map(|(_, k)| *k).collect()
    }
}

/// The kinds a `GetEventPropertiesResponse` says the camera can report:
/// each topic in its topic set, read like a message whose items are all on.
pub fn parse_event_kinds(xml: &str) -> Result<BTreeSet<Detection>, SoapError> {
    let doc = soap::parse(xml)?;
    let Some(set) = soap::find(doc.root(), "TopicSet") else {
        return Ok(BTreeSet::new());
    };
    let mut out = BTreeSet::new();
    for desc in set
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "MessageDescription")
    {
        // The topic: the element names from the set down to this one.
        let mut names: Vec<String> = desc
            .ancestors()
            .skip(1)
            .take_while(|a| *a != set)
            .filter(|a| a.is_element())
            .map(|a| a.tag_name().name().to_string())
            .collect();
        names.reverse();
        let data: Vec<(String, String)> = desc
            .children()
            .find(|c| c.is_element() && c.tag_name().name() == "Data")
            .map(|d| {
                d.children()
                    .filter(|c| c.is_element() && c.tag_name().name() == "SimpleItemDescription")
                    .filter_map(|c| c.attribute("Name"))
                    .map(|n| (n.to_string(), "true".to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let m = Message {
            topic: names.join("/"),
            operation: "Changed".into(),
            source: Vec::new(),
            data,
        };
        // Class items list no classes here: only what the topic says.
        let readings = m.readings();
        out.extend(readings.iter().filter(|(_, r)| *r != Reading::Off).map(|(k, _)| *k));
        if readings.is_empty()
            && let Some(k) = kind_of(&m.topic)
        {
            out.insert(k);
        }
    }
    Ok(out)
}

pub fn event_properties_body() -> String {
    format!("<GetEventProperties xmlns=\"{EVENTS}\"/>")
}

/// A subscription on the camera; its address answers pulls.
#[derive(Debug, Clone)]
pub struct PullPoint {
    pub address: String,
}

pub async fn subscribe(client: &Client, events: &str, host: &str) -> Result<PullPoint, SoapError> {
    let body = format!(
        "<CreatePullPointSubscription xmlns=\"{EVENTS}\"><InitialTerminationTime>{TERMINATION}</InitialTerminationTime></CreatePullPointSubscription>"
    );
    let xml = client.call(events, &body).await?;
    let doc = soap::parse(&xml)?;
    let address = soap::find(doc.root(), "SubscriptionReference")
        .and_then(|r| soap::text(r, "Address"))
        .ok_or_else(|| SoapError::Invalid("no subscription address".into()))?;
    Ok(PullPoint {
        address: crate::device::rehome(address, host),
    })
}

impl PullPoint {
    /// Lets the camera wait up to `wait` for messages.
    pub async fn pull(&self, client: &Client, wait: Duration) -> Result<Vec<Message>, SoapError> {
        let body = format!(
            "<PullMessages xmlns=\"{EVENTS}\"><Timeout>PT{}S</Timeout><MessageLimit>32</MessageLimit></PullMessages>",
            wait.as_secs().max(1)
        );
        let xml = client.call_with(&self.address, &body, Some(PULL_ACTION), wait + PULL_SLACK).await?;
        let messages = parse_notifications(&xml)?;
        // An empty pull and a pull the parser couldn't read look alike
        // without the reply's size (2026-12-05, the Tapo C100).
        tracing::debug!(messages = messages.len(), bytes = xml.len(), "ONVIF pull");
        Ok(messages)
    }

    pub async fn renew(&self, client: &Client) -> Result<(), SoapError> {
        let body = format!("<Renew xmlns=\"http://docs.oasis-open.org/wsn/b-2\"><TerminationTime>{TERMINATION}</TerminationTime></Renew>");
        client
            .call_with(&self.address, &body, Some(RENEW_ACTION), PULL_SLACK)
            .await
            .map(|_| ())
    }

    pub async fn unsubscribe(&self, client: &Client) {
        let body = "<Unsubscribe xmlns=\"http://docs.oasis-open.org/wsn/b-2\"/>";
        let _ = client
            .call_with(&self.address, body, Some(UNSUBSCRIBE_ACTION), Duration::from_secs(3))
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The test E1 Pro: the states right after subscribing, then a pan
    /// (which trips its motion detection).
    const INITIALIZED: &str = include_str!("../tests/fixtures/e1_pro_pull_initialized.xml");
    const MOTION: &str = include_str!("../tests/fixtures/e1_pro_pull_motion.xml");
    /// Other brands' messages, written from onvif-parsers' test cases and
    /// the brands' documented topics (`tests/fixtures/README.md`).
    const BRANDS: &str = include_str!("../tests/fixtures/brands_pull.xml");
    const PROPERTIES: &str = include_str!("../tests/fixtures/tapo_event_properties.xml");

    fn msg(topic: &str, data: &[(&str, &str)]) -> Message {
        Message {
            topic: topic.into(),
            operation: "Changed".into(),
            source: vec![("VideoSourceConfigurationToken".into(), "vsconf".into())],
            data: data.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect(),
        }
    }

    #[test]
    fn topics_read_as_the_hubs_kinds() {
        assert_eq!(kind_of("tns1:RuleEngine/CellMotionDetector/Motion"), Some(Detection::Motion));
        assert_eq!(kind_of("tns1:VideoSource/MotionAlarm"), Some(Detection::Motion));
        assert_eq!(kind_of("tns1:RuleEngine/MyRuleDetector/PeopleDetect"), Some(Detection::Person));
        assert_eq!(kind_of("tns1:RuleEngine/MyRuleDetector/FaceDetect"), Some(Detection::Person));
        assert_eq!(kind_of("tns1:RuleEngine/MyRuleDetector/VehicleDetect"), Some(Detection::Vehicle));
        assert_eq!(kind_of("tns1:RuleEngine/MyRuleDetector/DogCatDetect"), Some(Detection::Pet));
        assert_eq!(kind_of("tns1:RuleEngine/MyRuleDetector/Visitor"), Some(Detection::Visitor));
        assert_eq!(kind_of("tns1:RuleEngine/MyRuleDetector/Package"), None);
        assert_eq!(kind_of("tns1:Device/Trigger/DigitalInput"), None);
        assert_eq!(kind_of("tns1:Device/Location"), None, "not a cat");
        assert_eq!(kind_of("tns1:RuleEngine/MyRuleDetector/BabyCry"), Some(Detection::Cry));
        // Zones and lines (Hikvision, Dahua IVS, Bosch, i-PRO): movement.
        assert_eq!(kind_of("tns1:RuleEngine/FieldDetector/ObjectsInside"), Some(Detection::Motion));
        assert_eq!(kind_of("tns1:RuleEngine/LineDetector/Crossed"), Some(Detection::Motion));
        assert_eq!(
            kind_of("tns1:RuleEngine/LoiteringDetector/ObjectIsLoitering"),
            Some(Detection::Motion)
        );
        assert_eq!(kind_of("tns1:RuleEngine/MotionRegionDetector/Motion"), Some(Detection::Motion));
        // Axis: VMD 3 and 4, PIR, Object Analytics.
        assert_eq!(kind_of("tns1:RuleEngine/tnsaxis:VMD3/vmd3_video_1"), Some(Detection::Motion));
        assert_eq!(
            kind_of("tnsaxis:CameraApplicationPlatform/VMD/Camera1Profile1"),
            Some(Detection::Motion)
        );
        assert_eq!(kind_of("tns1:Device/tnsaxis:Sensor/PIR"), Some(Detection::Motion));
        assert_eq!(kind_of("tns1:VideoAnalytics/tnsaxis:MotionDetection"), Some(Detection::Motion));
        // Hanwha IVA.
        assert_eq!(kind_of("tnssamsung:IVA/FaceDetection"), Some(Detection::Person));
        assert_eq!(kind_of("tns1:VideoAnalytics/tnssamsung:MotionDetection"), Some(Detection::Motion));
        // Not the hub's kinds: the camera tampered with, a parcel, the picture.
        assert_eq!(kind_of("tns1:RuleEngine/CellMotionDetector/Tamper"), None);
        assert_eq!(kind_of("tns1:RuleEngine/TamperDetector/Tamper"), None);
        assert_eq!(kind_of("tns1:VideoSource/GlobalSceneChange/ImagingService"), None);
        assert_eq!(kind_of("tns1:RuleEngine/TPSmartEventDetector/TPSmartEvent"), None);
        assert_eq!(kind_of("tns1:Device/Trigger/tnshik:AlarmIn"), None);
    }

    #[test]
    fn tapo_names_the_kind_in_its_items() {
        // onvif-parsers' Tapo cases (Apache-2.0): the kind is the item's name.
        let smart = "tns1:RuleEngine/TPSmartEventDetector/TPSmartEvent";
        assert_eq!(
            msg(smart, &[("IsVehicle", "true")]).readings(),
            vec![(Detection::Vehicle, Reading::On)]
        );
        assert_eq!(msg(smart, &[("IsPet", "true")]).readings(), vec![(Detection::Pet, Reading::On)]);
        assert_eq!(
            msg("tns1:RuleEngine/CellMotionDetector/People", &[("IsPeople", "false")]).readings(),
            vec![(Detection::Person, Reading::Off)]
        );
        // A parcel, a tamper: nothing.
        assert!(msg(smart, &[("IsPackageDeliver", "true")]).readings().is_empty());
        assert!(
            msg("tns1:RuleEngine/CellMotionDetector/Tamper", &[("IsTamper", "true")])
                .readings()
                .is_empty()
        );
        // Line crossing and intrusion: movement.
        assert_eq!(
            msg("tns1:RuleEngine/CellMotionDetector/LineCross", &[("IsLineCross", "true")]).readings(),
            vec![(Detection::Motion, Reading::On)]
        );
        assert_eq!(
            msg("tns1:RuleEngine/CellMotionDetector/Intrusion", &[("IsIntrusion", "true")]).readings(),
            vec![(Detection::Motion, Reading::On)]
        );
        // An unknown "not" item is never a person, whatever the topic says.
        assert!(
            msg("tns1:RuleEngine/PeopleDetector/People", &[("IsNotPerson", "true")])
                .readings()
                .is_empty()
        );
    }

    #[test]
    fn classes_in_the_data() {
        // Ajax's object detection (onvif-parsers): classes are the state.
        let object = "tns1:RuleEngine/ObjectDetection/Object";
        let r = msg(object, &[("ClassTypes", "Human Animal")]).readings();
        assert!(r.contains(&(Detection::Person, Reading::On)) && r.contains(&(Detection::Pet, Reading::On)));
        assert!(r.contains(&(Detection::Vehicle, Reading::Off)));
        let r = msg(object, &[("ClassTypes", "")]).readings();
        assert!(r.iter().all(|(_, s)| *s == Reading::Off), "{r:?}");
        // i-PRO's field detector: a boolean and the class.
        let field = "tns1:RuleEngine/FieldDetector/ObjectsInside";
        let r = msg(field, &[("IsInside", "true"), ("ClassTypes", "Vehicle")]).readings();
        assert!(r.contains(&(Detection::Vehicle, Reading::On)) && r.contains(&(Detection::Person, Reading::Off)));
        let r = msg(field, &[("IsInside", "false"), ("ClassTypes", "Vehicle")]).readings();
        assert!(r.contains(&(Detection::Vehicle, Reading::Off)));
        // Dahua IVS: `ObjectType` Human.
        let r = msg("tns1:RuleEngine/LineDetector/Crossed", &[("ObjectType", "Human")]).readings();
        assert!(r.contains(&(Detection::Person, Reading::On)));
    }

    #[test]
    fn moments_turn_off_by_themselves() {
        // Hikvision and Dahua line crossing: an ObjectId, no boolean.
        let crossed = msg("tns1:RuleEngine/LineDetector/Crossed", &[("ObjectId", "0")]);
        assert_eq!(crossed.readings(), vec![(Detection::Motion, Reading::Pulse)]);
        let mut a = Activity::default();
        let t0 = Instant::now();
        assert_eq!(
            a.apply(std::slice::from_ref(&crossed), t0),
            Some(BTreeSet::from([Detection::Motion]))
        );
        assert_eq!(a.next_end(), Some(t0 + PULSE));
        assert_eq!(a.expire(t0 + PULSE / 2), None);
        assert_eq!(a.expire(t0 + PULSE), Some(BTreeSet::new()));
        assert_eq!(a.next_end(), None);
        // An old moment, read at subscription, isn't one.
        let old = Message {
            operation: "Initialized".into(),
            ..crossed
        };
        assert!(old.readings().is_empty());
    }

    #[test]
    fn a_pan_turns_motion_on_then_off() {
        let now = Instant::now();
        let mut a = Activity::default();
        let first = parse_notifications(INITIALIZED).unwrap();
        assert!(
            first
                .iter()
                .any(|m| m.topic.ends_with("PeopleDetect") && m.readings() == [(Detection::Person, Reading::Off)])
        );
        // Everything off at first: no change from nothing.
        assert_eq!(a.apply(&first, now), None);
        assert!(a.kinds().contains(&Detection::Person));
        let moved = parse_notifications(MOTION).unwrap();
        assert_eq!(a.apply(&moved, now), Some(BTreeSet::from([Detection::Motion])));
        // Motion stays on while either of its topics is.
        let alarm = moved.iter().find(|m| m.topic.ends_with("MotionAlarm")).unwrap().clone();
        let cell = moved
            .iter()
            .find(|m| m.topic.ends_with("CellMotionDetector/Motion"))
            .unwrap()
            .clone();
        let off = |m: &Message| Message {
            data: m.data.iter().map(|(n, _)| (n.clone(), "false".into())).collect(),
            ..m.clone()
        };
        assert_eq!(a.apply(&[off(&alarm)], now), None);
        assert_eq!(a.apply(&[off(&cell)], now), Some(BTreeSet::new()));
        let person = msg("tns1:RuleEngine/MyRuleDetector/PeopleDetect", &[("State", "true")]);
        assert_eq!(a.apply(&[person], now), Some(BTreeSet::from([Detection::Person])));
    }

    #[test]
    fn other_brands_messages() {
        let now = Instant::now();
        let messages = parse_notifications(BRANDS).unwrap();
        let read: Vec<(String, Vec<(Detection, Reading)>)> = messages.iter().map(|m| (m.topic.clone(), m.readings())).collect();
        let of = |topic: &str| read.iter().find(|(t, _)| t == topic).map(|(_, r)| r.clone()).unwrap_or_default();
        assert_eq!(
            of("tns1:RuleEngine/TPSmartEventDetector/TPSmartEvent"),
            vec![(Detection::Vehicle, Reading::On)]
        );
        assert_eq!(of("tns1:VideoSource/MotionAlarm"), vec![(Detection::Motion, Reading::On)]);
        assert_eq!(
            of("tns1:RuleEngine/LineDetector/Crossed"),
            vec![(Detection::Motion, Reading::Pulse)]
        );
        assert_eq!(of("tns1:Device/HardwareFailure/StorageFailure"), vec![]);
        assert_eq!(
            of("tns1:RuleEngine/tnsaxis:VMD3/vmd3_video_1"),
            vec![(Detection::Motion, Reading::On)]
        );
        let mut a = Activity::default();
        assert_eq!(
            a.apply(&messages, now),
            Some(BTreeSet::from([Detection::Motion, Detection::Vehicle, Detection::Person]))
        );
        // Source items keep rules apart, and are read from the message.
        let field = messages.iter().find(|m| m.topic.ends_with("ObjectsInside")).unwrap();
        assert_eq!(
            field.source.iter().find(|(n, _)| n == "Rule").map(|(_, v)| v.as_str()),
            Some("MyFieldDetector1")
        );
        assert_eq!(field.operation, "Changed");
        // The old pairs, for probes.
        assert!(
            parse_messages(BRANDS)
                .unwrap()
                .contains(&("tns1:VideoSource/MotionAlarm".to_string(), true))
        );
    }

    #[test]
    fn the_event_properties_list_the_kinds() {
        // Tapo-shaped topic set: TPSmartEvent's items name vehicle and pet,
        // People's a person, CellMotionDetector motion; Tamper nothing.
        let kinds = parse_event_kinds(PROPERTIES).unwrap();
        assert_eq!(
            kinds,
            BTreeSet::from([Detection::Motion, Detection::Person, Detection::Vehicle, Detection::Pet])
        );
        assert!(parse_event_kinds("<a/>").unwrap().is_empty());
    }

    #[test]
    fn a_real_tapo_c100_offers_motion_and_a_person() {
        // What a C100 sent (2026-12-05): its line crossing and
        // intrusion are movement; Tamper and TPSmartEvent (whose only item
        // is IsTPSmartEvent) name no kind, so no vehicle or pet is offered.
        let real = include_str!("../tests/fixtures/tapo_c100_event_properties.xml");
        assert_eq!(
            parse_event_kinds(real).unwrap(),
            BTreeSet::from([Detection::Motion, Detection::Person])
        );
    }
}
