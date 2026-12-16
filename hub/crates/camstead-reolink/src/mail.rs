//! The camera's own alert mails over the HTTPS API: `GetEmailV20` (with
//! its ranges, `action: 1`), `SetEmailV20`, `TestEmail` (Reolink's Camera
//! HTTP API guide v8, §3.3.7–3.3.9).
//!
//! Read from the E1 Pro (fw 3.1.0.4417, 2026-10-17;
//! docs/qa/2026-10-17-email-ftp):
//! - The login (`userName`, the sender's address too) and the recipients
//!   (`addr1`…`addr3`) read back masked (`ca**ra@…`), the password as
//!   `***********`. Writes send only what changed: a `SetEmailV20` without
//!   a field keeps it (the password included), so nothing masked is ever
//!   written back.
//! - `ssl` 1 is STARTTLS on a plain port.
//! - `attachmentType` 0, 1, 2 and 3 are all kept, but its range is `1`:
//!   with 1, person and motion mails came with a JPEG within seconds; with
//!   2 (video) a real person event sent no mail at all. So the range is
//!   the highest the camera offers, whatever `supportVideo` (1) says.
//! - `TestEmail` with the object as read (masked) mails with the saved
//!   login: the test checks what's saved.
//! - The schedule table's weeks say which detections mail.

use std::time::Duration;

use camstead_core::delivery::{CameraEmail, CameraEmailPatch, EmailAttachment, TestOutcome};
use camstead_core::driver::DriverError;
use serde_json::{Map, Value, json};

use crate::http::HttpApi;
use crate::settings::safe_error;

/// A test mail waits as long as the camera tries the server.
const TEST_WAIT: Duration = Duration::from_secs(45);
/// The camera's "email network err": it couldn't reach the server or speak
/// to it.
const RSP_NETWORK: i64 = -483;

const ATTACHMENTS: [(i64, EmailAttachment); 3] = [
    (0, EmailAttachment::None),
    (1, EmailAttachment::Picture),
    (2, EmailAttachment::Video),
];

/// `"30 Seconds"`, `"1 Minute"`, `"5 Minutes"`… in seconds.
fn interval_seconds(text: &str) -> Option<u32> {
    let (n, unit) = text.trim().split_once(' ')?;
    let n: u32 = n.parse().ok()?;
    let unit = unit.trim().to_ascii_lowercase();
    let per = match unit.trim_end_matches('s') {
        "second" => 1,
        "minute" => 60,
        "hour" => 3600,
        _ => return None,
    };
    n.checked_mul(per)
}

/// The camera's own words for `seconds`, from its range (or the guide's).
fn interval_text(range: &Value, seconds: u32) -> Option<String> {
    let known = ["30 Seconds", "1 Minute", "5 Minutes", "10 Minutes", "30 Minutes"];
    let choices: Vec<String> = match range["interval"].as_array() {
        Some(list) => list.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
        None => known.iter().map(|s| (*s).to_string()).collect(),
    };
    choices.into_iter().find(|c| interval_seconds(c) == Some(seconds))
}

const SLOTS: [&str; 3] = ["addr1", "addr2", "addr3"];

