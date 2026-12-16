//! The Google Play side (contracts/purchases.md) against a mocked Play
//! Developer API and a mocked Google OIDC issuer for Pub/Sub push.

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use aws_lc_rs::encoding::AsDer as _;
use aws_lc_rs::rsa::{KeyPair, KeySize};
use aws_lc_rs::signature::KeyPair as _;
use base64::Engine as _;
use camstead_commerce::google::token_key;
use camstead_commerce::rows::StoreName;
use camstead_commerce::{PlayClient, PushAuth, RtdnConfig, ServiceAccount};
use common::*;
use http::{Method, StatusCode};
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use serde_json::{Value, json};
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

const PACKAGE: &str = "com.mycamstead.app";
const PUSH_AUD: &str = "https://api.example.test/v1/store/google/notifications";
const PUSH_EMAIL: &str = "play-rtdn-push@camstead-test.iam.gserviceaccount.com";

fn rsa() -> (String, Value) {
    let pair = KeyPair::generate(KeySize::Rsa2048).unwrap();
    let der = pair.as_der().unwrap();
    let pem = format!(
        "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
        base64::engine::general_purpose::STANDARD.encode(der.as_ref())
    );
    let b64 = |b: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b);
    let public = pair.public_key();
    let jwks = json!({ "keys": [{ "kty": "RSA", "alg": "RS256", "use": "sig", "kid": "g1",
        "n": b64(public.modulus().big_endian_without_leading_zero()),
        "e": b64(public.exponent().big_endian_without_leading_zero()) }]});
    (pem, jwks)
}

/// What the mocked Play API answers now, by path after `/purchases/`
/// (404 for anything else: another package's token, or none).
#[derive(Clone, Default)]
struct Answers(Arc<Mutex<HashMap<String, Value>>>);

impl Answers {
    fn set(&self, key: &str, v: Value) {
        self.0.lock().unwrap().insert(key.to_string(), v);
    }
}

impl Respond for Answers {
    fn respond(&self, req: &Request) -> ResponseTemplate {
        let prefix = format!("/applications/{PACKAGE}/purchases/");
        let key = req.url.path().strip_prefix(&prefix).unwrap_or_default();
        match self.0.lock().unwrap().get(key) {
            Some(v) => ResponseTemplate::new(200).set_body_json(v.clone()),
            None => ResponseTemplate::new(404),
        }
    }
}

struct Play {
    server: MockServer,
    harness: Harness,
    google_pem: String,
    answers: Answers,
}

