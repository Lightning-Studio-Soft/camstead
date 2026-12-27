//! Every route of `contracts/homes.md`, in memory: accounts from access
//! tokens, hubs signing like the real ones, plans set by hand, a fake clock
//! and a fake mailer.

use std::sync::Arc;

use bytes::Bytes;
use camstead_domain::auth::UserKind;
use camstead_domain::plans::{Entitlements, Features, Plan, PlanState};
use camstead_domain::push::push_signing_input;
use camstead_homes::store::HomeStore;
use camstead_homes::tokens::{REJOIN_TYP, RejoinClaims};
use camstead_homes::{
    FakeHomeMail, HomesHooks, HomesLimits, HomesState, HomesSweeper, MemoryAccounts, MemoryHomes,
};
use camstead_plans::{HubOwners, MemoryEntitlements};
use camstead_platform::App;
use camstead_platform::auth::mint_access;
use camstead_platform::clock::{Clock, FakeClock};
use camstead_platform::ed25519::Keypair;
use camstead_platform::hooks::AccountHooks;
use camstead_platform::jwt::KeySet;
use camstead_platform::rate_limit::RateLimiter;
use camstead_relay::alert_store::{AlertChannel, AlertChannels, MemoryAlertChannels};
use camstead_rendezvous::{HubKeys, MemoryHubKeys};
use chrono::Duration;
use http::StatusCode;
use serde_json::{Value, json};

const CAMERA: &str = "QO71oyWRt6NFE9YyebwmuOox1dTU4Duy2H7Y746rdAc";
const FP: &str = "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789-_AbCdE";
const X25519: &str = "j0DFrbaPJWJK5bIU6nZ6bslNgp09e14a0bpvPiE4KF8";

