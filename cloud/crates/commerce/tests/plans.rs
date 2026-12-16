//! The Founder offer, the local fake store, and purchases in account
//! export, deletion and App Review (contracts/purchases.md).

mod common;

use std::sync::Arc;

use base64::Engine as _;
use camstead_commerce::catalog::FOUNDER_LIMIT;
use camstead_commerce::{CommerceHooks, CommerceStore, DdbCommerce, MemoryCommerce};
use camstead_domain::auth::{ExportResponse, User, UserKind};
use camstead_platform::hooks::AccountHooks;
use common::*;
use http::{Method, StatusCode};
use serde_json::{Value, json};

fn fake(v: Value) -> String {
    format!(
        "fake:{}",
        base64::engine::general_purpose::STANDARD.encode(v.to_string())
    )
}

async fn offer(h: &Harness) -> Value {
    let (s, v) = h.call(Method::GET, "/v1/plans/offer", None, None).await;
    assert_eq!(s, StatusCode::OK);
    v
}

#[tokio::test]
async fn the_founder_price_lasts_1000_sales() {
    let store = Arc::new(MemoryCommerce::new());
    let h = Harness::new(Options {
        store: store.clone(),
        ..Options::default()
    });
    // Before any sale and without a launch date: open, no end date yet.
    let v = offer(&h).await;
    assert_eq!(
        v,
        serde_json::from_str::<Value>(include_str!(
            "../../../../contracts/fixtures/plans/offer_founder_unstarted.json"
        ))
        .unwrap()
    );
    // The first sale opens the 90 days.
    let a = h.member();
    let now = h.now();
    let first = h.ca.sign(&tx(
        "plus.lifetime.founder",
        "f0",
        "f0",
        Some(&a),
        now,
        None,
        now,
    ));
    assert_eq!(h.buy_apple(&a, &first, false).await.0, StatusCode::OK);
    // The same purchase again counts once.
    assert_eq!(h.buy_apple(&a, &first, false).await.0, StatusCode::OK);
    let v = offer(&h).await;
    assert_eq!(v["founder"]["left"], FOUNDER_LIMIT - 1);
    let ends = chrono::DateTime::from_timestamp(now + 90 * DAY, 0).unwrap();
    assert_eq!(
        v["founder"]["endsAt"],
        ends.format("%Y-%m-%dT%H:%M:%S.000Z").to_string()
    );
    // Up to 999 sold: one left.
    for _ in 1..FOUNDER_LIMIT - 1 {
        store.count_founder(now).await.unwrap();
    }
    assert_eq!(offer(&h).await["founder"]["left"], 1);
    // The 1,000th closes it.
    let b = h.member();
    let last = h.ca.sign(&tx(
        "plus.lifetime.founder",
        "f1",
        "f1",
        Some(&b),
        now,
        None,
        now,
    ));
    assert_eq!(h.buy_apple(&b, &last, false).await.0, StatusCode::OK);
    let closed = offer(&h).await;
    assert_eq!(
        closed,
        serde_json::from_str::<Value>(include_str!(
            "../../../../contracts/fixtures/plans/offer_closed.json"
        ))
        .unwrap()
    );
    // A Founder purchase after that (an old screen) still gets Lifetime Plus.
    let c = h.member();
    let late = h.ca.sign(&tx(
        "plus.lifetime.founder",
        "f2",
        "f2",
        Some(&c),
        now,
        None,
        now,
    ));
    let (s, v) = h.buy_apple(&c, &late, false).await;
    assert_eq!(
        (s, v["entitlements"]["plan"].as_str()),
        (StatusCode::OK, Some("lifetime"))
    );
}

#[tokio::test]
async fn the_founder_price_lasts_90_days_from_launch() {
    let h0 = Harness::memory();
    let launch = h0.now() - 10 * DAY;
    let h = Harness::new(Options {
        launch_at: Some(launch),
        ..Options::default()
    });
    let v = offer(&h).await;
    assert_eq!(v["lifetimeProductId"], "plus.lifetime.founder");
    let ends = chrono::DateTime::from_timestamp(launch + 90 * DAY, 0).unwrap();
    assert_eq!(
        v["founder"]["endsAt"],
        ends.format("%Y-%m-%dT%H:%M:%S.000Z").to_string()
    );
    h.clock
        .advance(chrono::Duration::days(80) - chrono::Duration::seconds(1));
    assert!(offer(&h).await["founder"].is_object());
    h.clock.advance(chrono::Duration::seconds(1));
    assert_eq!(offer(&h).await["lifetimeProductId"], "plus.lifetime");
}

