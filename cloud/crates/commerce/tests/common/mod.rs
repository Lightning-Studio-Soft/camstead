//! A commerce app over a store (memory, or DynamoDB Local), a fake clock,
//! a test certificate chain for StoreKit-style signed data, and helpers to
//! call it as a signed-in member.

#![allow(dead_code)]

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use bytes::Bytes;
use camstead_commerce::testing::{TestCa, ms};
use camstead_commerce::{
    Accounts, AppleApi, Commerce, CommerceConfig, CommerceState, CommerceStore, MemoryCommerce,
    PlayApi, PushAuth, StripeState,
};
use camstead_domain::auth::UserKind;
use camstead_platform::App;
use camstead_platform::clock::{Clock, FakeClock};
use camstead_platform::error::ApiError;
use camstead_platform::jwt::KeySet;
use camstead_platform::rate_limit::RateLimiter;
use http::{Method, StatusCode};
use serde_json::{Value, json};

pub const BUNDLE: &str = "com.mycamstead.app";
pub const APP_APPLE_ID: i64 = 1234;
pub const START: &str = "2026-10-12T12:00:00Z";
pub const DAY: i64 = 86_400;

/// Accounts that exist in this environment (others are another env's).
#[derive(Default)]
pub struct KnownAccounts(pub Mutex<HashSet<String>>);

#[async_trait]
impl Accounts for KnownAccounts {
    async fn exists(&self, account_id: &str) -> Result<bool, ApiError> {
        Ok(self.0.lock().unwrap().contains(account_id))
    }
}

pub struct Harness {
    pub app: App,
    pub clock: Arc<FakeClock>,
    pub keys: Arc<KeySet>,
    pub ca: TestCa,
    pub commerce: Arc<Commerce>,
    pub accounts: Arc<KnownAccounts>,
}

pub struct Options {
    pub store: Arc<dyn CommerceStore>,
    pub apple_api: Option<Arc<dyn AppleApi>>,
    pub play: Option<Arc<dyn PlayApi>>,
    pub push_auth: Option<PushAuth>,
    pub stripe: StripeState,
    pub fake_store: bool,
    pub launch_at: Option<i64>,
    /// Production: sandbox purchases are capped.
    pub prod: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            store: Arc::new(MemoryCommerce::new()),
            apple_api: None,
            play: None,
            push_auth: None,
            stripe: StripeState::default(),
            fake_store: false,
            launch_at: None,
            prod: false,
        }
    }
}

impl Harness {
    pub fn new(o: Options) -> Self {
        let clock = Arc::new(FakeClock::at_rfc3339(START));
        let keys = Arc::new(KeySet::generate_dev().unwrap());
        let ca = TestCa::new(true);
        let accounts = Arc::new(KnownAccounts::default());
        let mut commerce = Commerce::new(o.store, accounts.clone(), clock.clone());
        commerce.launch_at = o.launch_at;
        commerce.prod = o.prod;
        let commerce = Arc::new(commerce);
        let state = Arc::new(CommerceState {
            commerce: commerce.clone(),
            keys: keys.clone(),
            config: CommerceConfig {
                fake_store: o.fake_store,
                app_apple_id: Some(APP_APPLE_ID),
                ..CommerceConfig::default()
            },
            apple: ca.verifier(BUNDLE, Some(APP_APPLE_ID)),
            apple_api: o.apple_api,
            play: o.play,
            push_auth: o.push_auth,
            stripe: o.stripe,
            rate: RateLimiter::memory(),
        });
        Self {
            app: App::new().mount(camstead_commerce::router(state).into_service()),
            clock,
            keys,
            ca,
            commerce,
            accounts,
        }
    }

    pub fn memory() -> Self {
        Self::new(Options::default())
    }

    pub fn now(&self) -> i64 {
        self.clock.now_secs()
    }

    /// A member account that exists here.
    pub fn member(&self) -> String {
        let id = uuid::Uuid::now_v7().to_string();
        self.accounts.0.lock().unwrap().insert(id.clone());
        id
    }

    pub fn token(&self, user: &str, kind: UserKind) -> String {
        camstead_platform::auth::mint_access(&self.keys, self.clock.as_ref(), user, "s1", kind)
            .unwrap()
            .0
    }

