//! The device's alert stream (`GET /ISAPI/Event/notification/alertStream`):
//! one long `multipart/mixed` reply, one `EventNotificationAlert` per part
//! (XML; JSON on some newer devices), a JPEG part after smart events. An
//! NVR sends every channel's alerts on one stream.
//!
//! Ported from pyHik (`pyhik/hikvision.py`, MIT, see NOTICE): alerts are
//! found by their tags whatever the multipart framing says (old NVRs
//! announce one boundary and use another), `channelID` then `dynChannelID`
//! names the channel, the target is `targetType` or a region's
//! `detectionTarget`, an alert without `eventState` is active, an event
//! that isn't renewed for 5 s has ended (many post only `active`), and the
//! periodic `videoloss` `inactive` is the stream's heartbeat. The legacy
//! `psialliance.org` alerts number an NVR's IP cameras from 33.

use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

use camstead_core::api::Detection;
use tokio::time::Instant;

use crate::xml;

/// The stream's path, and the one old devices answer on (pyHik).
pub const ALERT_STREAM: &str = "/ISAPI/Event/notification/alertStream";
pub const OLD_ALERT_STREAM: &str = "/Event/notification/alertStream";

/// An event not renewed for this long has ended (pyHik).
pub const STALE: Duration = Duration::from_secs(5);

/// A part bigger than this is dropped (a picture with no length that never
/// ends, say), and the scan starts again.
const MAX_BUFFER: usize = 4 * 1024 * 1024;

/// One alert.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    /// `eventType` as sent (`VMD`, `fielddetection`, `linedetection`…).
    pub event_type: String,
    /// `eventState` `active`, or none given.
    pub active: bool,
    /// The device's channel (1-based), when it says.
    pub channel: Option<u32>,
    /// `human`, `vehicle`… (AcuSense), lowercase.
    pub target: Option<String>,
}

impl Alert {
    /// The stream's heartbeat: `videoloss` `inactive`.
    pub fn is_heartbeat(&self) -> bool {
        self.event_type.eq_ignore_ascii_case("videoloss") && !self.active
    }

    /// What Camstead calls it, if anything.
    pub fn detection(&self) -> Option<Detection> {
        let t = self.event_type.to_ascii_lowercase();
        let target = self.target.as_deref().and_then(target_kind);
        match t.as_str() {
            // Motion, and AcuSense's motion with a person or vehicle in it.
            "vmd" | "vmdhumanvehicle" | "motiondetection" | "pir" => Some(target.unwrap_or(Detection::Motion)),
            // Smart events: crossing a line, entering a field (intrusion),
            // a region's entrance and exit.
            "linedetection" | "fielddetection" | "regionentrance" | "regionexiting" | "intrusion" => {
                Some(target.unwrap_or(Detection::Motion))
            }
            "facedetection" | "facesnap" => Some(Detection::Person),
            // Someone covering or moving the camera: Camstead has no kind for
            // it, and calling it motion would mislead (as ONVIF and Dahua).
            "tamperdetection" | "shelteralarm" | "videotampering" => None,
            t if t.contains("doorbell") || t == "callevent" || t == "videointercomevent" => Some(Detection::Visitor),
            _ => None,
        }
    }
}

/// AcuSense's target names.
fn target_kind(target: &str) -> Option<Detection> {
    match target.to_ascii_lowercase().as_str() {
        "human" | "person" | "people" | "humanbody" | "face" => Some(Detection::Person),
        "vehicle" | "car" | "motorvehicle" | "nonmotorvehicle" | "truck" | "bicycle" => Some(Detection::Vehicle),
        "animal" | "pet" | "dog" | "cat" => Some(Detection::Pet),
        _ => None,
    }
}

/// An `EventNotificationAlert` (XML).
pub fn parse_xml(text: &str) -> Option<Alert> {
    let doc = xml::parse(text.trim()).ok()?;
    let root = doc.root_element();
    let event_type = xml::child_text(root, "eventType")?.to_string();
    let active = xml::child_text(root, "eventState").is_none_or(|s| s.eq_ignore_ascii_case("active"));
    let mut channel = ["channelID", "dynChannelID", "inputIOPortID", "dynInputIOPortID"]
        .iter()
        .find_map(|name| xml::child_text(root, name).and_then(|c| c.parse::<u32>().ok()));
    // Legacy alerts (`urn:psialliance-org`) number an NVR's IP cameras
    // after its 32 analog slots (pyHik; hikvision_next's NVR fixtures).
    let legacy = root.tag_name().namespace().is_some_and(|ns| ns.contains("psialliance"));
    if legacy && let Some(c) = channel.filter(|c| *c > 32) {
        channel = Some(c - 32);
    }
    let target = xml::text(root, "targetType")
        .or_else(|| xml::text(root, "detectionTarget"))
        .map(str::to_ascii_lowercase);
    Some(Alert {
        event_type,
        active,
        channel,
        target,
    })
}

