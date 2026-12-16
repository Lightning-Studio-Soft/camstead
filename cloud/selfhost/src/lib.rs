//! `camstead-helper`: what a hub needs from the internet to be reached away
//! from home, for people who run it themselves (ADR 0008, ADR 0013).
//!
//! - WebSockets `/v1/hub` and `/v1/device`: the rendezvous
//!   (`contracts/signaling.md`). It only passes signed envelopes along; it
//!   can't read or forge them.
//! - `POST /v1/relay/push`: the push relay (`contracts/push.md`), sending
//!   through the self-hoster's own Firebase project. Without one, pushes
//!   answer `failed` (UnifiedPush goes from the hub straight to the phone's
//!   distributor and never needs this).
//! - `GET /v1/helper`: where the rendezvous is (here, `/v1/rendezvous`).
//! - Not `POST /v1/relay/ice` (Camstead cloud's metered relay, ADR 0015):
//!   `404` here; hubs hand out their own coturn credentials (`--turn`).
//! - `GET /health`.
//!
//! No accounts, no AWS, no DynamoDB: hub keys live in `<data>/hub-keys.json`,
//! rate limits and replay answers in memory. Video never passes through it;
//! TURN is a separate coturn whose credentials the hub hands out.

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{ConnectInfo, Request, State};
use axum::response::IntoResponse;
use camstead_platform::App;
use camstead_platform::body::Body;
use camstead_platform::clock::{Clock, SystemClock};
use camstead_platform::idempotency::Idempotency;
use camstead_platform::rate_limit::RateLimiter;
use camstead_platform::router::SOURCE_IP_HEADER;
use camstead_relay::{
    AlertLimits, AlertsState, DisabledFcm, FcmSender, FileAlertChannels, FilePictures, HelperState,
    PictureLimits, PicturesState, PushLimits, PushState,
};
use camstead_rendezvous::local::LocalRendezvous;
use camstead_rendezvous::{FileHubKeys, Limits};

const MAX_BODY: usize = 1024 * 1024;

pub struct Config {
    /// Holds `hub-keys.json`.
    pub data_dir: PathBuf,
    /// Firebase sender for the self-hoster's own app build; None = disabled.
    pub fcm: Option<Arc<dyn FcmSender>>,
    /// Take the client address from `X-Forwarded-For` (behind Caddy/nginx).
    pub behind_proxy: bool,
    pub clock: Arc<dyn Clock>,
}

impl Config {
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
            fcm: None,
            behind_proxy: false,
            clock: Arc::new(SystemClock),
        }
    }
}

pub struct Helper {
    app: App,
    rendezvous: Arc<LocalRendezvous>,
    keys: Arc<FileHubKeys>,
    behind_proxy: bool,
}

impl Helper {
    pub fn open(cfg: Config) -> Result<Arc<Self>, String> {
        std::fs::create_dir_all(&cfg.data_dir)
            .map_err(|e| format!("creating {}: {e}", cfg.data_dir.display()))?;
        let keys = Arc::new(
            FileHubKeys::open(cfg.data_dir.join("hub-keys.json")).map_err(|e| e.to_string())?,
        );
        let rendezvous = LocalRendezvous::new(keys.clone(), cfg.clock.clone(), Limits::default());
        rendezvous.spawn_sweeper();
        let fcm: Arc<dyn FcmSender> = cfg.fcm.unwrap_or_else(|| Arc::new(DisabledFcm));
        let push = Arc::new(PushState {
            hub_keys: keys.clone(),
            fcm: fcm.clone(),
            rate: RateLimiter::memory(),
            answers: Idempotency::memory(),
            clock: cfg.clock.clone(),
            limits: PushLimits::default(),
            // No accounts here: every hub has the free limits.
            plans: None,
        });
        let alerts = Arc::new(AlertsState {
            channels: Arc::new(
                FileAlertChannels::open(cfg.data_dir.join("alert-channels.json"))
                    .map_err(|e| e.to_string())?,
            ),
            fcm,
            rate: RateLimiter::memory(),
            clock: cfg.clock.clone(),
            limits: AlertLimits::default(),
        });
        let pictures = Arc::new(PicturesState {
            pictures: Arc::new(
                FilePictures::new(cfg.data_dir.join("pictures")).map_err(|e| e.to_string())?,
            ),
            hub_keys: keys.clone(),
            rate: RateLimiter::memory(),
            clock: cfg.clock,
            limits: PictureLimits::default(),
            plans: None,
        });
        Ok(Arc::new(Self {
            app: App::new()
                .mount(camstead_relay::push::router(push).into_service())
                .mount(camstead_relay::alerts::router(alerts).into_service())
                .mount(camstead_relay::pictures::router(pictures).into_service())
                .mount(
                    camstead_relay::helper::router(Arc::new(HelperState {
                        rendezvous_url: None,
                    }))
                    .into_service(),
                ),
            rendezvous,
            keys,
            behind_proxy: cfg.behind_proxy,
        }))
    }

    pub fn router(self: &Arc<Self>) -> axum::Router {
        axum::Router::new()
            .route("/health", axum::routing::get(health))
            .fallback(handle)
            .with_state(self.clone())
            .merge(self.rendezvous.clone().router())
    }
}

async fn health(State(h): State<Arc<Helper>>) -> impl IntoResponse {
    let (connections, sessions) = h.rendezvous.stats();
    axum::Json(serde_json::json!({
        "ok": true,
        "hubs": h.keys.len(),
        "rendezvous": { "connections": connections, "sessions": sessions },
    }))
}

/// The right-most `X-Forwarded-For` entry: the one our own proxy added.
fn forwarded(headers: &http::HeaderMap) -> Option<IpAddr> {
    headers
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .filter_map(|s| s.trim().parse().ok())
        .next_back()
}

async fn handle(
    State(h): State<Arc<Helper>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    req: Request,
) -> axum::response::Response {
    let (mut parts, body) = req.into_parts();
    let bytes = match axum::body::to_bytes(body, MAX_BODY).await {
        Ok(b) => b,
        Err(_) => return (http::StatusCode::PAYLOAD_TOO_LARGE, "too large").into_response(),
    };
    let ip = match h.behind_proxy {
        true => forwarded(&parts.headers).unwrap_or(addr.ip()),
        false => addr.ip(),
    };
    parts.headers.remove(SOURCE_IP_HEADER);
    if let Ok(v) = http::HeaderValue::from_str(&ip.to_string()) {
        parts.headers.insert(SOURCE_IP_HEADER, v);
    }
    let resp = h.app.handle(http::Request::from_parts(parts, bytes)).await;
    let (parts, body) = resp.into_parts();
    let body = match body {
        Body::Empty => axum::body::Body::empty(),
        Body::Full(b) => axum::body::Body::from(b),
        Body::Stream(s) => axum::body::Body::from_stream(s),
    };
    axum::response::Response::from_parts(parts, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forwarded_takes_the_proxy_entry() {
        let mut h = http::HeaderMap::new();
        assert_eq!(forwarded(&h), None);
        h.append("x-forwarded-for", "1.2.3.4, 10.0.0.9".parse().unwrap());
        assert_eq!(forwarded(&h), Some("10.0.0.9".parse().unwrap()));
        h.append("x-forwarded-for", "203.0.113.7".parse().unwrap());
        assert_eq!(forwarded(&h), Some("203.0.113.7".parse().unwrap()));
    }
}
