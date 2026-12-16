//! Purchases e2e (contracts/purchases.md). Anywhere: the offer and a fresh
//! account's entitlements. Locally: the fake store's purchases, restores
//! and notifications, a top-up lifting a linked hub's relay limit at once,
//! and Stripe Checkout through the fake Stripe (ADR 0110). On a deployed
//! cloud with Stripe set up: Checkout and the portal answer Stripe's URLs,
//! and with `E2E_STRIPE_SECRET_KEY` (a test-mode `sk_test_…`) a
//! subscription on a Stripe test clock goes through trial, renewal, a
//! failed renewal, cancel and refund. The cloud bundles (ADR 0118) through
//! the fake stores, with the hub's view of Cloud AI, and the fake Stripe.

use base64::Engine as _;
use camstead_e2e::{Api, Session, TestHub, e2e_email};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

fn fake(v: Value) -> String {
    format!(
        "fake:{}",
        base64::engine::general_purpose::STANDARD.encode(v.to_string())
    )
}

async fn member(api: &Api) -> Session {
    let (s, v) = api.email(&e2e_email(), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    Session::from(v)
}

async fn entitlements(api: &Api, s: &Session) -> Value {
    let (status, v) = api.get("/v1/me/entitlements", &s.access).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    v
}

#[tokio::test]
#[ignore = "needs a running cloud (make e2e)"]
async fn the_offer_and_a_fresh_accounts_entitlements() {
    let api = Api::from_env();
    let (s, offer) = api.call(Method::GET, "/v1/plans/offer", None, None).await;
    assert_eq!(s, StatusCode::OK, "{offer}");
    match offer["lifetimeProductId"].as_str() {
        Some("plus.lifetime.founder") => {
            assert!(offer["founder"]["left"].as_u64().unwrap() <= 1000)
        }
        Some("plus.lifetime") => assert!(offer["founder"].is_null()),
        other => panic!("{other:?}: {offer}"),
    }
    let (s, _) = api
        .call(Method::GET, "/v1/me/entitlements", None, None)
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    // A guest works everywhere (prod has no e2e email code).
    let guest = api.guest().await;
    let free: Value = serde_json::from_str(include_str!(
        "../../../contracts/fixtures/plans/entitlements_free.json"
    ))
    .unwrap();
    assert_eq!(entitlements(&api, &guest).await, free);
    // Guests can't buy.
    let (s, _) = api
        .post(
            "/v1/purchases/google",
            Some(&guest.access),
            json!({"productId": "relay.topup.10", "purchaseToken": "x"}),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    api.delete(&guest).await;
}

#[tokio::test]
#[ignore = "needs a running cloud (make e2e)"]
async fn fake_store_purchases_restores_and_refunds() {
    let api = Api::from_env();
    if !api.is_local() {
        eprintln!("skipped: the fake store is local only");
        return;
    }
    let (a, b) = (member(&api).await, member(&api).await);
    let tx = format!("e2e-{}", camstead_e2e::tag());
    let plus = fake(
        json!({"productId": "plus.monthly", "transactionId": tx, "appAccountToken": a.user_id, "trial": true}),
    );
    let (s, v) = api
        .post(
            "/v1/purchases/apple",
            Some(&a.access),
            json!({"signedTransaction": plus}),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (v["productId"].as_str(), v["entitlements"]["state"].as_str()),
        (Some("plus.monthly"), Some("trial"))
    );
    assert_eq!(entitlements(&api, &a).await["features"]["hubBackup"], true);

    // Someone else: refused, then moved by a restore.
    let (s, v) = api
        .post(
            "/v1/purchases/apple",
            Some(&b.access),
            json!({"signedTransaction": plus}),
        )
        .await;
    assert_eq!(
        (s, v["error"]["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("other_account"))
    );
    let (s, v) = api
        .post(
            "/v1/purchases/apple",
            Some(&b.access),
            json!({"signedTransaction": plus, "restore": true}),
        )
        .await;
    assert_eq!(
        (s, v["entitlements"]["plan"].as_str()),
        (StatusCode::OK, Some("plus")),
        "{v}"
    );
    assert_eq!(entitlements(&api, &a).await["plan"], "free");

    // A store notification: refunded, back to free at once.
    let (s, v) = api
        .post(
            "/_local/store/notify",
            None,
            json!({"store": "apple", "originalTransactionId": tx, "event": "refund"}),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let e = entitlements(&api, &b).await;
    assert_eq!(
        (e["state"].as_str(), e["features"]["hubBackup"].as_bool()),
        (Some("refunded"), Some(false))
    );

    // A Play top-up, credited once.
    let token = fake(json!({"orderId": format!("GPA.{tx}"), "obfuscatedAccountId": b.user_id}));
    for _ in 0..2 {
        let (s, v) = api
            .post(
                "/v1/purchases/google",
                Some(&b.access),
                json!({"productId": "relay.topup.10", "purchaseToken": token}),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }
    assert_eq!(
        entitlements(&api, &b).await["relay"]["topupBytes"],
        10_000_000_000u64
    );
    api.delete(&a).await;
    api.delete(&b).await;
}

/// A hub linked to an account at its relay limit: a top-up gives it TURN
/// on the very next request, and the next pass charges the top-ups.
#[tokio::test]
#[ignore = "needs a running cloud (make e2e)"]
async fn a_top_up_lifts_a_linked_hubs_relay_limit_at_once() {
    let api = Api::from_env();
    let Ok(usage_file) = std::env::var("E2E_RELAY_USAGE_FILE") else {
        eprintln!("skipped: no E2E_RELAY_USAGE_FILE (local server without a TURN provider)");
        return;
    };
    let _clock = api.exclusive_clock().await;
    let a = member(&api).await;
    let hub = TestHub::new();
    let (ws, ready) = hub.connect(&api).await;
    assert_eq!(ready["type"], "ready");
    ws.close().await;
    let (s, _) = api
        .post(
            "/_local/hubs/owner",
            None,
            json!({"hubId": hub.id, "accountId": a.user_id}),
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let ask = || async {
        let raw = json!({ "deviceId": "0192a8f0-0000-7000-8000-0000000000d2" })
            .to_string()
            .into_bytes();
        let now = api.server_now().await;
        let (s, v, _) = api
            .post_raw("/v1/relay/ice", raw.clone(), &hub.push_headers(&raw, now))
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    };
    assert_eq!(ask().await["relay"]["state"], "ok");
    std::fs::write(
        &usage_file,
        json!({ hub.id.clone(): 1_200_000_000u64 }).to_string(),
    )
    .unwrap();
    let (s, report) = api
        .call(Method::POST, "/_local/relay/poll", None, None)
        .await;
    assert_eq!(s, StatusCode::OK, "{report}");
    let v = ask().await;
    assert_eq!(
        (
            v["relay"]["state"].as_str(),
            v["iceServers"].as_array().unwrap().len()
        ),
        (Some("limited"), 1),
        "{v}"
    );

    // A top-up: TURN again, with no metering pass in between.
    let token = fake(
        json!({"obfuscatedAccountId": a.user_id, "orderId": format!("GPA.{}", camstead_e2e::tag())}),
    );
    let (s, v) = api
        .post(
            "/v1/purchases/google",
            Some(&a.access),
            json!({"productId": "relay.topup.10", "purchaseToken": token}),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let v = ask().await;
    assert_eq!(v["relay"]["state"], "ok", "{v}");
    assert_eq!(v["relay"]["limitBytes"], 11_000_000_000u64);
    assert!(
        v["iceServers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["username"].is_string()),
        "{v}"
    );
    // The next pass charges the 200 MB past the free 1 GB.
    let (s, _) = api
        .call(Method::POST, "/_local/relay/poll", None, None)
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        entitlements(&api, &a).await["relay"]["topupBytes"],
        9_800_000_000u64
    );

    std::fs::write(&usage_file, "{}").unwrap();
    api.post(
        "/_local/hubs/owner",
        None,
        json!({"hubId": hub.id, "accountId": null}),
    )
    .await;
    api.delete(&a).await;
}

// ---- Stripe (ADR 0110) ---------------------------------------------------------

/// Locally: Plus bought through Checkout with the fake Stripe, its states
/// from Stripe's events, a top-up credited once, and a plan that renews in
/// the App Store refused.
#[tokio::test]
#[ignore = "needs a running cloud (make e2e)"]
async fn stripe_checkout_through_the_fake_stripe() {
    let api = Api::from_env();
    if !api.is_local() {
        eprintln!("skipped: the fake Stripe is local only (see stripe_on_a_deployed_cloud)");
        return;
    }
    let a = member(&api).await;
    let (s, v) = api
        .post(
            "/v1/purchases/stripe/checkout",
            Some(&a.access),
            json!({"productId": "plus.monthly"}),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let session = v["url"]
        .as_str()
        .unwrap()
        .rsplit('/')
        .next()
        .unwrap()
        .to_string();
    let (s, paid) = api
        .post("/_local/stripe/pay", None, json!({"sessionId": session}))
        .await;
    assert_eq!(s, StatusCode::OK, "{paid}");
    let sub = paid["subscriptionId"].as_str().unwrap().to_string();
    let e = entitlements(&api, &a).await;
    assert_eq!(
        (e["plan"].as_str(), e["state"].as_str(), e["store"].as_str()),
        (Some("plus"), Some("trial"), Some("stripe"))
    );
    let (s, v) = api
        .call(
            Method::POST,
            "/v1/purchases/stripe/portal",
            Some(&a.access),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let change = |event: &'static str| {
        let (api, sub) = (&api, sub.clone());
        async move {
            let (s, v) = api
                .post(
                    "/_local/stripe/event",
                    None,
                    json!({"id": sub, "event": event}),
                )
                .await;
            assert_eq!(s, StatusCode::OK, "{event}: {v}");
        }
    };
    change("cancel").await;
    assert_eq!(entitlements(&api, &a).await["renews"], false);
    change("renew").await;
    change("past_due").await;
    assert_eq!(entitlements(&api, &a).await["state"], "grace");
    change("unpaid").await;
    assert_eq!(entitlements(&api, &a).await["state"], "hold");
    change("renew").await;
    change("refund").await;
    let e = entitlements(&api, &a).await;
    assert_eq!(
        (e["state"].as_str(), e["features"]["hubBackup"].as_bool()),
        (Some("refunded"), Some(false))
    );

    // A top-up: credited once, even when Stripe sends its event again.
    let (s, v) = api
        .post(
            "/v1/purchases/stripe/checkout",
            Some(&a.access),
            json!({"productId": "relay.topup.10"}),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let session = v["url"]
        .as_str()
        .unwrap()
        .rsplit('/')
        .next()
        .unwrap()
        .to_string();
    let (_, paid) = api
        .post("/_local/stripe/pay", None, json!({"sessionId": session}))
        .await;
    let (s, _) = api
        .post(
            "/_local/stripe/resend",
            None,
            json!({"eventId": paid["events"][0]}),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        entitlements(&api, &a).await["relay"]["topupBytes"],
        10_000_000_000u64
    );

    // Plus renewing in the App Store: Stripe refuses to sell it again.
    let b = member(&api).await;
    let plus = fake(
        json!({"productId": "plus.monthly", "transactionId": format!("e2e-{}", camstead_e2e::tag()), "appAccountToken": b.user_id}),
    );
    let (s, v) = api
        .post(
            "/v1/purchases/apple",
            Some(&b.access),
            json!({"signedTransaction": plus}),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, v) = api
        .post(
            "/v1/purchases/stripe/checkout",
            Some(&b.access),
            json!({"productId": "plus.yearly"}),
        )
        .await;
    assert_eq!(
        (s, v["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("plan_elsewhere"))
    );
    api.delete(&a).await;
    api.delete(&b).await;
}

/// A Stripe test-mode request with the e2e's own secret key.
async fn stripe_api(key: &str, method: Method, path: &str, form: &[(&str, String)]) -> Value {
    let http = reqwest::Client::new();
    let req = http
        .request(method, format!("https://api.stripe.com{path}"))
        .bearer_auth(key)
        .header("Stripe-Version", "2026-09-30.endive");
    let resp = if form.is_empty() {
        req.send().await
    } else {
        req.form(form).send().await
    }
    .unwrap_or_else(|e| panic!("{path}: {e}"));
    let status = resp.status();
    let v: Value = resp.json().await.unwrap_or(Value::Null);
    assert!(status.is_success(), "{path}: {status} {v}");
    v
}

/// Waits (up to `secs`) until the entitlements say `what`; Stripe's
/// webhooks take a few seconds.
async fn until_for(
    api: &Api,
    s: &Session,
    what: &str,
    secs: u64,
    check: impl Fn(&Value) -> bool,
) -> Value {
    for _ in 0..secs.div_ceil(2) {
        let e = entitlements(api, s).await;
        if check(&e) {
            eprintln!(
                "stripe e2e: {what}: state {} renews {}",
                e["state"], e["renews"]
            );
            return e;
        }
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    }
    panic!("never {what}: {}", entitlements(api, s).await);
}

async fn until(api: &Api, s: &Session, what: &str, check: impl Fn(&Value) -> bool) -> Value {
    until_for(api, s, what, 60, check).await
}

/// A customer of an account on its own Stripe test clock; deleting the
/// clock deletes the customer and its subscriptions.
struct Clocked {
    key: String,
    clock: String,
    customer: String,
}

impl Clocked {
    async fn new(key: &str, account: &str, now: i64) -> Self {
        let clock = stripe_api(
            key,
            Method::POST,
            "/v1/test_helpers/test_clocks",
            &[
                ("frozen_time", now.to_string()),
                ("name", "camstead e2e".into()),
            ],
        )
        .await;
        let clock = clock["id"].as_str().unwrap().to_string();
        let customer = stripe_api(
            key,
            Method::POST,
            "/v1/customers",
            &[
                ("test_clock", clock.clone()),
                ("metadata[accountId]", account.to_string()),
                ("metadata[app]", "camstead".into()),
            ],
        )
        .await;
        Self {
            key: key.to_string(),
            clock,
            customer: customer["id"].as_str().unwrap().to_string(),
        }
    }

    /// A test card (`pm_card_visa`, `pm_card_chargeCustomerFail`, …) as
    /// the customer's default.
    async fn card(&self, pm: &str) {
        let attached = stripe_api(
            &self.key,
            Method::POST,
            &format!("/v1/payment_methods/{pm}/attach"),
            &[("customer", self.customer.clone())],
        )
        .await;
        stripe_api(
            &self.key,
            Method::POST,
            &format!("/v1/customers/{}", self.customer),
            &[(
                "invoice_settings[default_payment_method]",
                attached["id"].as_str().unwrap().to_string(),
            )],
        )
        .await;
    }

    /// A subscription made the way Checkout makes it (the account and
    /// product in its metadata). Managed Payments only sells through
    /// Checkout, so this one is the studio's.
    async fn subscribe(&self, price: &str, account: &str, trial_days: Option<u32>) -> String {
        let mut form = vec![
            ("customer", self.customer.clone()),
            ("items[0][price]", price.to_string()),
            ("metadata[accountId]", account.to_string()),
            ("metadata[productId]", "plus.monthly".into()),
        ];
        if let Some(d) = trial_days {
            form.push(("trial_period_days", d.to_string()));
        }
        let sub = stripe_api(&self.key, Method::POST, "/v1/subscriptions", &form).await;
        sub["id"].as_str().unwrap().to_string()
    }

    /// Advances the clock and waits for Stripe to finish with it.
    async fn advance(&self, to: i64) {
        let path = format!("/v1/test_helpers/test_clocks/{}", self.clock);
        stripe_api(
            &self.key,
            Method::POST,
            &format!("{path}/advance"),
            &[("frozen_time", to.to_string())],
        )
        .await;
        for _ in 0..90 {
            let c = stripe_api(&self.key, Method::GET, &path, &[]).await;
            if c["status"] == "ready" {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        }
        panic!("test clock {} never ready", self.clock);
    }

    async fn subscription(&self, sub: &str) -> Value {
        stripe_api(
            &self.key,
            Method::GET,
            &format!("/v1/subscriptions/{sub}"),
            &[],
        )
        .await
    }

    /// The subscription's latest invoice and the payment intent and charge
    /// that paid it.
    async fn latest_payment(&self, sub: &str) -> (String, String, Value) {
        let invoice = self.subscription(sub).await["latest_invoice"]
            .as_str()
            .unwrap()
            .to_string();
        let paid = stripe_api(
            &self.key,
            Method::GET,
            &format!("/v1/invoice_payments?invoice={invoice}&status=paid"),
            &[],
        )
        .await;
        let pi = paid["data"][0]["payment"]["payment_intent"]
            .as_str()
            .unwrap_or_else(|| panic!("invoice {invoice} not paid: {paid}"))
            .to_string();
        let intent = stripe_api(
            &self.key,
            Method::GET,
            &format!("/v1/payment_intents/{pi}"),
            &[],
        )
        .await;
        let charge = stripe_api(
            &self.key,
            Method::GET,
            &format!("/v1/charges/{}", intent["latest_charge"].as_str().unwrap()),
            &[],
        )
        .await;
        (invoice, pi, charge)
    }

    async fn delete(self) {
        stripe_api(
            &self.key,
            Method::DELETE,
            &format!("/v1/test_helpers/test_clocks/{}", self.clock),
            &[],
        )
        .await;
    }
}

/// A deployed cloud (dev), skipped until Stripe is set up there. Checkout and
/// the portal answer Stripe's pages. With `E2E_STRIPE_SECRET_KEY` (test mode):
/// - the session Checkout made is read back: Managed Payments as
///   `E2E_STRIPE_MANAGED_PAYMENTS` says the cloud was deployed (default
///   `true`), the account on it;
/// - subscriptions on test clocks, each seen through the webhook: trial,
///   renewal, failed renewal (grace), paid again, cancel and refund; a
///   failed renewal Stripe gives up on (`unpaid` → hold, or `canceled` →
///   expired, as the account's settings say); a dispute, then won.
#[tokio::test]
#[ignore = "needs a running cloud (make e2e)"]
async fn stripe_on_a_deployed_cloud() {
    let api = Api::from_env();
    if api.is_local() || api.is_prod() {
        eprintln!(
            "skipped: Stripe test mode is for dev (locally: stripe_checkout_through_the_fake_stripe)"
        );
        return;
    }
    let a = member(&api).await;
    let (s, v) = api
        .post(
            "/v1/purchases/stripe/checkout",
            Some(&a.access),
            json!({"productId": "plus.monthly"}),
        )
        .await;
    if s == StatusCode::BAD_GATEWAY {
        eprintln!("skipped: Stripe isn't set up on this cloud (SSM stripe/api_key): {v}");
        api.delete(&a).await;
        return;
    }
    assert_eq!(s, StatusCode::OK, "{v}");
    let checkout_url = v["url"].as_str().unwrap().to_string();
    assert!(
        checkout_url.starts_with("https://checkout.stripe.com/"),
        "{v}"
    );
    let (s, v) = api
        .call(
            Method::POST,
            "/v1/purchases/stripe/portal",
            Some(&a.access),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(
        v["url"]
            .as_str()
            .unwrap()
            .starts_with("https://billing.stripe.com/"),
        "{v}"
    );
    let (s, _, _) = api
        .post_raw(
            "/v1/store/stripe/notifications",
            b"{}".to_vec(),
            &[("stripe-signature", "t=1,v1=00".into())],
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    let Ok(key) = std::env::var("E2E_STRIPE_SECRET_KEY") else {
        eprintln!(
            "skipped the test-clock journey: no E2E_STRIPE_SECRET_KEY (a test-mode sk_test_… key)"
        );
        api.delete(&a).await;
        return;
    };
    assert!(
        key.starts_with("sk_test_") || key.starts_with("rk_test_"),
        "test mode only"
    );

    // The session as Stripe has it: who sells, and for whom.
    let session_id = checkout_url
        .split("/pay/")
        .nth(1)
        .and_then(|rest| rest.split(['#', '?']).next())
        .unwrap_or_else(|| panic!("no session id in {checkout_url}"));
    let session = stripe_api(
        &key,
        Method::GET,
        &format!("/v1/checkout/sessions/{session_id}"),
        &[],
    )
    .await;
    let managed = std::env::var("E2E_STRIPE_MANAGED_PAYMENTS")
        .map(|v| v != "false")
        .unwrap_or(true);
    eprintln!(
        "stripe e2e: checkout session {session_id}: managed_payments {}, automatic_tax {}, mode {}",
        session["managed_payments"], session["automatic_tax"]["enabled"], session["mode"]
    );
    assert_eq!(
        session["managed_payments"]["enabled"].as_bool(),
        Some(managed),
        "{session}"
    );
    assert_eq!(session["client_reference_id"], a.user_id.as_str());
    assert_eq!(session["metadata"]["accountId"], a.user_id.as_str());
    assert_eq!(session["mode"], "subscription");
    stripe_api(
        &key,
        Method::POST,
        &format!("/v1/checkout/sessions/{session_id}/expire"),
        &[],
    )
    .await;

    let price = stripe_api(
        &key,
        Method::GET,
        "/v1/prices?lookup_keys[]=plus.monthly&active=true",
        &[],
    )
    .await;
    assert_eq!(price["data"][0]["unit_amount"], 249, "{price}");
    let price = price["data"][0]["id"]
        .as_str()
        .expect("run cloud/infra/stores/stripe_plans.sh --apply first")
        .to_string();
    let now = chrono::Utc::now().timestamp();
    let day = 86_400;

    // A: trial, renewal, a failed renewal paid later, cancel, refund.
    let c = Clocked::new(&key, &a.user_id, now).await;
    c.card("pm_card_visa").await;
    let sub = c.subscribe(&price, &a.user_id, Some(30)).await;
    until(&api, &a, "trial", |e| {
        e["state"] == "trial" && e["store"] == "stripe"
    })
    .await;
    // The trial ends and the first month is paid.
    c.advance(now + 31 * day).await;
    until(&api, &a, "active", |e| e["state"] == "active").await;
    let (_, _, charge) = c.latest_payment(&sub).await;
    let descriptor = charge["calculated_statement_descriptor"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    eprintln!("stripe e2e: a renewal's statement reads {descriptor:?}");
    assert!(!descriptor.is_empty() && descriptor.len() <= 22, "{charge}");
    // The next renewal fails: grace while Stripe retries.
    c.card("pm_card_chargeCustomerFail").await;
    c.advance(now + 62 * day).await;
    until(&api, &a, "grace", |e| e["state"] == "grace").await;
    // A good card again pays it; then cancelled in the portal's way.
    c.card("pm_card_visa").await;
    let invoice = c.subscription(&sub).await["latest_invoice"]
        .as_str()
        .unwrap()
        .to_string();
    stripe_api(
        &key,
        Method::POST,
        &format!("/v1/invoices/{invoice}/pay"),
        &[("off_session", "true".into())],
    )
    .await;
    until(&api, &a, "active again", |e| e["state"] == "active").await;
    stripe_api(
        &key,
        Method::POST,
        &format!("/v1/subscriptions/{sub}"),
        &[("cancel_at_period_end", "true".into())],
    )
    .await;
    until(&api, &a, "not renewing", |e| e["renews"] == false).await;
    // The latest payment refunded in full: refunded.
    let (_, pi, _) = c.latest_payment(&sub).await;
    stripe_api(&key, Method::POST, "/v1/refunds", &[("payment_intent", pi)]).await;
    until(&api, &a, "refunded", |e| e["state"] == "refunded").await;
    c.delete().await;

    // B: a failed renewal Stripe gives up on.
    let b = member(&api).await;
    let c = Clocked::new(&key, &b.user_id, now).await;
    c.card("pm_card_visa").await;
    let sub = c.subscribe(&price, &b.user_id, None).await;
    until(&api, &b, "active and renewing", |e| {
        e["state"] == "active" && e["renews"] == true
    })
    .await;
    c.card("pm_card_chargeCustomerFail").await;
    // Stripe charges a renewal about an hour after it falls due: two days
    // on, it has failed.
    let renews_at = c.subscription(&sub).await["items"]["data"][0]["current_period_end"]
        .as_i64()
        .unwrap();
    c.advance(renews_at + 2 * day).await;
    until(&api, &b, "grace", |e| e["state"] == "grace").await;
    // Past every retry (Smart Retries: 2 weeks at most), a day at a time
    // so each retry runs.
    for d in 3..=21 {
        c.advance(renews_at + d * day).await;
    }
    let status = c.subscription(&sub).await["status"]
        .as_str()
        .unwrap()
        .to_string();
    eprintln!("stripe e2e: after the retries Stripe says {status}");
    match status.as_str() {
        "unpaid" => {
            until(&api, &b, "hold", |e| e["state"] == "hold").await;
        }
        "canceled" => {
            until(&api, &b, "expired", |e| e["state"] == "expired").await;
        }
        other => panic!("after the retries: {other}"),
    }
    c.delete().await;

    // C: a dispute takes the payment back; won, the plan comes back.
    let d = member(&api).await;
    let c = Clocked::new(&key, &d.user_id, now).await;
    c.card("pm_card_createDispute").await;
    let sub = c.subscribe(&price, &d.user_id, None).await;
    until(&api, &d, "disputed", |e| e["state"] == "refunded").await;
    let (_, _, charge) = c.latest_payment(&sub).await;
    let disputes = stripe_api(
        &key,
        Method::GET,
        &format!("/v1/disputes?charge={}", charge["id"].as_str().unwrap()),
        &[],
    )
    .await;
    let dispute = disputes["data"][0]["id"].as_str().unwrap().to_string();
    stripe_api(
        &key,
        Method::POST,
        &format!("/v1/disputes/{dispute}"),
        &[
            ("evidence[uncategorized_text]", "winning_evidence".into()),
            ("submit", "true".into()),
        ],
    )
    .await;
    until_for(&api, &d, "dispute won", 240, |e| e["state"] == "active").await;
    c.delete().await;

    api.delete(&a).await;
    api.delete(&b).await;
    api.delete(&d).await;
}

/// A hub linked to `owner` through a real link ticket (`contracts/homes.md` §1).
async fn link_hub(api: &Api, owner: &Session) -> TestHub {
    let hub = TestHub::new();
    let (ws, ready) = hub.connect(api).await;
    assert_eq!(ready["type"], "ready");
    ws.close().await;
    let (s, v) = api
        .post("/v1/homes/link-tickets", Some(&owner.access), json!({}))
        .await;
    assert_eq!(s, StatusCode::CREATED, "ticket: {v}");
    let body = json!({ "ticket": v["ticket"], "publicKey": hub.public_key(), "name": "Home",
        "certFingerprint": "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789-_AbCdE",
        "lanAddresses": ["192.168.1.76:8443"] });
    let (s, v) = api
        .hub_call(&hub, Method::POST, "/v1/homes/link", Some(body))
        .await;
    assert_eq!(s, StatusCode::OK, "link: {v}");
    hub
}

async fn hub_plan(api: &Api, hub: &TestHub) -> Value {
    let (s, v) = api.hub_call(hub, Method::GET, "/v1/homes/plan", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v
}

/// A linked hub hears of every change to its owner's plan on its open
/// rendezvous connection (`{"type":"plan"}`, nothing else in it;
/// `contracts/homes.md` §9), and the plan it then asks for is the new one.
/// Locally through the fake store; on dev through Stripe test mode
/// (`E2E_STRIPE_SECRET_KEY`), the webhook, the commerce function and the
/// rendezvous function.
#[tokio::test]
#[ignore = "needs a running cloud (make e2e)"]
async fn a_linked_hub_hears_its_plan_change() {
    let api = Api::from_env();
    if api.is_prod() {
        eprintln!("skipped: no purchases on prod");
        return;
    }
    let key = std::env::var("E2E_STRIPE_SECRET_KEY").ok();
    if !api.is_local() && key.is_none() {
        eprintln!(
            "skipped: on a deployed cloud it buys through Stripe test mode (E2E_STRIPE_SECRET_KEY)"
        );
        return;
    }
    let a = member(&api).await;
    let hub = link_hub(&api, &a).await;
    let (mut ws, ready) = hub.connect(&api).await;
    assert_eq!(ready["type"], "ready");
    // A hub of another account, connected too, hears nothing of it.
    let b = member(&api).await;
    let other = link_hub(&api, &b).await;
    let (mut other_ws, ready) = other.connect(&api).await;
    assert_eq!(ready["type"], "ready");
    if api.is_local() {
        let original = format!("e2e-{}", camstead_e2e::tag());
        let tx = fake(
            json!({"productId": "cloud.ai.monthly", "transactionId": format!("{original}-1"),
            "originalTransactionId": original, "appAccountToken": a.user_id}),
        );
        let (s, v) = api
            .post(
                "/v1/purchases/apple",
                Some(&a.access),
                json!({"signedTransaction": tx}),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(ws.next().await, json!({ "type": "plan" }));
        assert_eq!(hub_plan(&api, &hub).await["ai"], true);
        // Refunded in the store: told again, and the plan is gone.
        let (s, v) = api
            .post(
                "/_local/store/notify",
                None,
                json!({"store": "apple", "originalTransactionId": original, "event": "refund"}),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(ws.next().await, json!({ "type": "plan" }));
        assert_eq!(hub_plan(&api, &hub).await["ai"], false);
    } else if let Some(key) = key {
        let price = stripe_api(
            &key,
            Method::GET,
            "/v1/prices?lookup_keys[]=plus.monthly&active=true",
            &[],
        )
        .await;
        let price = price["data"][0]["id"]
            .as_str()
            .expect("run cloud/infra/stores/stripe_plans.sh --apply first")
            .to_string();
        let c = Clocked::new(&key, &a.user_id, chrono::Utc::now().timestamp()).await;
        c.card("pm_card_visa").await;
        let started = std::time::Instant::now();
        c.subscribe(&price, &a.user_id, None).await;
        // Stripe's webhook, then the commerce and rendezvous functions.
        assert_eq!(ws.next_within(90).await, json!({ "type": "plan" }));
        eprintln!(
            "plan notice e2e: told {:?} after the subscription was made",
            started.elapsed()
        );
        assert_eq!(hub_plan(&api, &hub).await["plan"], "plus");
        c.delete().await;
    }
    // Nothing for the other account's hub; both sockets still open.
    other_ws.send(json!({ "type": "ping" })).await;
    assert_eq!(other_ws.next().await["type"], "pong");
    ws.send(json!({ "type": "ping" })).await;
    let mut frame = ws.next().await;
    // Stripe may still be sending events (more notices) on dev.
    while frame["type"] == "plan" {
        frame = ws.next().await;
    }
    assert_eq!(frame["type"], "pong");
    ws.close().await;
    other_ws.close().await;
    api.delete(&a).await;
    api.delete(&b).await;
}

/// The cloud bundles through the stores (ADR 0118): Plus upgraded to
/// Unlimited 30 then Cloud AI in the App Store's one group, the hub seeing
/// Cloud AI come and go, and Unlimited 180 yearly on Google Play.
#[tokio::test]
#[ignore = "needs a running cloud (make e2e)"]
async fn cloud_bundles_through_the_stores_and_the_hubs_view() {
    let api = Api::from_env();
    if !api.is_local() {
        eprintln!("skipped: the fake store is local only");
        return;
    }
    let a = member(&api).await;
    let hub = link_hub(&api, &a).await;
    let free = hub_plan(&api, &hub).await;
    assert_eq!(
        (free["plan"].as_str(), free["ai"].as_bool()),
        (Some("free"), Some(false))
    );

    let original = format!("e2e-{}", camstead_e2e::tag());
    let apple = |product: &str, n: u32| {
        json!({"signedTransaction": fake(json!({"productId": product,
            "transactionId": format!("{original}-{n}"), "originalTransactionId": original,
            "appAccountToken": a.user_id}))})
    };
    let (s, v) = api
        .post(
            "/v1/purchases/apple",
            Some(&a.access),
            apple("plus.monthly", 1),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(
        v["entitlements"]["cloud"].is_null(),
        "Plus has no bundle: {v}"
    );

    // An upgrade in the same subscription group: the bundle at once, with
    // Plus's features, and no cloud AI yet.
    let (s, v) = api
        .post(
            "/v1/purchases/apple",
            Some(&a.access),
            apple("cloud.unlimited.30.monthly", 2),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let e = entitlements(&api, &a).await;
    assert_eq!(
        (
            e["productId"].as_str(),
            e["state"].as_str(),
            e["cloud"]["tier"].as_str(),
            e["cloud"]["capBytes"].as_u64(),
            e["features"]["hubBackup"].as_bool(),
        ),
        (
            Some("cloud.unlimited.30.monthly"),
            Some("active"),
            Some("unlimited30"),
            Some(250_000_000_000),
            Some(true)
        ),
        "{e}"
    );
    assert!(e["features"]["ai"].is_null(), "{e}");
    let view = hub_plan(&api, &hub).await;
    assert_eq!(
        (view["ai"].as_bool(), view["cloud"]["tier"].as_str()),
        (Some(false), Some("unlimited30"))
    );

    // Up to Cloud AI: the hub sees it on its next ask.
    let (s, v) = api
        .post(
            "/v1/purchases/apple",
            Some(&a.access),
            apple("cloud.ai.monthly", 3),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let view = hub_plan(&api, &hub).await;
    assert_eq!(
        (
            view["ai"].as_bool(),
            view["aiEventsPerDay"].as_u64(),
            view["cloud"]["retentionDays"].as_u64()
        ),
        (Some(true), Some(500), Some(180)),
        "{view}"
    );

    // Refunded: the AI goes off at once, and the bundle with it.
    let (s, v) = api
        .post(
            "/_local/store/notify",
            None,
            json!({"store": "apple", "originalTransactionId": original, "event": "refund"}),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let view = hub_plan(&api, &hub).await;
    assert_eq!(
        (view["ai"].as_bool(), view["cloud"].is_null()),
        (Some(false), true),
        "{view}"
    );

    // Google Play: Unlimited 180 yearly, its own subscription.
    let b = member(&api).await;
    let token =
        fake(json!({"orderId": format!("GPA.{original}"), "obfuscatedAccountId": b.user_id}));
    let (s, v) = api
        .post(
            "/v1/purchases/google",
            Some(&b.access),
            json!({"productId": "cloud.unlimited.180.yearly", "purchaseToken": token}),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let e = entitlements(&api, &b).await;
    assert_eq!(
        (
            e["store"].as_str(),
            e["cloud"]["tier"].as_str(),
            e["cloud"]["retentionDays"].as_u64()
        ),
        (Some("google"), Some("unlimited180"), Some(180)),
        "{e}"
    );
    api.delete(&a).await;
    api.delete(&b).await;
}

/// A bundle through the fake Stripe (ADR 0110, ADR 0118): no free month,
/// on sale beside Plus, and a second plan refused while it renews.
#[tokio::test]
#[ignore = "needs a running cloud (make e2e)"]
async fn a_cloud_bundle_through_the_fake_stripe() {
    let api = Api::from_env();
    if !api.is_local() {
        eprintln!("skipped: the fake Stripe is local only");
        return;
    }
    let (s, prices) = api
        .call(Method::GET, "/v1/plans/stripe/prices", None, None)
        .await;
    assert_eq!(s, StatusCode::OK, "{prices}");
    for (id, cents) in [
        ("cloud.unlimited.30.monthly", 499),
        ("cloud.unlimited.30.yearly", 4999),
        ("cloud.unlimited.180.monthly", 999),
        ("cloud.unlimited.180.yearly", 9999),
        ("cloud.ai.monthly", 1499),
        ("cloud.ai.yearly", 14999),
    ] {
        assert_eq!(prices["prices"][id].as_u64(), Some(cents), "{id}: {prices}");
    }
    let a = member(&api).await;
    let (s, v) = api
        .post(
            "/v1/purchases/stripe/checkout",
            Some(&a.access),
            json!({"productId": "cloud.unlimited.180.monthly"}),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let session = v["url"]
        .as_str()
        .unwrap()
        .rsplit('/')
        .next()
        .unwrap()
        .to_string();
    let (s, paid) = api
        .post("/_local/stripe/pay", None, json!({"sessionId": session}))
        .await;
    assert_eq!(s, StatusCode::OK, "{paid}");
    let sub = paid["subscriptionId"].as_str().unwrap().to_string();
    let e = entitlements(&api, &a).await;
    assert_eq!(
        (
            e["state"].as_str(),
            e["store"].as_str(),
            e["productId"].as_str(),
            e["cloud"]["tier"].as_str(),
            e["trialEligible"].as_bool()
        ),
        (
            Some("active"),
            Some("stripe"),
            Some("cloud.unlimited.180.monthly"),
            Some("unlimited180"),
            Some(false)
        ),
        "no free month on a bundle: {e}"
    );
    // Plus on top is a change in the portal, not a second plan.
    let (s, v) = api
        .post(
            "/v1/purchases/stripe/checkout",
            Some(&a.access),
            json!({"productId": "plus.monthly"}),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    let event = |event: &'static str| {
        let (api, sub) = (&api, sub.clone());
        async move {
            let (s, v) = api
                .post(
                    "/_local/stripe/event",
                    None,
                    json!({"id": sub, "event": event}),
                )
                .await;
            assert_eq!(s, StatusCode::OK, "{event}: {v}");
        }
    };
    event("cancel").await;
    let e = entitlements(&api, &a).await;
    assert_eq!(
        (e["renews"].as_bool(), e["cloud"]["tier"].as_str()),
        (Some(false), Some("unlimited180"))
    );
    event("expire").await;
    assert_eq!(entitlements(&api, &a).await["state"], "expired");
    api.delete(&a).await;
}
