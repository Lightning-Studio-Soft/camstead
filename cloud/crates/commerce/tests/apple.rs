//! The App Store side (contracts/purchases.md): Apple's own signed test
//! vectors, then StoreKit-style transactions and App Store Server
//! Notifications V2 signed by a test chain shaped like Apple's (leaf with
//! the receipt-signing OID, WWDR intermediate), through the real verifier.

mod common;

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use camstead_commerce::testing::TestCa;
use camstead_commerce::{AppleApi, AppleVerifier, apple};
use camstead_domain::auth::UserKind;
use camstead_platform::error::ApiError;
use common::*;
use http::{Method, StatusCode};
use serde_json::{Value, json};

fn vector(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/vectors/apple/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
    .trim()
    .to_string()
}

fn test_ca_der() -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/vectors/apple/testCA.der",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

/// Apple's vectors (from Apple's App Store Server Library test resources,
/// as shipped with app-store-server-library 6.0): signed by Apple's test
/// CA for bundle `com.example` in the sandbox.
#[test]
fn apples_own_vectors_verify_and_tampering_fails() {
    let v = AppleVerifier::new(vec![test_ca_der()], "com.example", None, false);
    let tx = v.transaction(&vector("transactionInfo")).unwrap();
    assert_eq!(tx.bundle_id.as_deref(), Some("com.example"));
    assert!(apple::is_sandbox(&tx));
    // It has no product, so it never becomes a purchase.
    assert!(apple::purchase_from(&tx, None, None, 0).is_err());
    assert!(v.renewal(&vector("renewalInfo")).is_ok());
    assert!(v.notification(&vector("testNotification")).is_ok());

    // Tampered: one character of the payload changed.
    let good = vector("transactionInfo");
    let mut parts: Vec<String> = good.split('.').map(str::to_string).collect();
    let mut payload: Vec<char> = parts[1].chars().collect();
    payload[10] = if payload[10] == 'A' { 'B' } else { 'A' };
    parts[1] = payload.into_iter().collect();
    assert!(v.transaction(&parts.join(".")).is_err());
    // Another app, no chain, another bundle id configured, another root.
    assert!(v.notification(&vector("wrongBundleId")).is_err());
    assert!(v.notification(&vector("missingX5CHeaderClaim")).is_err());
    let other_app = AppleVerifier::new(vec![test_ca_der()], "com.example.other", None, false);
    assert!(other_app.transaction(&good).is_err());
    let apples_roots = AppleVerifier::apple("com.example", None, false);
    assert!(
        apples_roots.transaction(&good).is_err(),
        "Apple's real roots don't trust the test CA"
    );
}

/// The bundled root is Apple's (Apple Root CA - G3's published SHA-256).
#[test]
fn the_bundled_root_is_apples_g3() {
    use aws_lc_rs::digest::{SHA256, digest};
    let hex: String = digest(&SHA256, apple::ROOT_G3)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(
        hex,
        "63343abfb89a6a03ebb57e9b3f5fa7be7c4f5c756f3017b3a8c488c3653e9179"
    );
}

#[tokio::test]
async fn a_good_transaction_grants_plus_with_its_free_month() {
    let h = Harness::memory();
    let a = h.member();
    let now = h.now();
    let mut t = tx(
        "plus.monthly",
        "t1",
        "o1",
        Some(&a),
        now,
        Some(now + 30 * DAY),
        now,
    );
    t["offerType"] = json!(1);
    t["offerDiscountType"] = json!("FREE_TRIAL");
    let (s, v) = h.buy_apple(&a, &h.ca.sign(&t), false).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["productId"], "plus.monthly");
    let e = &v["entitlements"];
    assert_eq!(
        (e["plan"].as_str(), e["state"].as_str()),
        (Some("plus"), Some("trial"))
    );
    assert_eq!(
        (e["store"].as_str(), e["renews"].as_bool()),
        (Some("apple"), Some(true))
    );
    assert_eq!(e["relay"]["monthlyBytes"], 20_000_000_000u64);
    assert_eq!(e["features"]["hubBackup"], true);
    assert_eq!(h.entitlements(&a).await, *e);
    // The same transaction again changes nothing.
    let (s, again) = h.buy_apple(&a, &h.ca.sign(&t), false).await;
    assert_eq!((s, &again), (StatusCode::OK, &v));
}

