//! The camera's own card over the HTTPS API (2026-10-17): `GetHddInfo` for
//! its state and space, `GetRecV20` / `SetRecV20`'s `overwrite` for what
//! the camera does when it's full, and `Format`, which erases it.
//!
//! `Format` is Reolink's HTTP API command
//! (`[{"cmd":"Format","action":0,"param":{"HddInfo":{"id":[0]}}}]`, the
//! disk's `number` from `GetHddInfo`); reolink_aio 0.21.17 has no format.
//! **It's tested against a fake camera only**: never on the owner's card.
//! Reolink records both streams to the card, with no setting to choose
//! (the card's files are `GET …/recordings?stream=main|sub`).

use std::time::Duration;

use camstead_core::api::StreamId;
use camstead_core::card::{CameraCard, CardPatch, CardState, FormatRequest};
use camstead_core::driver::DriverError;
use serde_json::{Value, json};

use crate::http::HttpApi;
use crate::settings::safe_error;

/// How long the camera may take to answer `Format` (it answers when it's
/// done; a big card's quick format takes seconds).
const FORMAT_WAIT: Duration = Duration::from_secs(120);
/// After `Format`, how long the card may take to be mounted again, and
/// how often it's asked.
const REMOUNT_WAIT: Duration = Duration::from_secs(60);
const REMOUNT_POLL: Duration = Duration::from_secs(2);

/// The first disk `GetHddInfo` lists (a camera has one card slot).
fn disk(hdd: &Value) -> Option<&Value> {
    hdd["HddInfo"].as_array().and_then(|d| d.first())
}

/// The card from `GetHddInfo`'s value and `GetRecV20`'s full reply.
pub fn parse(hdd: &Value, rec: Option<&Value>) -> CameraCard {
    let d = disk(hdd);
    let state = match d {
        None => CardState::None,
        Some(d) if d["format"].as_i64() == Some(0) => CardState::Unformatted,
        Some(d) if d["mount"].as_i64() == Some(0) => CardState::Unmounted,
        Some(_) => CardState::Ready,
    };
    let mib = |key: &str| d.and_then(|d| d[key].as_u64());
    let overwrite = rec.and_then(|r| {
        let ranged = r["range"]["Rec"]["overwrite"] == "boolean";
        let v = r["value"]["Rec"]["overwrite"].as_i64().filter(|v| matches!(v, 0 | 1))?;
        ranged.then_some(v == 1)
    });
    CameraCard {
        revision: String::new(),
        state,
        capacity_mib: if state == CardState::None { None } else { mib("capacity") },
        free_mib: if state == CardState::None { None } else { mib("size") },
        overwrite,
        streams: vec![StreamId::Main, StreamId::Sub],
    }
    .sealed()
}

/// One read: the card, and the raw replies a write edits.
struct Read {
    card: CameraCard,
    hdd: Value,
    rec: Option<Value>,
}

async fn read(http: &HttpApi, channel: u8) -> Result<Read, DriverError> {
    let cmds = [("GetHddInfo", 0, json!({})), ("GetRecV20", 1, json!({ "channel": channel }))];
    let mut replies = http.batch(&cmds).await.map_err(safe_error)?.into_iter();
    let hdd = replies
        .next()
        .ok_or_else(|| DriverError::Offline("camera settings unavailable".into()))?
        .map_err(safe_error)?["value"]
        .clone();
    let rec = match replies.next() {
        Some(Ok(r)) => Some(r),
        Some(Err(e)) => match safe_error(e) {
            DriverError::Unsupported(_) => None,
            other => return Err(other),
        },
        None => None,
    };
    Ok(Read {
        card: parse(&hdd, rec.as_ref()),
        hdd,
        rec,
    })
}

pub async fn get(http: &HttpApi, channel: u8) -> Result<CameraCard, DriverError> {
    Ok(read(http, channel).await?.card)
}

