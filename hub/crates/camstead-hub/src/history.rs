//! Cloud alert history (`contracts/homes.md` §6: the last day free, 30 days
//! with Plus on the owner's account). Each alert the hub pushes is also sealed with the
//! hub's history key `H` (made here, kept in the database and in backups)
//! and left with Camstead cloud for the plan's days. Only owners and
//! admins get `H` (`GET /v1/hub/history`), so the cloud and everyone else
//! see only sealed entries, as with pushes.

use std::sync::{Arc, Mutex};

use aws_lc_rs::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::hmac;
use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use axum::Json;
use axum::extract::State;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use camstead_core::api::HistoryAccess;
use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use tracing::{debug, info, warn};

use crate::account::Homes;
use crate::api::Authed;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

pub(crate) const KEY_META: &str = "history_key";
/// How many days the cloud said the owner's plan keeps alerts.
const DAYS_META: &str = "history_days";
/// Plus keeps alerts 30 days (`alertHistoryDays`).
pub const DAYS: u32 = 30;
/// Free keeps the last day (ADR 0016, amendment 2026-12-04): what the hub
/// says until the cloud has answered an upload.
pub const FREE_DAYS: u32 = 1;
/// The most days the hub believes a plan keeps (a year).
pub const MAX_DAYS: u32 = 366;

/// The days a cloud answer says, read safely: missing (a cloud from before
/// free history, Plus only) is [`DAYS`]; anything else is held to
/// [`FREE_DAYS`]..=[`MAX_DAYS`].
pub fn days_of(answer: &Value) -> u32 {
    match answer.get("days") {
        None | Some(Value::Null) => DAYS,
        Some(d) => d
            .as_u64()
            .map_or(FREE_DAYS, |d| u32::try_from(d).unwrap_or(MAX_DAYS).clamp(FREE_DAYS, MAX_DAYS)),
    }
}
/// After `403 plan_required` the hub waits this long before trying again.
pub const PAUSE: Duration = Duration::hours(1);

/// `base64url(HMAC-SHA256(H, "camstead-history-stream-v1"))`, 22 characters.
pub fn stream_of(key: &[u8]) -> String {
    let tag = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), b"camstead-history-stream-v1");
    URL_SAFE_NO_PAD.encode(tag.as_ref())[..22].to_string()
}

fn aad(hub_id: &str, id: &str) -> String {
    format!("camstead-history-v1:{hub_id}:{id}")
}

/// An entry's `sealed`: `base64url(nonce(12) || ChaCha20-Poly1305(H, nonce,
/// plaintext, aad = "camstead-history-v1:" + hubId + ":" + id))`.
pub fn seal(key: &[u8], hub_id: &str, id: &str, plaintext: &[u8]) -> anyhow::Result<String> {
    let sealing = LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, key).map_err(|_| anyhow::anyhow!("bad history key"))?);
    let mut nonce = [0u8; 12];
    SystemRandom::new().fill(&mut nonce).map_err(|_| anyhow::anyhow!("rng"))?;
    let mut buf = plaintext.to_vec();
    sealing
        .seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(aad(hub_id, id).as_bytes()), &mut buf)
        .map_err(|_| anyhow::anyhow!("seal"))?;
    let mut out = nonce.to_vec();
    out.extend_from_slice(&buf);
    Ok(URL_SAFE_NO_PAD.encode(out))
}

/// Opens an entry as a phone does (tests, tools).
pub fn open(key: &[u8], hub_id: &str, id: &str, sealed: &str) -> Option<Vec<u8>> {
    let raw = URL_SAFE_NO_PAD.decode(sealed).ok()?;
    if raw.len() < 12 + 16 {
        return None;
    }
    let (nonce, ct) = raw.split_at(12);
    let opening = LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, key).ok()?);
    let mut buf = ct.to_vec();
    let plain = opening
        .open_in_place(
            Nonce::try_assume_unique_for_key(nonce).ok()?,
            Aad::from(aad(hub_id, id).as_bytes()),
            &mut buf,
        )
        .ok()?;
    Some(plain.to_vec())
}

/// The hub's alert history: its key, and uploads.
pub struct History {
    homes: Arc<Homes>,
    /// No uploads before then (the plan doesn't include history).
    paused_until: Mutex<Option<DateTime<Utc>>>,
}

impl History {
    pub fn new(homes: Arc<Homes>) -> Self {
        Self {
            homes,
            paused_until: Mutex::new(None),
        }
    }

    /// `H`, made on first use.
    pub fn key(&self) -> anyhow::Result<[u8; 32]> {
        let store = self.homes.store();
        if let Some(raw) = store.meta(KEY_META)?
            && let Ok(key) = URL_SAFE_NO_PAD.decode(raw.trim())
            && let Ok(key) = <[u8; 32]>::try_from(key)
        {
            return Ok(key);
        }
        let mut key = [0u8; 32];
        SystemRandom::new().fill(&mut key).map_err(|_| anyhow::anyhow!("rng"))?;
        store.set_meta(KEY_META, &URL_SAFE_NO_PAD.encode(key))?;
        Ok(key)
    }

    fn paused(&self, now: DateTime<Utc>) -> bool {
        self.paused_until.lock().expect("poisoned").is_some_and(|t| now < t)
    }

