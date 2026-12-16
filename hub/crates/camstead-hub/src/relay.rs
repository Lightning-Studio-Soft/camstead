//! Camstead's TURN relay and the home's free allowance (ADR 0015,
//! `contracts/relay.md`). The hub asks its helper for each device's TURN
//! credentials (`POST /v1/relay/ice`, hub-signed like the push relay), keeps
//! them until an hour before they expire, and keeps the home's latest
//! `RelayStatus` for the video rule (`hub-api.md` → `/v1/ice`).
//!
//! A helper without a relay (self-hosted) answers `404`: the hub remembers
//! that for an hour and hands out only its own STUN/TURN. Network errors fall
//! back to the hub's own servers and the last known status. Everything
//! follows the hub's cloud setting ([`crate::cloud::Cloud::subscribe`]): a
//! new helper starts from nothing.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use camstead_core::api::{IceConfig, IceServer, RelayIceRequest, RelayStatus};
use camstead_core::clock::Clock;
use chrono::{DateTime, Duration, Utc};
use tokio::sync::watch;
use tracing::{debug, info, warn};

use crate::identity::Identity;

/// Cloud credentials are asked again this long before they expire.
pub const REFRESH_BEFORE: Duration = Duration::hours(1);
/// A helper that answered `404` isn't asked again for this long.
pub const NO_RELAY_FOR: Duration = Duration::hours(1);
/// After a failed request, the helper isn't asked again for this long.
pub const RETRY_AFTER: Duration = Duration::seconds(60);
/// The video rule asks again when the helper last answered longer ago than
/// this (`--relay-status-secs`).
pub const DEFAULT_STATUS_TTL: std::time::Duration = std::time::Duration::from_secs(300);
/// While the last status blocks video (`limited`, `paused`), at most this:
/// a purchase lifts the limit in the cloud at once, so live video comes
/// back within a minute (`contracts/purchases.md`).
pub const BLOCKED_STATUS_TTL: Duration = Duration::seconds(60);
/// The helper is asked while a phone waits for `/v1/ice` or video.
const REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// What the helper said about one device.
#[derive(Clone)]
struct Cached {
    config: IceConfig,
    /// Ask again from then on.
    keep_until: DateTime<Utc>,
}

#[derive(Default)]
struct Cache {
    /// The helper these answers came from.
    helper: Option<String>,
    devices: HashMap<String, Cached>,
    /// The helper answered `404` (no relay); don't ask before then.
    no_relay_until: Option<DateTime<Utc>>,
    /// The helper failed; don't ask before then.
    retry_at: Option<DateTime<Utc>>,
    /// The home's latest status (None: the helper didn't say).
    status: Option<RelayStatus>,
    /// When the helper last answered.
    answered_at: Option<DateTime<Utc>>,
}

enum Answer {
    Config(IceConfig),
    NoRelay,
}

pub struct RelayClient {
    http: reqwest::Client,
    helper: watch::Receiver<Option<String>>,
    identity: Arc<Identity>,
    clock: Arc<dyn Clock>,
    status_ttl: Duration,
    cache: Mutex<Cache>,
    /// One request to the helper at a time (no stampede of credentials).
    asking: tokio::sync::Mutex<()>,
}

impl RelayClient {
    pub fn new(
        helper: watch::Receiver<Option<String>>,
        identity: Arc<Identity>,
        clock: Arc<dyn Clock>,
        status_ttl: std::time::Duration,
    ) -> anyhow::Result<Self> {
        Ok(Self {
            http: crate::http::client_builder().timeout(REQUEST_TIMEOUT).build()?,
            helper,
            identity,
            clock,
            status_ttl: Duration::from_std(status_ttl)?,
            cache: Mutex::default(),
            asking: tokio::sync::Mutex::new(()),
        })
    }

    /// The cache for the helper in use now (emptied when it changed), and
    /// that helper.
    fn cache(&self) -> (MutexGuard<'_, Cache>, Option<String>) {
        let helper = self.helper.borrow().clone();
        let mut cache = self.cache.lock().expect("poisoned");
        if cache.helper != helper {
            *cache = Cache {
                helper: helper.clone(),
                ..Cache::default()
            };
        }
        (cache, helper)
    }

    /// The plan may have changed: the video rule asks for the allowance the
    /// next time, however fresh the last status is.
    pub fn ask_again(&self) {
        self.cache().0.answered_at = None;
    }