/// Overwrite when full: `SetRecV20` with the camera's whole `Rec` and only
/// `overwrite` changed (its schedule and the rest as they were).
pub async fn set(http: &HttpApi, channel: u8, patch: &CardPatch) -> Result<CameraCard, DriverError> {
    let r = read(http, channel).await?;
    r.card.check(patch)?;
    if let Some(on) = patch.overwrite
        && r.card.overwrite != Some(on)
    {
        let mut value = r.rec.as_ref().map(|rec| rec["value"].clone()).unwrap_or(Value::Null);
        value["Rec"]["overwrite"] = json!(u8::from(on));
        if let Some(schedule) = value["Rec"]["schedule"].as_object_mut() {
            schedule.insert("channel".into(), json!(channel));
        }
        http.cmd("SetRecV20", 0, value).await.map_err(safe_error)?;
    }
    let after = get(http, channel).await?;
    if !after.shows(patch) {
        return Err(DriverError::SettingChanged);
    }
    Ok(after)
}

/// Formats the card `req` names: **every recording on it goes**. A fresh
/// read first (the card the owner saw, still in), then `Format`, then the
/// card is read until it's mounted again.
pub async fn format(http: &HttpApi, channel: u8, req: &FormatRequest) -> Result<CameraCard, DriverError> {
    let r = read(http, channel).await?;
    r.card.check_format(req)?;
    let id = disk(&r.hdd).and_then(|d| d["number"].as_i64()).unwrap_or(0);
    tracing::warn!(disk = id, "formatting the camera's card: every recording on it goes");
    http.cmd_within("Format", 0, json!({ "HddInfo": { "id": [id] } }), FORMAT_WAIT)
        .await
        .map_err(|e| match safe_error(e) {
            // No answer: it may still be formatting. Reload, never again.
            DriverError::Offline(_) => DriverError::Offline("the camera didn't answer the format; reload to check".into()),
            other => other,
        })?;
    let started = std::time::Instant::now();
    loop {
        match get(http, channel).await {
            Ok(card) if card.state == CardState::Ready || started.elapsed() >= REMOUNT_WAIT => return Ok(card),
            Err(e) if started.elapsed() >= REMOUNT_WAIT => return Err(e),
            _ => tokio::time::sleep(REMOUNT_POLL).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_e1_pro_s_card_reads_as_ready_with_overwrite_on() {
        // GetHddInfo and GetRecV20 as the E1 Pro answers (fw 3.1.0.4417,
        // 2026-10-17; the schedule trimmed).
        let hdd = json!({"HddInfo":[{"capacity":488095,"format":1,"mount":1,"number":0,"size":304570,"storageType":2}]});
        let rec = json!({"value":{"Rec":{"enable":1,"overwrite":1,"postRec":"15 Seconds","preRec":1,"schedule":{"channel":0,"table":{"MD":"1"}}}},
                         "range":{"Rec":{"enable":"boolean","overwrite":"boolean","preRec":"boolean"}}});
        let card = parse(&hdd, Some(&rec));
        assert_eq!(card.state, CardState::Ready);
        assert_eq!(
            (card.capacity_mib, card.free_mib, card.overwrite),
            (Some(488_095), Some(304_570), Some(true))
        );
        assert_eq!(card.streams, vec![StreamId::Main, StreamId::Sub]);
        // Without GetRecV20's range the switch isn't offered.
        assert_eq!(parse(&hdd, None).overwrite, None);
    }

    #[test]
    fn states_follow_format_and_mount() {
        let one = |format: i64, mount: i64| json!({"HddInfo":[{"capacity":30436,"format":format,"mount":mount,"number":0,"size":0}]});
        assert_eq!(parse(&one(0, 0), None).state, CardState::Unformatted);
        assert_eq!(parse(&one(1, 0), None).state, CardState::Unmounted);
        let none = parse(&json!({"HddInfo":[]}), None);
        assert_eq!((none.state, none.capacity_mib), (CardState::None, None));
    }
}