    /// How many days the owner's plan keeps alerts, as the cloud last said
    /// ([`FREE_DAYS`] before it has).
    pub fn days(&self) -> u32 {
        self.homes
            .store()
            .meta(DAYS_META)
            .ok()
            .flatten()
            .and_then(|d| d.parse::<u32>().ok())
            .map_or(FREE_DAYS, |d| d.clamp(FREE_DAYS, MAX_DAYS))
    }

    /// Whether alerts go to the cloud now: linked, and not paused.
    pub fn enabled(&self) -> bool {
        self.homes.available() && self.homes.link().is_some() && !self.paused(self.homes.clock().now())
    }

    pub fn access(&self) -> anyhow::Result<HistoryAccess> {
        let key = self.key()?;
        Ok(HistoryAccess {
            key: URL_SAFE_NO_PAD.encode(key),
            stream: stream_of(&key),
            days: self.days(),
            enabled: self.enabled(),
        })
    }

    /// An alert was pushed: its plaintext (push v1, without a picture),
    /// sealed and uploaded in the background.
    pub fn record(self: &Arc<Self>, id: &str, at: DateTime<Utc>, plaintext: String) {
        if !self.enabled() {
            return;
        }
        let (history, id) = (Arc::clone(self), id.to_string());
        tokio::spawn(async move { history.upload(&id, at, &plaintext).await });
    }

    /// Seals one alert and leaves it (`POST /v1/homes/history`). True when
    /// the cloud took it.
    pub async fn upload(&self, id: &str, at: DateTime<Utc>, plaintext: &str) -> bool {
        let sealed = match self
            .key()
            .and_then(|k| Ok((stream_of(&k), seal(&k, self.homes.hub_id(), id, plaintext.as_bytes())?)))
        {
            Ok(s) => s,
            Err(e) => {
                warn!("alert history: {e}");
                return false;
            }
        };
        let (stream, sealed) = sealed;
        let body = json!({
            "stream": stream,
            "entries": [ { "id": id, "at": camstead_core::time::format(&at), "sealed": sealed } ],
        });
        match self.homes.call(reqwest::Method::POST, "/v1/homes/history", Some(&body)).await {
            Ok((status, answer)) if status < 300 => {
                debug!("alert left in the cloud history");
                // `{ "days" }`; a cloud from before free history answers
                // `204` only for Plus.
                let days = days_of(&answer);
                // Another number of days is another plan, bought or ended
                // where no app could tell the hub (the website).
                if days != self.days() {
                    self.homes.plan_moved.notify_one();
                }
                if let Err(e) = self.homes.store().set_meta(DAYS_META, &days.to_string()) {
                    warn!("alert history: {e}");
                }
                true
            }
            Ok((403, _)) => {
                let until = self.homes.clock().now() + PAUSE;
                info!("alert history isn't in this account's plan; trying again in an hour");
                *self.paused_until.lock().expect("poisoned") = Some(until);
                false
            }
            Ok((status, _)) => {
                warn!(status, "alert history: Camstead cloud answered");
                false
            }
            Err(e) => {
                debug!("alert history: {e}");
                false
            }
        }
    }
}

/// `GET /v1/hub/history` (owner, admin): the key and stream.
pub async fn get_history(State(s): State<AppState>, auth: Authed) -> ApiResult<Json<HistoryAccess>> {
    auth.manages()?;
    Ok(Json(s.history.access().map_err(ApiError::internal)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn the_cloud_days_are_held_to_a_sane_range() {
        use serde_json::json;
        assert_eq!(days_of(&Value::Null), DAYS, "a 204 from an older cloud");
        assert_eq!(days_of(&json!({})), DAYS);
        assert_eq!(days_of(&json!({ "days": 1 })), 1);
        assert_eq!(days_of(&json!({ "days": 30 })), 30);
        assert_eq!(days_of(&json!({ "days": 0 })), FREE_DAYS);
        assert_eq!(days_of(&json!({ "days": 5_000_000_000u64 })), MAX_DAYS);
        assert_eq!(days_of(&json!({ "days": -3 })), FREE_DAYS);
        assert_eq!(days_of(&json!({ "days": "30" })), FREE_DAYS);
    }

    #[test]
    fn the_contract_vector_opens() {
        let v: Value = serde_json::from_str(include_str!("../../../../contracts/fixtures/homes/history_vector.json")).unwrap();
        let key = URL_SAFE_NO_PAD.decode(v["key"].as_str().unwrap()).unwrap();
        assert_eq!(stream_of(&key), v["stream"]);
        let (hub, id) = (v["hubId"].as_str().unwrap(), v["entry"]["id"].as_str().unwrap());
        let plain = open(&key, hub, id, v["entry"]["sealed"].as_str().unwrap()).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&plain).unwrap(), v["plaintext"]);
        assert!(open(&key, hub, "another-entry", v["entry"]["sealed"].as_str().unwrap()).is_none());
        // What the hub seals opens the same way.
        let sealed = seal(&key, hub, id, b"{\"v\":1}").unwrap();
        assert_eq!(open(&key, hub, id, &sealed).unwrap(), b"{\"v\":1}");
        assert!(open(&[0u8; 32], hub, id, &sealed).is_none());
    }
}