/// The typed settings from a `GetEmailV20` reply with ranges.
pub(crate) fn parse(reply: &Value) -> Option<CameraEmail> {
    let v = reply["value"].get("Email")?;
    let r = &reply["range"]["Email"];
    let text = |k: &str| v[k].as_str().unwrap_or_default().to_string();
    // The range's number is the highest choice; without one, video only
    // where the camera says it can.
    let highest = r["attachmentType"]
        .as_i64()
        .unwrap_or(if v["supportVideo"].as_i64() == Some(1) { 2 } else { 1 });
    let attachments: Vec<EmailAttachment> = ATTACHMENTS.iter().filter(|(code, _)| *code <= highest).map(|(_, a)| *a).collect();
    let attachment = v["attachmentType"]
        .as_i64()
        .and_then(|n| ATTACHMENTS.iter().find(|(code, _)| *code == n).map(|(_, a)| *a));
    let intervals: Vec<u32> = match r["interval"].as_array() {
        Some(list) => list.iter().filter_map(|t| t.as_str().and_then(interval_seconds)).collect(),
        None => vec![30, 60, 300, 600],
    };
    Some(
        CameraEmail {
            revision: String::new(),
            enabled: v["enable"].as_i64() == Some(1),
            server: text("smtpServer"),
            port: v["smtpPort"].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(0),
            tls: v["ssl"].as_i64() == Some(1),
            username: text("userName"),
            has_password: !text("password").is_empty(),
            sender_name: text("nickName"),
            recipients: SLOTS.iter().filter(|k| v.get(**k).is_some()).map(|k| text(k)).collect(),
            attachment,
            attachments,
            interval_seconds: v["interval"].as_str().and_then(interval_seconds).unwrap_or(0),
            intervals,
            schedule: crate::weeks::read(&v["schedule"]["table"], false),
            masked: true,
        }
        .sealed(),
    )
}

async fn read(http: &HttpApi, channel: u8) -> Result<(CameraEmail, Value), DriverError> {
    let reply = http
        .cmd_full("GetEmailV20", 1, json!({ "channel": channel }))
        .await
        .map_err(safe_error)?;
    let email = parse(&reply).ok_or_else(|| DriverError::Unsupported("camera email".into()))?;
    Ok((email, reply))
}

pub async fn get(http: &HttpApi, channel: u8) -> Result<CameraEmail, DriverError> {
    Ok(read(http, channel).await?.0)
}

/// The fields of `SetEmailV20` that make `patch` so, only those that
/// change; `None` when nothing does. Nothing masked is in it unless the
/// patch replaces it.
pub(crate) fn edit(reply: &Value, current: &CameraEmail, channel: u8, patch: &CameraEmailPatch) -> Option<Value> {
    let v = &reply["value"]["Email"];
    let r = &reply["range"]["Email"];
    let mut out = Map::new();
    let mut put = |k: &str, value: Value| {
        if v[k] != value {
            out.insert(k.to_string(), value);
        }
    };
    if let Some(on) = patch.enabled {
        put("enable", json!(u8::from(on)));
    }
    if let Some(s) = &patch.server {
        put("smtpServer", json!(s));
    }
    if let Some(p) = patch.port {
        put("smtpPort", json!(p));
    }
    if let Some(tls) = patch.tls {
        put("ssl", json!(u8::from(tls)));
    }
    if let Some(name) = &patch.sender_name {
        put("nickName", json!(name));
    }
    if let Some(a) = patch.attachment
        && current.attachment != Some(a)
        && let Some((code, _)) = ATTACHMENTS.iter().find(|(_, x)| *x == a)
    {
        put("attachmentType", json!(code));
    }
    if let Some(s) = patch.interval_seconds
        && s != current.interval_seconds
        && let Some(t) = interval_text(r, s)
    {
        put("interval", json!(t));
    }
    // Masked on the camera: written only when replaced, even with the same
    // text.
    if let Some(u) = &patch.username {
        out.insert("userName".into(), json!(u));
    }
    if let Some(p) = &patch.password {
        out.insert("password".into(), json!(p));
    }
    if let Some(slots) = &patch.recipients {
        let keys = SLOTS.iter().filter(|k| v.get(**k).is_some());
        for (k, slot) in keys.zip(slots) {
            if let Some(addr) = slot {
                out.insert((*k).to_string(), json!(addr));
            }
        }
    }
    if let Some(weeks) = &patch.schedule {
        let after = crate::weeks::edited(&v["schedule"], channel, weeks);
        if after["table"] != v["schedule"]["table"] {
            out.insert("schedule".into(), after);
        }
    }
    (!out.is_empty()).then_some(Value::Object(out))
}

