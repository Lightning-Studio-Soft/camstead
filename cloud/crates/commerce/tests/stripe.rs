//! Stripe Checkout through the commerce routes (ADR 0110,
//! contracts/purchases.md → Stripe), against the fake Stripe: checkout,
//! the portal, the webhook's signature, every state, top-ups credited
//! once, events de-duplicated and out of order, clashes with the stores.

mod common;

use std::sync::Arc;

use bytes::Bytes;
use camstead_commerce::catalog::Product;
use camstead_commerce::fakes::{FAKE_STRIPE_SECRET, FakeEvent, FakeStripe};
use camstead_commerce::rows::{EntRow, StoreName};
use camstead_commerce::{StripeUrls, stripe};
use camstead_domain::auth::UserKind;
use common::*;
use http::{Method, StatusCode};
use serde_json::{Value, json};

struct Shop {
    h: Harness,
    fake: Arc<FakeStripe>,
}

fn shop() -> Shop {
    let state = FakeStripe::state("http://fake.test", StripeUrls::default());
    let fake = state.fake.clone().unwrap();
    Shop {
        h: Harness::new(Options {
            stripe: state,
            ..Options::default()
        }),
        fake,
    }
}

impl Shop {
    async fn checkout(&self, user: &str, product: &str) -> (StatusCode, Value) {
        self.h
            .as_user(
                user,
                Method::POST,
                "/v1/purchases/stripe/checkout",
                Some(json!({ "productId": product })),
            )
            .await
    }

