//! Alerts a camera posts by itself to Camstead cloud when no hub runs
//! (ADR 0018, `contracts/alerts.md`). Only what's needed to tell the phone
//! is read: the kind. Names, models and times in the body are ignored; the
//! cloud uses the name the hub registered and its own clock.

use camstead_core::api::Detection;
use serde::Deserialize;

/// What a camera's webhook says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraAlert {
    /// Something was detected.
    Detected(Detection),
    /// The camera's own test (sent when the hook is set up): no alert.
    Test,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum WebhookError {
    #[error("not a camera alert")]
    Unknown,
}

/// The largest body a camera sends (a Reolink alert is about 330 bytes).
pub const MAX_BODY: usize = 16 * 1024;

/// Reads a camera's webhook body. Reolink (`{"alarm": {"type": …}}`) for now.
pub fn parse(body: &[u8]) -> Result<CameraAlert, WebhookError> {
    if body.len() > MAX_BODY {
        return Err(WebhookError::Unknown);
    }
    #[derive(Deserialize)]
    struct Reolink {
        alarm: Alarm,
    }
    #[derive(Deserialize)]
    struct Alarm {
        #[serde(rename = "type")]
        kind: String,
    }
    let alert: Reolink = serde_json::from_slice(body).map_err(|_| WebhookError::Unknown)?;
    Ok(reolink_kind(&alert.alarm.kind))
}

/// Reolink's alarm types, the most specific first when it names several.
/// Seen from the E1 Pro (fw 3.1.0.4417): `TEST`. The others follow
/// Reolink's push types (`MD`, `AI_PEOPLE`, `AI_VEHICLE`, `AI_DOG_CAT`, …);
/// anything else is motion: the camera saw something.
fn reolink_kind(kind: &str) -> CameraAlert {
    let names: Vec<String> = kind
        .split([',', '|', ' '])
        .filter(|s| !s.is_empty())
        .map(|s| s.trim().trim_start_matches("AI_").to_ascii_uppercase())
        .collect();
    if names.iter().all(|n| n == "TEST") && !names.is_empty() {
        return CameraAlert::Test;
    }
    let has = |any: &[&str]| names.iter().any(|n| any.contains(&n.as_str()));
    CameraAlert::Detected(if has(&["PEOPLE", "PERSON", "HUMAN", "FACE"]) {
        Detection::Person
    } else if has(&["VEHICLE", "CAR"]) {
        Detection::Vehicle
    } else if has(&["DOG_CAT", "PET", "ANIMAL"]) {
        Detection::Pet
    } else if has(&["VISITOR", "DOORBELL"]) {
        Detection::Visitor
    } else if has(&["CRY", "BABY_CRY"]) {
        Detection::Cry
    } else {
        Detection::Motion
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(kind: &str) -> Vec<u8> {
        format!(r#"{{"alarm":{{"alarmTime":"2026-10-12T02:56:57.000+0000","channel":0,"channelName":"Garden","device":"Garden","deviceModel":"E1 Pro","message":"m","name":"n","title":"t","type":"{kind}"}}}}"#).into_bytes()
    }

    #[test]
    fn the_e1_pro_test_message_is_a_test() {
        let fixture = include_bytes!("../../../../contracts/fixtures/alerts/reolink_test.json");
        assert_eq!(parse(fixture), Ok(CameraAlert::Test));
    }

    #[test]
    fn kinds_map_to_detections() {
        for (kind, want) in [
            ("MD", Detection::Motion),
            ("PEOPLE", Detection::Person),
            ("AI_PEOPLE", Detection::Person),
            ("VEHICLE", Detection::Vehicle),
            ("AI_DOG_CAT", Detection::Pet),
            ("VISITOR", Detection::Visitor),
            ("MD,PEOPLE", Detection::Person),
            ("SOMETHING_NEW", Detection::Motion),
        ] {
            assert_eq!(parse(&body(kind)), Ok(CameraAlert::Detected(want)), "{kind}");
        }
    }

    #[test]
    fn anything_else_is_refused() {
        for bad in [&b""[..], b"{}", b"[]", b"{\"alarm\":{}}", b"not json", b"{\"alarm\":{\"type\":3}}"] {
            assert_eq!(parse(bad), Err(WebhookError::Unknown), "{}", String::from_utf8_lossy(bad));
        }
        assert_eq!(parse(&vec![b' '; MAX_BODY + 1]), Err(WebhookError::Unknown));
    }
}