pub async fn set(http: &HttpApi, channel: u8, patch: &CameraEmailPatch) -> Result<CameraEmail, DriverError> {
    let (current, reply) = read(http, channel).await?;
    current.check(patch)?;
    if let Some(changes) = edit(&reply, &current, channel, patch) {
        http.cmd("SetEmailV20", 0, json!({ "Email": changes })).await.map_err(safe_error)?;
    }
    let (after, _) = read(http, channel).await?;
    if !after.shows(patch) {
        return Err(DriverError::SettingChanged);
    }
    Ok(after)
}

/// The test object: what the camera has (masked, so it mails with its own
/// saved login), without the schedule and the read-only `support*` fields.
pub(crate) fn test_param(reply: &Value) -> Value {
    let mut v = reply["value"]["Email"].as_object().cloned().unwrap_or_default();
    v.retain(|k, _| k != "schedule" && !k.starts_with("support"));
    json!({ "Email": v })
}

/// The camera's own test mail, with what it has saved.
pub async fn test(http: &HttpApi, channel: u8) -> Result<TestOutcome, DriverError> {
    let (current, reply) = read(http, channel).await?;
    if current.server.is_empty() || current.recipients.iter().all(String::is_empty) {
        return Err(DriverError::InvalidSetting("a server and a recipient first".into()));
    }
    match http.cmd_within("TestEmail", 0, test_param(&reply), TEST_WAIT).await {
        Ok(_) => Ok(TestOutcome::sent()),
        Err(crate::Error::Api { code: RSP_NETWORK, .. }) => Ok(TestOutcome::failed("unreachable")),
        Err(crate::Error::Api { .. }) => Ok(TestOutcome::failed("failed")),
        Err(e) => Err(safe_error(e)),
    }
}

#[cfg(test)]
mod tests {
    use camstead_core::delivery::{AlarmWeek, Trigger};

    use super::*;

    /// The E1 Pro's `GetEmailV20` (action 1) after a test login was set
    /// (fw 3.1.0.4417, 2026-10-17), with test values.
    fn e1_pro() -> Value {
        let (on, off) = ("1".repeat(168), "0".repeat(168));
        json!({
            "cmd": "GetEmailV20", "code": 0,
            "range": {"Email": {
                "addr1": {"maxLen": 127}, "addr2": {"maxLen": 127}, "addr3": {"maxLen": 127}, "attachmentType": 1,
                "enable": "boolean", "interval": ["30 Seconds", "1 Minute", "5 Minutes", "10 Minutes", "30 Minutes"],
                "nickName": {"maxLen": 127}, "password": {"maxLen": 127}, "smtpPort": {"max": 65535, "min": 1},
                "smtpServer": {"maxLen": 127}, "ssl": "boolean", "textType": 1, "userName": {"maxLen": 127}}},
            "value": {"Email": {
                "addr1": "o***r@qa.test", "addr2": "", "addr3": "", "attachmentType": 1, "enable": 1,
                "interval": "30 Seconds", "nickName": "QA camera", "password": "***********",
                "schedule": {"channel": 0, "table": {"AI_DOG_CAT": on, "AI_PEOPLE": on, "MD": on, "TIMING": off}},
                "smtpPort": 18925, "smtpServer": "192.168.1.223", "ssl": 0, "supportTextType": 1, "supportVideo": 1,
                "textType": 1, "userName": "ca**ra@qa.test"}}
        })
    }

    fn empty(e: &CameraEmail) -> CameraEmailPatch {
        CameraEmailPatch {
            revision: e.revision.clone(),
            enabled: None,
            server: None,
            port: None,
            tls: None,
            username: None,
            password: None,
            sender_name: None,
            recipients: None,
            attachment: None,
            interval_seconds: None,
            schedule: None,
        }
    }