/// A JSON alert (`{"eventType": …, "eventState": …, "channelID": …}`).
pub fn parse_json(text: &str) -> Option<Alert> {
    let v: serde_json::Value = serde_json::from_str(text.trim()).ok()?;
    let v = v.get("EventNotificationAlert").unwrap_or(&v);
    let event_type = v["eventType"].as_str()?.to_string();
    let active = v["eventState"].as_str().is_none_or(|s| s.eq_ignore_ascii_case("active"));
    let channel = ["channelID", "dynChannelID"].iter().find_map(|k| match &v[*k] {
        serde_json::Value::Number(n) => n.as_u64().and_then(|n| u32::try_from(n).ok()),
        serde_json::Value::String(s) => s.parse().ok(),
        _ => None,
    });
    let target = v["targetType"]
        .as_str()
        .or_else(|| v["DetectionRegionList"][0]["detectionTarget"].as_str())
        .map(str::to_ascii_lowercase);
    Some(Alert {
        event_type,
        active,
        channel,
        target,
    })
}

const OPEN: &[u8] = b"<EventNotificationAlert";
const CLOSE: &[u8] = b"</EventNotificationAlert>";

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if from >= hay.len() {
        return None;
    }
    hay[from..].windows(needle.len()).position(|w| w == needle).map(|i| i + from)
}

fn find_ci(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if from >= hay.len() {
        return None;
    }
    hay[from..]
        .windows(needle.len())
        .position(|w| w.eq_ignore_ascii_case(needle))
        .map(|i| i + from)
}

/// Takes the stream's bytes as they come and gives back its alerts. A
/// part with a `Content-Length` (a picture) is skipped by its length, so
/// its bytes are never searched; XML alerts are found by their tags, JSON
/// ones as parts.
#[derive(Debug, Default)]
pub struct Scanner {
    buf: Vec<u8>,
    /// Bytes of a picture still to skip.
    skip: usize,
}

impl Scanner {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, bytes: &[u8]) -> Vec<Alert> {
        let mut bytes = bytes;
        if self.skip > 0 {
            let n = self.skip.min(bytes.len());
            self.skip -= n;
            bytes = &bytes[n..];
        }
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        let mut at = 0;
        loop {
            // The next thing in the stream: an XML alert, or a part's
            // headers (a picture or a JSON alert).
            let alert = find(&self.buf, OPEN, at);
            let header = find_ci(&self.buf, b"content-type:", at);
            match (alert, header) {
                (Some(a), h) if h.is_none_or(|h| a < h) => {
                    let Some(end) = find(&self.buf, CLOSE, a) else { break };
                    let end = end + CLOSE.len();
                    if let Some(alert) = std::str::from_utf8(&self.buf[a..end]).ok().and_then(parse_xml) {
                        out.push(alert);
                    }
                    at = end;
                }
                (_, Some(h)) => {
                    let Some(head_end) = find(&self.buf, b"\r\n\r\n", h)
                        .map(|e| e + 4)
                        .or_else(|| find(&self.buf, b"\n\n", h).map(|e| e + 2))
                    else {
                        break;
                    };
                    let head = String::from_utf8_lossy(&self.buf[h..head_end]).to_ascii_lowercase();
                    let length = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse::<usize>().ok());
                    let json = head.lines().next().is_some_and(|l| l.contains("json"));
                    let image = head.lines().next().is_some_and(|l| l.contains("image"));
                    match length {
                        Some(n) if image || json => {
                            let available = self.buf.len() - head_end;
                            if json {
                                if available < n {
                                    break;
                                }
                                if let Some(alert) = std::str::from_utf8(&self.buf[head_end..head_end + n]).ok().and_then(parse_json) {
                                    out.push(alert);
                                }
                                at = head_end + n;
                            } else if available >= n {
                                at = head_end + n;
                            } else {
                                // The rest of the picture is still coming.
                                self.skip = n - available;
                                at = self.buf.len();
                                break;
                            }
                        }
                        // An XML part, or one without a length: its alert
                        // (if any) is found by its tags.
                        _ => at = head_end,
                    }
                }
                (None, None) => {
                    // Nothing whole yet: keep what could still become one.
                    let keep = self.buf.len().saturating_sub(OPEN.len().max(16));
                    at = at.max(keep);
                    break;
                }
                (Some(_), None) => unreachable!("matched above"),
            }
        }
        self.buf.drain(..at.min(self.buf.len()));
        if self.buf.len() > MAX_BUFFER {
            self.buf.clear();
        }
        out
    }
}