    /// The helper to ask now: None without one, or while it has no relay
    /// or recently failed.
    fn askable(&self, now: DateTime<Utc>) -> Option<String> {
        let (cache, helper) = self.cache();
        let quiet = |t: Option<DateTime<Utc>>| t.is_some_and(|t| now < t);
        if quiet(cache.no_relay_until) || quiet(cache.retry_at) {
            return None;
        }
        helper
    }

    fn cached(&self, device_id: &str, keep: impl Fn(&Cached) -> bool) -> Option<IceConfig> {
        let (cache, _) = self.cache();
        cache.devices.get(device_id).filter(|c| keep(c)).map(|c| c.config.clone())
    }

    /// How long a status holds: shorter while it blocks video.
    fn ttl_for(&self, status: Option<&RelayStatus>) -> Duration {
        if status.is_some_and(|s| s.state.blocks_video()) {
            self.status_ttl.min(BLOCKED_STATUS_TTL)
        } else {
            self.status_ttl
        }
    }

    /// The helper answered within the TTL.
    fn answered_lately(&self, now: DateTime<Utc>) -> bool {
        let (cache, _) = self.cache();
        let ttl = self.ttl_for(cache.status.as_ref());
        cache.answered_at.is_some_and(|at| now - at < ttl)
    }

    /// The home's latest status (whatever its age); None without a helper
    /// or when it has no relay.
    pub fn status(&self) -> Option<RelayStatus> {
        self.cache().0.status.clone()
    }

    /// The cloud's ICE servers for this device: cached until an hour before
    /// they expire, else asked now. None without a helper, when it has no
    /// relay, or when it can't be reached and nothing unexpired is cached.
    pub async fn ice(&self, device_id: &str) -> Option<IceConfig> {
        let now = self.clock.now();
        if let Some(config) = self.cached(device_id, |c| now < c.keep_until) {
            return Some(config);
        }
        let _turn = self.asking.lock().await;
        // Someone else may have asked while this one waited.
        if let Some(config) = self.cached(device_id, |c| now < c.keep_until) {
            return Some(config);
        }
        if let Some(helper) = self.askable(now) {
            self.ask(&helper, device_id).await;
        }
        // What it answered, or what's left of the last answer.
        self.cached(device_id, |c| now < c.config.expires_at)
    }

    /// The home's status when video over the relay must wait (`limited` or
    /// `paused`, before it resets). When the helper last answered longer ago
    /// than the TTL it is asked again first, as this device; on failure the
    /// last known status counts.
    pub async fn video_blocked(&self, device_id: &str) -> Option<RelayStatus> {
        let now = self.clock.now();
        if !self.answered_lately(now) {
            let _turn = self.asking.lock().await;
            if !self.answered_lately(now)
                && let Some(helper) = self.askable(now)
            {
                self.ask(&helper, device_id).await;
            }
        }
        self.status()
            .filter(|s| s.state.blocks_video() && s.resets_at.is_none_or(|r| now < r))
    }

    /// Ask the helper for this device and remember the answer.
    async fn ask(&self, helper: &str, device_id: &str) {
        let answer = self.fetch(helper, device_id).await;
        let now = self.clock.now();
        let (mut cache, current) = self.cache();
        if current.as_deref() != Some(helper) {
            return; // the helper changed meanwhile
        }
        match answer {
            Ok(Answer::Config(config)) => {
                let has_turn = config.ice_servers.iter().any(|s| s.username.is_some());
                // Credentials until an hour before they end; an answer
                // without any (the limit, a pause) only as long as a status.
                let keep_until = if has_turn {
                    config.expires_at - REFRESH_BEFORE
                } else {
                    (now + self.ttl_for(config.relay.as_ref())).min(config.expires_at)
                };
                cache.status = config.relay.clone();
                cache.answered_at = Some(now);
                cache.retry_at = None;
                cache.devices.insert(device_id.to_string(), Cached { config, keep_until });
            }
            Ok(Answer::NoRelay) => {
                info!(helper, "this helper has no relay; using the hub's own STUN/TURN");
                cache.no_relay_until = Some(now + NO_RELAY_FOR);
                cache.status = None;
                cache.devices.clear();
            }
            Err(e) => {
                warn!(helper, "relay credentials unavailable: {e}");
                cache.retry_at = Some(now + RETRY_AFTER);
            }
        }
    }

