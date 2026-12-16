//! `POST /v1/relay/push` (`contracts/push.md`).
//!
//! 1. Per-IP limit (cheap guard before any crypto).
//! 2. The hub's signature ([`hub_auth::verify`]): a key registered through
//!    the rendezvous, a timestamp within ±300 s, Ed25519 over
//!    `camstead-push:<timestamp>:<hex SHA-256 of the raw body>`
//!    ([`push_signing_input`]), so a captured request dies with its window.
//! 3. A body already answered (same digest, same hub, 7 days) gets the
//!    stored answer and nothing is re-sent, whatever its timestamp: hub
//!    retries are idempotent and a replay inside the window sends nothing.
//! 4. Limits per hub: 20 messages a minute, 500 a day; 60 and 5000 when
//!    the hub's owner account has higher alert limits (Plus, ADR 0016;
//!    [`PushState::plans`]). The first messages that fit are sent, the rest
//!    come back `rate_limited`; if none fit the answer is `429` with
//!    `Retry-After`.
//! 5. Each message goes to FCM; dead tokens come back `invalid_token`.
//!
//! Hub state lives in `camstead-hubs-{env}` (keys, `RL#push_*` counters,
//! `IDEM#push#…` answers).

use std::sync::Arc;

use camstead_domain::push::{
    PushMessage, PushPriority, PushRequest, PushResponse, PushResult, PushStatus,
    push_signing_input,
};
use camstead_plans::HubPlans;
use camstead_platform::Response;
use camstead_platform::body::json;
use camstead_platform::clock::Clock;
use camstead_platform::ed25519;
use camstead_platform::error::ApiError;
use camstead_platform::idempotency::Idempotency;
use camstead_platform::ids::sha256_hex;
use camstead_platform::rate_limit::RateLimiter;
use camstead_platform::router::{Ctx, Router};
use camstead_rendezvous::HubKeys;
use serde_json::{Value, json};

use crate::fcm::{FcmSender, SendOutcome};
use crate::hub_auth;

/// Title shown until the app decrypts the payload and replaces it.
pub const GENERIC_TITLE: &str = "Camstead";
/// FCM's maximum TTL (28 days).
pub const MAX_TTL_SECS: u32 = 28 * 24 * 3600;
/// When the hub doesn't say.
pub const DEFAULT_TTL_SECS: u32 = 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PushLimits {
    pub per_minute: u32,
    pub per_day: u32,
    /// For a hub whose owner account has higher alert limits (Plus,
    /// ADR 0016; [`PushState::plans`]).
    pub plus_per_minute: u32,
    pub plus_per_day: u32,
    /// Messages per request.
    pub max_batch: usize,
    /// Allowed clock difference for `X-Camstead-Timestamp`.
    pub timestamp_window_secs: i64,
    /// Requests per source IP per minute (signed or not).
    pub per_ip_minute: u32,
}

impl Default for PushLimits {
    fn default() -> Self {
        Self {
            per_minute: 20,
            per_day: 500,
            plus_per_minute: 60,
            plus_per_day: 5000,
            max_batch: 100,
            timestamp_window_secs: 300,
            per_ip_minute: 600,
        }
    }
}

impl PushLimits {
    /// `(per minute, per day)` for a hub.
    pub fn for_hub(&self, higher: bool) -> (u32, u32) {
        if higher {
            (self.plus_per_minute, self.plus_per_day)
        } else {
            (self.per_minute, self.per_day)
        }
    }
}

pub struct PushState {
    pub hub_keys: Arc<dyn HubKeys>,
    pub fcm: Arc<dyn FcmSender>,
    /// On the hubs table.
    pub rate: RateLimiter,
    /// On the hubs table.
    pub answers: Idempotency,
    pub clock: Arc<dyn Clock>,
    pub limits: PushLimits,
    /// Which hubs get higher alert limits (their owner's plan). `None`: the
    /// self-hosted helper, where every hub has the free limits.
    pub plans: Option<Arc<HubPlans>>,
}

/// Whether `hub_id` gets its owner's higher alert limits.
pub async fn higher_limits(plans: Option<&HubPlans>, hub_id: &str) -> bool {
    match plans {
        Some(p) => p.higher_alert_limits(hub_id).await,
        None => false,
    }
}

type C = Ctx<PushState>;

