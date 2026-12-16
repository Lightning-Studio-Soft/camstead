//! Local-only server clock (never deployed): system time plus an offset
//! tests can move forward, so time-based flows (refresh grace windows,
//! email resend cooldowns, session expiry) run without waiting.
//!
//!   GET    /_local/clock    {offsetSeconds, now}
//!   POST   /_local/clock    {addSeconds} → moves the clock forward
//!   DELETE /_local/clock    back to real time
//!
//! Access tokens minted before a jump expire with it; clients refresh.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use axum::extract::State;
use axum::response::IntoResponse;
use camstead_platform::clock::Clock;
use chrono::{DateTime, Duration, Utc};

#[derive(Debug, Default)]
pub struct OffsetClock(AtomicI64);

impl Clock for OffsetClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now() + Duration::seconds(self.0.load(Ordering::Relaxed))
    }
}

fn body(c: &OffsetClock) -> axum::Json<serde_json::Value> {
    axum::Json(serde_json::json!({
        "offsetSeconds": c.0.load(Ordering::Relaxed),
        "now": camstead_platform::clock::rfc3339(c.now()),
    }))
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Add {
    add_seconds: i64,
}

async fn get(State(c): State<Arc<OffsetClock>>) -> impl IntoResponse {
    body(&c)
}

async fn add(
    State(c): State<Arc<OffsetClock>>,
    axum::Json(req): axum::Json<Add>,
) -> axum::response::Response {
    if req.add_seconds < 0 {
        // Going back would break monotonic ids and rate-limit windows.
        return (http::StatusCode::BAD_REQUEST, "addSeconds must be ≥ 0").into_response();
    }
    c.0.fetch_add(req.add_seconds, Ordering::Relaxed);
    body(&c).into_response()
}

async fn reset(State(c): State<Arc<OffsetClock>>) -> impl IntoResponse {
    c.0.store(0, Ordering::Relaxed);
    body(&c)
}

pub fn routes(clock: Arc<OffsetClock>) -> axum::Router {
    axum::Router::new()
        .route(
            "/_local/clock",
            axum::routing::get(get).post(add).delete(reset),
        )
        .with_state(clock)
}
