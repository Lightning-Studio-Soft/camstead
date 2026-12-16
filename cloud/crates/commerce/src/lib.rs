//! Camstead cloud's purchases (`contracts/purchases.md`, ADR 0027): Plus,
//! Lifetime Plus, Extra relay and relay top-ups, bought in the App Store or
//! Google Play and checked on the server, with no third party in between.
//!
//! - [`catalog`]: the products and what each gives.
//! - [`rows`]: entitlement rows and the `Entitlements` they add up to.
//! - [`store`]: rows, purchase owners, top-ups, the Founder counter
//!   (DynamoDB `camstead-commerce-{env}`, or memory).
//! - [`purchases`]: [`Commerce`], which binds, moves and applies purchases.
//! - [`apple`], [`google`]: the stores' signed data, APIs and notifications.
//! - [`stripe`]: Stripe Checkout, the Customer Portal and Stripe's webhooks
//!   (ADR 0110).
//! - [`allowances`]: the paid relay allowance (`camstead_metering::Allowances`)
//!   and `camstead_plans::EntitlementSource`.
//! - [`hooks`]: export, purge and the App Review account.
//! - [`fakes`]: the local fake store and the fake Stripe.
//!
//! Routes ([`router`]): `GET /v1/me/entitlements`, `GET /v1/plans/offer`,
//! `POST /v1/purchases/apple`, `POST /v1/purchases/google`,
//! `POST /v1/store/apple/notifications`, `POST /v1/store/google/notifications`,
//! `POST /v1/purchases/stripe/checkout`, `POST /v1/purchases/stripe/portal`,
//! `POST /v1/store/stripe/notifications`, and `POST /_local/store/notify`
//! and `/_local/stripe/*` (fakes only). Hosted only: the
//! self-hosted helper never links this crate.

pub mod allowances;
pub mod apple;
pub mod catalog;
pub mod fakes;
pub mod google;
pub mod hooks;
pub mod purchases;
pub mod rows;
pub mod store;
pub mod stripe;
#[cfg(feature = "test-util")]
pub mod testing;

use std::sync::Arc;

use camstead_domain::auth::UserKind;
use camstead_domain::plans::{ApplePurchase, GooglePurchase, StripeCheckoutRequest, StripeUrl};
use camstead_platform::Response;
use camstead_platform::auth::{self, AuthCtx};
use camstead_platform::body::json;
use camstead_platform::error::{ApiError, ErrorCode};
use camstead_platform::jwt::KeySet;
use camstead_platform::rate_limit::RateLimiter;
use camstead_platform::router::{Ctx, Router};
use serde::Deserialize;

pub use allowances::{AccountAllowances, CommerceEntitlements};
pub use apple::{AppleApi, AppleVerifier, HttpAppleApi, IapKey};
pub use google::{PlayApi, PlayClient, PushAuth, RtdnConfig, ServiceAccount};
pub use hooks::CommerceHooks;
pub use purchases::{
    Accounts, AnyAccount, Commerce, DdbAccounts, RecordingView, StoreUpdate, VerifiedPurchase,
};
pub use store::{CommerceStore, DdbCommerce, MemoryCommerce};
pub use stripe::{HttpStripe, StripeApi, StripeState, StripeUrls};

use crate::catalog::{Kind, Product};
use crate::rows::StoreName;

/// The app's bundle id and Play package.
pub const APP_ID: &str = "com.mycamstead.app";

/// Purchase requests per account per hour (a restore sends a few).
pub const PURCHASES_PER_HOUR: u32 = 60;

#[derive(Debug, Clone)]
pub struct CommerceConfig {
    /// `fake:` purchases, Xcode's unsigned StoreKit testing and
    /// `/_local/store/notify` (the local server only, never deployed).
    pub fake_store: bool,
    pub bundle_id: String,
    /// The numeric App Store app id: production signed data is checked
    /// against it (without it, only sandbox data is accepted).
    pub app_apple_id: Option<i64>,
    pub package: String,
}

impl Default for CommerceConfig {
    fn default() -> Self {
        Self {
            fake_store: false,
            bundle_id: APP_ID.into(),
            app_apple_id: None,
            package: APP_ID.into(),
        }
    }
}