    /// Checkout, then the buyer pays: the subscription or payment intent.
    async fn buy(&self, user: &str, product: &str) -> Value {
        let (s, v) = self.checkout(user, product).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let url = v["url"].as_str().unwrap();
        assert!(
            url.starts_with("http://fake.test/_local/stripe/checkout/cs_"),
            "{url}"
        );
        let session = url.rsplit('/').next().unwrap();
        let (s, paid) = self
            .h
            .call(
                Method::POST,
                "/_local/stripe/pay",
                None,
                Some(json!({ "sessionId": session })),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{paid}");
        paid
    }

    async fn change(&self, id: &str, event: &str) -> Value {
        let (s, v) = self
            .h
            .call(
                Method::POST,
                "/_local/stripe/event",
                None,
                Some(json!({ "id": id, "event": event })),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{event}: {v}");
        v
    }

    /// Posts a raw webhook with this signature header.
    async fn webhook(&self, body: &[u8], signature: Option<&str>) -> (StatusCode, Value) {
        let mut b = http::Request::builder()
            .method(Method::POST)
            .uri("/v1/store/stripe/notifications");
        if let Some(sig) = signature {
            b = b.header("stripe-signature", sig);
        }
        let resp = self
            .h
            .app
            .handle(b.body(Bytes::copy_from_slice(body)).unwrap())
            .await;
        let status = resp.status();
        let raw = resp.into_body().collect().await.unwrap();
        (status, serde_json::from_slice(&raw).unwrap_or(Value::Null))
    }

    /// An event the fake made but didn't deliver, signed and posted.
    async fn deliver(&self, e: &FakeEvent) -> String {
        let (id, body) = self.fake.event_body(e, self.h.now()).unwrap();
        let sig = stripe::sign(&body, FAKE_STRIPE_SECRET, self.h.now());
        let (s, v) = self.webhook(&body, Some(&sig)).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        id
    }

    async fn resend(&self, event_id: &str) {
        let (s, v) = self
            .h
            .call(
                Method::POST,
                "/_local/stripe/resend",
                None,
                Some(json!({ "eventId": event_id })),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }

    async fn state(&self, user: &str) -> (String, bool, Option<String>) {
        let e = self.h.entitlements(user).await;
        (
            e["state"].as_str().unwrap().to_string(),
            e["renews"].as_bool().unwrap(),
            e["store"].as_str().map(str::to_string),
        )
    }
}

fn st(state: &str, renews: bool) -> (String, bool, Option<String>) {
    (state.to_string(), renews, Some("stripe".to_string()))
}

#[tokio::test]
async fn plus_through_checkout_goes_through_every_state() {
    let s = shop();
    let a = s.h.member();
    let paid = s.buy(&a, "plus.monthly").await;
    let sub = paid["subscriptionId"].as_str().unwrap().to_string();
    assert!(sub.starts_with("sub_"), "{paid}");
    // The free month, from Stripe.
    let e = s.h.entitlements(&a).await;
    assert_eq!(
        (
            e["plan"].as_str(),
            e["state"].as_str(),
            e["store"].as_str(),
            e["productId"].as_str()
        ),
        (
            Some("plus"),
            Some("trial"),
            Some("stripe"),
            Some("plus.monthly")
        )
    );
    assert_eq!(e["features"]["hubBackup"], true);
    assert_eq!(
        e["expiresAt"],
        chrono::DateTime::from_timestamp(s.h.now() + 30 * DAY, 0)
            .unwrap()
            .format("%Y-%m-%dT%H:%M:%S.000Z")
            .to_string()
    );
    // The portal opens for the account's customer.
    let (code, v) =
        s.h.as_user(&a, Method::POST, "/v1/purchases/stripe/portal", None)
            .await;
    assert_eq!(code, StatusCode::OK, "{v}");
    assert!(v["url"].as_str().unwrap().contains("customer=cus_fake"));

    // Cancelled in the portal: still the free month, not renewing.
    s.change(&sub, "cancel").await;
    assert_eq!(s.state(&a).await, st("trial", false));
    s.change(&sub, "resume").await;
    // Paid: active.
    s.change(&sub, "renew").await;
    assert_eq!(s.state(&a).await, st("active", true));
    // A renewal fails: grace while Stripe retries, then unpaid: hold.
    s.change(&sub, "past_due").await;
    let e = s.h.entitlements(&a).await;
    assert_eq!(
        (e["state"].as_str(), e["features"]["hubBackup"].as_bool()),
        (Some("grace"), Some(true))
    );
    assert!(e["graceUntil"].is_string(), "{e}");
    s.change(&sub, "unpaid").await;
    let e = s.h.entitlements(&a).await;
    assert_eq!(
        (e["state"].as_str(), e["features"]["hubBackup"].as_bool()),
        (Some("hold"), Some(false))
    );
    // Paid again, then refunded in full: refunded, free at once.
    s.change(&sub, "renew").await;
    assert_eq!(s.state(&a).await, st("active", true));
    s.change(&sub, "refund").await;
    let e = s.h.entitlements(&a).await;
    assert_eq!(
        (e["state"].as_str(), e["relay"]["monthlyBytes"].as_u64()),
        (Some("refunded"), Some(1_000_000_000))
    );
    // The next period paid: active again.
    s.change(&sub, "renew").await;
    assert_eq!(s.state(&a).await, st("active", true));
    // A dispute takes it back; won, it comes back; lost, it stays away.
    s.change(&sub, "dispute").await;
    assert_eq!(s.state(&a).await.0, "refunded");
    s.change(&sub, "dispute_won").await;
    assert_eq!(s.state(&a).await, st("active", true));
    s.change(&sub, "dispute").await;
    s.change(&sub, "dispute_lost").await;
    assert_eq!(s.state(&a).await.0, "refunded");
    // Cancelled now: expired.
    s.change(&sub, "renew").await;
    s.change(&sub, "expire").await;
    let e = s.h.entitlements(&a).await;
    assert_eq!(
        (
            e["plan"].as_str(),
            e["state"].as_str(),
            e["renews"].as_bool()
        ),
        (Some("plus"), Some("expired"), Some(false))
    );
    // Another account never sees it.
    let b = s.h.member();
    assert_eq!(s.h.entitlements(&b).await["plan"], "free");
}

#[tokio::test]
async fn the_free_month_is_only_for_accounts_that_never_had_plus() {
    let s = shop();
    let a = s.h.member();
    // Plus from Play, long expired.
    let mut old = row(StoreName::Google, Product::PlusYearly, "gp1", s.h.now());
    old.expires_at = Some(s.h.now() - 100 * DAY);
    old.renews = false;
    s.h.commerce.store.put_row(&a, &old).await.unwrap();
    s.buy(&a, "plus.monthly").await;
    assert_eq!(s.state(&a).await, st("active", true));
    // Yearly never has it.
    let b = s.h.member();
    s.buy(&b, "plus.yearly").await;
    assert_eq!(s.state(&b).await, st("active", true));
}

fn row(store: StoreName, product: Product, original_id: &str, now: i64) -> EntRow {
    EntRow {
        kind: product.kind(),
        product_id: product.id().into(),
        store,
        original_id: original_id.into(),
        started_at: now - DAY,
        expires_at: product.period_secs().map(|p| now - DAY + p),
        renews: product.is_subscription(),
        trial: false,
        grace_until: None,
        hold_until: None,
        refunded_at: None,
        replaced: false,
        source_at: now - DAY,
        updated_at: now - DAY,
        sandbox: false,
    }
}

#[tokio::test]
async fn bundles_sell_without_a_trial_and_clash_like_plus() {
    let s = shop();
    let a = s.h.member();
    s.buy(&a, "cloud.unlimited.30.monthly").await;
    assert_eq!(
        s.state(&a).await.0,
        "active",
        "no free month on a bundle (ADR 0118)"
    );
    let e = s.h.entitlements(&a).await;
    assert_eq!(
        (e["cloud"]["tier"].as_str(), e["store"].as_str()),
        (Some("unlimited30"), Some("stripe"))
    );
    // Plus (or another bundle) on top is a change in the portal.
    let (code, v) = s.checkout(&a, "plus.monthly").await;
    assert_eq!(code, StatusCode::CONFLICT, "{v}");
    let (code, _) = s.checkout(&a, "cloud.ai.monthly").await;
    assert_eq!(code, StatusCode::CONFLICT);
    let b = s.h.member();
    s.buy(&b, "cloud.ai.yearly").await;
    assert_eq!(s.state(&b).await.0, "active");
    assert_eq!(s.h.entitlements(&b).await["features"]["ai"], true);
}

#[tokio::test]
async fn a_plan_renewing_in_another_store_is_refused() {
    let s = shop();
    let a = s.h.member();
    let apple = row(StoreName::Apple, Product::PlusMonthly, "o1", s.h.now());
    s.h.commerce.store.put_row(&a, &apple).await.unwrap();
    let (code, v) = s.checkout(&a, "plus.yearly").await;
    assert_eq!(code, StatusCode::CONFLICT);
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../../contracts/fixtures/plans/error_plan_elsewhere.json"
    ))
    .unwrap();
    assert_eq!(v, fixture);
    // Other things still sell: Extra relay, a top-up.
    assert_eq!(s.checkout(&a, "relay.extra.25").await.0, StatusCode::OK);
    assert_eq!(s.checkout(&a, "relay.topup.10").await.0, StatusCode::OK);
    // Cancelled in the App Store (runs out on its own): Stripe may sell.
    let mut ending = apple.clone();
    ending.renews = false;
    s.h.commerce.store.put_row(&a, &ending).await.unwrap();
    s.buy(&a, "plus.yearly").await;
    // Apple and Stripe on one account: the latest expiry shows.
    let e = s.h.entitlements(&a).await;
    assert_eq!(
        (
            e["store"].as_str(),
            e["productId"].as_str(),
            e["state"].as_str()
        ),
        (Some("stripe"), Some("plus.yearly"), Some("active"))
    );
    // Renewing through Stripe already: the portal changes it.
    let (code, v) = s.checkout(&a, "plus.monthly").await;
    assert_eq!(
        (code, v["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("conflict"))
    );
}

/// Managed Payments by default; the studio as the seller when the settings
/// say so, with its statement suffix on one-time payments. Either way the
/// purchase goes through the same webhook.
#[tokio::test]
async fn checkout_sells_through_managed_payments_unless_set_otherwise() {
    let session_of = |v: &Value| {
        v["url"]
            .as_str()
            .unwrap()
            .rsplit('/')
            .next()
            .unwrap()
            .to_string()
    };
    let s = shop();
    let a = s.h.member();
    let (code, v) = s.checkout(&a, "relay.topup.10").await;
    assert_eq!(code, StatusCode::OK, "{v}");
    let req = s.fake.checkout_request(&session_of(&v)).unwrap();
    assert_eq!(req.seller, stripe::Seller::Managed);
    let form: std::collections::HashMap<_, _> = req.form().into_iter().collect();
    assert_eq!(form["managed_payments[enabled]"], "true");
    assert!(!form.contains_key("payment_intent_data[statement_descriptor_suffix]"));

    let mut state = FakeStripe::state("http://fake.test", StripeUrls::default());
    state.seller = stripe::Seller::Studio {
        automatic_tax: false,
    };
    let fake = state.fake.clone().unwrap();
    let studio = Shop {
        h: Harness::new(Options {
            stripe: state,
            ..Options::default()
        }),
        fake,
    };
    let b = studio.h.member();
    let (code, v) = studio.checkout(&b, "relay.topup.10").await;
    assert_eq!(code, StatusCode::OK, "{v}");
    let req = studio.fake.checkout_request(&session_of(&v)).unwrap();
    let form: std::collections::HashMap<_, _> = req.form().into_iter().collect();
    assert_eq!(form["managed_payments[enabled]"], "false");
    assert_eq!(
        form["payment_intent_data[statement_descriptor_suffix]"],
        stripe::STATEMENT_SUFFIX
    );
    assert!(!form.contains_key("automatic_tax[enabled]"));
    studio.buy(&b, "relay.topup.10").await;
    assert_eq!(
        studio.h.entitlements(&b).await["relay"]["topupBytes"].as_u64(),
        Some(10_000_000_000)
    );
}

#[tokio::test]
async fn lifetime_follows_the_offer_and_top_ups_are_credited_once() {
    let s = shop();
    let a = s.h.member();
    // Asking for the regular price while the Founder price is on: Founder.
    let paid = s.buy(&a, "plus.lifetime").await;
    let pi = paid["paymentIntentId"].as_str().unwrap().to_string();
    let e = s.h.entitlements(&a).await;
    assert_eq!(
        (
            e["plan"].as_str(),
            e["productId"].as_str(),
            e["store"].as_str()
        ),
        (
            Some("lifetime"),
            Some("plus.lifetime.founder"),
            Some("stripe")
        )
    );
    let (_, offer) = s.h.call(Method::GET, "/v1/plans/offer", None, None).await;
    assert_eq!(offer["founder"]["left"], 999);
    // Not twice.
    let (code, _) = s.checkout(&a, "plus.lifetime.founder").await;
    assert_eq!(code, StatusCode::CONFLICT);
    // Refunded: back to free, and the Founder count stays.
    s.change(&pi, "refund").await;
    assert_eq!(s.state(&a).await.0, "refunded");

    // Top-ups: each purchase once, however often Stripe says so.
    let paid = s.buy(&a, "relay.topup.10").await;
    let topup = paid["paymentIntentId"].as_str().unwrap().to_string();
    let first = paid["events"][0].as_str().unwrap().to_string();
    s.resend(&first).await;
    let top = || async { s.h.entitlements(&a).await["relay"]["topupBytes"].as_u64() };
    assert_eq!(top().await, Some(10_000_000_000));
    // A dispute won re-reads the payment: no second credit.
    s.change(&topup, "dispute").await;
    assert_eq!(top().await, Some(0));
    s.change(&topup, "dispute_won").await;
    assert_eq!(top().await, Some(0), "a top-up taken back stays taken");
    s.buy(&a, "relay.topup.10").await;
    assert_eq!(top().await, Some(10_000_000_000));
}

#[tokio::test]
async fn events_are_handled_once_and_out_of_order() {
    let s = shop();
    let a = s.h.member();
    let paid = s.buy(&a, "relay.extra.50").await;
    let sub = paid["subscriptionId"].as_str().unwrap().to_string();
    assert_eq!(
        s.h.entitlements(&a).await["relay"]["extraBytes"],
        50_000_000_000u64
    );
    let now = s.h.now();
    // Stripe renews, then the buyer cancels; the events come the other way.
    let renewed = s.fake.change(&sub, "renew", now).unwrap();
    let ended = s.fake.change(&sub, "expire", now).unwrap();
    s.deliver(&ended[0]).await;
    for e in &renewed {
        s.deliver(e).await;
    }
    let e = s.h.entitlements(&a).await;
    assert_eq!(
        e["relay"]["extraBytes"], 0,
        "the late renewal re-read Stripe: {e}"
    );

    // A second account: an event handled once is not re-read again.
    let b = s.h.member();
    let paid = s.buy(&b, "plus.yearly").await;
    let sub = paid["subscriptionId"].as_str().unwrap().to_string();
    let renewed = s.fake.change(&sub, "renew", now).unwrap();
    let id = s.deliver(&renewed[1]).await;
    assert_eq!(s.state(&b).await, st("active", true));
    let ended = s.fake.change(&sub, "expire", now).unwrap();
    s.resend(&id).await;
    assert_eq!(s.state(&b).await, st("active", true), "already handled");
    // Stripe's own event for the change applies it.
    s.deliver(&ended[0]).await;
    assert_eq!(s.state(&b).await, st("expired", false));
}

#[tokio::test]
async fn the_webhook_checks_its_signature() {
    let s = shop();
    let body = br#"{"id":"evt_1","type":"customer.subscription.updated","data":{"object":{"id":"sub_unknown","object":"subscription"}}}"#;
    let now = s.h.now();
    // Good: an object this Stripe doesn't know is acknowledged.
    let good = stripe::sign(body, FAKE_STRIPE_SECRET, now);
    assert_eq!(s.webhook(body, Some(&good)).await.0, StatusCode::OK);
    // Bad: another secret, an old one, none.
    let other = stripe::sign(body, "whsec_other", now);
    let (code, v) = s.webhook(body, Some(&other)).await;
    assert_eq!(
        (code, v["error"]["code"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("bad_signature"))
    );
    let old = stripe::sign(body, FAKE_STRIPE_SECRET, now - 301);
    assert_eq!(
        s.webhook(body, Some(&old)).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(s.webhook(body, None).await.0, StatusCode::UNAUTHORIZED);
    // Events about nothing we sell are acknowledged.
    let other_kind = br#"{"id":"evt_2","type":"customer.created","data":{"object":{"id":"cus_1","object":"customer"}}}"#;
    let sig = stripe::sign(other_kind, FAKE_STRIPE_SECRET, now);
    assert_eq!(s.webhook(other_kind, Some(&sig)).await.0, StatusCode::OK);
}

#[tokio::test]
async fn unconfigured_guests_and_unknown_products() {
    // No Stripe here: checkout and the portal 502, the webhook 401, and
    // the local routes don't exist.
    let h = Harness::memory();
    let a = h.member();
    let (code, v) = h
        .as_user(
            &a,
            Method::POST,
            "/v1/purchases/stripe/checkout",
            Some(json!({ "productId": "plus.monthly" })),
        )
        .await;
    assert_eq!(
        (code, v["error"]["code"].as_str()),
        (StatusCode::BAD_GATEWAY, Some("provider_error"))
    );
    let (code, _) = h
        .as_user(&a, Method::POST, "/v1/purchases/stripe/portal", None)
        .await;
    assert_eq!(code, StatusCode::BAD_GATEWAY);
    let (code, _) = h
        .call(
            Method::POST,
            "/v1/store/stripe/notifications",
            None,
            Some(json!({})),
        )
        .await;
    assert_eq!(code, StatusCode::UNAUTHORIZED);
    let (code, _) = h
        .call(
            Method::POST,
            "/_local/stripe/pay",
            None,
            Some(json!({ "sessionId": "cs_1" })),
        )
        .await;
    assert_eq!(code, StatusCode::NOT_FOUND);

    let s = shop();
    let a = s.h.member();
    // The portal before any Stripe purchase.
    let (code, _) =
        s.h.as_user(&a, Method::POST, "/v1/purchases/stripe/portal", None)
            .await;
    assert_eq!(code, StatusCode::NOT_FOUND);
    // Recording tiers and unknown ids aren't sold here.
    assert_eq!(
        s.checkout(&a, "recording.tier.129").await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(s.checkout(&a, "plus").await.0, StatusCode::BAD_REQUEST);
    // Guests can't buy; nor can anyone signed out.
    let guest =
        s.h.token(&uuid::Uuid::now_v7().to_string(), UserKind::Guest);
    let (code, _) =
        s.h.call(
            Method::POST,
            "/v1/purchases/stripe/checkout",
            Some(&guest),
            Some(json!({ "productId": "plus.monthly" })),
        )
        .await;
    assert_eq!(code, StatusCode::FORBIDDEN);
    let (code, _) =
        s.h.call(
            Method::POST,
            "/v1/purchases/stripe/checkout",
            None,
            Some(json!({ "productId": "plus.monthly" })),
        )
        .await;
    assert_eq!(code, StatusCode::UNAUTHORIZED);
    // The customer is made once per account, and `stripeCustomer` turns on
    // even before a plan is paid.
    let (_, before) =
        s.h.as_user(&a, Method::GET, "/v1/me/entitlements", None)
            .await;
    assert_eq!(
        (
            before["stripeCustomer"].as_bool(),
            before["trialEligible"].as_bool()
        ),
        (Some(false), Some(true))
    );
    s.checkout(&a, "relay.topup.10").await;
    let c1 = s.h.commerce.store.stripe_customer(&a).await.unwrap();
    s.checkout(&a, "relay.topup.10").await;
    assert_eq!(s.h.commerce.store.stripe_customer(&a).await.unwrap(), c1);
    assert!(c1.unwrap().starts_with("cus_"));
    let (_, after) =
        s.h.as_user(&a, Method::GET, "/v1/me/entitlements", None)
            .await;
    assert_eq!(
        (
            after["stripeCustomer"].as_bool(),
            after["trialEligible"].as_bool()
        ),
        (Some(true), Some(true)),
        "top-up checkout sets stripeCustomer without spending trialEligible"
    );

    // Public Stripe prices route: 502 without Stripe, 200 with all 16 products (8 and the 8 cloud bundles).
    let (code, _) = h
        .call(Method::GET, "/v1/plans/stripe/prices", None, None)
        .await;
    assert_eq!(code, StatusCode::BAD_GATEWAY);
    let (code, prices) =
        s.h.call(Method::GET, "/v1/plans/stripe/prices", None, None)
            .await;
    assert_eq!(code, StatusCode::OK, "{prices}");
    assert_eq!(prices["currency"], "USD");
    assert_eq!(prices["prices"]["plus.monthly"], 249);
    assert_eq!(prices["prices"]["plus.lifetime.founder"], 5999);
    assert_eq!(prices["prices"]["cloud.unlimited.30.monthly"], 499);
    assert_eq!(prices["prices"]["cloud.ai.yearly"], 14999);
    assert_eq!(prices["prices"]["cloud.ai.max.monthly"], 2499);
    assert_eq!(prices["prices"].as_object().unwrap().len(), 16);
}