impl Play {
    async fn new() -> Self {
        let server = MockServer::start().await;
        let (sa_pem, _) = rsa();
        let (google_pem, google_jwks) = rsa();
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"access_token": "at", "expires_in": 3600})),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/certs"))
            .respond_with(ResponseTemplate::new(200).set_body_json(google_jwks))
            .mount(&server)
            .await;
        // Acknowledge and consume always work.
        Mock::given(method("POST"))
            .and(path_regex(r":(acknowledge|consume)$"))
            .respond_with(ResponseTemplate::new(204))
            .mount(&server)
            .await;
        let answers = Answers::default();
        Mock::given(method("GET"))
            .and(path_regex(r"^/applications/.*/purchases/"))
            .respond_with(answers.clone())
            .mount(&server)
            .await;
        let clock: Arc<dyn camstead_platform::clock::Clock> =
            Arc::new(camstead_platform::clock::FakeClock::at_rfc3339(START));
        let play = PlayClient::new(
            ServiceAccount {
                client_email: "camstead-play@camstead-test.iam.gserviceaccount.com".into(),
                private_key: sa_pem,
                token_uri: format!("{}/token", server.uri()),
            },
            PACKAGE,
            server.uri(),
            clock,
        )
        .unwrap();
        let harness = Harness::new(Options {
            play: Some(Arc::new(play)),
            push_auth: Some(PushAuth::with_jwks(
                &RtdnConfig {
                    audience: PUSH_AUD.into(),
                    service_account_email: PUSH_EMAIL.into(),
                },
                &format!("{}/certs", server.uri()),
            )),
            ..Options::default()
        });
        Self {
            server,
            harness,
            google_pem,
            answers,
        }
    }

    /// Play now answers this for the subscription `token`.
    async fn subscription(&self, token: &str, body: Value) {
        self.answers
            .set(&format!("subscriptionsv2/tokens/{token}"), body);
    }

    async fn product(&self, product: &str, token: &str, body: Value) {
        self.answers
            .set(&format!("products/{product}/tokens/{token}"), body);
    }

    async fn buy(
        &self,
        user: &str,
        product: &str,
        token: &str,
        restore: bool,
    ) -> (StatusCode, Value) {
        self.harness
            .as_user(
                user,
                Method::POST,
                "/v1/purchases/google",
                Some(json!({"productId": product, "purchaseToken": token, "restore": restore})),
            )
            .await
    }

    fn oidc(&self, email: &str) -> String {
        let now = self.harness.now();
        let mut header = Header::new(Algorithm::RS256);
        header.kid = Some("g1".into());
        jsonwebtoken::encode(
            &header,
            &json!({"iss": "https://accounts.google.com", "aud": PUSH_AUD, "sub": "1", "email": email,
                    "email_verified": true, "iat": now, "exp": now + 600}),
            &EncodingKey::from_rsa_pem(self.google_pem.as_bytes()).unwrap(),
        )
        .unwrap()
    }

    async fn rtdn(&self, notification: Value, bearer: Option<&str>) -> StatusCode {
        let data = base64::engine::general_purpose::STANDARD.encode(notification.to_string());
        let push = json!({"message": {"data": data, "messageId": "m1"}, "subscription": "projects/p/subscriptions/s"});
        self.harness
            .call(
                Method::POST,
                "/v1/store/google/notifications",
                bearer,
                Some(push),
            )
            .await
            .0
    }

    async fn sub_event(&self, kind: i64, token: &str) -> StatusCode {
        let oidc = self.oidc(PUSH_EMAIL);
        self.rtdn(
            json!({"packageName": PACKAGE, "subscriptionNotification":
                {"version": "1.0", "notificationType": kind, "purchaseToken": token, "subscriptionId": "plus"}}),
            Some(&oidc),
        )
        .await
    }
}

fn sub(state: &str, base: &str, account: &str, expiry: &str, linked: Option<&str>) -> Value {
    let mut v = json!({
        "subscriptionState": state,
        "startTime": "2026-10-12T11:59:00Z",
        "latestOrderId": "GPA.3300-0001",
        "acknowledgementState": "ACKNOWLEDGEMENT_STATE_PENDING",
        "externalAccountIdentifiers": { "obfuscatedExternalAccountId": account },
        "lineItems": [{ "productId": "plus", "expiryTime": expiry,
            "autoRenewingPlan": { "autoRenewEnabled": state != "SUBSCRIPTION_STATE_CANCELED" },
            "offerDetails": { "basePlanId": base } }]
    });
    if let Some(l) = linked {
        v["linkedPurchaseToken"] = json!(l);
    }
    v
}