pub struct CommerceState {
    pub commerce: Arc<Commerce>,
    pub keys: Arc<KeySet>,
    pub config: CommerceConfig,
    pub apple: AppleVerifier,
    /// The App Store Server API (SSM `apple/iap_key`).
    pub apple_api: Option<Arc<dyn AppleApi>>,
    /// The Play Developer API (SSM `google/play_service_account`).
    pub play: Option<Arc<dyn PlayApi>>,
    /// Who may push Play notifications (SSM `google/rtdn`).
    pub push_auth: Option<PushAuth>,
    /// Stripe Checkout and its webhooks (SSM `stripe/api_key`,
    /// `stripe/webhook_secret`; ADR 0110).
    pub stripe: StripeState,
    pub rate: RateLimiter,
}

type C = Ctx<CommerceState>;

pub fn router(state: Arc<CommerceState>) -> Router<CommerceState> {
    Router::new(state)
        .get("/v1/me/entitlements", get_entitlements)
        .get("/v1/plans/offer", get_offer)
        .get("/v1/plans/stripe/prices", get_stripe_prices)
        .post("/v1/purchases/apple", purchase_apple)
        .limit(64 * 1024)
        .post("/v1/purchases/google", purchase_google)
        .limit(16 * 1024)
        .post("/v1/store/apple/notifications", apple_notification)
        .limit(256 * 1024)
        .post("/v1/store/google/notifications", google_notification)
        .limit(64 * 1024)
        .post("/v1/purchases/stripe/checkout", stripe_checkout)
        .limit(4 * 1024)
        .post("/v1/purchases/stripe/portal", stripe_portal)
        .limit(4 * 1024)
        .post("/v1/store/stripe/notifications", stripe_notification)
        .limit(256 * 1024)
        .post("/_local/store/notify", fakes::notify)
        .post("/_local/stripe/pay", fakes::stripe_pay)
        .post("/_local/stripe/event", fakes::stripe_event)
        .post("/_local/stripe/resend", fakes::stripe_resend)
        .get("/_local/stripe/checkout/{id}", fakes::stripe_checkout_page)
        .get("/_local/stripe/portal", fakes::stripe_portal_page)
}

fn signed_in(ctx: &C) -> Result<AuthCtx, ApiError> {
    auth::require(
        ctx.headers(),
        &ctx.state.keys,
        ctx.state.commerce.clock.as_ref(),
    )
}

/// Buying needs a signed-in account (not a guest).
async fn buyer(ctx: &C) -> Result<AuthCtx, ApiError> {
    let me = signed_in(ctx)?;
    if me.kind != UserKind::Member {
        return Err(ApiError::with_message(
            ErrorCode::Forbidden,
            "Sign in first",
        ));
    }
    let now = ctx.state.commerce.clock.now_secs();
    ctx.state
        .rate
        .hit("purchase", &me.user_id, PURCHASES_PER_HOUR, 3600, now)
        .await?;
    Ok(me)
}

async fn get_entitlements(ctx: C) -> Result<Response, ApiError> {
    let me = signed_in(&ctx)?;
    json(&ctx.state.commerce.entitlements(&me.user_id).await?)
}

async fn get_offer(ctx: C) -> Result<Response, ApiError> {
    json(&ctx.state.commerce.offer().await?)
}

async fn get_stripe_prices(ctx: C) -> Result<Response, ApiError> {
    let api = stripe_api(&ctx.state)?;
    json(&stripe::prices(api).await?)
}

