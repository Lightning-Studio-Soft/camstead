//! Push relay e2e (contracts/push.md). The hub registers its key through
//! the rendezvous first, as a real hub does.

use camstead_e2e::{Api, TestHub, b64url};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

fn message(token: &str, n: u8) -> Value {
    json!({ "provider": "fcm", "token": token, "priority": "high", "collapseKey": "camera-e2e",
        "ttlSeconds": 600, "ciphertext": b64url(&[n; 96]) })
}

async fn registered_hub(api: &Api) -> TestHub {
    let hub = TestHub::new();
    let (ws, ready) = hub.connect(api).await;
    assert_eq!(ready["type"], "ready");
    ws.close().await;
    hub
}

async fn push(api: &Api, hub: &TestHub, body: &Value) -> (StatusCode, Value, Option<String>) {
    let raw = body.to_string().into_bytes();
    let headers = hub.push_headers(&raw, api.server_now().await);
    api.post_raw("/v1/relay/push", raw, &headers).await
}

#[tokio::test]
#[ignore = "needs a running cloud (make e2e)"]
async fn signed_push_reaches_fcm_and_dead_tokens_are_reported() {
    let api = Api::from_env();
    let hub = registered_hub(&api).await;
    let token = format!("e2e-phone-{}", camstead_e2e::tag());
    let body = json!({ "messages": [message(&token, 1), message("invalid-e2e-phone", 2)] });
    let (s, v, _) = push(&api, &hub, &body).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    // Deployed, real FCM refuses a made-up token: `invalid_token` (not
    // `failed`) proves the relay reached FCM with working credentials.
    let first = if api.is_local() {
        "sent"
    } else {
        "invalid_token"
    };
    assert_eq!(
        v,
        json!({ "results": [{ "status": first }, { "status": "invalid_token" }] })
    );
    if api.is_local() {
        let (_, sent) = api.call(Method::GET, "/_local/fcm/sent", None, None).await;
        let ours: Vec<&Value> = sent["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["token"] == token.as_str())
            .collect();
        assert_eq!(ours.len(), 1, "{sent}");
        assert_eq!(
            ours[0]["data"]["ciphertext"],
            message(&token, 1)["ciphertext"]
        );
        assert_eq!(ours[0]["android"]["collapse_key"], "camera-e2e");
    }
}

#[tokio::test]
#[ignore = "needs a running cloud (make e2e)"]
async fn bad_signatures_and_unknown_hubs_get_401() {
    let api = Api::from_env();
    let hub = registered_hub(&api).await;
    let raw = json!({ "messages": [message("phone", 1)] })
        .to_string()
        .into_bytes();
    let now = api.server_now().await;
    // Signed by someone else.
    let headers = hub.imposter().push_headers(&raw, now);
    let (s, v, _) = api.post_raw("/v1/relay/push", raw.clone(), &headers).await;
    assert_eq!(
        (s, v["error"]["code"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("bad_signature"))
    );
    // Never registered through the rendezvous.
    let stranger = TestHub::new();
    let (s, _, _) = api
        .post_raw(
            "/v1/relay/push",
            raw.clone(),
            &stranger.push_headers(&raw, now),
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    // The timestamp moved after signing (it is part of the signature).
    let mut moved = hub.push_headers(&raw, now);
    moved[1].1 = (now + 1).to_string();
    let (s, v, _) = api.post_raw("/v1/relay/push", raw.clone(), &moved).await;
    assert_eq!(
        (s, v["error"]["code"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("bad_signature"))
    );
    // Stale timestamp (correctly signed).
    let (s, _, _) = api
        .post_raw(
            "/v1/relay/push",
            raw.clone(),
            &hub.push_headers(&raw, now - 600),
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
#[ignore = "needs a running cloud (make e2e)"]
async fn the_per_minute_limit_answers_429() {
    let api = Api::from_env();
    let hub = registered_hub(&api).await;
    // 20 a minute. A minute boundary can pass between two requests, so try
    // twice before calling it a failure.
    for attempt in 0..2 {
        let batch: Vec<Value> = (0..20)
            .map(|i| message(&format!("phone-{attempt}-{i}"), i))
            .collect();
        let (s, v, _) = push(&api, &hub, &json!({ "messages": batch })).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let (s, v, retry) = push(
            &api,
            &hub,
            &json!({ "messages": [message(&format!("one-more-{attempt}"), 99)] }),
        )
        .await;
        if s == StatusCode::TOO_MANY_REQUESTS {
            assert_eq!(v["error"]["code"], "rate_limited");
            let retry: u64 = retry.expect("Retry-After").parse().unwrap();
            assert!((1..=60).contains(&retry), "{retry}");
            return;
        }
        assert_eq!(s, StatusCode::OK, "{v}");
    }
    panic!("never rate limited");
}

/// `POST /v1/relay/ice` (contracts/relay.md): signed like the push relay.
/// Locally (no TURN provider) and on a stack without the Cloudflare
/// parameter the state is `unavailable`; with it, a fresh hub is `ok` with
/// TURN credentials.
#[tokio::test]
#[ignore = "needs a running cloud (make e2e)"]
async fn relay_ice_answers_registered_hubs() {
    let api = Api::from_env();
    let hub = registered_hub(&api).await;
    if api.is_local() {
        // Other tests move the clock; free relay needs a recent reading.
        // (404 without a TURN provider.)
        api.call(Method::POST, "/_local/relay/poll", None, None)
            .await;
    }
    let raw = json!({ "deviceId": format!("e2e-device-{}", camstead_e2e::tag()) })
        .to_string()
        .into_bytes();
    let now = api.server_now().await;
    let (s, v, _) = api
        .post_raw("/v1/relay/ice", raw.clone(), &hub.push_headers(&raw, now))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let servers = v["iceServers"].as_array().expect("iceServers");
    assert!(
        servers[0]["urls"][0]
            .as_str()
            .is_some_and(|u| u.starts_with("stun:")),
        "{v}"
    );
    assert!(
        chrono::DateTime::parse_from_rfc3339(v["expiresAt"].as_str().unwrap()).is_ok(),
        "{v}"
    );
    match v["relay"]["state"].as_str() {
        Some("unavailable") => {
            assert_eq!(servers.len(), 1, "STUN only: {v}");
            assert!(v["relay"].get("usedBytes").is_none(), "{v}");
        }
        Some("ok") => {
            assert_eq!(v["relay"]["limitBytes"], 1_000_000_000u64, "{v}");
            assert!(servers.iter().any(|s| s["username"].is_string()), "{v}");
        }
        other => panic!("a fresh hub is ok or unavailable, got {other:?}: {v}"),
    }

    // A hub that never registered through the rendezvous.
    let stranger = TestHub::new();
    let (s, v, _) = api
        .post_raw(
            "/v1/relay/ice",
            raw.clone(),
            &stranger.push_headers(&raw, now),
        )
        .await;
    assert_eq!(
        (s, v["error"]["code"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("bad_signature"))
    );
}

/// The local server with a TURN provider and a usage file (`make e2e` sets
/// `RELAY_COTURN_*` and `RELAY_USAGE_FILE`, and gives the file to the tests
/// as `E2E_RELAY_USAGE_FILE`): coturn credentials tagged with the hub, then
/// a metering pass over 1.104 GB leaves the home `limited` with STUN only.
#[tokio::test]
#[ignore = "needs a running cloud (make e2e)"]
async fn relay_ice_limits_a_home_past_its_allowance() {
    let api = Api::from_env();
    let Ok(usage_file) = std::env::var("E2E_RELAY_USAGE_FILE") else {
        eprintln!("skipped: no E2E_RELAY_USAGE_FILE (local server without a TURN provider)");
        return;
    };
    // The month must not change under us (other tests move the clock).
    let _clock = api.exclusive_clock().await;
    let hub = registered_hub(&api).await;
    let ask = || async {
        let raw = json!({ "deviceId": "0192a8f0-0000-7000-8000-0000000000d2" })
            .to_string()
            .into_bytes();
        let now = api.server_now().await;
        api.post_raw("/v1/relay/ice", raw.clone(), &hub.push_headers(&raw, now))
            .await
    };

    let (s, report) = api
        .call(Method::POST, "/_local/relay/poll", None, None)
        .await;
    assert_eq!(s, StatusCode::OK, "{report}");
    let (s, v, _) = ask().await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["relay"]["state"], "ok", "{v}");
    let turn = &v["iceServers"][1];
    let username = turn["username"].as_str().expect("TURN credentials");
    assert!(username.ends_with(&format!(":{}", hub.id)), "{username}");
    assert!(turn["credential"].is_string());

    std::fs::write(
        &usage_file,
        json!({ hub.id.clone(): 1_104_000_000u64 }).to_string(),
    )
    .unwrap();
    let (s, report) = api
        .call(Method::POST, "/_local/relay/poll", None, None)
        .await;
    assert_eq!(s, StatusCode::OK, "{report}");
    assert!(report["hubs"].as_u64().unwrap() >= 1, "{report}");
    let (s, v, _) = ask().await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["relay"]["state"], "limited", "{v}");
    assert_eq!(v["relay"]["usedBytes"], 1_104_000_000u64);
    assert_eq!(
        v["iceServers"].as_array().unwrap().len(),
        1,
        "STUN only: {v}"
    );
    std::fs::write(&usage_file, "{}").unwrap();
}
