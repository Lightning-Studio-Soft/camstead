//! `POST /v1/relay/ice` (`contracts/relay.md`): TURN credentials for a
//! paired device the hub has accepted, and the home's relay status.
//!
//! 1. Per-IP limit (cheap guard before any crypto).
//! 2. The hub's signature ([`camstead_relay::hub_auth`], as for the push
//!    relay): `401 bad_signature`.
//! 3. 120 requests an hour per hub: `429 rate_limited`.
//! 4. The home's state this month ([`crate::status::decide`]); TURN
//!    credentials (tagged with the hub id; 6 h free, 24 h paid) only when it
//!    allows them, remembered for revocation. STUN always comes first.
//! 5. Free relay is only handed out while it's metered ([`unmetered`]), and
//!    within caps on hubs new to the relay (per source and overall) and on
//!    credentials per hub. Paid relay isn't held back by any of these.
//!
//! No TURN provider set up (no Cloudflare parameter): `unavailable`.

use std::sync::Arc;

use camstead_domain::relay::{IceConfig, RelayIceRequest, RelayStatus};
use camstead_domain::turn::IceServer;
use camstead_platform::Response;
use camstead_platform::body::json;
use camstead_platform::clock::Clock;
use camstead_platform::error::ApiError;
use camstead_platform::rate_limit::RateLimiter;
use camstead_platform::router::{Ctx, Router};
use camstead_relay::hub_auth;
use camstead_relay::turn::TurnProvider;
use camstead_rendezvous::HubKeys;
use chrono::Duration;

use crate::allowance::Allowances;
use crate::status::{CONTROL_BUDGET_BYTES, decide, month_key, previous_month_key};
use crate::store::{HubUsage, Issued, MeterState, MeteringStore};

pub const ICE_PATH: &str = "/v1/relay/ice";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IceLimits {
    /// Credential lifetime with paid relay.
    pub ttl_secs: u32,
    /// Credential lifetime with free relay.
    pub free_ttl_secs: u32,
    /// Requests per hub per hour.
    pub per_hour: u32,
    /// Requests per source IP per minute (signed or not).
    pub per_ip_minute: u32,
    /// Allowed clock difference for `X-Camstead-Timestamp`.
    pub timestamp_window_secs: i64,
    /// Relay after the allowance for controls (then credentials stop).
    pub control_bytes: u64,
    /// Free credentials per hub per hour. A hub asks every 5 minutes while
    /// someone watches, and once per phone and lifetime.
    pub free_per_hour: u32,
    /// Free hubs new to the relay per source address ([`Ctx::source_net`])
    /// per hour and per day. A home has one hub.
    pub new_per_ip_hour: u32,
    pub new_per_ip_day: u32,
    /// Free hubs new to the relay per hour, from anywhere.
    pub new_per_hour: u32,
    /// Free relay stops when usage was last read longer ago than this.
    pub meter_stale_secs: i64,
}

impl Default for IceLimits {
    fn default() -> Self {
        Self {
            ttl_secs: 86_400,
            free_ttl_secs: 6 * 3600,
            per_hour: 120,
            per_ip_minute: 600,
            timestamp_window_secs: hub_auth::DEFAULT_WINDOW_SECS,
            control_bytes: CONTROL_BUDGET_BYTES,
            free_per_hour: 40,
            new_per_ip_hour: 6,
            new_per_ip_day: 20,
            new_per_hour: 300,
            meter_stale_secs: 2 * 3600,
        }
    }
}

/// Whether a hub's relay isn't being measured: nothing read its usage for
/// `stale_secs`, neither the last pass over every hub nor a read of its own.
/// Before the first pass ever, its first credentials count as that moment.
pub fn unmetered(
    meter: &MeterState,
    usage: Option<&HubUsage>,
    stale_secs: i64,
    now_secs: i64,
) -> bool {
    let own = usage.and_then(|u| u.read_at);
    let last = meter
        .read_at
        .max(own)
        .or_else(|| usage.and_then(|u| u.first_issued_at));
    last.is_some_and(|at| now_secs - at > stale_secs)
}

pub struct IceState {
    pub hub_keys: Arc<dyn HubKeys>,
    /// `None`: no TURN provider set up (`unavailable`).
    pub provider: Option<Arc<dyn TurnProvider>>,
    pub store: Arc<dyn MeteringStore>,
    pub allowances: Arc<dyn Allowances>,
    /// On the hubs table.
    pub rate: RateLimiter,
    pub clock: Arc<dyn Clock>,
    /// Listed first, always.
    pub stun_urls: Vec<String>,
    pub limits: IceLimits,
}

pub fn router(state: Arc<IceState>) -> Router<IceState> {
    Router::new(state).post(ICE_PATH, ice).limit(4 * 1024)
}

fn valid_device_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
}