    #[test]
    fn reads_the_e1_pro() {
        let e = parse(&e1_pro()).unwrap();
        assert!(e.enabled && !e.tls && e.has_password && e.masked);
        assert_eq!((e.server.as_str(), e.port), ("192.168.1.223", 18925));
        assert_eq!(e.recipients, vec!["o***r@qa.test", "", ""]);
        assert_eq!(e.attachment, Some(EmailAttachment::Picture));
        assert_eq!(
            e.attachments,
            vec![EmailAttachment::None, EmailAttachment::Picture],
            "its range is 1, whatever supportVideo says"
        );
        // A camera whose range offers video.
        let mut video = e1_pro();
        video["range"]["Email"]["attachmentType"] = json!(2);
        assert_eq!(parse(&video).unwrap().attachments.len(), 3);
        assert_eq!((e.interval_seconds, e.intervals.clone()), (30, vec![30, 60, 300, 600, 1800]));
        assert_eq!(
            e.schedule.iter().map(|w| w.trigger).collect::<Vec<_>>(),
            vec![Trigger::Motion, Trigger::Person, Trigger::Pet]
        );
        assert!(!e.revision.is_empty());
        // A reset camera: no password, no login.
        let mut reset = e1_pro();
        reset["value"]["Email"]["password"] = json!("");
        reset["value"]["Email"]["userName"] = json!("");
        let r = parse(&reset).unwrap();
        assert!(!r.has_password && r.username.is_empty());
        assert_ne!(r.revision, e.revision);
    }

    #[test]
    fn writes_only_what_changes_and_never_a_mask() {
        let reply = e1_pro();
        let e = parse(&reply).unwrap();
        assert_eq!(edit(&reply, &e, 0, &empty(&e)), None);
        let mut p = empty(&e);
        p.server = Some("192.168.1.223".into()); // the same: not sent
        p.tls = Some(true);
        p.interval_seconds = Some(300);
        p.attachment = Some(EmailAttachment::None);
        p.recipients = Some(vec![None, Some("second@qa.test".into()), None]);
        p.schedule = Some(vec![AlarmWeek::never(Trigger::Pet)]);
        let out = edit(&reply, &e, 0, &p).unwrap();
        let mut keys: Vec<&str> = out.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, vec!["addr2", "attachmentType", "interval", "schedule", "ssl"]);
        assert_eq!((out["ssl"].as_i64(), out["attachmentType"].as_i64()), (Some(1), Some(0)));
        assert_eq!(out["interval"], "5 Minutes");
        assert_eq!(out["schedule"]["table"]["AI_DOG_CAT"], "0".repeat(168));
        assert_eq!(
            out["schedule"]["table"]["MD"],
            "1".repeat(168),
            "the whole table, the rest as it was"
        );
        assert!(out.get("password").is_none() && out.get("userName").is_none() && out.get("addr1").is_none());
        // A new password and login go as given.
        let mut p = empty(&e);
        p.password = Some("qa-pass-1234".into());
        p.username = Some("camera@qa.test".into());
        let out = edit(&reply, &e, 0, &p).unwrap();
        assert_eq!(
            (out["password"].as_str(), out["userName"].as_str()),
            (Some("qa-pass-1234"), Some("camera@qa.test"))
        );
    }

    #[test]
    fn the_test_sends_what_the_camera_has() {
        let param = test_param(&e1_pro());
        let v = &param["Email"];
        assert_eq!(v["password"], "***********", "masked: the camera uses its own");
        assert!(v.get("schedule").is_none() && v.get("supportVideo").is_none());
        assert_eq!(v["smtpServer"], "192.168.1.223");
    }

    #[test]
    fn intervals_in_the_cameras_words() {
        assert_eq!(interval_seconds("30 Seconds"), Some(30));
        assert_eq!(interval_seconds("1 Minute"), Some(60));
        assert_eq!(interval_seconds("10 Minutes"), Some(600));
        assert_eq!(interval_seconds("soon"), None);
        let r = &e1_pro()["range"]["Email"];
        assert_eq!(interval_text(r, 1800).as_deref(), Some("30 Minutes"));
        assert_eq!(interval_text(r, 45), None);
    }
}