fn fixture(name: &str) -> Value {
    let raw = std::fs::read_to_string(format!(
        "{}/../../../contracts/fixtures/homes/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    serde_json::from_str(&raw).unwrap()
}

fn plus(expires: Option<chrono::DateTime<chrono::Utc>>) -> Entitlements {
    let mut e = Entitlements::free();
    e.plan = Plan::Plus;
    e.state = PlanState::Active;
    e.features = Features::PLUS;
    e.expires_at = expires;
    e
}

struct Hub {
    id: String,
    key: Keypair,
}

impl Hub {
    fn new() -> Self {
        Self {
            id: uuid::Uuid::now_v7().to_string(),
            key: Keypair::generate(),
        }
    }
}

struct Answer {
    status: StatusCode,
    body: Value,
    retry_after: Option<String>,
}

struct H {
    app: App,
    clock: Arc<FakeClock>,
    keys: Arc<KeySet>,
    store: Arc<MemoryHomes>,
    plans: Arc<MemoryEntitlements>,
    accounts: Arc<MemoryAccounts>,
    mail: Arc<FakeHomeMail>,
    hub_keys: Arc<MemoryHubKeys>,
    channels: Arc<MemoryAlertChannels>,
}

impl H {
    fn new() -> Self {
        let clock = Arc::new(FakeClock::at_rfc3339("2026-10-12T16:00:00Z"));
        let keys = Arc::new(KeySet::generate_dev().unwrap());
        let store = Arc::new(MemoryHomes::new());
        let plans = Arc::new(MemoryEntitlements::default());
        let accounts = Arc::new(MemoryAccounts::default());
        let mail = Arc::new(FakeHomeMail::new());
        let hub_keys = Arc::new(MemoryHubKeys::default());
        let dyn_clock: Arc<dyn Clock> = clock.clone();
        let state = Arc::new(HomesState {
            store: store.clone(),
            hub_keys: hub_keys.clone(),
            keys: keys.clone(),
            entitlements: plans.clone(),
            accounts: accounts.clone(),
            mail: mail.clone(),
            rate: RateLimiter::memory(),
            clock: dyn_clock,
            limits: HomesLimits::default(),
        });
        Self {
            app: App::new().mount(camstead_homes::router(state).into_service()),
            clock,
            keys,
            store,
            plans,
            accounts,
            mail,
            hub_keys,
            channels: Arc::new(MemoryAlertChannels::new()),
        }
    }

    fn sweeper(&self) -> HomesSweeper {
        HomesSweeper {
            store: self.store.clone(),
            entitlements: self.plans.clone(),
            clock: self.clock.clone(),
        }
    }

    fn hooks(&self) -> HomesHooks {
        HomesHooks {
            store: self.store.clone(),
            channels: self.channels.clone(),
            clock: self.clock.clone(),
        }
    }

    /// A linked hub on Plus with a backup: the account, its id, the hub.
    async fn backed_up(&self, until: Option<chrono::DateTime<chrono::Utc>>) -> (String, Hub) {
        let (a, ta) = self.account("owner@example.com");
        let hub = Hub::new();
        self.link(&hub, &ta).await;
        self.plans.set(&a, plus(until));
        self.upload(&hub).await;
        (a, hub)
    }

    async fn upload(&self, hub: &Hub) {
        let vector = fixture("backup_vector.json");
        let body = json!({ "keyId": vector["keyId"], "hubName": "Home", "cameras": 3, "sealed": vector["sealed"] });
        let ans = self.hub(hub, "PUT", "/v1/homes/backup", Some(body)).await;
        assert_eq!(ans.status, StatusCode::OK, "{}", ans.body);
    }

    async fn has_backup(&self, hub: &Hub) -> bool {
        self.store.backup(&hub.id).await.unwrap().is_some()
    }

    /// The daily sweep every day for `days` days.
    async fn sweep_days(&self, days: i64) {
        for _ in 0..days {
            self.clock.advance(Duration::days(1));
            self.sweeper().run_once().await.unwrap();
        }
    }

    /// An account with an email, and its access token.
    fn account(&self, email: &str) -> (String, String) {
        let id = uuid::Uuid::now_v7().to_string();
        self.accounts.set(&id, email);
        let (token, _) = mint_access(
            &self.keys,
            self.clock.as_ref(),
            &id,
            "session",
            UserKind::Member,
        )
        .unwrap();
        (id, token)
    }

    /// A fresh access token (the clock moved).
    fn token(&self, account: &str) -> String {
        mint_access(
            &self.keys,
            self.clock.as_ref(),
            account,
            "session",
            UserKind::Member,
        )
        .unwrap()
        .0
    }

    async fn send(&self, req: http::request::Builder, body: Vec<u8>) -> Answer {
        let resp = self
            .app
            .handle(
                req.header("x-camstead-source-ip", "203.0.113.9")
                    .body(Bytes::from(body))
                    .unwrap(),
            )
            .await;
        let status = resp.status();
        let retry_after = resp
            .headers()
            .get(http::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let raw = resp.into_body().collect().await.unwrap();
        Answer {
            status,
            body: serde_json::from_slice(&raw).unwrap_or(Value::Null),
            retry_after,
        }
    }

    async fn me(&self, method: &str, path: &str, token: &str, body: Option<Value>) -> Answer {
        let req = http::Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {token}"));
        self.send(
            req,
            body.map(|b| b.to_string().into_bytes()).unwrap_or_default(),
        )
        .await
    }

    async fn hub(&self, hub: &Hub, method: &str, path: &str, body: Option<Value>) -> Answer {
        let raw = body.map(|b| b.to_string().into_bytes()).unwrap_or_default();
        let ts = self.clock.now_secs().to_string();
        let sig = hub.key.sign_b64(push_signing_input(&ts, &raw).as_bytes());
        let req = http::Request::builder()
            .method(method)
            .uri(path)
            .header("x-camstead-hub", &hub.id)
            .header("x-camstead-timestamp", ts)
            .header("x-camstead-signature", sig);
        self.send(req, raw).await
    }

    async fn ticket(&self, token: &str) -> String {
        let a = self.me("POST", "/v1/homes/link-tickets", token, None).await;
        assert_eq!(a.status, StatusCode::CREATED, "{}", a.body);
        a.body["ticket"].as_str().unwrap().to_string()
    }

    fn link_body(&self, hub: &Hub, ticket: &str) -> Value {
        json!({ "ticket": ticket, "publicKey": hub.key.public_key_b64(), "name": "Home",
                "certFingerprint": FP, "lanAddresses": ["192.168.1.76:8443"] })
    }

    /// Links `hub` to the account behind `token`.
    async fn link(&self, hub: &Hub, token: &str) -> Answer {
        let ticket = self.ticket(token).await;
        self.hub(
            hub,
            "POST",
            "/v1/homes/link",
            Some(self.link_body(hub, &ticket)),
        )
        .await
    }

    async fn claim(&self, hub: &Hub, reset: bool) -> Answer {
        self.hub(
            hub,
            "POST",
            "/v1/homes/claims",
            Some(json!({ "camera": CAMERA, "cameraName": "Front Door", "reset": reset })),
        )
        .await
    }
}

// ---- §1 links -----------------------------------------------------------------

#[tokio::test]
async fn a_hub_links_to_its_owner_and_pins_the_keys() {
    let h = H::new();
    let (a, token) = h.account("sam@example.com");
    let hub = Hub::new();
    let ans = h.link(&hub, &token).await;
    assert_eq!(ans.status, StatusCode::OK, "{}", ans.body);
    assert_eq!(ans.body["accountId"], a.as_str());
    assert_eq!(ans.body["email"], "s***@example.com");
    assert_eq!(ans.body["issuer"], h.keys.settings().issuer.as_str());
    assert_eq!(
        ans.body["keys"],
        serde_json::to_value(h.keys.jwks()).unwrap()
    );
    // The hub's key is registered by the link (it never reached the rendezvous).
    assert_eq!(
        h.hub_keys.get(&hub.id).await.unwrap(),
        Some(hub.key.public_key_b64())
    );
    assert_eq!(
        camstead_homes::StoreOwners(h.store.clone())
            .owner_of(&hub.id)
            .await
            .unwrap(),
        Some(a.clone())
    );

    let homes = h.me("GET", "/v1/me/homes", &token, None).await;
    assert_eq!(homes.status, StatusCode::OK);
    let home = &homes.body["homes"][0];
    assert_eq!(home["hubId"], hub.id.as_str());
    assert_eq!(home["certFingerprint"], FP);
    assert_eq!(home["lanAddresses"][0], "192.168.1.76:8443");

    // The hub renames itself and moves.
    h.clock.advance(Duration::minutes(5));
    let up = h
        .hub(
            &hub,
            "PUT",
            "/v1/homes/link",
            Some(json!({ "name": "Cabin", "certFingerprint": FP, "lanAddresses": ["10.0.0.5:8443"] })),
        )
        .await;
    assert_eq!(up.status, StatusCode::OK, "{}", up.body);
    let homes = h.me("GET", "/v1/me/homes", &h.token(&a), None).await;
    assert_eq!(homes.body["homes"][0]["name"], "Cabin");
    assert_ne!(
        homes.body["homes"][0]["linkedAt"],
        homes.body["homes"][0]["updatedAt"]
    );

    // Someone else's homes don't show it.
    let (_, other) = h.account("ana@example.com");
    let none = h.me("GET", "/v1/me/homes", &other, None).await;
    assert_eq!(none.body["homes"], json!([]));

    // Unlinked on the hub.
    let del = h.hub(&hub, "DELETE", "/v1/homes/link", None).await;
    assert_eq!(del.status, StatusCode::NO_CONTENT);
    let homes = h.me("GET", "/v1/me/homes", &h.token(&a), None).await;
    assert_eq!(homes.body["homes"], json!([]));
}

#[tokio::test]
async fn tickets_are_single_use_and_keys_cant_be_swapped() {
    let h = H::new();
    let (_, token) = h.account("sam@example.com");
    let hub = Hub::new();
    let ticket = h.ticket(&token).await;
    let body = h.link_body(&hub, &ticket);
    assert_eq!(
        h.hub(&hub, "POST", "/v1/homes/link", Some(body.clone()))
            .await
            .status,
        StatusCode::OK
    );
    let again = h.hub(&hub, "POST", "/v1/homes/link", Some(body)).await;
    assert_eq!(again.status, StatusCode::BAD_REQUEST);
    assert_eq!(again.body["error"]["code"], "invalid_token");

    // An imposter with the hub's id but its own key.
    let imposter = Hub {
        id: hub.id.clone(),
        key: Keypair::generate(),
    };
    let ticket = h.ticket(&token).await;
    let ans = h
        .hub(
            &imposter,
            "POST",
            "/v1/homes/link",
            Some(h.link_body(&imposter, &ticket)),
        )
        .await;
    assert_eq!(ans.status, StatusCode::UNAUTHORIZED);
    assert_eq!(ans.body["error"]["code"], "bad_signature");

    // A body naming the hub's key, signed by another.
    let ticket = h.ticket(&token).await;
    let ans = h
        .hub(
            &imposter,
            "POST",
            "/v1/homes/link",
            Some(h.link_body(&hub, &ticket)),
        )
        .await;
    assert_eq!(ans.status, StatusCode::UNAUTHORIZED);

    // An expired ticket.
    let ticket = h.ticket(&token).await;
    h.clock.advance(Duration::minutes(11));
    let ans = h
        .hub(
            &hub,
            "POST",
            "/v1/homes/link",
            Some(h.link_body(&hub, &ticket)),
        )
        .await;
    assert_eq!(ans.body["error"]["code"], "invalid_token");

    // No ticket without an account.
    let a = h.me("POST", "/v1/homes/link-tickets", "nope", None).await;
    assert_eq!(a.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn relinking_moves_the_hub_and_unlinking_from_the_account_is_404_not_linked() {
    let h = H::new();
    let (a, ta) = h.account("sam@example.com");
    let (b, tb) = h.account("ana@example.com");
    let hub = Hub::new();
    h.link(&hub, &ta).await;
    let ans = h.link(&hub, &tb).await;
    assert_eq!(ans.body["accountId"], b.as_str());
    let homes = h.me("GET", "/v1/me/homes", &ta, None).await;
    assert_eq!(homes.body["homes"], json!([]));
    let _ = a;

    // b forgets it (a lost hub).
    let path = format!("/v1/me/homes/{}", hub.id);
    assert_eq!(
        h.me("DELETE", &path, &ta, None).await.status,
        StatusCode::NOT_FOUND,
        "not a's"
    );
    assert_eq!(
        h.me("DELETE", &path, &tb, None).await.status,
        StatusCode::NO_CONTENT
    );
    let up = h
        .hub(
            &hub,
            "PUT",
            "/v1/homes/link",
            Some(json!({ "name": "Home", "certFingerprint": FP, "lanAddresses": [] })),
        )
        .await;
    assert_eq!(up.status, StatusCode::NOT_FOUND);
    assert_eq!(up.body["error"]["code"], "not_linked");
}

// ---- §1a the other people of a home ---------------------------------------------

async fn joins(h: &H, hub: &Hub, token: &str) -> Answer {
    let t = h
        .me(
            "POST",
            "/v1/homes/member-tickets",
            token,
            Some(json!({ "hubId": hub.id })),
        )
        .await;
    assert_eq!(t.status, StatusCode::CREATED, "{}", t.body);
    let body = json!({ "ticket": t.body["ticket"] });
    h.hub(hub, "POST", "/v1/homes/members", Some(body)).await
}

async fn home_ids(h: &H, token: &str) -> Vec<(String, bool)> {
    h.me("GET", "/v1/me/homes", token, None).await.body["homes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| {
            (
                x["hubId"].as_str().unwrap().to_string(),
                x["owner"].as_bool().unwrap(),
            )
        })
        .collect()
}

async fn rejoins(h: &H, hub: &Hub, token: &str) -> StatusCode {
    let body = json!({ "publicKey": Keypair::generate().public_key_b64() });
    let path = format!("/v1/me/homes/{}/rejoin", hub.id);
    h.me("POST", &path, token, Some(body)).await.status
}

#[tokio::test]
async fn a_member_sees_the_home_and_gets_rejoin_tokens() {
    let h = H::new();
    let (a, ta) = h.account("sam@example.com");
    let (b, tb) = h.account("ana@example.com");
    let (hub, own) = (Hub::new(), Hub::new());
    // Nobody belongs to a hub without an owner account.
    h.hub_keys
        .register_or_check(&hub.id, &hub.key.public_key_b64(), 0)
        .await
        .unwrap();
    let early = joins(&h, &hub, &tb).await;
    assert_eq!(early.status, StatusCode::CONFLICT);
    assert_eq!(early.body["error"]["code"], "not_linked");

    h.link(&hub, &ta).await;
    h.link(&own, &tb).await;
    assert_eq!(rejoins(&h, &hub, &tb).await, StatusCode::NOT_FOUND);
    let ans = joins(&h, &hub, &tb).await;
    assert_eq!(ans.status, StatusCode::OK, "{}", ans.body);
    assert_eq!(ans.body, json!({ "accountId": b }));
    assert_eq!(joins(&h, &hub, &tb).await.status, StatusCode::OK, "again");
    // Its own home first, then the one it belongs to.
    assert_eq!(
        home_ids(&h, &tb).await,
        [(own.id.clone(), true), (hub.id.clone(), false)]
    );
    assert_eq!(rejoins(&h, &hub, &tb).await, StatusCode::CREATED);
    // The owner's own phones aren't members.
    let mine = joins(&h, &hub, &ta).await;
    assert_eq!(mine.body, json!({ "accountId": a }));
    assert_eq!(home_ids(&h, &ta).await, [(hub.id.clone(), true)]);
    assert_eq!(h.store.members_of(&hub.id).await.unwrap().len(), 1);

    // Leaving the list isn't unlinking the owner's hub.
    let path = format!("/v1/me/homes/{}", hub.id);
    let left = h.me("DELETE", &path, &tb, None).await;
    assert_eq!(left.status, StatusCode::NO_CONTENT);
    assert_eq!(home_ids(&h, &tb).await, [(own.id.clone(), true)]);
    assert_eq!(home_ids(&h, &ta).await, [(hub.id.clone(), true)]);
    assert_eq!(rejoins(&h, &hub, &tb).await, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_member_ticket_is_for_one_hub_once() {
    let h = H::new();
    let (_, ta) = h.account("sam@example.com");
    let (_, tb) = h.account("ana@example.com");
    let (hub, other) = (Hub::new(), Hub::new());
    h.link(&hub, &ta).await;
    h.link(&other, &ta).await;
    let t = h
        .me(
            "POST",
            "/v1/homes/member-tickets",
            &tb,
            Some(json!({ "hubId": hub.id })),
        )
        .await;
    let body = json!({ "ticket": t.body["ticket"] });
    let stolen = h
        .hub(&other, "POST", "/v1/homes/members", Some(body.clone()))
        .await;
    assert_eq!(stolen.body["error"]["code"], "invalid_token");
    let first = h
        .hub(&hub, "POST", "/v1/homes/members", Some(body.clone()))
        .await;
    assert_eq!(first.status, StatusCode::OK);
    let twice = h.hub(&hub, "POST", "/v1/homes/members", Some(body)).await;
    assert_eq!(twice.body["error"]["code"], "invalid_token");
    // A link ticket makes nobody a member, a member's links nothing.
    let link = json!({ "ticket": h.ticket(&tb).await });
    let wrong = h.hub(&hub, "POST", "/v1/homes/members", Some(link)).await;
    assert_eq!(wrong.body["error"]["code"], "invalid_token");
    let bad = h
        .me(
            "POST",
            "/v1/homes/member-tickets",
            &tb,
            Some(json!({ "hubId": "x" })),
        )
        .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn the_hub_and_unlinking_forget_members() {
    let h = H::new();
    let (_, ta) = h.account("sam@example.com");
    let (_, tb) = h.account("ana@example.com");
    let (c, tc) = h.account("kim@example.com");
    let hub = Hub::new();
    h.link(&hub, &ta).await;
    joins(&h, &hub, &tb).await;
    joins(&h, &hub, &tc).await;
    let update = |members: Option<Vec<&str>>| {
        let mut v = json!({ "name": "Home", "certFingerprint": FP, "lanAddresses": [] });
        if let Some(m) = members {
            v["members"] = json!(m);
        }
        Some(v)
    };
    // An older hub names nobody: nobody is forgotten.
    h.hub(&hub, "PUT", "/v1/homes/link", update(None)).await;
    assert_eq!(h.store.members_of(&hub.id).await.unwrap().len(), 2);
    // An account the hub names but never brought here isn't added.
    let known = Some(vec![c.as_str(), "someone-else"]);
    h.hub(&hub, "PUT", "/v1/homes/link", update(known)).await;
    let left = h.store.members_of(&hub.id).await.unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].account_id, c);
    assert_eq!(rejoins(&h, &hub, &tb).await, StatusCode::NOT_FOUND);
    // The owner unlinks: the rest go too.
    h.hub(&hub, "DELETE", "/v1/homes/link", None).await;
    assert!(h.store.members_of(&hub.id).await.unwrap().is_empty());
    assert_eq!(home_ids(&h, &tc).await, []);
}

#[tokio::test]
async fn deleting_an_account_forgets_its_homes_and_its_members() {
    let h = H::new();
    let (a, ta) = h.account("sam@example.com");
    let (b, tb) = h.account("ana@example.com");
    let (hub, lake) = (Hub::new(), Hub::new());
    h.link(&hub, &ta).await;
    h.link(&lake, &tb).await;
    joins(&h, &hub, &tb).await;
    joins(&h, &lake, &ta).await;
    h.hooks().purge(&a).await.unwrap();
    assert!(h.store.members_of(&hub.id).await.unwrap().is_empty());
    assert!(h.store.members_of(&lake.id).await.unwrap().is_empty());
    assert_eq!(home_ids(&h, &tb).await, [(lake.id.clone(), true)]);
    assert!(h.store.memberships_of(&b).await.unwrap().is_empty());
}

// ---- §2 rejoin ----------------------------------------------------------------

#[tokio::test]
async fn only_the_owner_account_gets_rejoin_tokens() {
    let h = H::new();
    let (a, ta) = h.account("sam@example.com");
    let (_, tb) = h.account("ana@example.com");
    let hub = Hub::new();
    h.link(&hub, &ta).await;
    let phone = Keypair::generate();
    let path = format!("/v1/me/homes/{}/rejoin", hub.id);
    let body = json!({ "publicKey": phone.public_key_b64() });

    let ans = h.me("POST", &path, &ta, Some(body.clone())).await;
    assert_eq!(ans.status, StatusCode::CREATED, "{}", ans.body);
    let token = ans.body["token"].as_str().unwrap();
    let claims: RejoinClaims = h
        .keys
        .verify(
            token,
            REJOIN_TYP,
            &format!("camstead-hub:{}", hub.id),
            h.clock.now_secs(),
        )
        .unwrap();
    assert_eq!(claims.sub, a);
    assert_eq!(claims.dpk, phone.public_key_b64());
    assert_eq!(claims.exp - claims.iat, 300);
    assert_eq!(
        ans.body["expiresAt"],
        chrono::DateTime::from_timestamp(claims.exp, 0)
            .unwrap()
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    );
    // Not for another account, and not for a hub nobody linked.
    assert_eq!(
        h.me("POST", &path, &tb, Some(body.clone())).await.status,
        StatusCode::NOT_FOUND
    );
    let stranger = format!("/v1/me/homes/{}/rejoin", Hub::new().id);
    assert_eq!(
        h.me("POST", &stranger, &ta, Some(body.clone()))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    // A bad key.
    let bad = h
        .me("POST", &path, &ta, Some(json!({ "publicKey": "short" })))
        .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
    // 10 an hour: a used 3 above (a token, a stranger hub, a bad key).
    for _ in 0..7 {
        h.me("POST", &path, &ta, Some(body.clone())).await;
    }
    let limited = h.me("POST", &path, &ta, Some(body)).await;
    assert_eq!(limited.status, StatusCode::TOO_MANY_REQUESTS);
}

// ---- §3 claims ----------------------------------------------------------------

#[tokio::test]
async fn a_claimed_camera_is_refused_elsewhere_and_ask_to_join_makes_an_invite() {
    let h = H::new();
    let (a, ta) = h.account("owner@example.com");
    let (b, tb) = h.account("sam@example.com");
    let (hub_a, hub_b, hub_c) = (Hub::new(), Hub::new(), Hub::new());
    h.link(&hub_a, &ta).await;
    h.link(&hub_b, &tb).await;
    // An unlinked hub registers its key through the rendezvous.
    h.hub_keys
        .register_or_check(&hub_c.id, &hub_c.key.public_key_b64(), 0)
        .await
        .unwrap();

    // Nobody holds it, and hub C has no account: nothing is claimed.
    assert_eq!(h.claim(&hub_c, false).await.body["state"], "unclaimed");
    let first = h.claim(&hub_a, false).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.body);
    assert_eq!(first.body, json!({ "state": "claimed" }));
    // Adding it again on the same home is fine.
    assert_eq!(h.claim(&hub_a, false).await.body["state"], "claimed");

    // The second account's hub (and an unlinked one) are refused.
    let refused = h.claim(&hub_b, false).await;
    assert_eq!(refused.body["state"], "elsewhere");
    let ask = refused.body["ask"].as_str().unwrap().to_string();
    assert_eq!(h.claim(&hub_c, false).await.body["state"], "elsewhere");
    assert_eq!(h.store.claim(CAMERA).await.unwrap().unwrap().account_id, a);

    // Sam asks to join.
    let create = json!({ "ask": ask, "publicKey": X25519, "deviceName": "Sam's Pixel" });
    let made = h
        .me("POST", "/v1/me/join-requests", &tb, Some(create.clone()))
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    assert_eq!(made.body["state"], "pending");
    assert_eq!(made.body["cameraName"], "Front Door");
    assert_eq!(made.body["invite"], Value::Null);
    let id = made.body["id"].as_str().unwrap().to_string();
    // Asking twice is the same request, one email.
    let again = h
        .me("POST", "/v1/me/join-requests", &tb, Some(create))
        .await;
    assert_eq!(again.body["id"], id.as_str());
    let emails = h.mail.sent_to("owner@example.com");
    assert_eq!(emails.len(), 1);
    assert_eq!(emails[0].kind, "joinRequested");
    assert!(emails[0].text.contains("Front Door"));
    assert!(!emails[0].text.contains(CAMERA), "never the hash");

    // The owner sees it, with the asker masked.
    let list = h.me("GET", "/v1/me/join-requests", &ta, None).await;
    let incoming = &list.body["incoming"][0];
    assert_eq!(incoming["id"], id.as_str());
    assert_eq!(incoming["from"], "s***@example.com");
    assert_eq!(incoming["hubId"], hub_a.id.as_str());
    assert_eq!(list.body["outgoing"], json!([]));

    // Only the owner's hub reads it.
    let path = format!("/v1/homes/join-requests/{id}");
    assert_eq!(
        h.hub(&hub_b, "GET", &path, None).await.status,
        StatusCode::NOT_FOUND
    );
    let read = h.hub(&hub_a, "GET", &path, None).await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.body);
    assert_eq!(read.body["camera"], CAMERA);
    assert_eq!(read.body["publicKey"], X25519);

    // The owner's hub leaves the sealed invite: approved.
    let invite = fixture("join_invite_vector.json")["invite"].clone();
    let up = h
        .hub(
            &hub_a,
            "POST",
            &format!("{path}/invite"),
            Some(json!({ "invite": invite })),
        )
        .await;
    assert_eq!(up.status, StatusCode::NO_CONTENT, "{}", up.body);
    let mine = h.me("GET", "/v1/me/join-requests", &tb, None).await;
    let out = &mine.body["outgoing"][0];
    assert_eq!(out["state"], "approved");
    assert_eq!(out["invite"], invite);
    // No longer pending: the hub can't read or approve it again.
    assert_eq!(
        h.hub(&hub_a, "GET", &path, None).await.status,
        StatusCode::NOT_FOUND
    );
    // The camera stays the owner's: an invite, not a transfer.
    assert_eq!(h.store.claim(CAMERA).await.unwrap().unwrap().account_id, a);
    let _ = b;
}

#[tokio::test]
async fn the_owner_denies_and_requests_expire() {
    let h = H::new();
    let (_, ta) = h.account("owner@example.com");
    let (_, tb) = h.account("sam@example.com");
    let (hub_a, hub_b) = (Hub::new(), Hub::new());
    h.link(&hub_a, &ta).await;
    h.link(&hub_b, &tb).await;
    h.claim(&hub_a, false).await;
    let ask = h.claim(&hub_b, false).await.body["ask"].clone();
    let made = h
        .me(
            "POST",
            "/v1/me/join-requests",
            &tb,
            Some(json!({ "ask": ask, "publicKey": X25519, "deviceName": "Sam" })),
        )
        .await;
    let id = made.body["id"].as_str().unwrap().to_string();
    // Sam can't deny their own request; the owner can.
    let deny = format!("/v1/me/join-requests/{id}/deny");
    assert_eq!(
        h.me("POST", &deny, &tb, None).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        h.me("POST", &deny, &ta, None).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        h.me("POST", &deny, &ta, None).await.status,
        StatusCode::CONFLICT
    );
    let mine = h.me("GET", "/v1/me/join-requests", &tb, None).await;
    assert_eq!(mine.body["outgoing"][0]["state"], "denied");
    // A denied request can't be approved by the hub.
    assert_eq!(
        h.hub(
            &hub_a,
            "GET",
            &format!("/v1/homes/join-requests/{id}"),
            None
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    // Either side removes it.
    assert_eq!(
        h.me("DELETE", &format!("/v1/me/join-requests/{id}"), &tb, None)
            .await
            .status,
        StatusCode::NO_CONTENT
    );

    // A new request expires after 7 days, then goes a week later.
    let ask = h.claim(&hub_b, false).await.body["ask"].clone();
    h.me(
        "POST",
        "/v1/me/join-requests",
        &tb,
        Some(json!({ "ask": ask, "publicKey": X25519, "deviceName": "Sam" })),
    )
    .await;
    let owner = h.store.claim(CAMERA).await.unwrap().unwrap().account_id;
    h.clock.advance(Duration::days(7));
    let list = h
        .me("GET", "/v1/me/join-requests", &h.token(&owner), None)
        .await;
    assert_eq!(list.body["incoming"][0]["state"], "expired");
    h.clock.advance(Duration::days(7));
    let list = h
        .me("GET", "/v1/me/join-requests", &h.token(&owner), None)
        .await;
    assert_eq!(list.body["incoming"], json!([]));
}

const HOMES: &str = "/v1/me/join-requests?homes=1";

/// Asks to join `hub`'s home, with the key of the phone that asks.
async fn ask_home(h: &H, hub: &Hub, token: &str, key: &str) -> Answer {
    let body = json!({ "hubId": hub.id, "publicKey": key, "deviceName": "Sam's Pixel" });
    h.me("POST", "/v1/me/join-requests", token, Some(body))
        .await
}

/// §2a: someone the hub doesn't know asks, and the owner's app answers with
/// an invite only they can open.
#[tokio::test]
async fn asking_to_join_a_home_goes_to_its_owner_account() {
    let h = H::new();
    let (_, ta) = h.account("owner@example.com");
    let (_, tb) = h.account("sam@example.com");
    let hub = Hub::new();
    // Nobody linked it: there's no one to ask.
    assert_eq!(
        ask_home(&h, &hub, &tb, X25519).await.status,
        StatusCode::NOT_FOUND
    );
    h.link(&hub, &ta).await;

    let made = ask_home(&h, &hub, &tb, X25519).await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    assert_eq!(made.body["state"], "pending");
    assert_eq!(made.body["home"], true);
    assert_eq!(made.body["cameraName"], "Home");
    let id = made.body["id"].as_str().unwrap().to_string();
    // Set up again meanwhile: the same request, to the new key, one email.
    let key = "NYBy1jZYgNGu6jKa35EhODhR7SGijjt16WXQ0s0WYlQ";
    let again = ask_home(&h, &hub, &tb, key).await;
    assert_eq!(again.body["id"], id.as_str());
    let emails = h.mail.sent_to("owner@example.com");
    assert_eq!(emails.len(), 1);
    assert_eq!(emails[0].kind, "homeRequested");
    assert_eq!(emails[0].subject, "Someone wants to join Home");
    // Its own owner can't ask.
    assert_eq!(
        ask_home(&h, &hub, &ta, X25519).await.status,
        StatusCode::CONFLICT
    );

    // The owner sees it with the key to seal to. An app that only knows
    // cameras doesn't: its Approve couldn't work.
    let list = h.me("GET", HOMES, &ta, None).await;
    let incoming = &list.body["incoming"][0];
    assert_eq!(incoming["id"], id.as_str());
    assert_eq!(incoming["home"], true);
    assert_eq!(incoming["hubId"], hub.id.as_str());
    assert_eq!(incoming["from"], "s***@example.com");
    assert_eq!(incoming["publicKey"], key);
    let old = h.me("GET", "/v1/me/join-requests", &ta, None).await;
    assert_eq!(old.body["incoming"], json!([]));
    // It isn't a camera's: the hub has nothing to read or answer.
    let by_hub = format!("/v1/homes/join-requests/{id}");
    assert_eq!(
        h.hub(&hub, "GET", &by_hub, None).await.status,
        StatusCode::NOT_FOUND
    );

    let path = format!("/v1/me/join-requests/{id}/invite");
    let invite = fixture("join_invite_vector.json")["invite"].clone();
    let body = Some(json!({ "invite": invite }));
    // Not the asker's to approve, and never something that isn't sealed.
    assert_eq!(
        h.me("POST", &path, &tb, body.clone()).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        h.me("POST", &path, &ta, Some(json!({ "invite": "c2hvcnQ" })))
            .await
            .status,
        StatusCode::BAD_REQUEST
    );
    let up = h.me("POST", &path, &ta, body.clone()).await;
    assert_eq!(up.status, StatusCode::NO_CONTENT, "{}", up.body);
    let mine = h.me("GET", HOMES, &tb, None).await;
    assert_eq!(mine.body["outgoing"][0]["state"], "approved");
    assert_eq!(mine.body["outgoing"][0]["invite"], invite);
    // Answered once.
    assert_eq!(
        h.me("POST", &path, &ta, body).await.status,
        StatusCode::CONFLICT
    );
}

#[tokio::test]
async fn a_home_that_changed_accounts_cant_be_answered_by_the_old_one() {
    let h = H::new();
    let (_, ta) = h.account("owner@example.com");
    let (_, tb) = h.account("sam@example.com");
    let (_, tc) = h.account("next@example.com");
    let hub = Hub::new();
    h.link(&hub, &ta).await;
    let made = ask_home(&h, &hub, &tb, X25519).await;
    let id = made.body["id"].as_str().unwrap().to_string();
    h.link(&hub, &tc).await;
    let invite = fixture("join_invite_vector.json")["invite"].clone();
    let path = format!("/v1/me/join-requests/{id}/invite");
    assert_eq!(
        h.me("POST", &path, &ta, Some(json!({ "invite": invite })))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    // Asking again goes to the new owner.
    let again = ask_home(&h, &hub, &tb, X25519).await;
    assert_ne!(again.body["id"], id.as_str());
    assert_eq!(h.mail.sent_to("next@example.com").len(), 1);
}

/// An owner who said no isn't emailed all day by the same person, nor asked
/// by an account nobody can recognize.
#[tokio::test]
async fn asking_to_join_a_home_is_limited() {
    let h = H::new();
    let (a, ta) = h.account("owner@example.com");
    let (b, _) = h.account("sam@example.com");
    let hub = Hub::new();
    h.link(&hub, &ta).await;
    for _ in 0..3 {
        let made = ask_home(&h, &hub, &h.token(&b), X25519).await;
        assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
        let id = made.body["id"].as_str().unwrap();
        let deny = format!("/v1/me/join-requests/{id}/deny");
        assert_eq!(
            h.me("POST", &deny, &h.token(&a), None).await.status,
            StatusCode::NO_CONTENT
        );
        h.clock.advance(Duration::hours(2));
    }
    let tb = h.token(&b);
    let more = ask_home(&h, &hub, &tb, X25519).await;
    assert_eq!(more.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(h.mail.sent_to("owner@example.com").len(), 3);

    let both = json!({ "ask": "x", "hubId": hub.id, "publicKey": X25519, "deviceName": "Sam" });
    for bad in [
        both,
        json!({ "publicKey": X25519, "deviceName": "Sam" }),
        json!({ "hubId": "no such/hub", "publicKey": X25519, "deviceName": "Sam" }),
    ] {
        let r = h.me("POST", "/v1/me/join-requests", &tb, Some(bad)).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    }
}

#[tokio::test]
async fn take_over_after_a_reset_moves_the_claim_and_emails_the_previous_owner() {
    let h = H::new();
    let (a, ta) = h.account("owner@example.com");
    let (b, tb) = h.account("sam@example.com");
    let (hub_a, hub_b) = (Hub::new(), Hub::new());
    h.link(&hub_a, &ta).await;
    h.link(&hub_b, &tb).await;
    h.claim(&hub_a, false).await;

    let taken = h.claim(&hub_b, true).await;
    assert_eq!(taken.body, json!({ "state": "takenOver" }));
    assert_eq!(h.store.claim(CAMERA).await.unwrap().unwrap().account_id, b);
    let emails = h.mail.sent_to("owner@example.com");
    assert_eq!(emails.len(), 1);
    assert_eq!(emails[0].kind, "takenOver");
    assert!(emails[0].text.contains("Front Door was reset"));
    assert!(h.mail.sent_to("sam@example.com").is_empty());
    // Now a's hub is the one refused.
    assert_eq!(h.claim(&hub_a, false).await.body["state"], "elsewhere");

    // The owner releases it by removing the camera; the old hub can't.
    let path = format!("/v1/homes/claims/{CAMERA}");
    assert_eq!(
        h.hub(&hub_a, "DELETE", &path, None).await.status,
        StatusCode::NO_CONTENT
    );
    assert!(h.store.claim(CAMERA).await.unwrap().is_some());
    assert_eq!(
        h.hub(&hub_b, "DELETE", &path, None).await.status,
        StatusCode::NO_CONTENT
    );
    assert!(h.store.claim(CAMERA).await.unwrap().is_none());
    assert_eq!(h.claim(&hub_a, false).await.body["state"], "claimed");
    let _ = a;
}

/// Only a hub with an account takes a claim over, a camera changes hands a
/// few times a month at most, and so does one home's share of take-overs.
#[tokio::test]
async fn take_overs_need_a_linked_hub_and_are_limited() {
    let h = H::new();
    let (a, ta) = h.account("owner@example.com");
    let (_, tb) = h.account("sam@example.com");
    let (hub_a, hub_b, loose) = (Hub::new(), Hub::new(), Hub::new());
    h.hub_keys
        .register_or_check(&loose.id, &loose.key.public_key_b64(), 0)
        .await
        .unwrap();
    h.link(&hub_a, &ta).await;
    h.link(&hub_b, &tb).await;
    h.claim(&hub_a, false).await;

    // No account: the hub may add the camera, the claim doesn't move.
    assert_eq!(h.claim(&loose, true).await.body["state"], "unclaimed");
    assert_eq!(h.store.claim(CAMERA).await.unwrap().unwrap().account_id, a);
    assert!(h.mail.sent_to("owner@example.com").is_empty());

    // Back and forth: three times in 30 days.
    for hub in [&hub_b, &hub_a, &hub_b] {
        assert_eq!(h.claim(hub, true).await.body["state"], "takenOver");
    }
    let refused = h.claim(&hub_a, true).await;
    assert_eq!(refused.body["state"], "elsewhere");
    assert!(refused.body["ask"].is_string(), "they can still ask");
    h.clock.advance(Duration::days(31));
    assert_eq!(h.claim(&hub_a, true).await.body["state"], "takenOver");

    // One home takes over 16 cameras a day.
    let camera = |n: u8| camstead_platform::ed25519::encode_b64url(&[n; 32]);
    let claim = async |hub: &Hub, n: u8, reset: bool| {
        h.hub(
            hub,
            "POST",
            "/v1/homes/claims",
            Some(json!({ "camera": camera(n), "cameraName": "Shed", "reset": reset })),
        )
        .await
        .body["state"]
            .clone()
    };
    h.clock.advance(Duration::days(1));
    for n in 0..17 {
        assert_eq!(claim(&hub_a, n, false).await, "claimed");
    }
    for n in 0..16 {
        assert_eq!(claim(&hub_b, n, true).await, "takenOver", "{n}");
    }
    assert_eq!(claim(&hub_b, 16, true).await, "elsewhere");
    h.clock.advance(Duration::days(1));
    assert_eq!(claim(&hub_b, 16, true).await, "takenOver");
}

#[tokio::test]
async fn claims_need_a_signed_hub_and_a_real_hash() {
    let h = H::new();
    let (_, ta) = h.account("owner@example.com");
    let hub = Hub::new();
    h.link(&hub, &ta).await;
    let bad = h
        .hub(
            &hub,
            "POST",
            "/v1/homes/claims",
            Some(json!({ "camera": "ABC123DEF456", "cameraName": "x" })),
        )
        .await;
    assert_eq!(
        bad.status,
        StatusCode::BAD_REQUEST,
        "a serial is never sent"
    );
    let stranger = Hub::new();
    assert_eq!(
        h.claim(&stranger, false).await.status,
        StatusCode::UNAUTHORIZED
    );
}

// ---- §4 backups ---------------------------------------------------------------

#[tokio::test]
async fn backups_need_plus_stay_sealed_and_outlive_the_plan_by_90_days() {
    let h = H::new();
    let (a, ta) = h.account("owner@example.com");
    let hub = Hub::new();
    let vector = fixture("backup_vector.json");
    let upload = json!({ "keyId": vector["keyId"], "hubName": "Home", "cameras": 3, "sealed": vector["sealed"] });

    let ans = h
        .hub(&hub, "PUT", "/v1/homes/backup", Some(upload.clone()))
        .await;
    assert_eq!(ans.status, StatusCode::UNAUTHORIZED, "unknown hub");
    h.hub_keys
        .register_or_check(&hub.id, &hub.key.public_key_b64(), 0)
        .await
        .unwrap();
    let ans = h
        .hub(&hub, "PUT", "/v1/homes/backup", Some(upload.clone()))
        .await;
    assert_eq!(
        (ans.status, ans.body["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("not_linked"))
    );
    h.link(&hub, &ta).await;
    let ans = h
        .hub(&hub, "PUT", "/v1/homes/backup", Some(upload.clone()))
        .await;
    assert_eq!(
        (ans.status, ans.body["error"]["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("plan_required"))
    );

    // Plus, renewing monthly.
    let period_end = h.clock.now() + Duration::days(30);
    h.plans.set(&a, plus(Some(period_end)));
    let ans = h
        .hub(&hub, "PUT", "/v1/homes/backup", Some(upload.clone()))
        .await;
    assert_eq!(ans.status, StatusCode::OK, "{}", ans.body);
    assert_eq!(ans.body["restorableUntil"], Value::Null);
    assert_eq!(ans.body["keyId"], vector["keyId"]);

    // The cloud keeps what it was given, and never anything it could read.
    let stored = h.store.backup(&hub.id).await.unwrap().unwrap();
    assert_eq!(stored.sealed, vector["sealed"].as_str().unwrap());
    let everything = serde_json::to_string(&stored).unwrap();
    for secret in [
        vector["key"].as_str().unwrap(),
        vector["secret"].as_str().unwrap(),
        vector["plaintext"].as_str().unwrap(),
        "synthetic",
    ] {
        assert!(!everything.contains(secret), "the cloud holds {secret}");
    }

    let list = h.me("GET", "/v1/me/backups", &ta, None).await;
    assert_eq!(list.body["backups"][0]["hubId"], hub.id.as_str());
    assert!(list.body["backups"][0].get("sealed").is_none());
    let path = format!("/v1/me/backups/{}", hub.id);
    let got = h.me("GET", &path, &ta, None).await;
    assert_eq!(got.body["sealed"], vector["sealed"]);
    // Not someone else's.
    let (_, tb) = h.account("ana@example.com");
    assert_eq!(
        h.me("GET", &path, &tb, None).await.status,
        StatusCode::NOT_FOUND
    );

    // The plan ends: 90 days from the end of the paid period.
    h.clock.set(period_end + Duration::hours(1));
    h.plans.set(&a, Entitlements::free());
    let token = h.token(&a);
    let list = h.me("GET", "/v1/me/backups", &token, None).await;
    let until = period_end + Duration::days(90);
    assert_eq!(
        list.body["backups"][0]["restorableUntil"],
        until.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    );
    // Uploads stop with the plan.
    let ans = h.hub(&hub, "PUT", "/v1/homes/backup", Some(upload)).await;
    assert_eq!(ans.body["error"]["code"], "plan_required");

    // One second before: still there. At the boundary: gone, and deleted.
    h.clock.set(until - Duration::seconds(1));
    let token = h.token(&a);
    assert_eq!(
        h.me("GET", &path, &token, None).await.status,
        StatusCode::OK
    );
    h.clock.set(until);
    let token = h.token(&a);
    assert_eq!(
        h.me("GET", &path, &token, None).await.status,
        StatusCode::NOT_FOUND
    );
    assert!(h.store.backup(&hub.id).await.unwrap().is_none());
    let list = h.me("GET", "/v1/me/backups", &token, None).await;
    assert_eq!(list.body["backups"], json!([]));
}

#[tokio::test]
async fn a_paid_account_keeps_a_dead_hubs_backup() {
    let h = H::new();
    let (a, ta) = h.account("owner@example.com");
    let hub = Hub::new();
    h.link(&hub, &ta).await;
    h.plans.set(&a, plus(None));
    let vector = fixture("backup_vector.json");
    let upload = json!({ "keyId": vector["keyId"], "hubName": "Home", "cameras": 3, "sealed": vector["sealed"] });
    assert_eq!(
        h.hub(&hub, "PUT", "/v1/homes/backup", Some(upload))
            .await
            .status,
        StatusCode::OK
    );
    // The hub dies; the plan goes on for a year.
    h.clock.advance(Duration::days(365));
    let token = h.token(&a);
    let list = h.me("GET", "/v1/me/backups", &token, None).await;
    assert_eq!(list.body["backups"][0]["restorableUntil"], Value::Null);
    // It ends then: 90 days from now (when it was last seen paid).
    let seen = h.clock.now();
    h.plans.set(&a, Entitlements::free());
    let list = h.me("GET", "/v1/me/backups", &token, None).await;
    assert_eq!(
        list.body["backups"][0]["restorableUntil"],
        (seen + Duration::days(90)).to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    );
}

/// The end of a plan, seen only by the daily sweep: nobody opens anything.
#[tokio::test]
async fn the_sweep_deletes_a_backup_90_days_after_the_plan_ended() {
    let h = H::new();
    let period_end = h.clock.now() + Duration::days(30);
    let (a, hub) = h.backed_up(Some(period_end)).await;
    h.sweep_days(30).await;
    let mut ended = Entitlements::free();
    ended.state = PlanState::Expired;
    ended.expires_at = Some(period_end);
    h.plans.set(&a, ended);
    // Seen paid for the last time on day 29, or at the period's end: the
    // later one counts.
    h.sweep_days(89).await;
    assert!(h.has_backup(&hub).await, "89 days");
    h.sweep_days(1).await;
    assert!(!h.has_backup(&hub).await, "90 days");
    assert!(h.store.backups_of(&a).await.unwrap().is_empty());
    assert_eq!(h.sweeper().run_once().await.unwrap().backups, 0);
}

/// Renewals for two years with the hub dead since the first day: no upload
/// and no look at the account ever says the plan goes on.
#[tokio::test]
async fn the_sweep_never_deletes_a_paid_plans_backup() {
    let h = H::new();
    let (a, hub) = h.backed_up(Some(h.clock.now() + Duration::days(30))).await;
    for _ in 0..24 {
        h.plans
            .set(&a, plus(Some(h.clock.now() + Duration::days(30))));
        h.sweep_days(30).await;
    }
    assert!(h.has_backup(&hub).await);
    // It ends now: the 90 days count from now, not from two years ago.
    h.plans.set(&a, Entitlements::free());
    h.sweep_days(89).await;
    assert!(h.has_backup(&hub).await);
    h.sweep_days(2).await;
    assert!(!h.has_backup(&hub).await);
}

/// Grace, then the store's retries (`hold`, 60 days at Google), then paid
/// again. And the notice of a renewal that comes 80 days late.
#[tokio::test]
async fn a_billing_problem_or_a_late_notice_costs_no_backup() {
    let h = H::new();
    let (a, hub) = h.backed_up(Some(h.clock.now() + Duration::days(30))).await;
    let mut e = plus(Some(h.clock.now() + Duration::days(46)));
    e.state = PlanState::Grace;
    h.plans.set(&a, e);
    h.sweep_days(46).await;
    let mut e = Entitlements::free();
    e.state = PlanState::Hold;
    e.expires_at = Some(h.clock.now());
    h.plans.set(&a, e);
    h.sweep_days(120).await;
    assert!(h.has_backup(&hub).await, "still being charged for");
    h.plans
        .set(&a, plus(Some(h.clock.now() + Duration::days(30))));
    h.sweep_days(30).await;

    // The store's notice is late: it looks expired meanwhile.
    let mut e = Entitlements::free();
    e.state = PlanState::Expired;
    e.expires_at = Some(h.clock.now());
    h.plans.set(&a, e);
    h.sweep_days(80).await;
    h.plans
        .set(&a, plus(Some(h.clock.now() + Duration::days(30))));
    h.sweep_days(1).await;
    assert!(h.has_backup(&hub).await);
    // It ends for good: the whole 90 days again.
    h.plans.set(&a, Entitlements::free());
    h.sweep_days(89).await;
    assert!(
        h.has_backup(&hub).await,
        "resumed plans start the 90 days over"
    );
}

/// The plans can't be read: nothing is decided.
#[tokio::test]
async fn the_sweep_keeps_what_it_cant_decide() {
    struct Down;
    #[async_trait::async_trait]
    impl camstead_plans::EntitlementSource for Down {
        async fn entitlements(
            &self,
            _: &str,
        ) -> Result<Entitlements, camstead_platform::error::ApiError> {
            Err(camstead_platform::error::ApiError::internal("down"))
        }
    }
    let h = H::new();
    let (_, hub) = h.backed_up(Some(h.clock.now() + Duration::days(30))).await;
    h.clock.advance(Duration::days(400));
    let sweeper = HomesSweeper {
        entitlements: Arc::new(Down),
        ..h.sweeper()
    };
    let report = sweeper.run_once().await.unwrap();
    assert_eq!((report.backups, report.expired, report.failed), (1, 0, 1));
    assert!(h.has_backup(&hub).await);
}

#[tokio::test]
async fn unlinking_releases_the_hubs_cameras_and_dates_its_backup() {
    let h = H::new();
    let (a, hub) = h.backed_up(None).await;
    let token = h.token(&a);
    h.claim(&hub, false).await;
    // Another hub of the account keeps its camera.
    let cabin = Hub::new();
    h.link(&cabin, &token).await;
    let other = "A".repeat(43);
    h.claim_hash(&cabin, &other).await;
    assert_eq!(h.store.claims_of(&a).await.unwrap().len(), 2);

    // The hub is dead: it's unlinked from the account.
    let path = format!("/v1/me/homes/{}", hub.id);
    assert_eq!(
        h.me("DELETE", &path, &token, None).await.status,
        StatusCode::NO_CONTENT
    );
    let claims = h.store.claims_of(&a).await.unwrap();
    assert_eq!(claims.len(), 1);
    assert_eq!(claims[0].hub_id, cabin.id);
    // Its backup can still be restored onto a new hub, for 90 days, though
    // the plan goes on.
    let until = h.clock.now() + Duration::days(90);
    let list = h.me("GET", "/v1/me/backups", &token, None).await;
    assert_eq!(
        list.body["backups"][0]["restorableUntil"],
        until.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    );
    h.sweep_days(89).await;
    assert!(h.has_backup(&hub).await);
    h.sweep_days(1).await;
    assert!(!h.has_backup(&hub).await);
    assert!(h.store.link(&cabin.id).await.unwrap().is_some());
}

#[tokio::test]
async fn linking_the_hub_again_keeps_its_backup() {
    let h = H::new();
    let (a, hub) = h.backed_up(None).await;
    h.claim(&hub, false).await;
    // Unlinked on the hub this time.
    let ans = h.hub(&hub, "DELETE", "/v1/homes/link", None).await;
    assert_eq!(ans.status, StatusCode::NO_CONTENT);
    assert!(h.store.claims_of(&a).await.unwrap().is_empty());
    let b = h.store.backup(&hub.id).await.unwrap().unwrap();
    assert_eq!(b.unlinked_at, Some(h.clock.now()));
    h.sweep_days(60).await;
    h.link(&hub, &h.token(&a)).await;
    h.sweep_days(60).await;
    let b = h.store.backup(&hub.id).await.unwrap().unwrap();
    assert_eq!(b.unlinked_at, None);
    // Unlinked again: 90 days from now.
    h.hub(&hub, "DELETE", "/v1/homes/link", None).await;
    h.sweep_days(89).await;
    assert!(h.has_backup(&hub).await);
    h.sweep_days(1).await;
    assert!(!h.has_backup(&hub).await);
}

#[tokio::test]
async fn backups_are_at_most_192_kib() {
    let h = H::new();
    let (a, ta) = h.account("owner@example.com");
    let hub = Hub::new();
    h.link(&hub, &ta).await;
    h.plans.set(&a, plus(None));
    let big = camstead_platform::ed25519::encode_b64url(&vec![7u8; 192 * 1024 + 1]);
    let ans = h
        .hub(
            &hub,
            "PUT",
            "/v1/homes/backup",
            Some(json!({ "keyId": "IDwHxneE3DPWEXdc", "hubName": "Home", "cameras": 1, "sealed": big })),
        )
        .await;
    assert_eq!(ans.status, StatusCode::PAYLOAD_TOO_LARGE);
    let ok = camstead_platform::ed25519::encode_b64url(&vec![7u8; 192 * 1024]);
    let ans = h
        .hub(
            &hub,
            "PUT",
            "/v1/homes/backup",
            Some(json!({ "keyId": "IDwHxneE3DPWEXdc", "hubName": "Home", "cameras": 1, "sealed": ok })),
        )
        .await;
    assert_eq!(ans.status, StatusCode::OK, "{}", ans.body);
}

// ---- §5 settings --------------------------------------------------------------

#[tokio::test]
async fn settings_sync_needs_plus_and_never_overwrites_silently() {
    let h = H::new();
    let (a, ta) = h.account("owner@example.com");
    let ans = h.me("GET", "/v1/me/settings", &ta, None).await;
    assert_eq!(ans.body["error"]["code"], "plan_required");
    h.plans.set(&a, plus(None));
    let ans = h.me("GET", "/v1/me/settings", &ta, None).await;
    assert_eq!(
        ans.body,
        json!({ "settings": null, "revision": 0, "updatedAt": null })
    );
    let put = fixture("settings_put.json");
    let mut first = put.clone();
    first["revision"] = json!(0);
    let ans = h
        .me("PUT", "/v1/me/settings", &ta, Some(first.clone()))
        .await;
    assert_eq!(ans.status, StatusCode::OK, "{}", ans.body);
    assert_eq!(ans.body["revision"], 1);
    assert_eq!(ans.body["settings"], put["settings"]);
    // The other phone still had revision 0.
    let stale = h.me("PUT", "/v1/me/settings", &ta, Some(first)).await;
    assert_eq!(
        (stale.status, stale.body["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("conflict"))
    );
    let read = h.me("GET", "/v1/me/settings", &ta, None).await;
    assert_eq!(read.body["revision"], 1);
    // Not an object; too large.
    let ans = h
        .me(
            "PUT",
            "/v1/me/settings",
            &ta,
            Some(json!({ "settings": [1], "revision": 1 })),
        )
        .await;
    assert_eq!(ans.status, StatusCode::BAD_REQUEST);
    let ans = h
        .me(
            "PUT",
            "/v1/me/settings",
            &ta,
            Some(json!({ "settings": { "x": "y".repeat(17 * 1024) }, "revision": 1 })),
        )
        .await;
    assert_eq!(ans.status, StatusCode::PAYLOAD_TOO_LARGE);
}

// ---- §6 history ---------------------------------------------------------------

async fn linked_plus(h: &H) -> (String, Hub) {
    let (a, ta) = h.account("owner@example.com");
    let hub = Hub::new();
    h.link(&hub, &ta).await;
    h.plans.set(&a, plus(None));
    (a, hub)
}

fn entry(id: &str, at: chrono::DateTime<chrono::Utc>) -> Value {
    let sealed = fixture("history_vector.json")["entry"]["sealed"].clone();
    json!({ "id": id, "at": at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true), "sealed": sealed })
}

// ---- §9 the hub's plan ---------------------------------------------------------

#[tokio::test]
async fn the_hub_sees_its_owners_cloud_ai() {
    let h = H::new();
    let (a, ta) = h.account("owner@example.com");
    let hub = Hub::new();
    h.hub_keys
        .register_or_check(&hub.id, &hub.key.public_key_b64(), 0)
        .await
        .unwrap();
    let ans = h.hub(&hub, "GET", "/v1/homes/plan", None).await;
    assert_eq!(ans.body["error"]["code"], "not_linked");
    h.link(&hub, &ta).await;
    let ans = h.hub(&hub, "GET", "/v1/homes/plan", None).await;
    assert_eq!(ans.status, StatusCode::OK);
    let plans = |f: &str| -> Value {
        let raw = std::fs::read_to_string(format!(
            "{}/../../../contracts/fixtures/plans/{f}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        serde_json::from_str(&raw).unwrap()
    };
    assert_eq!(ans.body, plans("hub_plan_free.json"));
    let ai: Entitlements = serde_json::from_value(plans("entitlements_cloud_ai.json")).unwrap();
    h.plans.set(&a, ai.clone());
    let ans = h.hub(&hub, "GET", "/v1/homes/plan", None).await;
    assert_eq!(ans.body, plans("hub_plan_ai.json"));
    // Plus alone: no AI.
    h.plans.set(&a, plus(None));
    let ans = h.hub(&hub, "GET", "/v1/homes/plan", None).await;
    assert_eq!(
        (ans.body["plan"].as_str(), ans.body["ai"].as_bool()),
        (Some("plus"), Some(false))
    );
    // Unsigned: 401.
    let ans = h
        .send(
            http::Request::builder().method("GET").uri("/v1/homes/plan"),
            Vec::new(),
        )
        .await;
    assert_eq!(ans.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn history_needs_a_linked_hub_and_keeps_a_day_free() {
    let h = H::new();
    let (a, ta) = h.account("owner@example.com");
    let hub = Hub::new();
    let vector = fixture("history_vector.json");
    let upload = json!({ "stream": vector["stream"], "entries": [vector["entry"]] });
    h.hub_keys
        .register_or_check(&hub.id, &hub.key.public_key_b64(), 0)
        .await
        .unwrap();
    let ans = h
        .hub(&hub, "POST", "/v1/homes/history", Some(upload.clone()))
        .await;
    assert_eq!(ans.body["error"]["code"], "not_linked");
    h.link(&hub, &ta).await;
    let ans = h
        .hub(&hub, "POST", "/v1/homes/history", Some(upload.clone()))
        .await;
    // Free keeps the last day: the vector's entry (2026-10-04) is older,
    // so it isn't kept, and the answer says one day.
    assert_eq!(ans.status, StatusCode::OK, "{}", ans.body);
    assert_eq!(ans.body, json!({ "days": 1 }));
    let stream = vector["stream"].as_str().unwrap();
    assert!(history_ids(&h, stream).await.is_empty());
    // One from an hour ago is kept, until a day after it happened.
    let recent = h.clock.now() - Duration::hours(1);
    let ans = h
        .hub(
            &hub,
            "POST",
            "/v1/homes/history",
            Some(json!({ "stream": stream, "entries": [entry("recent", recent)] })),
        )
        .await;
    assert_eq!(ans.body, json!({ "days": 1 }));
    assert_eq!(history_ids(&h, stream).await, ["recent"]);
    h.clock
        .set(recent + Duration::days(1) - Duration::seconds(1));
    assert_eq!(history_ids(&h, stream).await, ["recent"]);
    h.clock.set(recent + Duration::days(1));
    assert!(history_ids(&h, stream).await.is_empty());
    h.clock.set(recent + Duration::hours(1));
    h.plans.set(&a, plus(None));
    // The vector's entry is from 2026-10-04, within 30 days of the clock.
    let ans = h.hub(&hub, "POST", "/v1/homes/history", Some(upload)).await;
    assert_eq!(ans.status, StatusCode::OK, "{}", ans.body);
    assert_eq!(ans.body, json!({ "days": 30 }));
    let page = h
        .send(
            http::Request::builder().method("GET").uri(format!(
                "/v1/history/{}",
                vector["stream"].as_str().unwrap()
            )),
            Vec::new(),
        )
        .await;
    assert_eq!(page.status, StatusCode::OK);
    assert_eq!(page.body["entries"][0], vector["entry"]);
    assert_eq!(page.body["nextBefore"], Value::Null);

    // Another hub can't write into the stream.
    let (_, tb) = h.account("ana@example.com");
    let other = Hub::new();
    h.link(&other, &tb).await;
    let ans = h
        .hub(
            &other,
            "POST",
            "/v1/homes/history",
            Some(json!({ "stream": vector["stream"], "entries": [vector["entry"]] })),
        )
        .await;
    assert_eq!(ans.status, StatusCode::FORBIDDEN);
}

/// Entries are kept 30 × 86,400 s from their own time, also across
/// midnight: one at 23:59:59 is gone at 23:59:59 thirty days later.
#[tokio::test]
async fn history_expires_at_exactly_30_days() {
    let h = H::new();
    let (_, hub) = linked_plus(&h).await;
    let stream = "AAAAAAAAAAAAAAAAAAAAAA";
    let late = chrono::DateTime::parse_from_rfc3339("2026-10-11T23:59:59Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let midnight = late + Duration::seconds(1);
    let ans = h
        .hub(
            &hub,
            "POST",
            "/v1/homes/history",
            Some(json!({ "stream": stream, "entries": [entry("late", late), entry("midnight", midnight)] })),
        )
        .await;
    assert_eq!(ans.status, StatusCode::OK, "{}", ans.body);
    assert_eq!(history_ids(&h, stream).await, ["midnight", "late"]);
    h.clock
        .set(late + Duration::days(30) - Duration::seconds(1));
    assert_eq!(history_ids(&h, stream).await, ["midnight", "late"]);
    h.clock.set(late + Duration::days(30));
    assert_eq!(history_ids(&h, stream).await, ["midnight"]);
    h.clock.set(midnight + Duration::days(30));
    assert!(history_ids(&h, stream).await.is_empty());

    // An entry already older than 30 days isn't kept; one from the future
    // is refused.
    let now = h.clock.now();
    let ans = h
        .hub(
            &hub,
            "POST",
            "/v1/homes/history",
            Some(json!({ "stream": stream, "entries": [entry("old", now - Duration::days(30))] })),
        )
        .await;
    assert_eq!(ans.status, StatusCode::OK);
    assert!(history_ids(&h, stream).await.is_empty());
    let ans = h
        .hub(
            &hub,
            "POST",
            "/v1/homes/history",
            Some(json!({ "stream": stream, "entries": [entry("soon", now + Duration::minutes(10))] })),
        )
        .await;
    assert_eq!(ans.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn history_pages_newest_first() {
    let h = H::new();
    let (_, hub) = linked_plus(&h).await;
    let stream = "BBBBBBBBBBBBBBBBBBBBBB";
    let now = h.clock.now();
    let entries: Vec<Value> = (0..5)
        .map(|i| entry(&format!("e{i}"), now - Duration::minutes(10 - i)))
        .collect();
    h.hub(
        &hub,
        "POST",
        "/v1/homes/history",
        Some(json!({ "stream": stream, "entries": entries })),
    )
    .await;
    let page = |q: String| {
        let req = http::Request::builder()
            .method("GET")
            .uri(format!("/v1/history/{stream}{q}"));
        h.send(req, Vec::new())
    };
    let first = page("?limit=2".into()).await;
    let ids: Vec<_> = first.body["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].clone())
        .collect();
    assert_eq!(ids, [json!("e4"), json!("e3")]);
    let next = first.body["nextBefore"].as_str().unwrap().to_string();
    let second = page(format!("?limit=2&before={next}")).await;
    assert_eq!(second.body["entries"][0]["id"], "e2");
    let last = page(format!(
        "?limit=10&before={}",
        second.body["nextBefore"].as_str().unwrap()
    ))
    .await;
    assert_eq!(last.body["entries"].as_array().unwrap().len(), 1);
    assert_eq!(last.body["nextBefore"], Value::Null);
    assert_eq!(
        page("?limit=0".into()).await.status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        h.send(
            http::Request::builder()
                .method("GET")
                .uri("/v1/history/short"),
            Vec::new()
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
}

// ---- §8 the hub setup email ------------------------------------------------------

const HUB_SETUP: &str = "/v1/me/hub-setup-email";

#[tokio::test]
async fn the_hub_setup_link_goes_to_the_accounts_own_address() {
    let h = H::new();
    let (_, token) = h.account("owner@example.com");
    let ans = h.me("POST", HUB_SETUP, &token, None).await;
    assert_eq!(ans.status, StatusCode::ACCEPTED, "{}", ans.body);
    // contracts/fixtures/homes/hub_setup_email_sent.json, field for field.
    assert_eq!(ans.body, json!({ "sentTo": "o***@example.com" }));
    let fx = fixture("hub_setup_email_sent.json");
    let keys = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(keys(&ans.body), keys(&fx));
    let sent = h.mail.all();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].to, "owner@example.com");
    assert_eq!(sent[0].kind, "hubSetup");
    assert_eq!(sent[0].subject, "Set up your Camstead hub");
    let text = &sent[0].text;
    assert!(
        text.contains("1. On a computer that stays on at home, open https://mycamstead.com/hub")
    );
    assert!(text.contains("2. Follow the steps for your Mac, Windows PC or Linux."));
    assert!(text.contains("3. Start the hub. It shows a QR code."));
    assert!(text.contains("4. In the Camstead app, tap Pair hub and scan the code."));
    assert!(text.contains("You asked for this email in the Camstead app."));
    // `{}` and an empty body are the same request.
    let ans = h.me("POST", HUB_SETUP, &token, Some(json!({}))).await;
    assert_eq!(ans.status, StatusCode::ACCEPTED, "{}", ans.body);
}

#[tokio::test]
async fn a_body_never_changes_who_gets_it_or_what_it_says() {
    let h = H::new();
    let (_, token) = h.account("owner@example.com");
    let body = json!({
        "to": "victim@example.net",
        "email": "victim@example.net",
        "link": "https://evil.example/hub",
        "text": "Click here",
    });
    let ans = h.me("POST", HUB_SETUP, &token, Some(body)).await;
    assert_eq!(ans.status, StatusCode::ACCEPTED, "{}", ans.body);
    assert_eq!(ans.body["sentTo"], "o***@example.com");
    let sent = h.mail.all();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].to, "owner@example.com");
    assert!(h.mail.sent_to("victim@example.net").is_empty());
    assert!(!sent[0].text.contains("evil.example"));
    assert!(!sent[0].text.contains("Click here"));
    // Not even a body that isn't JSON is read.
    let req = http::Request::builder()
        .method("POST")
        .uri(HUB_SETUP)
        .header("authorization", format!("Bearer {token}"));
    let ans = h.send(req, b"to=victim@example.net".to_vec()).await;
    assert_eq!(ans.status, StatusCode::ACCEPTED, "{}", ans.body);
    assert!(h.mail.sent_to("victim@example.net").is_empty());
}

#[tokio::test]
async fn the_hub_setup_email_needs_a_signed_in_account_with_an_email() {
    let h = H::new();
    let req = http::Request::builder().method("POST").uri(HUB_SETUP);
    let ans = h.send(req, Vec::new()).await;
    assert_eq!(ans.status, StatusCode::UNAUTHORIZED);
    assert_eq!(ans.body["error"]["code"], "unauthorized");
    let ans = h.me("POST", HUB_SETUP, "not-a-token", None).await;
    assert_eq!(ans.status, StatusCode::UNAUTHORIZED);

    // An account with no address (a guest): the app opens a draft instead.
    let id = uuid::Uuid::now_v7().to_string();
    let ans = h.me("POST", HUB_SETUP, &h.token(&id), None).await;
    assert_eq!(ans.status, StatusCode::CONFLICT);
    assert_eq!(ans.body["error"]["code"], "no_email");
    assert!(h.mail.all().is_empty());
}

#[tokio::test]
async fn three_a_utc_day_per_account() {
    let h = H::new();
    let (a, token) = h.account("owner@example.com");
    for _ in 0..3 {
        let ans = h.me("POST", HUB_SETUP, &token, None).await;
        assert_eq!(ans.status, StatusCode::ACCEPTED, "{}", ans.body);
    }
    let ans = h.me("POST", HUB_SETUP, &token, None).await;
    assert_eq!(ans.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(ans.body["error"]["code"], "rate_limited");
    // 16:00 UTC: the day ends in 8 hours.
    assert_eq!(ans.retry_after.as_deref(), Some("28800"));
    assert_eq!(h.mail.all().len(), 3);
    // Another account isn't held back by this one.
    let (_, other) = h.account("sam@example.com");
    let ans = h.me("POST", HUB_SETUP, &other, None).await;
    assert_eq!(ans.status, StatusCode::ACCEPTED, "{}", ans.body);
    // The next UTC day, three more.
    h.clock.set(
        chrono::DateTime::parse_from_rfc3339("2026-10-13T00:00:01Z")
            .unwrap()
            .to_utc(),
    );
    let ans = h.me("POST", HUB_SETUP, &h.token(&a), None).await;
    assert_eq!(ans.status, StatusCode::ACCEPTED, "{}", ans.body);
    assert_eq!(h.mail.sent_to("owner@example.com").len(), 4);
}

#[tokio::test]
async fn twenty_an_hour_from_one_address() {
    let h = H::new();
    for i in 0..20 {
        let (_, token) = h.account(&format!("user{i}@example.com"));
        let ans = h.me("POST", HUB_SETUP, &token, None).await;
        assert_eq!(ans.status, StatusCode::ACCEPTED, "{i}: {}", ans.body);
    }
    let (late, token) = h.account("late@example.com");
    let ans = h.me("POST", HUB_SETUP, &token, None).await;
    assert_eq!(ans.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(ans.retry_after.is_some());
    assert!(h.mail.sent_to("late@example.com").is_empty());
    h.clock.advance(Duration::hours(1));
    let ans = h.me("POST", HUB_SETUP, &h.token(&late), None).await;
    assert_eq!(ans.status, StatusCode::ACCEPTED, "{}", ans.body);
}

// ---- account deletion ---------------------------------------------------------

#[tokio::test]
async fn deleting_an_account_purges_its_homes() {
    let h = H::new();
    let (a, ta) = linked_owner(&h).await;
    let hooks = h.hooks();
    let hub = Hub::new();
    h.link(&hub, &ta).await;
    h.plans.set(&a, plus(None));
    h.claim(&hub, false).await;
    let vector = fixture("backup_vector.json");
    h.hub(
        &hub,
        "PUT",
        "/v1/homes/backup",
        Some(json!({ "keyId": vector["keyId"], "hubName": "Home", "cameras": 3, "sealed": vector["sealed"] })),
    )
    .await;
    h.me(
        "PUT",
        "/v1/me/settings",
        &ta,
        Some(json!({ "settings": { "a": 1 }, "revision": 0 })),
    )
    .await;

    let mut export = camstead_domain::auth::ExportResponse {
        user: serde_json::from_value(json!({ "id": a, "kind": "member", "email": null, "providers": [], "displayName": null, "createdAt": "2026-10-11T12:00:00Z" })).unwrap(),
        sessions: vec![],
        sections: Default::default(),
    };
    hooks.export(&a, &mut export).await.unwrap();
    let section = &export.sections["homes"];
    assert_eq!(section["homes"].as_array().unwrap().len(), 1);
    assert_eq!(section["claimedCameras"][0]["cameraName"], "Front Door");
    assert_eq!(section["backups"].as_array().unwrap().len(), 1);
    assert_eq!(section["settings"], json!({ "a": 1 }));

    hooks.purge(&a).await.unwrap();
    assert!(h.store.links_of(&a).await.unwrap().is_empty());
    assert!(h.store.claims_of(&a).await.unwrap().is_empty());
    assert!(h.store.backups_of(&a).await.unwrap().is_empty());
    assert!(h.store.settings(&a).await.unwrap().is_none());
    assert!(h.store.link(&hub.id).await.unwrap().is_none());
}

fn channel(id: &str, hub: &str) -> AlertChannel {
    AlertChannel {
        id: id.into(),
        hub_id: hub.into(),
        camera_id: "cam".into(),
        camera_name: "Garden".into(),
        ..Default::default()
    }
}

#[tokio::test]
async fn deleting_an_account_takes_its_hubs_history_and_alert_channels() {
    let h = H::new();
    let (a, hub) = linked_plus(&h).await;
    let stream = "A".repeat(22);
    assert_eq!(
        upload_batch(&h, &hub, &stream, 20).await.status,
        StatusCode::OK
    );
    h.channels.put(&channel("mine", &hub.id)).await.unwrap();
    h.channels.put(&channel("other", "hub-2")).await.unwrap();

    h.hooks().purge(&a).await.unwrap();
    assert!(h.channels.get("mine").await.unwrap().is_none());
    assert!(h.channels.get("other").await.unwrap().is_some());
    // The hourly pass deletes the history: every entry and the stream id.
    let report = h.sweeper().run_purges().await.unwrap();
    assert_eq!(report.history_purged, 20);
    assert!(history_ids(&h, &stream).await.is_empty());
    assert!(h.store.streams_of(&hub.id).await.unwrap().is_empty());
    assert!(h.store.history_purges().await.unwrap().is_empty());
    assert_eq!(h.sweeper().run_purges().await.unwrap().history_purged, 0);
}

#[tokio::test]
async fn turning_sync_off_deletes_the_settings_on_any_plan() {
    let h = H::new();
    let (a, _) = linked_plus(&h).await;
    let token = h.token(&a);
    let body = json!({ "settings": { "a": 1 }, "revision": 0 });
    h.me("PUT", "/v1/me/settings", &token, Some(body)).await;
    assert!(h.store.settings(&a).await.unwrap().is_some());
    h.plans.set(&a, Entitlements::free());
    for _ in 0..2 {
        let ans = h.me("DELETE", "/v1/me/settings", &token, None).await;
        assert_eq!(ans.status, StatusCode::NO_CONTENT);
    }
    assert!(h.store.settings(&a).await.unwrap().is_none());
    let ans = h
        .send(
            http::Request::builder()
                .method("DELETE")
                .uri("/v1/me/settings"),
            vec![],
        )
        .await;
    assert_eq!(ans.status, StatusCode::UNAUTHORIZED);
}

async fn linked_owner(h: &H) -> (String, String) {
    h.account("owner@example.com")
}

async fn history_ids(h: &H, stream: &str) -> Vec<String> {
    let req = http::Request::builder()
        .method("GET")
        .uri(format!("/v1/history/{stream}"));
    h.send(req, Vec::new()).await.body["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap().to_string())
        .collect()
}

/// `n` fresh entries from `hub` into its stream.
async fn upload_batch(h: &H, hub: &Hub, stream: &str, n: usize) -> Answer {
    let at = h.clock.now() - Duration::hours(1);
    let entries: Vec<Value> = (0..n)
        .map(|i| {
            entry(
                &format!("e{}", uuid::Uuid::now_v7().simple()),
                at + Duration::milliseconds(i as i64),
            )
        })
        .collect();
    h.hub(
        hub,
        "POST",
        "/v1/homes/history",
        Some(json!({ "stream": stream, "entries": entries })),
    )
    .await
}

#[tokio::test]
async fn history_uploads_have_daily_quotas_per_hub_and_per_account() {
    let h = H::new();
    let limits = HomesLimits::default();
    let (a, ta) = h.account("owner@example.com");
    let hubs: Vec<Hub> = (0..3).map(|_| Hub::new()).collect();
    for hub in &hubs {
        assert_eq!(h.link(hub, &ta).await.status, StatusCode::OK);
    }
    let streams = [
        "AAAAAAAAAAAAAAAAAAAAAA",
        "BBBBBBBBBBBBBBBBBBBBBB",
        "CCCCCCCCCCCCCCCCCCCCCC",
    ];
    let batches = |limit: u32| limit as usize / 20;

    // A free hub: 500 entries a UTC day, then 429 until midnight.
    for _ in 0..batches(limits.history_per_hub_day) {
        let ans = upload_batch(&h, &hubs[0], streams[0], 20).await;
        assert_eq!(ans.status, StatusCode::OK, "{}", ans.body);
    }
    let ans = upload_batch(&h, &hubs[0], streams[0], 1).await;
    assert_eq!(ans.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(ans.retry_after.as_deref(), Some("28800"));

    // The account's hubs share 1,000 a day: a second hub fills it, a
    // third is refused though its own count is 0.
    for _ in 0..batches(limits.history_per_account_day - limits.history_per_hub_day) {
        let ans = upload_batch(&h, &hubs[1], streams[1], 20).await;
        assert_eq!(ans.status, StatusCode::OK, "{}", ans.body);
    }
    let ans = upload_batch(&h, &hubs[2], streams[2], 1).await;
    assert_eq!(ans.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(history_ids(&h, streams[2]).await.is_empty(), "nothing kept");

    // A paid plan raises both.
    h.plans.set(&a, plus(None));
    let ans = upload_batch(&h, &hubs[0], streams[0], 20).await;
    assert_eq!(ans.status, StatusCode::OK, "{}", ans.body);
    let ans = upload_batch(&h, &hubs[2], streams[2], 1).await;
    assert_eq!(ans.status, StatusCode::OK, "{}", ans.body);

    // A new UTC day starts over.
    h.plans.set(&a, Entitlements::free());
    let ans = upload_batch(&h, &hubs[1], streams[1], 1).await;
    assert_eq!(ans.status, StatusCode::TOO_MANY_REQUESTS);
    h.clock.advance(Duration::hours(8));
    let ans = upload_batch(&h, &hubs[1], streams[1], 20).await;
    assert_eq!(ans.status, StatusCode::OK, "{}", ans.body);
}

#[tokio::test]
async fn a_guest_account_never_links_a_hub() {
    let h = H::new();
    let (guest, _) = h.account("guest@example.com");
    let (token, _) = mint_access(
        &h.keys,
        h.clock.as_ref(),
        &guest,
        "session",
        UserKind::Guest,
    )
    .unwrap();
    let ans = h.me("POST", "/v1/homes/link-tickets", &token, None).await;
    assert_eq!(ans.status, StatusCode::FORBIDDEN);
    assert_eq!(ans.body["error"]["code"], "forbidden");
}

// ---- §3 placeholder serials -----------------------------------------------------

/// `fixtures/homes/placeholder_serials.json`, the hub's twin of this test.
fn placeholder_fixture() -> Value {
    serde_json::from_str(include_str!(
        "../../../../contracts/fixtures/homes/placeholder_serials.json"
    ))
    .unwrap()
}

fn camera_hash(brand: &str, serial: &str) -> String {
    use base64::Engine;
    use sha2::Digest;
    let input = format!(
        "camstead-camera-v1\n{brand}\n{}",
        serial.trim().to_uppercase()
    );
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(input.as_bytes()))
}

impl H {
    async fn claim_hash(&self, hub: &Hub, camera: &str) -> Answer {
        self.hub(
            hub,
            "POST",
            "/v1/homes/claims",
            Some(json!({ "camera": camera, "cameraName": "Front Door", "reset": false })),
        )
        .await
    }
}

#[tokio::test]
async fn a_placeholder_serial_is_never_claimed_by_any_home() {
    let h = H::new();
    let (_a, ta) = h.account("owner@example.com");
    let (_b, tb) = h.account("sam@example.com");
    let (hub_a, hub_b) = (Hub::new(), Hub::new());
    h.link(&hub_a, &ta).await;
    h.link(&hub_b, &tb).await;
    let f = placeholder_fixture();
    let brands: Vec<&str> = f["brands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b.as_str().unwrap())
        .collect();
    assert!(brands.contains(&"reolink") && brands.contains(&"rtsp"));
    // (Every brand is hashed in the crate's own test; here two a sample, for
    // the hub-per-address rate limit.)
    for (i, s) in f["serials"].as_array().unwrap().iter().enumerate() {
        let (serial, placeholder) = (
            s["serial"].as_str().unwrap(),
            s["placeholder"].as_bool().unwrap(),
        );
        for brand in ["reolink", brands[i % brands.len()]] {
            let hash = camera_hash(brand, serial);
            let first = h.claim_hash(&hub_a, &hash).await;
            assert_eq!(first.status, StatusCode::OK);
            if placeholder {
                // Both homes are told nobody holds it, and nothing is stored.
                assert_eq!(
                    first.body,
                    json!({ "state": "unclaimed" }),
                    "{brand} {serial:?}"
                );
                assert_eq!(h.claim_hash(&hub_b, &hash).await.body["state"], "unclaimed");
                assert_eq!(
                    h.store.claim(&hash).await.unwrap(),
                    None,
                    "{brand} {serial:?}"
                );
            } else {
                assert_eq!(first.body["state"], "claimed", "{brand} {serial:?}");
                assert_eq!(h.claim_hash(&hub_b, &hash).await.body["state"], "elsewhere");
            }
        }
    }
    for w in f["words"].as_array().unwrap() {
        let hash = camera_hash("reolink", w.as_str().unwrap());
        assert_eq!(
            h.claim_hash(&hub_b, &hash).await.body["state"],
            "unclaimed",
            "{w}"
        );
    }
    // The name of the serial in the e2e journey: brand + "0", twice.
    let zero = camera_hash("reolink", "0");
    assert_eq!(h.claim_hash(&hub_a, &zero).await.body["state"], "unclaimed");
    assert_eq!(h.claim_hash(&hub_b, &zero).await.body["state"], "unclaimed");
}

#[tokio::test]
async fn a_claim_stored_under_a_placeholder_is_ignored() {
    let h = H::new();
    let (a, ta) = h.account("owner@example.com");
    let (b, tb) = h.account("sam@example.com");
    let (hub_a, hub_b) = (Hub::new(), Hub::new());
    h.link(&hub_a, &ta).await;
    h.link(&hub_b, &tb).await;
    // What the cloud stored before the rule: home A holds brand + "0".
    let zero = camera_hash("reolink", "0");
    let stale = camstead_homes::store::Claim {
        camera: zero.clone(),
        account_id: a.clone(),
        hub_id: hub_a.id.clone(),
        camera_name: "Front Door".into(),
        claimed_at: h.clock.now(),
    };
    assert!(h.store.swap_claim(&stale, None).await.unwrap());

    // Home B is not refused, and the old claim is neither moved nor read.
    let ans = h.claim_hash(&hub_b, &zero).await;
    assert_eq!(ans.body, json!({ "state": "unclaimed" }));
    assert_eq!(h.store.claim(&zero).await.unwrap().unwrap().account_id, a);
    // A reset camera isn't "taken over" either.
    let reset = h
        .hub(
            &hub_b,
            "POST",
            "/v1/homes/claims",
            Some(json!({ "camera": zero, "cameraName": "Cabin", "reset": true })),
        )
        .await;
    assert_eq!(reset.body, json!({ "state": "unclaimed" }));
    assert_eq!(h.store.claim(&zero).await.unwrap().unwrap().account_id, a);

    // An ask ticket for it (made before the rule) asks nobody.
    let ticket =
        camstead_homes::tokens::ask_ticket(&h.keys, &zero, &hub_b.id, "Cabin", h.clock.now_secs())
            .unwrap();
    let ask = h
        .me(
            "POST",
            "/v1/me/join-requests",
            &tb,
            Some(json!({ "ask": ticket, "publicKey": X25519, "deviceName": "Sam" })),
        )
        .await;
    assert_eq!(ask.status, StatusCode::NOT_FOUND, "{}", ask.body);
    assert!(h.mail.sent_to("owner@example.com").is_empty());
    let _ = b;
}