async fn ice(ctx: Ctx<IceState>) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let now = st.clock.now();
    let now_secs = now.timestamp();
    st.rate
        .hit(
            "relay_ice_ip",
            ctx.source_ip(),
            st.limits.per_ip_minute,
            60,
            now_secs,
        )
        .await?;
    let hub_id = hub_auth::verify(
        st.hub_keys.as_ref(),
        ctx.headers(),
        ctx.req.body(),
        now_secs,
        st.limits.timestamp_window_secs,
    )
    .await?;
    st.rate
        .hit("relay_ice", &hub_id, st.limits.per_hour, 3600, now_secs)
        .await?;
    let req: RelayIceRequest = ctx.json()?;
    if !valid_device_id(&req.device_id) {
        return Err(ApiError::bad_request("Invalid deviceId"));
    }

    let mut ice_servers = Vec::new();
    if !st.stun_urls.is_empty() {
        ice_servers.push(IceServer {
            urls: st.stun_urls.clone(),
            username: None,
            credential: None,
        });
    }
    let Some(provider) = &st.provider else {
        tracing::info!(hub = %hub_id, device = %req.device_id, "relay ice: unavailable");
        return answer(IceConfig {
            ice_servers,
            expires_at: now + Duration::seconds(i64::from(st.limits.ttl_secs)),
            relay: RelayStatus::unavailable(),
        });
    };

    let month = month_key(now);
    let (usage, month_state, meter, allowance) = futures::try_join!(
        st.store.usage(&month, &hub_id),
        st.store.month(&month),
        st.store.meter(),
        st.allowances.allowance(&hub_id, &month),
    )?;
    let blind = unmetered(&meter, usage.as_ref(), st.limits.meter_stale_secs, now_secs);
    if blind && allowance.free {
        tracing::error!(hub = %hub_id, read_at = ?meter.read_at, "relay usage unread for too long; free relay waits");
    }
    let used = usage.as_ref().map(|u| u.used_bytes).unwrap_or(0);
    let decision = decide(
        used,
        &allowance,
        month_state.paused || blind,
        st.limits.control_bytes,
        now,
    );
    if allowance.free && decision.turn {
        free_caps(&ctx, &hub_id, usage.is_none()).await?;
    }
    let ttl_secs = if allowance.free {
        st.limits.free_ttl_secs
    } else {
        st.limits.ttl_secs
    };
    let ttl = Duration::seconds(i64::from(ttl_secs));

    let expires_at = if decision.turn {
        let turn = provider.credentials(&hub_id, ttl_secs).await?;
        let expires_at = now + ttl;
        let issued: Vec<Issued> = turn
            .iter()
            .filter_map(|s| s.username.clone())
            .map(|username| Issued {
                username,
                expires_at: expires_at.timestamp(),
            })
            .collect();
        st.store
            .record_issued(&month, &hub_id, &issued, now_secs)
            .await?;
        ice_servers.extend(turn);
        expires_at
    } else {
        // Nothing to renew before the month resets.
        let resets = decision.status.resets_at.unwrap_or(now + ttl);
        (now + ttl).min(resets)
    };
    tracing::info!(
        hub = %hub_id,
        device = %req.device_id,
        state = decision.status.state.as_str(),
        used,
        turn = decision.turn,
        "relay ice"
    );
    answer(IceConfig {
        ice_servers,
        expires_at,
        relay: decision.status,
    })
}

/// The caps on free credentials, counted only when some are about to be
/// handed out. `first` is the hub's first time this month; one that used
/// the relay last month isn't new.
async fn free_caps(ctx: &Ctx<IceState>, hub_id: &str, first: bool) -> Result<(), ApiError> {
    let st = &ctx.state;
    let now = st.clock.now();
    let now_secs = now.timestamp();
    let limits = &st.limits;
    st.rate
        .hit(
            "relay_ice_free",
            hub_id,
            limits.free_per_hour,
            3600,
            now_secs,
        )
        .await?;
    if !first
        || st
            .store
            .usage(&previous_month_key(now), hub_id)
            .await?
            .is_some()
    {
        return Ok(());
    }
    // The source's caps first, so one source can't use up everyone's.
    let net = ctx.source_net();
    for (scope, limit, window) in [
        ("relay_ice_new_ip", limits.new_per_ip_hour, 3600),
        ("relay_ice_new_ip_day", limits.new_per_ip_day, 86_400),
    ] {
        st.rate.hit(scope, &net, limit, window, now_secs).await?;
    }
    st.rate
        .hit("relay_ice_new", "all", limits.new_per_hour, 3600, now_secs)
        .await
        .inspect_err(|_| {
            tracing::error!(
                limit = limits.new_per_hour,
                "relay: the hourly cap on new free hubs was reached"
            );
        })
}

fn answer(config: IceConfig) -> Result<Response, ApiError> {
    let mut resp = json(&config)?;
    resp.headers_mut().insert(
        http::header::CACHE_CONTROL,
        http::HeaderValue::from_static("no-store"),
    );
    Ok(resp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_ids() {
        assert!(valid_device_id("0192a8f0-0000-7000-8000-0000000000d2"));
        assert!(!valid_device_id(""));
        assert!(!valid_device_id("has space"));
        assert!(!valid_device_id(&"a".repeat(129)));
    }
}