async fn purchase_apple(ctx: C) -> Result<Response, ApiError> {
    let me = buyer(&ctx).await?;
    let req: ApplePurchase = ctx.json()?;
    let st = &ctx.state;
    let now = st.commerce.clock.now_secs();
    let (p, sandbox) = match (
        req.signed_transaction.as_deref(),
        req.transaction_id.as_deref(),
    ) {
        (Some(s), _) if s.starts_with(fakes::PREFIX) => {
            if !st.config.fake_store {
                return Err(ApiError::bad_request("Invalid App Store signature"));
            }
            (fakes::apple(&s[fakes::PREFIX.len()..], now)?, None)
        }
        (Some(s), _) => {
            let tx = st.apple.transaction(s)?;
            let sandbox = apple::is_sandbox(&tx);
            (
                apple::freshest(&st.apple, st.apple_api.as_deref(), tx, now).await?,
                Some(sandbox),
            )
        }
        (None, Some(id)) => {
            let api = st
                .apple_api
                .as_deref()
                .ok_or_else(|| ApiError::bad_request("Send the signed transaction"))?;
            let p = apple::by_id(&st.apple, api, id, now).await?;
            // A bare transactionId proves no control of the device's Apple ID:
            // accept it only when `appAccountToken` names this account (and
            // nobody else restored it) or this account already holds it.
            let names_me = p
                .account_token
                .as_deref()
                .map(str::trim)
                .is_some_and(|t| t.eq_ignore_ascii_case(&me.user_id));
            let holder = st
                .commerce
                .store
                .owner(StoreName::Apple, &p.original_id)
                .await?
                .and_then(|o| o.account_id);
            let allowed = match holder.as_deref() {
                Some(h) => h == me.user_id,
                None => names_me,
            };
            if !allowed {
                return Err(ApiError::new(ErrorCode::OtherAccount));
            }
            (p, None)
        }
        (None, None) => {
            return Err(ApiError::bad_request(
                "signedTransaction or transactionId required",
            ));
        }
    };
    let mut result = st.commerce.purchase(&me.user_id, &p, req.restore).await?;
    if req.restore
        && let Some(api) = st.apple_api.as_deref()
    {
        // Refunds the notifications may have missed.
        for sb in sandbox.map_or(vec![false, true], |s| vec![s]) {
            reconcile_refunds(st, api, &p.transaction_id, sb, now).await;
        }
        result.entitlements = st.commerce.entitlements(&me.user_id).await?;
    }
    tracing::info!(store = "apple", product = %result.product_id, restore = req.restore, "purchase");
    json(&result)
}

/// Applies the customer's refunds from the App Store Server API.
async fn reconcile_refunds(
    st: &CommerceState,
    api: &dyn AppleApi,
    transaction_id: &str,
    sandbox: bool,
    now: i64,
) {
    let refunds = match api.refunds(transaction_id, sandbox).await {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!(error = %e.message, "App Store refund lookup failed");
            return;
        }
    };
    for jws in refunds {
        let applied = async {
            let tx = st.apple.transaction(&jws)?;
            if tx
                .product_id
                .as_deref()
                .and_then(Product::from_id)
                .is_none()
            {
                return Ok(None);
            }
            let mut p = apple::purchase_from(&tx, None, None, now)?;
            p.revoked_at.get_or_insert(now);
            st.commerce.notified(&p).await
        }
        .await;
        if let Err(e) = applied {
            tracing::warn!(error = %e.message, "an App Store refund wasn't applied");
        }
    }
}