pub fn router(state: Arc<PushState>) -> Router<PushState> {
    Router::new(state)
        .post("/v1/relay/push", push)
        .limit(512 * 1024)
}

/// The bytes a hub signs (re-exported from the domain crate so hubs and
/// tests use the exact same format).
pub fn signing_input(timestamp: &str, body: &[u8]) -> String {
    push_signing_input(timestamp, body)
}

/// Checks a request's shape before anything is counted or sent.
pub fn validate(req: &PushRequest, limits: &PushLimits) -> Result<(), ApiError> {
    if req.messages.is_empty() || req.messages.len() > limits.max_batch {
        return Err(ApiError::bad_request(format!(
            "Send 1 to {} messages",
            limits.max_batch
        )));
    }
    for m in &req.messages {
        if m.token.is_empty() || m.token.len() > 4096 || m.token.contains(char::is_whitespace) {
            return Err(ApiError::bad_request("Invalid token"));
        }
        if m.collapse_key
            .as_ref()
            .is_some_and(|k| k.is_empty() || k.len() > 64)
        {
            return Err(ApiError::bad_request("Invalid collapseKey"));
        }
        if m.ttl_seconds.is_some_and(|t| t > MAX_TTL_SECS) {
            return Err(ApiError::bad_request("ttlSeconds too large"));
        }
        // ephemeral key (32) + nonce (12) + tag (16) + a plaintext of 12 bytes
        // or more (contracts/push.md), and FCM's 4 KB data limit.
        let ok = m.ciphertext.len() <= 3072
            && ed25519::decode_b64url(&m.ciphertext).is_some_and(|b| b.len() >= 72);
        if !ok {
            return Err(ApiError::bad_request("Invalid ciphertext"));
        }
    }
    Ok(())
}

/// The FCM HTTP v1 `message` for one push. Android gets a data-only
/// message (the app decrypts and shows it); iOS gets a generic alert with
/// `mutable-content`, which the Notification Service Extension replaces.
pub fn fcm_message(m: &PushMessage, now_secs: i64) -> Value {
    let ttl = m.ttl_seconds.unwrap_or(DEFAULT_TTL_SECS).min(MAX_TTL_SECS);
    let high = m.priority == PushPriority::High;
    let mut android = json!({
        "priority": if high { "HIGH" } else { "NORMAL" },
        "ttl": format!("{ttl}s"),
    });
    let mut apns_headers = json!({
        "apns-priority": if high { "10" } else { "5" },
        "apns-push-type": "alert",
        "apns-expiration": (now_secs + i64::from(ttl)).to_string(),
    });
    if let Some(key) = &m.collapse_key {
        android["collapse_key"] = json!(key);
        apns_headers["apns-collapse-id"] = json!(key);
    }
    json!({
        "token": m.token,
        "data": { "v": "1", "ciphertext": m.ciphertext },
        "android": android,
        "apns": {
            "headers": apns_headers,
            "payload": { "aps": { "alert": { "title": GENERIC_TITLE }, "mutable-content": 1 } },
        },
    })
}

fn status_of(outcome: SendOutcome) -> PushStatus {
    match outcome {
        SendOutcome::Sent(_) => PushStatus::Sent,
        SendOutcome::InvalidToken => PushStatus::InvalidToken,
        SendOutcome::Failed(e) => {
            tracing::warn!(error = %e, "push failed");
            PushStatus::Failed
        }
        SendOutcome::Disabled => PushStatus::Failed,
    }
}

