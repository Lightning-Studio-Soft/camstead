//! `GET /v1/helper` (no auth): where this helper's rendezvous is
//! (`contracts/signaling.md`). Hosted, the URL is configured (the WebSocket
//! API's own domain); a self-hosted helper serves the rendezvous itself at
//! `/v1/rendezvous` and works out its public URL from the request.

use std::sync::Arc;

use camstead_domain::helper::HelperInfo;
use camstead_platform::Response;
use camstead_platform::body::json;
use camstead_platform::error::ApiError;
use camstead_platform::router::{Ctx, Router};

pub struct HelperState {
    /// The rendezvous URL when it isn't this host (API Gateway).
    pub rendezvous_url: Option<String>,
}

impl HelperState {
    /// `RENDEZVOUS_URL` when set, else served by this host.
    pub fn from_env() -> Self {
        Self {
            rendezvous_url: std::env::var("RENDEZVOUS_URL")
                .ok()
                .map(|u| u.trim().trim_end_matches('/').to_string())
                .filter(|u| !u.is_empty()),
        }
    }
}

pub fn router(state: Arc<HelperState>) -> Router<HelperState> {
    Router::new(state).get("/v1/helper", helper)
}

/// `wss://<host>/v1/rendezvous` from the request, behind a proxy too
/// (`X-Forwarded-Proto`, `X-Forwarded-Host`).
fn served_here(ctx: &Ctx<HelperState>) -> Option<String> {
    let first = |name: &str| {
        ctx.header(name)
            .and_then(|v| v.split(',').next())
            .map(str::trim)
            .filter(|v| !v.is_empty())
    };
    let host = first("x-forwarded-host").or_else(|| first("host"))?;
    if host.contains(['/', '@', ' ', '?', '#']) {
        return None;
    }
    let scheme = match first("x-forwarded-proto") {
        Some("https") => "wss",
        _ => "ws",
    };
    Some(format!("{scheme}://{host}/v1/rendezvous"))
}

async fn helper(ctx: Ctx<HelperState>) -> Result<Response, ApiError> {
    let rendezvous_url = match &ctx.state.rendezvous_url {
        Some(u) => u.clone(),
        None => served_here(&ctx).ok_or_else(|| ApiError::bad_request("No Host header"))?,
    };
    json(&HelperInfo { rendezvous_url })
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;
    use camstead_platform::App;

    async fn get(
        state: HelperState,
        headers: &[(&str, &str)],
    ) -> (http::StatusCode, serde_json::Value) {
        let app = App::new().mount(router(Arc::new(state)).into_service());
        let mut b = http::Request::builder().method("GET").uri("/v1/helper");
        for (k, v) in headers {
            b = b.header(*k, *v);
        }
        let resp = app.handle(b.body(Bytes::new()).unwrap()).await;
        let status = resp.status();
        let body = resp.into_body().collect().await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or_default())
    }

    #[tokio::test]
    async fn hosted_names_the_websocket_api() {
        let (s, v) = get(
            HelperState {
                rendezvous_url: Some("wss://rendezvous.mycamstead.com".into()),
            },
            &[("host", "api.mycamstead.com")],
        )
        .await;
        assert_eq!(s, http::StatusCode::OK);
        assert_eq!(
            v,
            serde_json::json!({ "rendezvousUrl": "wss://rendezvous.mycamstead.com" })
        );
    }

    #[tokio::test]
    async fn self_hosted_serves_it_here() {
        let here = || HelperState {
            rendezvous_url: None,
        };
        let (_, v) = get(here(), &[("host", "10.0.2.2:8787")]).await;
        assert_eq!(v["rendezvousUrl"], "ws://10.0.2.2:8787/v1/rendezvous");
        let (_, v) = get(
            here(),
            &[
                ("host", "helper:8787"),
                ("x-forwarded-host", "helper.example.net"),
                ("x-forwarded-proto", "https"),
            ],
        )
        .await;
        assert_eq!(v["rendezvousUrl"], "wss://helper.example.net/v1/rendezvous");
        let (s, _) = get(here(), &[]).await;
        assert_eq!(s, http::StatusCode::BAD_REQUEST);
    }
}