/// What one camera (one channel) has going on, from its alerts.
#[derive(Debug, Default)]
pub struct Activity {
    /// Each `(event type, kind)` and when it was last renewed.
    active: HashMap<(String, Detection), Instant>,
}

impl Activity {
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes one alert; true when the set of kinds changed.
    pub fn apply(&mut self, alert: &Alert, now: Instant) -> bool {
        let Some(kind) = alert.detection() else { return false };
        let before = self.kinds();
        let key = (alert.event_type.to_ascii_lowercase(), kind);
        if alert.active {
            self.active.insert(key, now);
        } else {
            // An end says which event, not which target: it ends them all.
            let t = key.0;
            self.active.retain(|(event, _), _| *event != t);
        }
        before != self.kinds()
    }

    /// Ends what wasn't renewed within [`STALE`]; true when that changed the set.
    pub fn prune(&mut self, now: Instant) -> bool {
        let before = self.kinds();
        self.active.retain(|_, at| now.saturating_duration_since(*at) < STALE);
        // Several events can give one kind: only a kind gone counts.
        before != self.kinds()
    }

    pub fn kinds(&self) -> BTreeSet<Detection> {
        self.active.keys().map(|(_, k)| *k).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VMD: &str = include_str!("../tests/fixtures/alert_vmd.xml");
    const FIELD_HUMAN: &str = include_str!("../tests/fixtures/alert_fielddetection_human.xml");
    const LINE_VEHICLE: &str = include_str!("../tests/fixtures/alert_linedetection_vehicle.xml");
    const HEARTBEAT: &str = include_str!("../tests/fixtures/alert_videoloss_heartbeat.xml");
    const LEGACY_NVR: &str = include_str!("../tests/fixtures/alert_nvr_legacy.xml");
    const TAMPER: &str = include_str!("../tests/fixtures/alert_tamperdetection.xml");
    const ENTRANCE: &str = include_str!("../tests/fixtures/alert_regionentrance.xml");

    #[test]
    fn alerts_map_to_camstead_kinds() {
        let vmd = parse_xml(VMD).unwrap();
        assert_eq!((vmd.event_type.as_str(), vmd.active, vmd.channel), ("VMD", true, Some(1)));
        assert_eq!(vmd.detection(), Some(Detection::Motion));
        let field = parse_xml(FIELD_HUMAN).unwrap();
        assert_eq!(field.target.as_deref(), Some("human"));
        assert_eq!(field.detection(), Some(Detection::Person));
        let line = parse_xml(LINE_VEHICLE).unwrap();
        assert_eq!(line.detection(), Some(Detection::Vehicle));
        let entrance = parse_xml(ENTRANCE).unwrap();
        assert_eq!(entrance.detection(), Some(Detection::Motion), "no target: motion");
        assert_eq!(parse_xml(TAMPER).unwrap().detection(), None, "tampering: no kind");
        let beat = parse_xml(HEARTBEAT).unwrap();
        assert!(beat.is_heartbeat());
        assert_eq!(beat.detection(), None);
        let legacy = parse_xml(LEGACY_NVR).unwrap();
        assert_eq!(legacy.channel, Some(2), "channelID 34 is the NVR's second IP camera");
        let doorbell = Alert {
            event_type: "doorbellRing".into(),
            active: true,
            channel: Some(1),
            target: None,
        };
        assert_eq!(doorbell.detection(), Some(Detection::Visitor));
        let disk = Alert {
            event_type: "diskfull".into(),
            ..doorbell
        };
        assert_eq!(disk.detection(), None);
    }

    #[test]
    fn json_alerts_too() {
        let a = parse_json(r#"{"ipAddress":"192.0.2.10","channelID":2,"dateTime":"2026-10-18T10:00:00+01:00","activePostCount":1,"eventType":"fielddetection","eventState":"active","eventDescription":"fielddetection alarm","DetectionRegionList":[{"RegionID":"1","detectionTarget":"vehicle"}]}"#).unwrap();
        assert_eq!((a.channel, a.detection()), (Some(2), Some(Detection::Vehicle)));
        assert!(parse_json("{}").is_none());
    }

    fn part(xml: &str) -> String {
        format!(
            "--boundary\r\nContent-Type: application/xml; charset=\"UTF-8\"\r\nContent-Length: {}\r\n\r\n{xml}\r\n",
            xml.len()
        )
    }

    #[test]
    fn the_scanner_finds_alerts_however_the_bytes_arrive() {
        // An alert, a picture whose bytes look like an alert, another alert.
        let fake = format!("{}{}", OPEN.escape_ascii(), "<eventType>VMD</eventType>");
        let picture = format!("\u{ff}\u{d8}{fake}</EventNotificationAlert>\u{ff}\u{d9}");
        let stream = format!(
            "{}--boundary\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n{picture}\r\n{}",
            part(FIELD_HUMAN),
            picture.len(),
            part(LINE_VEHICLE)
        );
        let whole: Vec<Alert> = Scanner::new().push(stream.as_bytes());
        assert_eq!(
            whole.iter().map(|a| a.event_type.as_str()).collect::<Vec<_>>(),
            ["fielddetection", "linedetection"]
        );
        // Byte by byte, the same alerts.
        let mut s = Scanner::new();
        let mut one: Vec<Alert> = Vec::new();
        for b in stream.as_bytes() {
            one.extend(s.push(std::slice::from_ref(b)));
        }
        assert_eq!(one, whole);
        // In uneven chunks, too.
        let mut s = Scanner::new();
        let mut chunked = Vec::new();
        for c in stream.as_bytes().chunks(7) {
            chunked.extend(s.push(c));
        }
        assert_eq!(chunked, whole);
    }

    #[test]
    fn framing_that_disagrees_or_is_missing_still_works() {
        // An old NVR: `--boundary` declared, `----boundary` sent, no lengths.
        let odd = format!("----boundary\r\nContent-Type: application/xml\r\n\r\n{VMD}\r\n----boundary\r\n\r\n{HEARTBEAT}");
        let alerts = Scanner::new().push(odd.as_bytes());
        assert_eq!(alerts.len(), 2);
        // No multipart at all: alerts one after another.
        let bare = format!("{VMD}\n{FIELD_HUMAN}");
        assert_eq!(Scanner::new().push(bare.as_bytes()).len(), 2);
        // A JSON part.
        let json = r#"{"eventType":"VMD","eventState":"active","channelID":1}"#;
        let j = format!(
            "--boundary\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{json}\r\n",
            json.len()
        );
        assert_eq!(Scanner::new().push(j.as_bytes())[0].detection(), Some(Detection::Motion));
    }

    #[test]
    fn a_picture_split_across_reads_is_skipped() {
        let picture = vec![0xabu8; 5000];
        let mut stream = format!(
            "--boundary\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n",
            picture.len()
        )
        .into_bytes();
        stream.extend_from_slice(&picture);
        stream.extend_from_slice(b"\r\n");
        stream.extend_from_slice(part(VMD).as_bytes());
        let mut s = Scanner::new();
        let mut alerts = s.push(&stream[..100]);
        alerts.extend(s.push(&stream[100..3000]));
        alerts.extend(s.push(&stream[3000..]));
        assert_eq!(alerts.len(), 1);
    }

    #[test]
    fn activity_ends_events_that_stop_or_go_quiet() {
        let t0 = Instant::now();
        let mut a = Activity::new();
        let vmd = parse_xml(VMD).unwrap();
        let human = parse_xml(FIELD_HUMAN).unwrap();
        assert!(a.apply(&vmd, t0));
        assert!(!a.apply(&vmd, t0 + Duration::from_secs(1)), "renewed, no change");
        assert!(a.apply(&human, t0 + Duration::from_secs(1)));
        assert_eq!(a.kinds(), BTreeSet::from([Detection::Motion, Detection::Person]));
        // VMD ends.
        let ended = Alert {
            active: false,
            ..vmd.clone()
        };
        assert!(a.apply(&ended, t0 + Duration::from_secs(2)));
        assert_eq!(a.kinds(), BTreeSet::from([Detection::Person]));
        // The field detection posted once: gone 5 s later.
        assert!(!a.prune(t0 + Duration::from_secs(5)));
        assert!(a.prune(t0 + Duration::from_secs(6)));
        assert!(a.kinds().is_empty());
        // A heartbeat is no event.
        assert!(!a.apply(&parse_xml(HEARTBEAT).unwrap(), t0));
    }
}