    async fn fetch(&self, helper: &str, device_id: &str) -> anyhow::Result<Answer> {
        let url = format!("{}/v1/relay/ice", helper.trim_end_matches('/'));
        let body = serde_json::to_vec(&RelayIceRequest {
            device_id: device_id.to_string(),
        })?;
        let ts = self.clock.now().timestamp().to_string();
        let sig = self.identity.sign(crate::push::signing_input(&ts, &body).as_bytes());
        let resp = self
            .http
            .post(&url)
            .header("content-type", "application/json")
            .header("X-Camstead-Hub", &self.identity.hub_id)
            .header("X-Camstead-Timestamp", &ts)
            .header("X-Camstead-Signature", sig)
            .body(body)
            .send()
            .await?;
        let status = resp.status();
        if status == reqwest::StatusCode::NOT_FOUND {
            return Ok(Answer::NoRelay);
        }
        if !status.is_success() {
            anyhow::bail!("the helper answered {status}");
        }
        let config: IceConfig = resp.json().await?;
        debug!(
            device = device_id,
            servers = config.ice_servers.len(),
            state = ?config.relay.as_ref().map(|r| r.state),
            "relay credentials"
        );
        Ok(Answer::Config(config))
    }
}

/// The hub's own ICE servers plus the cloud's: STUN the hub already lists
/// isn't repeated, `expiresAt` is the earliest of the two, and `relay` is
/// the home's status.
pub fn merge(mut own: IceConfig, cloud: Option<IceConfig>, relay: Option<RelayStatus>) -> IceConfig {
    if let Some(cloud) = cloud {
        for server in cloud.ice_servers {
            let server = if server.username.is_none() && server.credential.is_none() {
                let known = |u: &String| own.ice_servers.iter().any(|s| s.username.is_none() && s.urls.contains(u));
                let urls: Vec<String> = server.urls.iter().filter(|u| !known(u)).cloned().collect();
                if urls.is_empty() {
                    continue;
                }
                IceServer { urls, ..server }
            } else {
                server
            };
            own.ice_servers.push(server);
        }
        own.expires_at = own.expires_at.min(cloud.expires_at);
    }
    own.relay = relay;
    own
}

#[cfg(test)]
mod tests {
    use super::*;
    use camstead_core::api::RelayState;

    fn t(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    fn fixture(name: &str) -> IceConfig {
        let path = format!("{}/../../../contracts/fixtures/hub/{name}", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    fn own(now: DateTime<Utc>) -> IceConfig {
        IceConfig {
            ice_servers: vec![
                IceServer {
                    urls: vec!["stun:stun.cloudflare.com:3478".into(), "stun:stun.l.google.com:19302".into()],
                    username: None,
                    credential: None,
                },
                IceServer {
                    urls: vec!["turn:turn.example.net:3478?transport=udp".into()],
                    username: Some("1:d1".into()),
                    credential: Some("c".into()),
                },
            ],
            expires_at: now + Duration::days(7),
            relay: None,
        }
    }

    #[test]
    fn merging_adds_the_clouds_turn_and_the_earliest_expiry() {
        let now = t("2026-10-09T12:00:00Z");
        let cloud = fixture("ice_config_relay.json");
        let status = cloud.relay.clone();
        let merged = merge(own(now), Some(cloud.clone()), status.clone());
        assert_eq!(merged.ice_servers.len(), 3, "the cloud's STUN is already listed");
        assert_eq!(merged.ice_servers[2], cloud.ice_servers[1]);
        assert_eq!(merged.expires_at, t("2026-10-10T12:00:00Z"));
        assert_eq!(merged.relay, status);
        assert_eq!(merged.relay.unwrap().state, RelayState::Warning);

        // New STUN URLs are kept; the hub's own expiry when it's earlier.
        let mut cloud = fixture("ice_config_unavailable.json");
        cloud.ice_servers[0].urls.push("stun:stun.example.org:3478".into());
        cloud.expires_at = now + Duration::days(30);
        let merged = merge(own(now), Some(cloud), None);
        assert_eq!(merged.ice_servers[2].urls, vec!["stun:stun.example.org:3478"]);
        assert_eq!(merged.expires_at, now + Duration::days(7));
        assert!(merged.relay.is_none());

        // Without the cloud: the hub's own, with the last known status.
        let limited = fixture("ice_config_limited.json").relay;
        let merged = merge(own(now), None, limited.clone());
        assert_eq!((merged.ice_servers.len(), merged.relay), (2, limited));
    }
}