#[tokio::test]
async fn cloud_bundles_upgrade_plus_downgrade_and_expire() {
    let h = Harness::new(Options {
        fake_store: true,
        ..Options::default()
    });
    let a = h.member();
    let buy = |product: &str, txn: &str, expires: &str| {
        fake(
            json!({"productId": product, "transactionId": txn, "originalTransactionId": "fb1",
            "appAccountToken": a, "expiresDate": expires}),
        )
    };
    // Plus first.
    let (s, v) = h
        .buy_apple(
            &a,
            &buy("plus.monthly", "fb1", "2099-01-01T00:00:00Z"),
            false,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["entitlements"]["cloud"], Value::Null);
    // Upgrade in the same App Store group: the same original transaction.
    let (s, v) = h
        .buy_apple(
            &a,
            &buy("cloud.unlimited.30.monthly", "fb2", "2098-02-01T00:00:00Z"),
            false,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let e = &v["entitlements"];
    assert_eq!(
        (e["plan"].as_str(), e["productId"].as_str()),
        (Some("plus"), Some("cloud.unlimited.30.monthly"))
    );
    assert_eq!(e["cloud"]["tier"], "unlimited30");
    assert_eq!(e["cloud"]["capBytes"], 250_000_000_000u64);
    assert_eq!(
        e["expiresAt"], "2098-02-01T00:00:00.000Z",
        "the new period, not Plus's"
    );
    assert_eq!(e["features"]["hubBackup"], true, "Plus's benefits");
    assert_eq!(e["features"].get("ai"), None);
    // Up to Cloud AI: the ai entitlement.
    let (_, v) = h
        .buy_apple(
            &a,
            &buy("cloud.ai.monthly", "fb3", "2098-03-01T00:00:00Z"),
            false,
        )
        .await;
    let e = &v["entitlements"];
    assert_eq!(
        (e["cloud"]["tier"].as_str(), e["features"]["ai"].as_bool()),
        (Some("ai"), Some(true))
    );
    assert_eq!(e["features"]["aiEventsPerDay"], 500);
    assert_eq!(e["cloud"]["retentionDays"], 180);
    // Down to Unlimited 180 at the renewal (a newer transaction).
    let (_, v) = h
        .buy_apple(
            &a,
            &buy("cloud.unlimited.180.monthly", "fb4", "2098-04-01T00:00:00Z"),
            false,
        )
        .await;
    let e = &v["entitlements"];
    assert_eq!(
        (e["cloud"]["tier"].as_str(), e["features"].get("ai")),
        (Some("unlimited180"), None)
    );
    // Expired: free, no cloud.
    let (s, _) = h
        .call(
            Method::POST,
            "/_local/store/notify",
            None,
            Some(json!({"store": "apple", "originalTransactionId": "fb1", "event": "expire"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let e = h.entitlements(&a).await;
    assert_eq!(
        (e["state"].as_str(), e.get("cloud")),
        (Some("expired"), None)
    );
    assert_eq!(e["features"]["hubBackup"], false);
    // On Play: its own subscription, base plan yearly.
    let b = h.member();
    let (s, v) = h
        .as_user(&b, Method::POST, "/v1/purchases/google", Some(json!({"productId": "cloud.unlimited.180.yearly",
            "purchaseToken": fake(json!({"obfuscatedAccountId": b, "expiryTime": "2099-01-01T00:00:00Z"}))})))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["entitlements"]["cloud"]["tier"], "unlimited180");
    assert_eq!(v["productId"], "cloud.unlimited.180.yearly");
}

#[tokio::test]
async fn the_fake_store_plays_purchases_and_notifications() {
    let h = Harness::new(Options {
        fake_store: true,
        ..Options::default()
    });
    let a = h.member();
    let (s, v) = h
        .buy_apple(&a, &fake(json!({"productId": "plus.monthly", "transactionId": "ft1", "appAccountToken": a, "trial": true})), false)
        .await;
    assert_eq!(
        (s, v["entitlements"]["state"].as_str()),
        (StatusCode::OK, Some("trial")),
        "{v}"
    );
    let (s, v) = h
        .as_user(&a, Method::POST, "/v1/purchases/google", Some(json!({"productId": "relay.topup.10", "purchaseToken": fake(json!({"obfuscatedAccountId": a}))})))
        .await;
    assert_eq!(
        (s, v["entitlements"]["relay"]["topupBytes"].as_u64()),
        (StatusCode::OK, Some(10_000_000_000))
    );
    let notify =
        |event: &str| json!({"store": "apple", "originalTransactionId": "ft1", "event": event});
    for (event, state) in [
        ("grace", "grace"),
        ("hold", "hold"),
        ("renew", "active"),
        ("refund", "refunded"),
        ("restore", "active"),
        ("expire", "expired"),
    ] {
        let (s, _) = h
            .call(
                Method::POST,
                "/_local/store/notify",
                None,
                Some(notify(event)),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{event}");
        assert_eq!(h.entitlements(&a).await["state"], state, "{event}");
    }
    let (s, _) = h
        .call(
            Method::POST,
            "/_local/store/notify",
            None,
            Some(notify("nope")),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    // Off without the fake store.
    let off = Harness::memory();
    let (s, _) = off
        .call(
            Method::POST,
            "/_local/store/notify",
            None,
            Some(notify("renew")),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn entitlements_need_a_session_and_start_free() {
    let h = Harness::memory();
    let (s, _) = h.call(Method::GET, "/v1/me/entitlements", None, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let a = h.member();
    assert_eq!(
        h.entitlements(&a).await,
        serde_json::from_str::<Value>(include_str!(
            "../../../../contracts/fixtures/plans/entitlements_free.json"
        ))
        .unwrap()
    );
    // A guest reads (free) entitlements too.
    let g = h.token(&a, UserKind::Guest);
    assert_eq!(
        h.call(Method::GET, "/v1/me/entitlements", Some(&g), None)
            .await
            .0,
        StatusCode::OK
    );
}

async fn hooks_scenario(h: Harness) {
    let hooks = CommerceHooks(h.commerce.clone());
    let a = h.member();
    let now = h.now();
    let life =
        h.ca.sign(&tx("plus.lifetime", "l1", "l1", Some(&a), now, None, now));
    assert_eq!(h.buy_apple(&a, &life, false).await.0, StatusCode::OK);
    // Export.
    let mut out = ExportResponse {
        user: User {
            id: a.clone(),
            kind: UserKind::Member,
            email: None,
            display_name: None,
            providers: vec![],
            created_at: chrono::Utc::now(),
            terms: None,
        },
        sessions: vec![],
        sections: serde_json::Map::new(),
    };
    hooks.export(&a, &mut out).await.unwrap();
    assert_eq!(
        out.sections["purchases"]["entitlements"]["plan"],
        "lifetime"
    );
    assert_eq!(
        out.sections["purchases"]["purchases"][0]["productId"],
        "plus.lifetime"
    );
    // Deleted: everything goes, and the purchase can be restored elsewhere.
    hooks.purge(&a).await.unwrap();
    assert_eq!(h.entitlements(&a).await["plan"], "free");
    let b = h.member();
    let (s, v) = h.buy_apple(&b, &life, true).await;
    assert_eq!(
        (s, v["entitlements"]["plan"].as_str()),
        (StatusCode::OK, Some("lifetime"))
    );
    // The App Review account: Plus for 30 days from each sign-in.
    let r = h.member();
    hooks.review_account(&r).await.unwrap();
    let e = h.entitlements(&r).await;
    assert_eq!(
        (
            e["plan"].as_str(),
            e["store"].as_str(),
            e["renews"].as_bool()
        ),
        (Some("plus"), None, Some(false))
    );
    h.clock.advance(chrono::Duration::days(31));
    assert_eq!(h.entitlements(&r).await["state"], "expired");
    hooks.review_account(&r).await.unwrap();
    assert_eq!(h.entitlements(&r).await["state"], "active");
}

#[tokio::test]
async fn export_purge_and_the_review_account() {
    hooks_scenario(Harness::memory()).await;
}

#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn purchases_on_dynamodb() {
    let (client, tables) = camstead_aws::ddb::testing::isolated_tables().await;
    let store: Arc<dyn CommerceStore> =
        Arc::new(DdbCommerce::new(client.clone(), tables.commerce.clone()));
    hooks_scenario(Harness::new(Options {
        store: store.clone(),
        ..Options::default()
    }))
    .await;
    // Restore moves, top-ups count once, on DynamoDB too.
    let h = Harness::new(Options {
        store,
        ..Options::default()
    });
    let (a, b) = (h.member(), h.member());
    let now = h.now();
    let sub = h.ca.sign(&tx(
        "plus.yearly",
        "y1",
        "y1",
        Some(&a),
        now,
        Some(now + 365 * DAY),
        now,
    ));
    assert_eq!(h.buy_apple(&a, &sub, false).await.0, StatusCode::OK);
    assert_eq!(h.buy_apple(&b, &sub, false).await.0, StatusCode::FORBIDDEN);
    assert_eq!(h.buy_apple(&b, &sub, true).await.0, StatusCode::OK);
    assert_eq!(h.entitlements(&a).await["plan"], "free");
    let top =
        h.ca.sign(&tx("relay.topup.10", "c9", "c9", Some(&b), now, None, now));
    for _ in 0..3 {
        assert_eq!(h.buy_apple(&b, &top, false).await.0, StatusCode::OK);
    }
    assert_eq!(
        h.entitlements(&b).await["relay"]["topupBytes"],
        10_000_000_000u64
    );
    camstead_aws::ddb::drop_tables(&client, &tables).await;
}

/// Deleting the account and restoring a top-up into another one gives back
/// what was left of it, however many times.
#[tokio::test]
async fn a_restored_top_up_is_worth_what_was_left_of_it() {
    const GB: u64 = 1_000_000_000;
    let h = Harness::memory();
    let now = h.now();
    let mut left = 10 * GB;
    let mut first = None;
    for use_now in [8 * GB, GB, GB] {
        let account = h.member();
        let buyer = first.get_or_insert_with(|| account.clone()).clone();
        let top = h.ca.sign(&tx(
            "relay.topup.10",
            "c1",
            "c1",
            Some(&buyer),
            now,
            None,
            now,
        ));
        assert_eq!(h.buy_apple(&account, &top, true).await.0, StatusCode::OK);
        assert_eq!(h.entitlements(&account).await["relay"]["topupBytes"], left);
        let store = &h.commerce.store;
        assert!(
            store
                .charge(&account, "2026-10", "h1", 0, use_now, now)
                .await
                .unwrap()
        );
        left -= use_now;
        store.purge(&account, now).await.unwrap();
    }
    let last = h.member();
    let top = h.ca.sign(&tx(
        "relay.topup.10",
        "c1",
        "c1",
        first.as_deref(),
        now,
        None,
        now,
    ));
    assert_eq!(h.buy_apple(&last, &top, true).await.0, StatusCode::OK);
    assert_eq!(h.entitlements(&last).await["relay"]["topupBytes"], 0);
}

/// In production a sandbox purchase works, with small caps; the same
/// purchase from the App Store gives everything.
#[tokio::test]
async fn sandbox_purchases_work_in_production_with_small_caps() {
    let h = Harness::new(Options {
        prod: true,
        ..Options::default()
    });
    let now = h.now();
    for (env, relay, cap, ai) in [
        ("Sandbox", 2_000_000_000u64, 5_000_000_000u64, 20),
        ("Production", 20_000_000_000, 600_000_000_000, 500),
    ] {
        let a = h.member();
        let mut t = tx(
            "cloud.ai.monthly",
            env,
            env,
            Some(&a),
            now,
            Some(now + 30 * DAY),
            now,
        );
        t["environment"] = json!(env);
        assert_eq!(
            h.buy_apple(&a, &h.ca.sign(&t), false).await.0,
            StatusCode::OK
        );
        let e = h.entitlements(&a).await;
        assert_eq!(e["plan"], "plus", "{env}");
        assert_eq!(e["relay"]["monthlyBytes"], relay, "{env}");
        assert_eq!(e["cloud"]["capBytes"], cap, "{env}");
        assert_eq!(e["features"]["aiEventsPerDay"], ai, "{env}");
    }

    // Sandbox top-ups: a little each, none while there's that much left.
    let a = h.member();
    for (n, balance) in [(1, 1_000_000_000u64), (2, 1_000_000_000)] {
        let id = format!("top-{n}");
        let top =
            h.ca.sign(&tx("relay.topup.10", &id, &id, Some(&a), now, None, now));
        assert_eq!(h.buy_apple(&a, &top, false).await.0, StatusCode::OK);
        assert_eq!(h.entitlements(&a).await["relay"]["topupBytes"], balance);
    }
}