async fn purchase_google(ctx: C) -> Result<Response, ApiError> {
    let me = buyer(&ctx).await?;
    let req: GooglePurchase = ctx.json()?;
    let st = &ctx.state;
    let now = st.commerce.clock.now_secs();
    let product = Product::from_id(&req.product_id)
        .ok_or_else(|| ApiError::bad_request("Unknown product"))?;
    let token = req.purchase_token.as_str();
    if token.is_empty() || token.len() > 4096 {
        return Err(ApiError::bad_request("Invalid purchaseToken"));
    }
    let (p, play) = if token.starts_with(fakes::PREFIX) {
        if !st.config.fake_store {
            return Err(ApiError::bad_request("Unknown Play purchase"));
        }
        (fakes::google(&req.product_id, token, now)?, None)
    } else {
        let play = st.play.as_deref().ok_or_else(|| {
            ApiError::provider("Google Play isn't set up (SSM google/play_service_account)")
        })?;
        (
            google::read_purchase(play, product, token, now).await?,
            Some(play),
        )
    };
    let result = st.commerce.purchase(&me.user_id, &p, req.restore).await?;
    // Granted: Play may now consider it delivered.
    if let Some(play) = play {
        google::settle_with_play(play, &p, token).await;
    }
    tracing::info!(store = "google", product = %result.product_id, restore = req.restore, "purchase");
    json(&result)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppleNotification {
    signed_payload: String,
}

async fn apple_notification(ctx: C) -> Result<Response, ApiError> {
    let body: AppleNotification = ctx.json()?;
    let st = &ctx.state;
    let now = st.commerce.clock.now_secs();
    let n = st.apple.notification(&body.signed_payload)?;
    if let Some(p) = apple::notification_purchase(&st.apple, &n, now)? {
        st.commerce.notified(&p).await?;
    }
    json(&serde_json::json!({}))
}

async fn google_notification(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let now = st.commerce.clock.now_secs();
    let auth = st.push_auth.as_ref().ok_or_else(|| {
        tracing::warn!("a Play notification arrived, but SSM google/rtdn isn't set");
        ApiError::unauthorized()
    })?;
    auth.check(ctx.bearer(), now).await?;
    let push: google::PubSubPush = ctx.json()?;
    let n = push.notification()?;
    if n.test_notification.is_some() {
        tracing::info!("Play test notification");
        return json(&serde_json::json!({}));
    }
    if !n.package_name.is_empty() && n.package_name != st.config.package {
        tracing::warn!(package = %n.package_name, "Play notification for another package");
        return json(&serde_json::json!({}));
    }
    let play = st
        .play
        .as_deref()
        .ok_or_else(|| ApiError::provider("Google Play isn't set up"))?;
    if let Some(s) = &n.subscription_notification {
        tracing::info!(kind = s.notification_type, "Play subscription notification");
        match play.subscription(&s.purchase_token).await {
            Ok(sub) => match google::purchase_from_subscription(&s.purchase_token, &sub, now) {
                Ok(mut p) => {
                    if s.notification_type == google::SUB_REVOKED {
                        p.revoked_at = Some(now);
                    }
                    if st.commerce.notified(&p).await?.is_some() {
                        google::settle_with_play(play, &p, &s.purchase_token).await;
                    }
                }
                Err(e) => tracing::info!(error = %e.message, "Play subscription not applied"),
            },
            Err(e) if e.code == ErrorCode::BadRequest => {
                tracing::warn!("Play notification for a token Play doesn't know here");
            }
            Err(e) => return Err(e),
        }
    }
    if let Some(o) = &n.one_time_product_notification {
        tracing::info!(kind = o.notification_type, sku = %o.sku, "Play one-time product notification");
        if let (1, Some(product)) = (o.notification_type, google::one_time_product(&o.sku)) {
            match google::read_purchase(play, product, &o.purchase_token, now).await {
                Ok(p) => {
                    if st.commerce.notified(&p).await?.is_some() {
                        google::settle_with_play(play, &p, &o.purchase_token).await;
                    }
                }
                Err(e) if e.code != ErrorCode::ProviderError => {
                    tracing::info!(error = %e.message, "Play product not applied");
                }
                Err(e) => return Err(e),
            }
        }
    }
    if let Some(v) = &n.voided_purchase_notification {
        tracing::info!(order = ?v.order_id, "Play voided purchase");
        st.commerce
            .update(
                StoreName::Google,
                &google::token_key(&v.purchase_token),
                StoreUpdate::Refunded,
            )
            .await?;
    }
    json(&serde_json::json!({}))
}

// ---- Stripe (ADR 0110) --------------------------------------------------------

fn stripe_api(st: &CommerceState) -> Result<&dyn StripeApi, ApiError> {
    st.stripe
        .api
        .as_deref()
        .ok_or_else(|| ApiError::provider("Stripe isn't set up (SSM stripe/api_key)"))
}

/// `POST /v1/purchases/stripe/checkout {productId}` → `{url}`: a Checkout
/// Session for the signed-in account, which the app opens in the browser.
async fn stripe_checkout(ctx: C) -> Result<Response, ApiError> {
    let me = buyer(&ctx).await?;
    let req: StripeCheckoutRequest = ctx.json()?;
    let st = &ctx.state;
    let api = stripe_api(st)?;
    let mut product = Product::from_id(&req.product_id)
        .filter(|p| stripe::sold(*p))
        .ok_or_else(|| ApiError::bad_request("Unknown product"))?;
    // Founder or regular: whichever the offer sells now.
    if product.kind() == Kind::Lifetime {
        let offer = st.commerce.offer().await?;
        product = Product::from_id(&offer.lifetime_product_id).unwrap_or(product);
    }
    let now = st.commerce.clock.now_secs();
    let rows = st.commerce.store.rows(&me.user_id).await?;
    stripe::check_clash(&rows, product, now)?;
    let trial_days = stripe::trial_days(&rows, product);
    let customer = match st.commerce.store.stripe_customer(&me.user_id).await? {
        Some(c) => c,
        None => {
            let c = api.create_customer(&me.user_id).await?;
            st.commerce
                .store
                .set_stripe_customer(&me.user_id, &c, now)
                .await?;
            c
        }
    };
    let price = api.price(product.id()).await?;
    let session = api
        .create_checkout(&stripe::CheckoutRequest {
            account: me.user_id.clone(),
            customer,
            product,
            price: price.id,
            trial_days,
            success_url: st.stripe.urls.success.clone(),
            cancel_url: st.stripe.urls.cancel.clone(),
            seller: st.stripe.seller,
        })
        .await?;
    let url = session
        .url
        .ok_or_else(|| ApiError::provider("Stripe gave the Checkout Session no url"))?;
    tracing::info!(
        store = "stripe",
        product = product.id(),
        trial = trial_days.is_some(),
        seller = st.stripe.seller.label(),
        managed_payments = session.managed_payments.map(|m| m.enabled),
        "checkout"
    );
    json(&StripeUrl { url })
}

/// `POST /v1/purchases/stripe/portal` → `{url}`: the Customer Portal
/// (cancel, change plan, card, invoices); `404` before a first Checkout.
async fn stripe_portal(ctx: C) -> Result<Response, ApiError> {
    let me = buyer(&ctx).await?;
    let st = &ctx.state;
    let api = stripe_api(st)?;
    let customer = st
        .commerce
        .store
        .stripe_customer(&me.user_id)
        .await?
        .ok_or_else(|| ApiError::with_message(ErrorCode::NotFound, "Nothing bought with Stripe"))?;
    let url = api
        .create_portal(&customer, &st.stripe.urls.portal_return)
        .await?;
    json(&StripeUrl { url })
}

/// `POST /v1/store/stripe/notifications`: Stripe's webhook.
async fn stripe_notification(ctx: C) -> Result<Response, ApiError> {
    stripe_webhook(&ctx.state, ctx.header("stripe-signature"), ctx.req.body()).await?;
    json(&serde_json::json!({}))
}

/// Checks a webhook's signature, then applies what its object says now
/// (re-read from Stripe), once per event id. A `502` makes Stripe retry.
pub(crate) async fn stripe_webhook(
    st: &CommerceState,
    signature: Option<&str>,
    body: &[u8],
) -> Result<(), ApiError> {
    let now = st.commerce.clock.now_secs();
    let secret = st.stripe.webhook_secret.as_deref().ok_or_else(|| {
        tracing::warn!("a Stripe event arrived, but SSM stripe/webhook_secret isn't set");
        ApiError::unauthorized()
    })?;
    let signature = signature.ok_or_else(|| {
        ApiError::with_message(ErrorCode::BadSignature, "Stripe-Signature missing")
    })?;
    stripe::verify_signature(signature, body, secret, now)?;
    let event: stripe::Event = camstead_platform::router::parse_json(body)?;
    let api = stripe_api(st)?;
    let store = &st.commerce.store;
    if store.event_handled(StoreName::Stripe, &event.id).await? {
        tracing::info!(kind = %event.kind, "Stripe event already handled");
        return Ok(());
    }
    match stripe::event_purchase(api, &event, now).await {
        Ok(Some(p)) => {
            // A subscription never paid (its first payment failed) binds
            // nothing; one someone holds is updated whatever its state.
            let held = store
                .owner(StoreName::Stripe, &p.original_id)
                .await?
                .is_some();
            let gives_nothing =
                p.expires_at.is_some_and(|e| e <= now) && p.renewal.is_some_and(|r| !r.renews);
            if !held && gives_nothing {
                tracing::info!(kind = %event.kind, "Stripe purchase that never gave anything; ignored");
            } else {
                let applied = st.commerce.notified(&p).await?;
                tracing::info!(
                    kind = %event.kind,
                    product = p.product.id(),
                    applied = applied.is_some(),
                    "Stripe event"
                );
            }
        }
        Ok(None) => tracing::info!(kind = %event.kind, "Stripe event about nothing we sell"),
        Err(e) if e.code == ErrorCode::NotFound => {
            tracing::warn!(kind = %event.kind, "Stripe event for an object this key can't read");
        }
        Err(e) if matches!(e.code, ErrorCode::BadRequest | ErrorCode::PurchasePending) => {
            tracing::info!(kind = %event.kind, error = %e.message, "Stripe event not applied");
        }
        Err(e) => return Err(e),
    }
    store.event_done(StoreName::Stripe, &event.id, now).await
}