#[tokio::test]
async fn bad_signatures_other_apps_and_family_sharing_are_refused() {
    let h = Harness::memory();
    let a = h.member();
    let now = h.now();
    let t = tx(
        "plus.yearly",
        "t1",
        "o1",
        Some(&a),
        now,
        Some(now + 365 * DAY),
        now,
    );
    let good = h.ca.sign(&t);
    // Tampered payload.
    let mut parts: Vec<&str> = good.split('.').collect();
    let forged = h.ca.sign(&json!({"productId": "plus.lifetime"}));
    parts[1] = forged.split('.').nth(1).unwrap();
    let (s, v) = h.buy_apple(&a, &parts.join("."), false).await;
    assert_eq!(
        (s, v["error"]["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("bad_request"))
    );
    // Another bundle id.
    let mut other = t.clone();
    other["bundleId"] = json!("com.other.app");
    assert_eq!(
        h.buy_apple(&a, &h.ca.sign(&other), false).await.0,
        StatusCode::BAD_REQUEST
    );
    // Signed by a chain whose leaf isn't Apple's receipt signer.
    let rogue = TestCa::new(false);
    assert_eq!(
        h.buy_apple(&a, &rogue.sign(&t), false).await.0,
        StatusCode::BAD_REQUEST
    );
    // Another root entirely.
    assert_eq!(
        h.buy_apple(&a, &TestCa::new(true).sign(&t), false).await.0,
        StatusCode::BAD_REQUEST
    );
    // Family Sharing is off.
    let mut family = t.clone();
    family["inAppOwnershipType"] = json!("FAMILY_SHARED");
    assert_eq!(
        h.buy_apple(&a, &h.ca.sign(&family), false).await.0,
        StatusCode::BAD_REQUEST
    );
    // A product we don't sell.
    let mut unknown = t.clone();
    unknown["productId"] = json!("recording.tier.600"); // not a price point
    assert_eq!(
        h.buy_apple(&a, &h.ca.sign(&unknown), false).await.0,
        StatusCode::BAD_REQUEST
    );
    // `fake:` only with the fake store.
    assert_eq!(
        h.buy_apple(&a, "fake:e30", false).await.0,
        StatusCode::BAD_REQUEST
    );
    // Not signed in, or a guest.
    let (s, _) = h
        .call(
            Method::POST,
            "/v1/purchases/apple",
            None,
            Some(json!({"signedTransaction": good})),
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let guest = h.token(&a, UserKind::Guest);
    let (s, _) = h
        .call(
            Method::POST,
            "/v1/purchases/apple",
            Some(&guest),
            Some(json!({"signedTransaction": good})),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    // Nothing was granted along the way.
    assert_eq!(h.entitlements(&a).await["plan"], "free");
    // The good one works.
    assert_eq!(h.buy_apple(&a, &good, false).await.0, StatusCode::OK);
}

#[tokio::test]
async fn another_accounts_purchase_needs_a_restore_which_moves_it() {
    let h = Harness::memory();
    let (a, b) = (h.member(), h.member());
    let now = h.now();
    let lifetime =
        h.ca.sign(&tx("plus.lifetime", "t1", "t1", Some(&a), now, None, now));
    assert_eq!(h.buy_apple(&a, &lifetime, false).await.0, StatusCode::OK);
    // B can't take it by buying...
    let (s, v) = h.buy_apple(&b, &lifetime, false).await;
    assert_eq!(
        (s, v),
        (
            StatusCode::FORBIDDEN,
            serde_json::from_str::<Value>(include_str!(
                "../../../../contracts/fixtures/plans/error_other_account.json"
            ))
            .unwrap()
        )
    );
    // ...nor with a receipt that has no account (bound to A already).
    let bare =
        h.ca.sign(&tx("plus.lifetime", "t1", "t1", None, now, None, now));
    assert_eq!(h.buy_apple(&b, &bare, false).await.0, StatusCode::FORBIDDEN);
    // A purchase naming A, sent first by B, is refused too.
    let named = h.ca.sign(&tx(
        "relay.extra.25",
        "x1",
        "x1",
        Some(&a),
        now,
        Some(now + 30 * DAY),
        now,
    ));
    assert_eq!(
        h.buy_apple(&b, &named, false).await.0,
        StatusCode::FORBIDDEN
    );
    // Restore moves it: B has Lifetime Plus, A is back to free.
    let (s, v) = h.buy_apple(&b, &lifetime, true).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["entitlements"]["plan"], "lifetime");
    assert_eq!(h.entitlements(&a).await["plan"], "free");
    // And back again.
    assert_eq!(h.buy_apple(&a, &lifetime, true).await.0, StatusCode::OK);
    assert_eq!(h.entitlements(&b).await["plan"], "free");
    assert_eq!(h.entitlements(&a).await["plan"], "lifetime");
}

/// After a restore, renewals still name the first buyer: they belong to
/// whoever holds the purchase now.
#[tokio::test]
async fn renewals_of_a_restored_subscription_go_to_its_new_holder() {
    let h = Harness::memory();
    let (a, b) = (h.member(), h.member());
    let now = h.now();
    let first = h.ca.sign(&tx(
        "plus.yearly",
        "r1",
        "r0",
        Some(&a),
        now,
        Some(now + 365 * DAY),
        now,
    ));
    assert_eq!(h.buy_apple(&a, &first, false).await.0, StatusCode::OK);
    assert_eq!(h.buy_apple(&b, &first, true).await.0, StatusCode::OK);
    h.clock.advance(chrono::Duration::days(365));
    let now = h.now();
    let renewal = h.ca.sign(&tx(
        "plus.yearly",
        "r2",
        "r0",
        Some(&a),
        now,
        Some(now + 365 * DAY),
        now,
    ));
    let (s, v) = h.buy_apple(&b, &renewal, false).await;
    assert_eq!(
        (s, v["entitlements"]["state"].as_str()),
        (StatusCode::OK, Some("active")),
        "{v}"
    );
    // A still can't take it back without restoring.
    assert_eq!(
        h.buy_apple(&a, &renewal, false).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(h.entitlements(&a).await["plan"], "free");
}

#[tokio::test]
async fn top_ups_are_credited_once_and_never_move() {
    let h = Harness::memory();
    let (a, b) = (h.member(), h.member());
    let now = h.now();
    let t1 =
        h.ca.sign(&tx("relay.topup.10", "c1", "c1", Some(&a), now, None, now));
    let t2 =
        h.ca.sign(&tx("relay.topup.10", "c2", "c2", Some(&a), now, None, now));
    for t in [&t1, &t1, &t2] {
        assert_eq!(h.buy_apple(&a, t, false).await.0, StatusCode::OK);
    }
    assert_eq!(
        h.entitlements(&a).await["relay"]["topupBytes"],
        20_000_000_000u64
    );
    // A restore elsewhere doesn't move a top-up.
    let (s, v) = h.buy_apple(&b, &t1, true).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["entitlements"]["relay"]["topupBytes"], 0);
    assert_eq!(
        h.entitlements(&a).await["relay"]["topupBytes"],
        20_000_000_000u64
    );
}

/// Renew, fail → grace → hold, recover, cancel, upgrade and downgrade,
/// expire, refund and its reversal: each a signed notification.
#[tokio::test]
async fn notifications_walk_a_subscription_through_its_life() {
    let h = Harness::memory();
    let a = h.member();
    let t0 = h.now();
    let month = 30 * DAY;
    let sub = |product: &str, id: &str, expires: i64, signed: i64| {
        tx(product, id, "o1", Some(&a), t0, Some(expires), signed)
    };
    assert_eq!(
        h.buy_apple(
            &a,
            &h.ca.sign(&sub("plus.monthly", "t1", t0 + month, t0)),
            false
        )
        .await
        .0,
        StatusCode::OK
    );
    let state = |v: &Value| {
        (
            v["state"].as_str().unwrap().to_string(),
            v["renews"].as_bool().unwrap(),
        )
    };
    let notify =
        |kind: &'static str, subtype: Option<&'static str>, t: Value, r: Value, at: i64| {
            notification(&h.ca, kind, subtype, &t, Some(&r), at)
        };

    // Renewed.
    h.clock.advance(chrono::Duration::days(30));
    let now = h.now();
    let n = notify(
        "DID_RENEW",
        None,
        sub("plus.monthly", "t2", t0 + 2 * month, now),
        renewal("o1", "plus.monthly", true, now),
        now,
    );
    assert_eq!(h.notify_apple(n).await.0, StatusCode::OK);
    let e = h.entitlements(&a).await;
    assert_eq!(state(&e), ("active".into(), true));
    assert_eq!(
        e["expiresAt"],
        chrono::DateTime::from_timestamp(t0 + 2 * month, 0)
            .unwrap()
            .format("%Y-%m-%dT%H:%M:%S.000Z")
            .to_string()
    );

    // The next renewal fails: grace for 16 days, then billing retry (hold).
    h.clock
        .set(chrono::DateTime::from_timestamp(t0 + 2 * month + 60, 0).unwrap());
    let now = h.now();
    let mut r = renewal("o1", "plus.monthly", true, now);
    r["isInBillingRetryPeriod"] = json!(true);
    r["gracePeriodExpiresDate"] = json!((t0 + 2 * month + 16 * DAY) * 1000);
    let n = notify(
        "DID_FAIL_TO_RENEW",
        Some("GRACE_PERIOD"),
        sub("plus.monthly", "t2", t0 + 2 * month, now),
        r.clone(),
        now,
    );
    assert_eq!(h.notify_apple(n).await.0, StatusCode::OK);
    let e = h.entitlements(&a).await;
    assert_eq!(state(&e), ("grace".into(), true));
    assert_eq!(e["features"]["hubBackup"], true, "grace still works");
    h.clock.advance(chrono::Duration::days(17));
    let now = h.now();
    r["signedDate"] = json!(now * 1000);
    let n = notify(
        "GRACE_PERIOD_EXPIRED",
        None,
        sub("plus.monthly", "t2", t0 + 2 * month, now),
        r,
        now,
    );
    assert_eq!(h.notify_apple(n).await.0, StatusCode::OK);
    let e = h.entitlements(&a).await;
    assert_eq!(state(&e), ("hold".into(), true));
    assert_eq!(
        (
            e["features"]["hubBackup"].as_bool(),
            e["relay"]["monthlyBytes"].as_u64()
        ),
        (Some(false), Some(1_000_000_000))
    );

    // Billing recovers.
    let now = h.now();
    let n = notify(
        "DID_RENEW",
        Some("BILLING_RECOVERY"),
        sub("plus.monthly", "t3", now + month, now),
        renewal("o1", "plus.monthly", true, now),
        now,
    );
    assert_eq!(h.notify_apple(n).await.0, StatusCode::OK);
    assert_eq!(state(&h.entitlements(&a).await), ("active".into(), true));

    // Upgrade to yearly (same original transaction, now), then turn
    // auto-renew off.
    h.clock.advance(chrono::Duration::days(1));
    let now = h.now();
    let n = notify(
        "DID_CHANGE_RENEWAL_PREF",
        Some("UPGRADE"),
        sub("plus.yearly", "t4", now + 365 * DAY, now),
        renewal("o1", "plus.yearly", true, now),
        now,
    );
    assert_eq!(h.notify_apple(n).await.0, StatusCode::OK);
    let rows = h.commerce.store.rows(&a).await.unwrap();
    assert_eq!(rows[0].product_id, "plus.yearly");
    let n = notify(
        "DID_CHANGE_RENEWAL_STATUS",
        Some("AUTO_RENEW_DISABLED"),
        sub("plus.yearly", "t4", now + 365 * DAY, now + 1),
        renewal("o1", "plus.yearly", false, now + 1),
        now + 1,
    );
    assert_eq!(h.notify_apple(n).await.0, StatusCode::OK);
    assert_eq!(state(&h.entitlements(&a).await), ("active".into(), false));
    // A downgrade only changes the next renewal's product: still yearly.
    let n = notify(
        "DID_CHANGE_RENEWAL_PREF",
        Some("DOWNGRADE"),
        sub("plus.yearly", "t4", now + 365 * DAY, now + 2),
        renewal("o1", "plus.monthly", true, now + 2),
        now + 2,
    );
    assert_eq!(h.notify_apple(n).await.0, StatusCode::OK);
    assert_eq!(
        h.commerce.store.rows(&a).await.unwrap()[0].product_id,
        "plus.yearly"
    );

    // Refunded: back to free at once; reversed: back.
    let now = h.now() + 10;
    let mut refunded = sub("plus.yearly", "t4", now + 365 * DAY, now);
    refunded["revocationDate"] = json!(now * 1000);
    refunded["revocationReason"] = json!(0);
    let n = notification(&h.ca, "REFUND", None, &refunded, None, now);
    assert_eq!(h.notify_apple(n).await.0, StatusCode::OK);
    let e = h.entitlements(&a).await;
    assert_eq!(
        (
            e["plan"].as_str(),
            e["state"].as_str(),
            e["renews"].as_bool()
        ),
        (Some("plus"), Some("refunded"), Some(false))
    );
    assert_eq!(e["relay"]["monthlyBytes"], 1_000_000_000u64);
    // An old receipt can't undo it.
    let (s, v) = h
        .buy_apple(
            &a,
            &h.ca.sign(&sub("plus.monthly", "t1", t0 + month, t0)),
            false,
        )
        .await;
    assert_eq!(
        (s, v["entitlements"]["state"].as_str()),
        (StatusCode::OK, Some("refunded"))
    );
    let n = notification(
        &h.ca,
        "REFUND_REVERSED",
        None,
        &sub("plus.yearly", "t4", now + 365 * DAY, now + 5),
        None,
        now + 5,
    );
    assert_eq!(h.notify_apple(n).await.0, StatusCode::OK);
    assert_eq!(h.entitlements(&a).await["state"], "active");

    // Expired at the end.
    h.clock.advance(chrono::Duration::days(400));
    let now = h.now();
    let n = notify(
        "EXPIRED",
        Some("VOLUNTARY"),
        sub("plus.yearly", "t4", now - DAY, now),
        renewal("o1", "plus.yearly", false, now),
        now,
    );
    assert_eq!(h.notify_apple(n).await.0, StatusCode::OK);
    let e = h.entitlements(&a).await;
    assert_eq!(state(&e), ("expired".into(), false));
    assert_eq!(e["features"]["settingsSync"], false);
}

#[tokio::test]
async fn notifications_bind_only_accounts_that_are_here() {
    let h = Harness::memory();
    let a = h.member();
    let now = h.now();
    // A purchase the app never sent, naming an account here: bound.
    let t = tx(
        "plus.lifetime.founder",
        "f1",
        "f1",
        Some(&a),
        now,
        None,
        now,
    );
    let n = notification(&h.ca, "ONE_TIME_CHARGE", None, &t, None, now);
    assert_eq!(h.notify_apple(n).await.0, StatusCode::OK);
    assert_eq!(h.entitlements(&a).await["plan"], "lifetime");
    // Naming an account of another environment: ignored.
    let elsewhere = uuid::Uuid::now_v7().to_string();
    let t = tx(
        "plus.lifetime",
        "f2",
        "f2",
        Some(&elsewhere),
        now,
        None,
        now,
    );
    let n = notification(&h.ca, "ONE_TIME_CHARGE", None, &t, None, now);
    assert_eq!(h.notify_apple(n).await.0, StatusCode::OK);
    assert!(
        h.commerce
            .store
            .owner(camstead_commerce::rows::StoreName::Apple, "f2")
            .await
            .unwrap()
            .is_none()
    );
    // Tests, unknown products and other apps change nothing.
    let mut test = notification(&h.ca, "TEST", None, &t, None, now);
    test["data"]["signedTransactionInfo"] = Value::Null;
    assert_eq!(h.notify_apple(test).await.0, StatusCode::OK);
    let mut other = notification(&h.ca, "SUBSCRIBED", None, &t, None, now);
    other["data"]["bundleId"] = json!("com.other.app");
    assert_eq!(h.notify_apple(other).await.0, StatusCode::BAD_REQUEST);
    let unsigned = TestCa::new(true).sign(&notification(&h.ca, "SUBSCRIBED", None, &t, None, now));
    let (s, _) = h
        .call(
            Method::POST,
            "/v1/store/apple/notifications",
            None,
            Some(json!({"signedPayload": unsigned})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

/// The App Store Server API: a purchase sent by id, its live status, and
/// refunds found on restore.
#[derive(Default)]
struct FakeApi {
    transactions: Mutex<Vec<(String, String)>>,
    status: Mutex<Option<(String, Option<String>)>>,
    refunds: Mutex<Vec<String>>,
}

#[async_trait]
impl AppleApi for FakeApi {
    async fn transaction(&self, id: &str, sandbox: bool) -> Result<Option<String>, ApiError> {
        Ok(sandbox
            .then(|| {
                self.transactions
                    .lock()
                    .unwrap()
                    .iter()
                    .find(|(t, _)| t == id)
                    .map(|(_, j)| j.clone())
            })
            .flatten())
    }
    async fn subscription(
        &self,
        _id: &str,
        _original: &str,
        _sandbox: bool,
    ) -> Result<Option<(String, Option<String>)>, ApiError> {
        Ok(self.status.lock().unwrap().clone())
    }
    async fn refunds(&self, _id: &str, _sandbox: bool) -> Result<Vec<String>, ApiError> {
        Ok(self.refunds.lock().unwrap().clone())
    }
}

#[tokio::test]
async fn the_app_store_server_api_fills_in_status_and_refunds() {
    let api = Arc::new(FakeApi::default());
    let h = Harness::new(Options {
        apple_api: Some(api.clone()),
        ..Options::default()
    });
    let a = h.member();
    let now = h.now();
    // A transaction id only: looked up (production first, then sandbox).
    let life = tx("plus.lifetime", "200", "200", Some(&a), now, None, now);
    api.transactions
        .lock()
        .unwrap()
        .push(("200".into(), h.ca.sign(&life)));
    let (s, v) = h
        .as_user(
            &a,
            Method::POST,
            "/v1/purchases/apple",
            Some(json!({"transactionId": "200"})),
        )
        .await;
    assert_eq!(
        (s, v["entitlements"]["plan"].as_str()),
        (StatusCode::OK, Some("lifetime")),
        "{v}"
    );
    // Another user cannot take over that purchase with a bare transactionId +
    // `restore: true` (HIGH-01: requires a device JWS).
    let attacker = h.member();
    let (s, err) = h
        .as_user(
            &attacker,
            Method::POST,
            "/v1/purchases/apple",
            Some(json!({"transactionId": "200", "restore": true})),
        )
        .await;
    assert_eq!(
        (s, err["error"]["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("other_account")),
        "{err}"
    );
    // Nor can a bare transactionId claim an unbound purchase with no appAccountToken.
    let untagged = tx("plus.lifetime", "201", "201", None, now, None, now);
    api.transactions
        .lock()
        .unwrap()
        .push(("201".into(), h.ca.sign(&untagged)));
    let (s, _) = h
        .as_user(
            &attacker,
            Method::POST,
            "/v1/purchases/apple",
            Some(json!({"transactionId": "201", "restore": true})),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = h
        .as_user(
            &a,
            Method::POST,
            "/v1/purchases/apple",
            Some(json!({"transactionId": "999"})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    // A subscription sent as an old JWS: the API's status says it's in its
    // grace period now.
    let mut r = renewal("o9", "relay.extra.50", true, now);
    r["isInBillingRetryPeriod"] = json!(true);
    r["gracePeriodExpiresDate"] = json!((now + 10 * DAY) * 1000);
    *api.status.lock().unwrap() = Some((
        h.ca.sign(&tx(
            "relay.extra.50",
            "x2",
            "o9",
            Some(&a),
            now - 30 * DAY,
            Some(now - 60),
            now,
        )),
        Some(h.ca.sign(&r)),
    ));
    let old = h.ca.sign(&tx(
        "relay.extra.50",
        "x1",
        "o9",
        Some(&a),
        now - 30 * DAY,
        Some(now - 60),
        now - 30 * DAY,
    ));
    let (s, v) = h.buy_apple(&a, &old, false).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        v["entitlements"]["relay"]["extraBytes"], 50_000_000_000u64,
        "grace still gives it"
    );
    let rows = h.commerce.store.rows(&a).await.unwrap();
    assert!(
        rows.iter()
            .any(|r| r.original_id == "o9" && r.grace_until.is_some())
    );
    // Restore finds a refund the notifications missed.
    let mut refunded = life.clone();
    refunded["revocationDate"] = json!(now * 1000);
    api.refunds.lock().unwrap().push(h.ca.sign(&refunded));
    let (s, v) = h.buy_apple(&a, &h.ca.sign(&life), true).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (
            v["entitlements"]["plan"].as_str(),
            v["entitlements"]["state"].as_str()
        ),
        (Some("lifetime"), Some("refunded"))
    );
}