async fn push(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let now = st.clock.now_secs();
    st.rate
        .hit("push_ip", ctx.source_ip(), st.limits.per_ip_minute, 60, now)
        .await?;

    let body = ctx.req.body();
    let hub_id = hub_auth::verify(
        st.hub_keys.as_ref(),
        ctx.headers(),
        body,
        now,
        st.limits.timestamp_window_secs,
    )
    .await?;

    let digest = sha256_hex(body);
    if let Some(previous) = st
        .answers
        .get::<PushResponse>("push", &hub_id, &digest)
        .await?
    {
        tracing::info!(hub = %hub_id, "push: replay answered from record");
        return json(&previous);
    }

    let req: PushRequest = ctx.json()?;
    validate(&req, &st.limits)?;
    let n = req.messages.len() as u32;
    let (per_minute, per_day) = st
        .limits
        .for_hub(higher_limits(st.plans.as_deref(), &hub_id).await);
    let minute = st
        .rate
        .take("push_min", &hub_id, n, per_minute, 60, now)
        .await?;
    if minute.allowed == 0 {
        return Err(ApiError::rate_limited(minute.retry_after));
    }
    let day = st
        .rate
        .take("push_day", &hub_id, minute.allowed, per_day, 86_400, now)
        .await?;
    if day.allowed == 0 {
        return Err(ApiError::rate_limited(day.retry_after));
    }
    let allowed = day.allowed as usize;

    let sends = req.messages[..allowed].iter().map(|m| {
        let message = fcm_message(m, now);
        let fcm = st.fcm.clone();
        async move { status_of(fcm.send(&message).await) }
    });
    let mut results: Vec<PushResult> = futures::future::join_all(sends)
        .await
        .into_iter()
        .map(|status| PushResult { status })
        .collect();
    results.extend((allowed..req.messages.len()).map(|_| PushResult {
        status: PushStatus::RateLimited,
    }));
    let sent = results
        .iter()
        .filter(|r| r.status == PushStatus::Sent)
        .count();
    let response = PushResponse { results };
    st.answers
        .store("push", &hub_id, &digest, &response, now)
        .await?;
    tracing::info!(hub = %hub_id, messages = n, allowed, sent, "push relayed");
    json(&response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use camstead_domain::push::PushProvider;

    fn msg() -> PushMessage {
        PushMessage {
            provider: PushProvider::Fcm,
            token: "tok".into(),
            priority: PushPriority::High,
            collapse_key: Some("camera-1".into()),
            ttl_seconds: Some(600),
            ciphertext: ed25519::encode_b64url(&[7u8; 100]),
        }
    }

    #[test]
    fn fcm_message_shape() {
        let m = fcm_message(&msg(), 1_000);
        assert_eq!(m["token"], "tok");
        assert_eq!(m["data"]["ciphertext"], msg().ciphertext);
        assert_eq!(m["android"]["priority"], "HIGH");
        assert_eq!(m["android"]["ttl"], "600s");
        assert_eq!(m["android"]["collapse_key"], "camera-1");
        assert!(
            m["android"].get("notification").is_none(),
            "data-only on Android"
        );
        assert_eq!(m["apns"]["headers"]["apns-collapse-id"], "camera-1");
        assert_eq!(m["apns"]["headers"]["apns-expiration"], "1600");
        assert_eq!(m["apns"]["payload"]["aps"]["mutable-content"], 1);
        assert_eq!(m["apns"]["payload"]["aps"]["alert"]["title"], "Camstead");
        let mut low = msg();
        low.priority = PushPriority::Normal;
        low.collapse_key = None;
        low.ttl_seconds = None;
        let m = fcm_message(&low, 0);
        assert_eq!(m["android"]["priority"], "NORMAL");
        assert_eq!(m["apns"]["headers"]["apns-priority"], "5");
        assert_eq!(m["android"]["ttl"], "3600s");
        assert!(m["android"].get("collapse_key").is_none());
    }

    #[test]
    fn validation() {
        let limits = PushLimits::default();
        let ok = PushRequest {
            messages: vec![msg()],
        };
        assert!(validate(&ok, &limits).is_ok());
        assert!(validate(&PushRequest { messages: vec![] }, &limits).is_err());
        assert!(
            validate(
                &PushRequest {
                    messages: vec![msg(); 101]
                },
                &limits
            )
            .is_err()
        );
        let mut bad = msg();
        bad.ciphertext = "short".into();
        assert!(
            validate(
                &PushRequest {
                    messages: vec![bad]
                },
                &limits
            )
            .is_err()
        );
        let mut bad = msg();
        bad.token = "has space".into();
        assert!(
            validate(
                &PushRequest {
                    messages: vec![bad]
                },
                &limits
            )
            .is_err()
        );
        let mut bad = msg();
        bad.ttl_seconds = Some(MAX_TTL_SECS + 1);
        assert!(
            validate(
                &PushRequest {
                    messages: vec![bad]
                },
                &limits
            )
            .is_err()
        );
    }

    #[test]
    fn signing_input_is_prefix_timestamp_and_hex_digest() {
        assert_eq!(
            signing_input("1759608912", b"abc"),
            "camstead-push:1759608912:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
