//! Cloud recording e2e (contracts/recording.md). Locally (`make e2e` runs
//! the server with an in-memory bucket and the fake store): an owner links
//! the hub, asks for a plan, buys its tier, the hub gets credentials for
//! exactly its camera's prefix and the entitlements show the plan; an
//! upgrade waits for the bigger tier; the store expires it and uploads
//! stop; 30 days later the sweep forgets the camera. A cloud bundle's cap
//! journey (ADR 0118) through `/_local/recording/usage`. Against a deployed env
//! only that the routes answer in shape.

use base64::Engine as _;
use camstead_e2e::{Api, Session, TestHub, e2e_email};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

fn usage() -> Value {
    json!({ "mainBps": 3000000, "subBps": 1000000, "eventsPerDay": 50, "eventSecondsPerDay": 1250,
            "awayPermille": 500, "estimated": [] })
}

fn fake(v: Value) -> String {
    format!(
        "fake:{}",
        base64::engine::general_purpose::STANDARD.encode(v.to_string())
    )
}

async fn ask_hub(api: &Api, hub: &TestHub, camera: &str) -> (StatusCode, Value) {
    let body = json!({ "cameras": [{ "cameraId": camera, "name": "Porch", "usage": usage() }] })
        .to_string()
        .into_bytes();
    let headers = hub.push_headers(&body, api.server_now().await);
    let (s, v, _) = api.post_raw("/v1/recording/hub", body, &headers).await;
    (s, v)
}

