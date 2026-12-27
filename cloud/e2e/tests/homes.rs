//! Homes (`contracts/homes.md`) end to end: hub links and rejoin tokens,
//! camera claims and join requests, backups, settings sync, the alert
//! history and the hub setup email. Plans and emails come from the local
//! server's `/_local` routes, so the Plus and email parts run locally only.

use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use base64::Engine as _;
use camstead_e2e::{Api, Session, TestHub, b64url};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

const FP: &str = "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789-_AbCdE";

fn unb64(s: &str) -> Vec<u8> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(s)
        .expect("base64url")
}

fn random32() -> String {
    b64url(uuid::Uuid::new_v4().as_bytes().repeat(2).as_slice())
}

fn email_of(s: &Session) -> String {
    s.raw["user"]["email"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

/// Links `hub` to the account behind `owner`; the cloud's answer.
async fn link(api: &Api, hub: &TestHub, owner: &Session) -> Value {
    let (s, v) = api
        .post("/v1/homes/link-tickets", Some(&owner.access), json!({}))
        .await;
    assert_eq!(s, StatusCode::CREATED, "ticket: {v}");
    let ticket = v["ticket"].as_str().unwrap();
    let body = json!({ "ticket": ticket, "publicKey": hub.public_key(), "name": "Home",
        "certFingerprint": FP, "lanAddresses": ["192.168.1.76:8443"] });
    let (s, v) = api
        .hub_call(hub, Method::POST, "/v1/homes/link", Some(body))
        .await;
    assert_eq!(s, StatusCode::OK, "link: {v}");
    v
}

async fn claim(api: &Api, hub: &TestHub, camera: &str, reset: bool) -> Value {
    let (s, v) = api
        .hub_call(
            hub,
            Method::POST,
            "/v1/homes/claims",
            Some(json!({ "camera": camera, "cameraName": "Front Door", "reset": reset })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "claim: {v}");
    v
}

async fn set_plan(api: &Api, account: &Session, plan: &str) {
    let (s, v) = api
        .post(
            "/_local/entitlements",
            None,
            json!({ "accountId": account.user_id, "plan": plan }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "plan: {v}");
}

async fn home_mail(api: &Api, account: &Session) -> Vec<Value> {
    let (_, v) = api
        .call(
            Method::GET,
            &format!("/_local/home-mail?email={}", email_of(account)),
            None,
            None,
        )
        .await;
    v["emails"].as_array().cloned().unwrap_or_default()
}

#[tokio::test]
#[ignore = "e2e: needs a running cloud (make e2e)"]
async fn a_linked_hub_is_listed_and_only_its_owner_gets_rejoin_tokens() {
    let api = Api::from_env();
    if api.is_prod() {
        return;
    }
    let (owner, other) = (api.account().await, api.account().await);
    let hub = TestHub::new();
    let linked = link(&api, &hub, &owner).await;
    assert_eq!(linked["accountId"], owner.user_id.as_str());
    assert!(linked["email"].as_str().unwrap().contains("***@"));
    let jwks = linked["keys"]["keys"].as_array().unwrap().clone();
    assert!(!jwks.is_empty());

    let (s, homes) = api.get("/v1/me/homes", &owner.access).await;
    assert_eq!(s, StatusCode::OK);
    let home = homes["homes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["hubId"] == hub.id.as_str())
        .expect("the linked hub");
    assert_eq!(home["certFingerprint"], FP);
    let (_, none) = api.get("/v1/me/homes", &other.access).await;
    assert_eq!(none["homes"], json!([]));

    // The owner's new phone gets a token the hub can check with the keys
    // it pinned when linked.
    let phone = TestHub::new();
    let path = format!("/v1/me/homes/{}/rejoin", hub.id);
    let (s, v) = api
        .post(
            &path,
            Some(&owner.access),
            json!({ "publicKey": phone.public_key() }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "rejoin: {v}");
    let token = v["token"].as_str().unwrap();
    let parts: Vec<&str> = token.split('.').collect();
    let header: Value = serde_json::from_slice(&unb64(parts[0])).unwrap();
    let claims: Value = serde_json::from_slice(&unb64(parts[1])).unwrap();
    assert_eq!(header["typ"], "rejoin+jwt");
    assert_eq!(claims["aud"], format!("camstead-hub:{}", hub.id));
    assert_eq!(claims["sub"], owner.user_id.as_str());
    assert_eq!(claims["dpk"], phone.public_key());
    assert_eq!(
        claims["exp"].as_i64().unwrap() - claims["iat"].as_i64().unwrap(),
        300
    );
    let key = jwks
        .iter()
        .find(|k| k["kid"] == header["kid"])
        .expect("signed with a pinned key");
    UnparsedPublicKey::new(&ED25519, unb64(key["x"].as_str().unwrap()))
        .verify(
            format!("{}.{}", parts[0], parts[1]).as_bytes(),
            &unb64(parts[2]),
        )
        .expect("the pinned key verifies it");

    let (s, _) = api
        .post(
            &path,
            Some(&other.access),
            json!({ "publicKey": phone.public_key() }),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "not the owner");

    // Unlinked on the hub.
    let (s, _) = api
        .hub_call(&hub, Method::DELETE, "/v1/homes/link", None)
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = api
        .post(
            &path,
            Some(&owner.access),
            json!({ "publicKey": phone.public_key() }),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    api.delete(&owner).await;
    api.delete(&other).await;
}

/// §2a: the hub doesn't know this account, so it asks the home's owner.
#[tokio::test]
#[ignore = "e2e: needs a running cloud (make e2e)"]
async fn someone_new_asks_to_join_a_home_and_the_owner_answers() {
    let api = Api::from_env();
    if api.is_prod() {
        return;
    }
    let (owner, sam) = (api.account().await, api.account().await);
    let hub = TestHub::new();
    link(&api, &hub, &owner).await;
    let x25519 = random32();
    let ask = json!({ "hubId": hub.id, "publicKey": x25519, "deviceName": "Sam's phone" });
    let (s, made) = api
        .post("/v1/me/join-requests", Some(&sam.access), ask)
        .await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    let id = made["id"].as_str().unwrap().to_string();
    if api.is_local() {
        let mail = home_mail(&api, &owner).await;
        assert!(
            mail.iter().any(|m| m["kind"] == "homeRequested"),
            "{mail:?}"
        );
    }
    let homes = "/v1/me/join-requests?homes=1";
    let (_, list) = api.get(homes, &owner.access).await;
    assert_eq!(list["incoming"][0]["id"], id.as_str(), "{list}");
    assert_eq!(list["incoming"][0]["publicKey"], x25519.as_str());

    let invite = b64url(&[9u8; 120]);
    let path = format!("/v1/me/join-requests/{id}/invite");
    let body = json!({ "invite": invite });
    let (s, _) = api.post(&path, Some(&sam.access), body.clone()).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "only the owner answers");
    let (s, v) = api.post(&path, Some(&owner.access), body).await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
    let (_, mine) = api.get(homes, &sam.access).await;
    assert_eq!(mine["outgoing"][0]["state"], "approved");
    assert_eq!(mine["outgoing"][0]["invite"], invite.as_str());
    api.delete(&owner).await;
    api.delete(&sam).await;
}

#[tokio::test]
#[ignore = "e2e: needs a running cloud (make e2e)"]
async fn a_claimed_camera_asks_to_join_or_is_taken_over_after_a_reset() {
    let api = Api::from_env();
    if api.is_prod() {
        return;
    }
    let (owner, sam) = (api.account().await, api.account().await);
    let (hub_a, hub_b) = (TestHub::new(), TestHub::new());
    link(&api, &hub_a, &owner).await;
    link(&api, &hub_b, &sam).await;
    let camera = random32();

    assert_eq!(
        claim(&api, &hub_a, &camera, false).await["state"],
        "claimed"
    );
    let refused = claim(&api, &hub_b, &camera, false).await;
    assert_eq!(refused["state"], "elsewhere");
    let ask = refused["ask"].as_str().unwrap();

    // Ask to join.
    let x25519 = random32();
    let (s, made) = api
        .post(
            "/v1/me/join-requests",
            Some(&sam.access),
            json!({ "ask": ask, "publicKey": x25519, "deviceName": "Sam's phone" }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    let id = made["id"].as_str().unwrap().to_string();
    if api.is_local() {
        let mail = home_mail(&api, &owner).await;
        assert!(
            mail.iter().any(|m| m["kind"] == "joinRequested"),
            "{mail:?}"
        );
    }
    let (_, list) = api.get("/v1/me/join-requests", &owner.access).await;
    assert_eq!(list["incoming"][0]["id"], id.as_str());
    assert_eq!(list["incoming"][0]["hubId"], hub_a.id.as_str());

    // The owner's hub (only it) reads it and leaves the sealed invite.
    let path = format!("/v1/homes/join-requests/{id}");
    let (s, _) = api.hub_call(&hub_b, Method::GET, &path, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, read) = api.hub_call(&hub_a, Method::GET, &path, None).await;
    assert_eq!(s, StatusCode::OK, "{read}");
    assert_eq!(read["camera"], camera.as_str());
    assert_eq!(read["publicKey"], x25519.as_str());
    let invite = b64url(&[9u8; 120]);
    let (s, v) = api
        .hub_call(
            &hub_a,
            Method::POST,
            &format!("{path}/invite"),
            Some(json!({ "invite": invite })),
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
    let (_, mine) = api.get("/v1/me/join-requests", &sam.access).await;
    assert_eq!(mine["outgoing"][0]["state"], "approved");
    assert_eq!(mine["outgoing"][0]["invite"], invite.as_str());

    // Another request, denied.
    let ask = claim(&api, &hub_b, &camera, false).await["ask"].clone();
    let (_, again) = api
        .post(
            "/v1/me/join-requests",
            Some(&sam.access),
            json!({ "ask": ask, "publicKey": x25519, "deviceName": "Sam's phone" }),
        )
        .await;
    let second = again["id"].as_str().unwrap().to_string();
    let (s, _) = api
        .post(
            &format!("/v1/me/join-requests/{second}/deny"),
            Some(&owner.access),
            json!({}),
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, mine) = api.get("/v1/me/join-requests", &sam.access).await;
    let denied = mine["outgoing"]
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["id"] == second.as_str())
        .unwrap()
        .clone();
    assert_eq!(denied["state"], "denied");

    // Taken over after a factory reset: the previous owner is told.
    assert_eq!(
        claim(&api, &hub_b, &camera, true).await["state"],
        "takenOver"
    );
    if api.is_local() {
        let mail = home_mail(&api, &owner).await;
        assert!(mail.iter().any(|m| m["kind"] == "takenOver"), "{mail:?}");
    }
    assert_eq!(
        claim(&api, &hub_a, &camera, false).await["state"],
        "elsewhere"
    );
    // Sam removes it: released.
    let (s, _) = api
        .hub_call(
            &hub_b,
            Method::DELETE,
            &format!("/v1/homes/claims/{camera}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(
        claim(&api, &hub_a, &camera, false).await["state"],
        "claimed"
    );
    api.delete(&owner).await;
    api.delete(&sam).await;
}

#[tokio::test]
#[ignore = "e2e: needs a running cloud (make e2e)"]
async fn backups_need_plus_and_come_back_sealed() {
    let api = Api::from_env();
    if !api.is_local() {
        return;
    }
    let owner = api.account().await;
    let hub = TestHub::new();
    link(&api, &hub, &owner).await;
    let sealed = b64url(&[7u8; 300]);
    let upload =
        json!({ "keyId": "IDwHxneE3DPWEXdc", "hubName": "Home", "cameras": 2, "sealed": sealed });
    let (s, v) = api
        .hub_call(&hub, Method::PUT, "/v1/homes/backup", Some(upload.clone()))
        .await;
    assert_eq!(
        (s, v["error"]["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("plan_required"))
    );
    set_plan(&api, &owner, "plus").await;
    let (s, v) = api
        .hub_call(&hub, Method::PUT, "/v1/homes/backup", Some(upload))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["bytes"], 300);
    let (_, list) = api.get("/v1/me/backups", &owner.access).await;
    assert_eq!(list["backups"][0]["hubId"], hub.id.as_str());
    assert_eq!(list["backups"][0]["restorableUntil"], Value::Null);
    let (s, got) = api
        .get(&format!("/v1/me/backups/{}", hub.id), &owner.access)
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(got["sealed"], sealed.as_str());
    // The plan ends: still restorable, for 90 days.
    set_plan(&api, &owner, "expired").await;
    let (_, list) = api.get("/v1/me/backups", &owner.access).await;
    assert!(list["backups"][0]["restorableUntil"].is_string(), "{list}");
    api.delete(&owner).await;
}

#[tokio::test]
#[ignore = "e2e: needs a running cloud (make e2e)"]
async fn settings_sync_with_revisions() {
    let api = Api::from_env();
    if !api.is_local() {
        return;
    }
    let owner = api.account().await;
    let (_, v) = api.get("/v1/me/settings", &owner.access).await;
    assert_eq!(v["error"]["code"], "plan_required");
    set_plan(&api, &owner, "plus").await;
    let (s, v) = api.get("/v1/me/settings", &owner.access).await;
    assert_eq!((s, v["revision"].as_u64()), (StatusCode::OK, Some(0)));
    let put = |revision: u64, theme: &str| json!({ "settings": { "appearance": { "themeId": theme } }, "revision": revision });
    let (s, v) = api
        .call(
            Method::PUT,
            "/v1/me/settings",
            Some(&owner.access),
            Some(put(0, "lagoon")),
        )
        .await;
    assert_eq!((s, v["revision"].as_u64()), (StatusCode::OK, Some(1)));
    let (s, _) = api
        .call(
            Method::PUT,
            "/v1/me/settings",
            Some(&owner.access),
            Some(put(0, "sunrise")),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "another phone wrote first");
    let (_, v) = api.get("/v1/me/settings", &owner.access).await;
    assert_eq!(v["settings"]["appearance"]["themeId"], "lagoon");
    // Sync off: the copy goes, and the next phone starts from nothing.
    let (s, _) = api
        .call(Method::DELETE, "/v1/me/settings", Some(&owner.access), None)
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, v) = api.get("/v1/me/settings", &owner.access).await;
    assert_eq!(v["revision"], 0, "{v}");
    api.delete(&owner).await;
}

#[tokio::test]
#[ignore = "e2e: needs a running cloud (make e2e)"]
async fn history_is_kept_30_days() {
    let api = Api::from_env();
    if !api.is_local() {
        return;
    }
    let _clock = api.exclusive_clock().await;
    let owner = api.account().await;
    let hub = TestHub::new();
    link(&api, &hub, &owner).await;
    set_plan(&api, &owner, "plus").await;
    let stream = b64url(&uuid::Uuid::new_v4().as_bytes()[..])[..22].to_string();
    let now = api.server_now().await;
    let at = |secs: i64| {
        chrono::DateTime::from_timestamp(secs, 0)
            .unwrap()
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    };
    let sealed = b64url(&[3u8; 64]);
    // One alert about to turn 30 days old, one fresh.
    let old = now - 30 * 86_400 + 5;
    let entries = json!([
        { "id": "old", "at": at(old), "sealed": sealed },
        { "id": "new", "at": at(now), "sealed": sealed },
    ]);
    let (s, v) = api
        .hub_call(
            &hub,
            Method::POST,
            "/v1/homes/history",
            Some(json!({ "stream": stream, "entries": entries })),
        )
        .await;
    // The answer says how long the owner's plan keeps them (Plus: 30 days).
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["days"], 30, "{v}");
    let ids = || async {
        let (_, v) = api
            .call(Method::GET, &format!("/v1/history/{stream}"), None, None)
            .await;
        v["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["id"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids().await, ["new", "old"]);
    api.wait(6).await;
    assert_eq!(
        ids().await,
        ["new"],
        "30 days after its time, an alert is gone"
    );
    // The account goes (in the background here): the purge pass after it
    // takes what was left.
    api.delete(&owner).await;
    for _ in 0..40 {
        let (s, v) = api.post("/_local/homes/sweep", None, json!({})).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        if ids().await.is_empty() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    panic!("a deleted account's history is still there");
}

#[tokio::test]
#[ignore = "e2e: needs a running cloud (make e2e)"]
async fn the_hub_setup_link_goes_to_the_accounts_own_address() {
    let api = Api::from_env();
    let path = "/v1/me/hub-setup-email";
    let (s, v) = api.call(Method::POST, path, None, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "signed out: {v}");
    // A guest has no address: nothing is sent anywhere (deployed too).
    let guest = api.guest().await;
    let (s, v) = api
        .call(Method::POST, path, Some(&guest.access), None)
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "guest: {v}");
    assert_eq!(v["error"]["code"], "no_email");
    // Nor does a guest ever own a hub in the cloud.
    let (s, v) = api
        .post("/v1/homes/link-tickets", Some(&guest.access), json!({}))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "guest ticket: {v}");
    api.delete(&guest).await;
    // Sending is checked locally only: deployed, the e2e address (`.test`)
    // would bounce at SES.
    if !api.is_local() {
        return;
    }
    let owner = api.account().await;
    let body = json!({ "to": "someone-else@e2e.camstead.test" });
    let (s, v) = api
        .call(Method::POST, path, Some(&owner.access), Some(body))
        .await;
    assert_eq!(s, StatusCode::ACCEPTED, "{v}");
    let email = email_of(&owner);
    let masked = format!("{}***@{}", &email[..1], email.split_once('@').unwrap().1);
    assert_eq!(v, json!({ "sentTo": masked }));
    let mails = home_mail(&api, &owner).await;
    assert_eq!(mails.len(), 1, "{mails:?}");
    assert_eq!(mails[0]["kind"], "hubSetup");
    assert_eq!(mails[0]["subject"], "Set up your Camstead hub");
    assert!(
        mails[0]["text"]
            .as_str()
            .unwrap()
            .contains("https://mycamstead.com/hub")
    );
    api.delete(&owner).await;
}

/// `GET /v1/homes/plan` (§9) is served by the deployed API, not only the
/// local server: hub-signed, `409 not_linked` before the hub is linked and
/// the owner's plan after (free here: `ai` off).
#[tokio::test]
#[ignore = "e2e: needs a running cloud (make e2e)"]
async fn a_hub_reads_its_owners_plan_once_linked() {
    let api = Api::from_env();
    if api.is_prod() {
        return;
    }
    let owner = api.account().await;
    let hub = TestHub::new();
    // The first hello registers the hub's key; its requests are signed.
    let (ws, ready) = hub.connect(&api).await;
    assert_eq!(ready["type"], "ready");
    ws.close().await;

    let (s, v) = api
        .hub_call(&hub, Method::GET, "/v1/homes/plan", None)
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "unlinked: {v}");
    assert_eq!(v["error"]["code"], "not_linked");

    link(&api, &hub, &owner).await;
    let (s, v) = api
        .hub_call(&hub, Method::GET, "/v1/homes/plan", None)
        .await;
    assert_eq!(s, StatusCode::OK, "linked: {v}");
    assert_eq!(v["plan"], "free", "{v}");
    assert_eq!(v["ai"], false, "{v}");
    assert_eq!(v["aiEventsPerDay"], 0, "{v}");

    let (s, _) = api
        .hub_call(&hub, Method::DELETE, "/v1/homes/link", None)
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    api.delete(&owner).await;
}