#[tokio::test]
async fn a_play_subscription_is_read_acknowledged_and_kept_up_by_rtdn() {
    let p = Play::new().await;
    let h = &p.harness;
    let (a, b) = (h.member(), h.member());
    let token = "play-token-abc";
    p.subscription(
        token,
        sub(
            "SUBSCRIPTION_STATE_ACTIVE",
            "monthly",
            &a,
            "2026-11-12T12:00:00Z",
            None,
        ),
    )
    .await;

    let (s, v) = p.buy(&a, "plus.monthly", token, false).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let e = &v["entitlements"];
    assert_eq!(
        (e["plan"].as_str(), e["store"].as_str(), e["state"].as_str()),
        (Some("plus"), Some("google"), Some("active"))
    );
    // Acknowledged with Play.
    let acked = p.server.received_requests().await.unwrap().iter().any(|r| {
        r.url.path().ends_with(&format!(
            "/purchases/subscriptions/plus/tokens/{token}:acknowledge"
        ))
    });
    assert!(acked);
    // Another account: refused; Play doesn't know the token here: refused.
    assert_eq!(
        p.buy(&b, "plus.monthly", token, false).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        p.buy(&a, "plus.monthly", "token-of-another-package", false)
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        p.buy(&a, "plus.monthly", "../../x", false).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        p.buy(&a, "plus.nope", token, false).await.0,
        StatusCode::BAD_REQUEST
    );

    // RTDN: no token, a token for someone else, then the real one.
    assert_eq!(
        p.rtdn(
            json!({"packageName": PACKAGE, "testNotification": {"version": "1.0"}}),
            None
        )
        .await,
        StatusCode::UNAUTHORIZED
    );
    let wrong = p.oidc("someone@example.com");
    assert_eq!(
        p.rtdn(
            json!({"packageName": PACKAGE, "testNotification": {}}),
            Some(&wrong)
        )
        .await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(p.sub_event(2, token).await, StatusCode::OK);

    // In grace (Play extends the expiry to the grace period's end).
    p.subscription(
        token,
        sub(
            "SUBSCRIPTION_STATE_IN_GRACE_PERIOD",
            "monthly",
            &a,
            "2026-11-19T12:00:00Z",
            None,
        ),
    )
    .await;
    assert_eq!(p.sub_event(6, token).await, StatusCode::OK);
    assert_eq!(p.harness.entitlements(&a).await["state"], "grace");
    // On hold: works like free.
    p.subscription(
        token,
        sub(
            "SUBSCRIPTION_STATE_ON_HOLD",
            "monthly",
            &a,
            "2026-10-12T00:00:00Z",
            None,
        ),
    )
    .await;
    assert_eq!(p.sub_event(5, token).await, StatusCode::OK);
    let e = p.harness.entitlements(&a).await;
    assert_eq!(
        (e["state"].as_str(), e["features"]["hubBackup"].as_bool()),
        (Some("hold"), Some(false))
    );
    // Recovered, then canceled (still active, not renewing), then expired.
    p.subscription(
        token,
        sub(
            "SUBSCRIPTION_STATE_ACTIVE",
            "monthly",
            &a,
            "2026-12-12T12:00:00Z",
            None,
        ),
    )
    .await;
    assert_eq!(p.sub_event(1, token).await, StatusCode::OK);
    assert_eq!(p.harness.entitlements(&a).await["state"], "active");
    p.subscription(
        token,
        sub(
            "SUBSCRIPTION_STATE_CANCELED",
            "monthly",
            &a,
            "2026-12-12T12:00:00Z",
            None,
        ),
    )
    .await;
    assert_eq!(p.sub_event(3, token).await, StatusCode::OK);
    let e = p.harness.entitlements(&a).await;
    assert_eq!(
        (e["state"].as_str(), e["renews"].as_bool()),
        (Some("active"), Some(false))
    );
    p.subscription(
        token,
        sub(
            "SUBSCRIPTION_STATE_EXPIRED",
            "monthly",
            &a,
            "2026-10-12T11:00:00Z",
            None,
        ),
    )
    .await;
    assert_eq!(p.sub_event(13, token).await, StatusCode::OK);
    // Play's read is the current state: its expiry stands.
    let e = p.harness.entitlements(&a).await;
    assert_eq!(
        (e["state"].as_str(), e["relay"]["monthlyBytes"].as_u64()),
        (Some("expired"), Some(1_000_000_000))
    );
}

#[tokio::test]
async fn a_plan_change_replaces_the_old_token_and_revoke_refunds() {
    let p = Play::new().await;
    let h = &p.harness;
    let a = h.member();
    p.subscription(
        "old-token",
        sub(
            "SUBSCRIPTION_STATE_ACTIVE",
            "monthly",
            &a,
            "2026-11-12T12:00:00Z",
            None,
        ),
    )
    .await;
    assert_eq!(
        p.buy(&a, "plus.monthly", "old-token", false).await.0,
        StatusCode::OK
    );
    // Monthly → yearly: a new token that names the old one.
    p.subscription(
        "new-token",
        sub(
            "SUBSCRIPTION_STATE_ACTIVE",
            "yearly",
            &a,
            "2027-10-12T12:00:00Z",
            Some("old-token"),
        ),
    )
    .await;
    let (s, v) = p.buy(&a, "plus.yearly", "new-token", false).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["entitlements"]["expiresAt"], "2027-10-12T12:00:00.000Z");
    let rows = h.commerce.store.rows(&a).await.unwrap();
    let old = rows
        .iter()
        .find(|r| r.original_id == token_key("old-token"))
        .unwrap();
    assert!(old.replaced && !old.renews);
    // Someone else can't continue it.
    let b = h.member();
    p.subscription(
        "third-token",
        sub(
            "SUBSCRIPTION_STATE_ACTIVE",
            "monthly",
            "",
            "2026-11-12T12:00:00Z",
            Some("new-token"),
        ),
    )
    .await;
    assert_eq!(
        p.buy(&b, "plus.monthly", "third-token", false).await.0,
        StatusCode::FORBIDDEN
    );
    // Revoked (a refund): back to free.
    assert_eq!(p.sub_event(12, "new-token").await, StatusCode::OK);
    let e = h.entitlements(&a).await;
    assert_eq!(
        (e["state"].as_str(), e["features"]["hubBackup"].as_bool()),
        (Some("refunded"), Some(false))
    );
}