async fn buy(api: &Api, owner: &Session, tx: &str, tier: u32) -> Value {
    let signed = fake(json!({
        "productId": format!("recording.tier.{tier}"), "transactionId": format!("{tx}-{tier}"),
        "originalTransactionId": tx, "appAccountToken": owner.user_id,
    }));
    let (s, v) = api
        .post(
            "/v1/purchases/apple",
            Some(&owner.access),
            json!({ "signedTransaction": signed }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v
}

#[tokio::test]
#[ignore = "needs a running cloud (make e2e)"]
async fn a_plan_is_bought_uploads_and_lapses() {
    let api = Api::from_env();
    let hub = TestHub::new();
    let (ws, ready) = hub.connect(&api).await;
    assert_eq!(ready["type"], "ready");
    ws.close().await;
    let camera = uuid::Uuid::now_v7().to_string();

    if !api.is_local() {
        // Deployed: on or off, the routes are there and answer in shape.
        let guest = api.guest().await;
        let (s, v) = api.get("/v1/recording", &guest.access).await;
        assert!(
            s == StatusCode::OK || v["error"]["code"] == "recording_unavailable",
            "{s} {v}"
        );
        let (s, v) = ask_hub(&api, &hub, &camera).await;
        assert!(s == StatusCode::OK || s == StatusCode::NOT_FOUND, "{s} {v}");
        if s == StatusCode::OK {
            assert_eq!(v["cameras"], json!([]), "nobody owns a fresh hub");
        }
        api.delete(&guest).await;
        return;
    }
    let _clock = api.exclusive_clock().await;
    let (s, v) = api.email(&e2e_email(), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let owner = Session::from(v);

    // Not linked yet: the account doesn't own the hub.
    let path = format!("/v1/recording/cameras/{}/{camera}", hub.id);
    let sub_247 = json!({ "name": "Porch", "usage": usage(),
        "streams": [{ "stream": "sub", "record": "continuous", "retentionDays": 7, "schedule": null }] });
    let (s, v) = api
        .call(
            Method::PUT,
            &path,
            Some(&owner.access),
            Some(sub_247.clone()),
        )
        .await;
    assert_eq!(
        (s, v["error"]["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("not_hub_owner"))
    );
    let (s, _) = api
        .post(
            "/_local/hubs/owner",
            None,
            json!({ "hubId": hub.id, "accountId": owner.user_id }),
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);

    // Asked: priced, waiting for payment; nothing to upload yet.
    let (s, v) = api
        .call(Method::PUT, &path, Some(&owner.access), Some(sub_247))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["cameras"][0]["state"], "pending");
    assert_eq!(v["cameras"][0]["pending"]["priceCents"], 316);
    assert_eq!(v["product"], "recording.tier.349");
    let (_, answer) = ask_hub(&api, &hub, &camera).await;
    assert_eq!(answer["cameras"], json!([]), "{answer}");

    // Bought through the store: the plan is active, the hub uploads under
    // its camera's prefix only, and the entitlements say so.
    let tx = format!("e2e-rec-{}", camstead_e2e::tag());
    let bought = buy(&api, &owner, &tx, 349).await;
    assert_eq!(bought["productId"], "recording.tier.349");
    assert_eq!(bought["entitlements"]["plan"], "free", "a tier isn't Plus");
    assert_eq!(
        bought["entitlements"]["recording"]["cameras"][0]["state"],
        "active"
    );
    assert_eq!(
        bought["entitlements"]["recording"]["subscription"]["product"],
        "recording.tier.349"
    );
    let (s, answer) = ask_hub(&api, &hub, &camera).await;
    assert_eq!(s, StatusCode::OK, "{answer}");
    assert_eq!(answer["cameras"][0]["state"], "active");
    assert_eq!(
        answer["cameras"][0]["streams"][0]["prefix"],
        format!("r7/{}/{camera}/sub/", hub.id)
    );
    assert!(answer["upload"]["accessKeyId"].is_string());
    assert_eq!(answer["storage"]["bucket"], "camstead-recordings-e2e");

    // An upgrade (30 days, plus main events) waits for the bigger tier,
    // then applies once it's bought.
    let bigger = json!({ "name": "Porch", "usage": usage(), "streams": [
        { "stream": "sub", "record": "continuous", "retentionDays": 30, "schedule": null },
        { "stream": "main", "record": "events", "retentionDays": 30, "schedule": null }] });
    let (_, v) = api
        .call(Method::PUT, &path, Some(&owner.access), Some(bigger))
        .await;
    assert_eq!(v["cameras"][0]["pending"]["priceCents"], 1244, "{v}");
    assert_eq!(v["product"], "recording.tier.1499");
    let (_, answer) = ask_hub(&api, &hub, &camera).await;
    assert_eq!(answer["cameras"][0]["streams"].as_array().unwrap().len(), 1);
    buy(&api, &owner, &tx, 1499).await;
    let (_, answer) = ask_hub(&api, &hub, &camera).await;
    assert_eq!(
        answer["cameras"][0]["streams"].as_array().unwrap().len(),
        2,
        "{answer}"
    );

    // The store expires it: no uploads, readable until deleteAt.
    let (s, v) = api
        .post(
            "/_local/store/notify",
            None,
            json!({ "store": "apple", "originalTransactionId": tx, "event": "expire" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (_, answer) = ask_hub(&api, &hub, &camera).await;
    assert_eq!(answer["cameras"][0]["state"], "ended", "{answer}");
    assert!(answer["upload"].is_null());
    assert!(answer["read"].is_object());
    let (_, e) = api.get("/v1/me/entitlements", &owner.access).await;
    assert_eq!(e["recording"]["cameras"][0]["state"], "ended", "{e}");
    assert_eq!(e["recording"]["subscription"]["state"], "expired");

    // Removed, and 30 days on the sweep forgets it.
    api.call(Method::DELETE, &path, Some(&owner.access), None)
        .await;
    api.wait(31 * 86_400).await;
    let (s, report) = api.post("/_local/recording/sweep", None, json!({})).await;
    assert_eq!(s, StatusCode::OK, "{report}");
    let (_, answer) = ask_hub(&api, &hub, &camera).await;
    assert_eq!(answer["cameras"], json!([]));
    // Back to now (the access token is valid again): nothing left.
    api.call(Method::DELETE, "/_local/clock", None, None).await;
    let (_, v) = api.get("/v1/recording", &owner.access).await;
    assert_eq!(v["cameras"], json!([]), "{v}");
    api.post(
        "/_local/hubs/owner",
        None,
        json!({ "hubId": hub.id, "accountId": null }),
    )
    .await;
}

/// The cap journey (ADR 0118): Unlimited 30 covers every camera the hub
/// reports; at 80 % of the cap the app warns, at 100 % only the sub stream
/// uploads, under 90 % the main stream comes back. A camera can be left out.
#[tokio::test]
#[ignore = "needs a running cloud (make e2e)"]
async fn a_bundle_records_every_camera_up_to_its_cap() {
    let api = Api::from_env();
    if !api.is_local() {
        eprintln!("skipped: the measured storage is set through /_local");
        return;
    }
    let hub = TestHub::new();
    let (ws, ready) = hub.connect(&api).await;
    assert_eq!(ready["type"], "ready");
    ws.close().await;
    let camera = uuid::Uuid::now_v7().to_string();
    let (s, v) = api.email(&e2e_email(), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let owner = Session::from(v);
    let (s, _) = api
        .post(
            "/_local/hubs/owner",
            None,
            json!({ "hubId": hub.id, "accountId": owner.user_id }),
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let signed = fake(json!({ "productId": "cloud.unlimited.30.monthly",
        "transactionId": format!("e2e-u30-{}", camstead_e2e::tag()), "appAccountToken": owner.user_id }));
    let (s, v) = api
        .post(
            "/v1/purchases/apple",
            Some(&owner.access),
            json!({ "signedTransaction": signed }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");

    // No per-camera plan: the hub's camera uploads its main stream's events.
    let streams = |answer: &Value| -> Vec<String> {
        answer["cameras"][0]["streams"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|s| s["stream"].as_str().unwrap_or("").to_string())
                    .collect()
            })
            .unwrap_or_default()
    };
    let (s, answer) = ask_hub(&api, &hub, &camera).await;
    assert_eq!(s, StatusCode::OK, "{answer}");
    assert_eq!(streams(&answer), ["main"], "{answer}");
    assert_eq!(answer["cameras"][0]["streams"][0]["retentionDays"], 30);
    assert!(answer["upload"]["accessKeyId"].is_string());

    let measured = |used: u64| {
        let api = &api;
        let account = owner.user_id.clone();
        async move {
            let (s, v) = api
                .post(
                    "/_local/recording/usage",
                    None,
                    json!({ "accountId": account, "usedBytes": used }),
                )
                .await;
            assert_eq!(s, StatusCode::OK, "{v}");
            v["storage"]["level"].as_str().unwrap_or("").to_string()
        }
    };
    const GB: u64 = 1_000_000_000;
    assert_eq!(measured(100 * GB).await, "ok");
    assert_eq!(measured(210 * GB).await, "warn");
    let (_, e) = api.get("/v1/me/entitlements", &owner.access).await;
    assert_eq!(
        (
            e["recording"]["storage"]["capBytes"].as_u64(),
            e["recording"]["storage"]["level"].as_str()
        ),
        (Some(250 * GB), Some("warn")),
        "{e}"
    );
    // At the cap: the sub stream only, history kept.
    assert_eq!(measured(251 * GB).await, "full");
    let (_, answer) = ask_hub(&api, &hub, &camera).await;
    assert_eq!(streams(&answer), ["sub"], "{answer}");
    // 92 %: still full (it clears under 90 %).
    assert_eq!(measured(230 * GB).await, "full");
    assert_eq!(measured(220 * GB).await, "warn");
    let (_, answer) = ask_hub(&api, &hub, &camera).await;
    assert_eq!(streams(&answer), ["main"], "{answer}");

    // Left out of the bundle: it stops uploading; its clips stay readable
    // until they age out (`deleteAt`).
    let path = format!("/v1/recording/covered/{}/{camera}", hub.id);
    let (s, v) = api
        .call(
            Method::PUT,
            &path,
            Some(&owner.access),
            Some(json!({ "off": true })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["covered"][0]["state"], "off", "{v}");
    let (_, answer) = ask_hub(&api, &hub, &camera).await;
    assert_eq!(
        (
            answer["cameras"][0]["state"].as_str(),
            streams(&answer).len()
        ),
        (Some("ended"), 0),
        "{answer}"
    );
    assert!(answer["cameras"][0]["deleteAt"].is_string(), "{answer}");
    api.post(
        "/_local/hubs/owner",
        None,
        json!({ "hubId": hub.id, "accountId": null }),
    )
    .await;
    api.delete(&owner).await;
}

/// Encrypted with your key (ADR 0035): the account's public key and its
/// keyring, sealed on the phone, set, read back and cleared. Locally and
/// deployed alike (a guest account, deleted after).
#[tokio::test]
#[ignore = "needs a running cloud (make e2e)"]
async fn the_clip_key_and_the_sealed_keyring() {
    let api = Api::from_env();
    let owner = api.guest().await;
    let (s, v) = api.get("/v1/recording/clip-key", &owner.access).await;
    if v["error"]["code"] == "recording_unavailable" {
        api.delete(&owner).await;
        return;
    }
    assert_eq!(s, StatusCode::NOT_FOUND, "off at first: {v}");

    // The contract's key (contracts/fixtures/recording/clip_key.json).
    let key = |public: &str| json!({ "publicKey": public });
    let path = "/v1/recording/clip-key";
    let (s, v) = api
        .call(
            Method::PUT,
            path,
            Some(&owner.access),
            Some(key("not a key")),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    let public = "j0DFrbaPJWJK5bIU6nZ6bslNgp09e14a0bpvPiE4KF8";
    let (s, v) = api
        .call(Method::PUT, path, Some(&owner.access), Some(key(public)))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (v["keyId"].as_str(), v["publicKey"].as_str()),
        (Some("7t2IPaCpRRWT3Ao45YP7dw"), Some(public))
    );
    let (s, read) = api.get(path, &owner.access).await;
    assert_eq!((s, read), (StatusCode::OK, v));

    // The keyring's copy: opaque here, given back as it was.
    let keys = "/v1/recording/clip-keys";
    let (s, v) = api.get(keys, &owner.access).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{v}");
    let copy =
        json!({ "sealed": "c2VhbGVkLW9uLXRoZS1waG9uZQ", "codeKeyId": "HJs0VesOcduEu_4sm5OoIw" });
    let (s, v) = api
        .call(Method::PUT, keys, Some(&owner.access), Some(copy.clone()))
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
    let (s, v) = api.get(keys, &owner.access).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (&v["sealed"], &v["codeKeyId"]),
        (&copy["sealed"], &copy["codeKeyId"])
    );

    // Off: new clips plain again; the keyring stays for the sealed ones.
    let (s, v) = api
        .call(Method::DELETE, path, Some(&owner.access), None)
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
    assert_eq!(api.get(path, &owner.access).await.0, StatusCode::NOT_FOUND);
    assert_eq!(api.get(keys, &owner.access).await.0, StatusCode::OK);
    api.delete(&owner).await;
}