    pub async fn call(
        &self,
        m: Method,
        uri: &str,
        bearer: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut b = http::Request::builder().method(m).uri(uri);
        if let Some(t) = bearer {
            b = b.header("authorization", format!("Bearer {t}"));
        }
        let bytes = body.map(|v| Bytes::from(v.to_string())).unwrap_or_default();
        let resp = self.app.handle(b.body(bytes).unwrap()).await;
        let status = resp.status();
        let raw = resp.into_body().collect().await.unwrap();
        (status, serde_json::from_slice(&raw).unwrap_or(Value::Null))
    }

    /// As a signed-in member.
    pub async fn as_user(
        &self,
        user: &str,
        m: Method,
        uri: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let t = self.token(user, UserKind::Member);
        self.call(m, uri, Some(&t), body).await
    }

    pub async fn entitlements(&self, user: &str) -> Value {
        let (s, v) = self
            .as_user(user, Method::GET, "/v1/me/entitlements", None)
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    }

    pub async fn buy_apple(&self, user: &str, jws: &str, restore: bool) -> (StatusCode, Value) {
        self.as_user(
            user,
            Method::POST,
            "/v1/purchases/apple",
            Some(json!({ "signedTransaction": jws, "restore": restore })),
        )
        .await
    }

    /// Posts an App Store notification signed by the test chain.
    pub async fn notify_apple(&self, payload: Value) -> (StatusCode, Value) {
        let signed = self.ca.sign(&payload);
        self.call(
            Method::POST,
            "/v1/store/apple/notifications",
            None,
            Some(json!({ "signedPayload": signed })),
        )
        .await
    }
}

/// A StoreKit transaction (sandbox, our bundle) at `now`.
pub fn tx(
    product: &str,
    transaction_id: &str,
    original_id: &str,
    account: Option<&str>,
    purchased: i64,
    expires: Option<i64>,
    signed: i64,
) -> Value {
    let kind = match product {
        "plus.monthly" | "plus.yearly" | "relay.extra.25" | "relay.extra.50"
        | "relay.extra.100" => "Auto-Renewable Subscription",
        "relay.topup.10" => "Consumable",
        _ => "Non-Consumable",
    };
    let mut v = json!({
        "transactionId": transaction_id,
        "originalTransactionId": original_id,
        "bundleId": BUNDLE,
        "productId": product,
        "purchaseDate": ms(purchased),
        "originalPurchaseDate": ms(purchased),
        "quantity": 1,
        "type": kind,
        "inAppOwnershipType": "PURCHASED",
        "signedDate": ms(signed),
        "environment": "Sandbox",
        "transactionReason": "PURCHASE",
        "storefront": "USA",
        "price": 1990,
        "currency": "USD",
    });
    if let Some(e) = expires {
        v["expiresDate"] = json!(ms(e));
    }
    if let Some(a) = account {
        v["appAccountToken"] = json!(a);
    }
    v
}

/// Renewal info for a subscription.
pub fn renewal(original_id: &str, product: &str, auto_renew: bool, signed: i64) -> Value {
    json!({
        "originalTransactionId": original_id,
        "productId": product,
        "autoRenewProductId": product,
        "autoRenewStatus": if auto_renew { 1 } else { 0 },
        "isInBillingRetryPeriod": false,
        "signedDate": ms(signed),
        "environment": "Sandbox",
        "recentSubscriptionStartDate": ms(signed),
    })
}

/// A notification body around signed transaction and renewal info.
pub fn notification(
    ca: &TestCa,
    kind: &str,
    subtype: Option<&str>,
    tx: &Value,
    renewal: Option<&Value>,
    signed: i64,
) -> Value {
    let mut data = json!({
        "appAppleId": APP_APPLE_ID,
        "bundleId": BUNDLE,
        "bundleVersion": "1",
        "environment": "Sandbox",
        "signedTransactionInfo": ca.sign(tx),
    });
    if let Some(r) = renewal {
        data["signedRenewalInfo"] = json!(ca.sign(r));
    }
    let mut n = json!({
        "notificationType": kind,
        "notificationUUID": uuid::Uuid::now_v7().to_string(),
        "data": data,
        "version": "2.0",
        "signedDate": ms(signed),
    });
    if let Some(s) = subtype {
        n["subtype"] = json!(s);
    }
    n
}