#[tokio::test]
async fn top_ups_and_lifetime_on_play_and_voided_purchases() {
    let p = Play::new().await;
    let h = &p.harness;
    let a = h.member();
    let bought = |order: &str, state: i64| {
        json!({"purchaseState": state, "orderId": order,
        "purchaseTimeMillis": "1791806400000", "obfuscatedExternalAccountId": a})
    };
    p.product("relay.topup.10", "topup-1", bought("GPA.1", 0))
        .await;
    p.product("relay.topup.10", "topup-pending", bought("GPA.2", 2))
        .await;
    p.product("plus.lifetime", "life-1", bought("GPA.3", 0))
        .await;

    let (s, v) = p.buy(&a, "relay.topup.10", "topup-1", false).await;
    assert_eq!(
        (s, v["entitlements"]["relay"]["topupBytes"].as_u64()),
        (StatusCode::OK, Some(10_000_000_000))
    );
    let consumed = p.server.received_requests().await.unwrap().iter().any(|r| {
        r.url
            .path()
            .ends_with("/purchases/products/relay.topup.10/tokens/topup-1:consume")
    });
    assert!(consumed, "the cloud consumes top-ups");
    let (s, v) = p.buy(&a, "relay.topup.10", "topup-pending", false).await;
    assert_eq!(
        (s, v["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("purchase_pending"))
    );
    assert_eq!(
        p.buy(&a, "plus.lifetime", "life-1", false).await.0,
        StatusCode::OK
    );
    assert_eq!(h.entitlements(&a).await["plan"], "lifetime");

    // A one-time product notification for a purchase the app never sent.
    p.product("relay.topup.10", "topup-2", bought("GPA.4", 0))
        .await;
    let oidc = p.oidc(PUSH_EMAIL);
    let s = p
        .rtdn(json!({"packageName": PACKAGE, "oneTimeProductNotification":
            {"version": "1.0", "notificationType": 1, "purchaseToken": "topup-2", "sku": "relay.topup.10"}}), Some(&oidc))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        h.entitlements(&a).await["relay"]["topupBytes"],
        20_000_000_000u64
    );
    // Voided: the top-up leaves, then Lifetime Plus is refunded.
    for token in ["topup-1", "life-1"] {
        let s = p
            .rtdn(
                json!({"packageName": PACKAGE, "voidedPurchaseNotification":
                {"purchaseToken": token, "orderId": "GPA.x", "productType": 2}}),
                Some(&oidc),
            )
            .await;
        assert_eq!(s, StatusCode::OK);
    }
    let e = h.entitlements(&a).await;
    assert_eq!(e["relay"]["topupBytes"], 10_000_000_000u64);
    assert_eq!(
        (e["plan"].as_str(), e["state"].as_str()),
        (Some("lifetime"), Some("refunded"))
    );
    // Another package's notification is ignored.
    let s = p
        .rtdn(json!({"packageName": "com.other", "voidedPurchaseNotification": {"purchaseToken": "topup-2"}}), Some(&oidc))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        h.entitlements(&a).await["relay"]["topupBytes"],
        10_000_000_000u64
    );
    assert!(
        h.commerce
            .store
            .owner(StoreName::Google, &token_key("topup-2"))
            .await
            .unwrap()
            .is_some()
    );
}
