//! Stripe (ADR 0110): Plus and the other products bought through Stripe
//! Checkout, from the desktop app and later the website. Stripe sells; the
//! cloud decides, exactly as for the App Store and Play
//! (`contracts/purchases.md` → Stripe).
//!
//! - A small client over Stripe's REST API ([`HttpStripe`], reqwest, no
//!   SDK), pinned to [`API_VERSION`]. The key is SSM `stripe/api_key`.
//! - Webhooks ([`verify_signature`]): the `Stripe-Signature` header,
//!   HMAC-SHA256 over `"{t}.{body}"` with the endpoint's secret (SSM
//!   `stripe/webhook_secret`), [`TOLERANCE_SECS`], every `v1` tried with a
//!   constant-time compare.
//! - **Every event re-reads its object from Stripe** ([`event_purchase`]):
//!   only the event's object id and type are used, so events arriving late,
//!   twice or out of order can't roll anything back.
//! - Rows: a subscription's id (`sub_…`) or a one-time product's payment
//!   intent (`pi_…`) is the row's original id.
//!
//! Recording tiers (ADR 0029) aren't sold here yet: [`sold`].

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use aws_lc_rs::hmac;
use camstead_platform::clock::Clock;
use camstead_platform::error::{ApiError, ErrorCode};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use tokio::sync::RwLock;

use crate::catalog::{Kind, Product};
use crate::purchases::{Renewal, VerifiedPurchase};
use crate::rows::{EntRow, HOLD_SECS, StoreName};

/// The Stripe API version every request names (`Stripe-Version`), and the
/// version the webhook endpoints are created with (docs.stripe.com/upgrades,
/// 2026-10-26).
pub const API_VERSION: &str = "2026-09-30.endive";
pub const API_BASE: &str = "https://api.stripe.com";

/// A webhook's `t` may be this far from our clock.
pub const TOLERANCE_SECS: i64 = 300;

/// Plus monthly's free month, for accounts that never had Plus.
pub const TRIAL_DAYS: u32 = 30;

/// How long Stripe retries a failed renewal (`past_due`, our grace): the
/// Stripe account's Smart Retries are set to "2 weeks", plus a day. Stripe
/// then marks the subscription `unpaid` (hold).
pub const RETRY_SECS: i64 = 15 * 86_400;

/// Prices are looked up again after this long.
const PRICE_CACHE_SECS: i64 = 600;

/// Metadata keys on sessions, subscriptions and payment intents.
pub const META_ACCOUNT: &str = "accountId";
pub const META_PRODUCT: &str = "productId";

/// What a one-time card payment's statement shows after the account's
/// prefix when the studio sells (`LIGHTNING ST* CAMSTEAD` in the sandbox,
/// 2026-10-27: Stripe cuts the prefix so the whole fits 22 characters).
/// Subscriptions take the product's `statement_descriptor` instead
/// (`stripe_plans.sh`); Managed Payments sets its own (`LINK.COM* …`).
pub const STATEMENT_SUFFIX: &str = "CAMSTEAD";

/// Who sells through Stripe Checkout (ADR 0110). Env
/// `STRIPE_MANAGED_PAYMENTS` (default `true`) and `STRIPE_AUTOMATIC_TAX`
/// (default `true`; only without Managed Payments).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Seller {
    /// Stripe Managed Payments (2026-10-27): Stripe is the
    /// merchant of record ("Sold through Link") and calculates, collects
    /// and files sales tax and VAT. Checkout then refuses `automatic_tax`,
    /// `customer_update` and a statement descriptor suffix
    /// (docs.stripe.com/payments/managed-payments/update-checkout).
    #[default]
    Managed,
    /// Lightning Studio LLC sells; with `automatic_tax`, Stripe Tax
    /// calculates the tax (it needs the account's head office address:
    /// without it Checkout answers 400).
    Studio { automatic_tax: bool },
}

impl Seller {
    /// From the two settings' values (`true`/`false`, `1`/`0`, `yes`/`no`;
    /// unset or unknown = the default).
    pub fn from_settings(managed: Option<&str>, automatic_tax: Option<&str>) -> Self {
        let flag = |v: Option<&str>, default: bool| match v.map(|s| s.trim().to_ascii_lowercase()) {
            Some(s) if matches!(s.as_str(), "true" | "1" | "yes") => true,
            Some(s) if matches!(s.as_str(), "false" | "0" | "no") => false,
            _ => default,
        };
        if flag(managed, true) {
            Self::Managed
        } else {
            Self::Studio {
                automatic_tax: flag(automatic_tax, true),
            }
        }
    }

    /// For logs: `managed`, `studio` or `studio-no-tax`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Managed => "managed",
            Self::Studio {
                automatic_tax: true,
            } => "studio",
            Self::Studio {
                automatic_tax: false,
            } => "studio-no-tax",
        }
    }
}

/// What Stripe Checkout sells: Plus, Lifetime Plus, Extra relay and the
/// top-up. Cloud recording tiers come later.
pub fn sold(product: Product) -> bool {
    !matches!(product, Product::Recording(_))
}

// ---- webhook signatures --------------------------------------------------

fn bad_signature() -> ApiError {
    ApiError::with_message(ErrorCode::BadSignature, "Bad Stripe signature")
}

/// Checks a `Stripe-Signature` header (`t=<unix>,v1=<hex>[,v1=…][,v0=…]`)
/// against the raw body: HMAC-SHA256 of `"{t}.{body}"` keyed with the
/// endpoint's secret (`whsec_…`, as is). Any `v1` may match (Stripe signs
/// with the old and the new secret while one is rolled); `v0` is ignored.
pub fn verify_signature(header: &str, body: &[u8], secret: &str, now: i64) -> Result<(), ApiError> {
    let mut t: Option<&str> = None;
    let mut sigs: Vec<Vec<u8>> = Vec::new();
    for part in header.split(',') {
        let Some((k, v)) = part.trim().split_once('=') else {
            continue;
        };
        match k {
            "t" => t = Some(v),
            "v1" => {
                if let Ok(s) = hex::decode(v) {
                    sigs.push(s);
                }
            }
            _ => {}
        }
    }
    let t = t.ok_or_else(bad_signature)?;
    let at: i64 = t.parse().map_err(|_| bad_signature())?;
    if sigs.is_empty() || secret.is_empty() {
        return Err(bad_signature());
    }
    if (now - at).abs() > TOLERANCE_SECS {
        return Err(ApiError::with_message(
            ErrorCode::BadSignature,
            "Stripe signature too old",
        ));
    }
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    let mut signed = Vec::with_capacity(t.len() + 1 + body.len());
    signed.extend_from_slice(t.as_bytes());
    signed.push(b'.');
    signed.extend_from_slice(body);
    // hmac::verify compares in constant time.
    if sigs.iter().any(|s| hmac::verify(&key, &signed, s).is_ok()) {
        Ok(())
    } else {
        Err(bad_signature())
    }
}

/// A `Stripe-Signature` header for `body` (the local fake's deliveries and
/// tests).
pub fn sign(body: &[u8], secret: &str, at: i64) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    let mut signed = at.to_string().into_bytes();
    signed.push(b'.');
    signed.extend_from_slice(body);
    format!(
        "t={at},v1={}",
        hex::encode(hmac::sign(&key, &signed).as_ref())
    )
}

// ---- API shapes (only the fields we use) ----------------------------------

/// An expandable field: an id, an object with an `id`, or null.
fn id<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::String(s) => Some(s),
        serde_json::Value::Object(o) => o.get("id").and_then(|v| v.as_str()).map(str::to_string),
        _ => None,
    })
}

fn null_map<'de, D: Deserializer<'de>>(d: D) -> Result<HashMap<String, String>, D::Error> {
    Ok(Option::<HashMap<String, String>>::deserialize(d)?.unwrap_or_default())
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct List<T> {
    #[serde(default = "Vec::new")]
    pub data: Vec<T>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Price {
    pub id: String,
    #[serde(default)]
    pub lookup_key: Option<String>,
    /// `one_time` or `recurring`.
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub unit_amount: Option<i64>,
    #[serde(default)]
    pub currency: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct CheckoutSession {
    pub id: String,
    #[serde(default)]
    pub url: Option<String>,
    /// `payment`, `subscription` or `setup`.
    #[serde(default)]
    pub mode: String,
    /// `open`, `complete` or `expired`.
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub client_reference_id: Option<String>,
    #[serde(default, deserialize_with = "null_map")]
    pub metadata: HashMap<String, String>,
    #[serde(default, deserialize_with = "id")]
    pub subscription: Option<String>,
    #[serde(default, deserialize_with = "id")]
    pub payment_intent: Option<String>,
    /// Whether Stripe sells it (Managed Payments; since 2026-04-22.dahlia).
    #[serde(default)]
    pub managed_payments: Option<ManagedPayments>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
pub struct ManagedPayments {
    #[serde(default)]
    pub enabled: bool,
}

fn default_livemode() -> bool {
    true
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Subscription {
    pub id: String,
    #[serde(default = "default_livemode")]
    pub livemode: bool,
    /// `incomplete`, `incomplete_expired`, `trialing`, `active`,
    /// `past_due`, `canceled`, `unpaid` or `paused`.
    pub status: String,
    #[serde(default, deserialize_with = "id")]
    pub customer: Option<String>,
    #[serde(default)]
    pub cancel_at_period_end: bool,
    #[serde(default)]
    pub cancel_at: Option<i64>,
    #[serde(default)]
    pub canceled_at: Option<i64>,
    #[serde(default)]
    pub ended_at: Option<i64>,
    #[serde(default)]
    pub trial_end: Option<i64>,
    #[serde(default)]
    pub start_date: i64,
    #[serde(default, deserialize_with = "id")]
    pub latest_invoice: Option<String>,
    #[serde(default, deserialize_with = "null_map")]
    pub metadata: HashMap<String, String>,
    #[serde(default)]
    pub items: List<SubscriptionItem>,
}

/// Since API version 2025-03-31 the period is on the item.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct SubscriptionItem {
    #[serde(default)]
    pub price: Price,
    #[serde(default)]
    pub current_period_start: i64,
    #[serde(default)]
    pub current_period_end: i64,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Invoice {
    pub id: String,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub parent: Option<InvoiceParent>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct InvoiceParent {
    #[serde(default)]
    pub subscription_details: Option<SubscriptionDetails>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SubscriptionDetails {
    #[serde(default, deserialize_with = "id")]
    pub subscription: Option<String>,
}

impl Invoice {
    pub fn subscription(&self) -> Option<&str> {
        self.parent
            .as_ref()?
            .subscription_details
            .as_ref()?
            .subscription
            .as_deref()
    }
}

/// `GET /v1/invoice_payments`: what paid an invoice.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct InvoicePayment {
    #[serde(default, deserialize_with = "id")]
    pub invoice: Option<String>,
    /// `paid`, `open` or `canceled`.
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub payment: InvoicePaymentRef,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct InvoicePaymentRef {
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default, deserialize_with = "id")]
    pub payment_intent: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct PaymentIntent {
    pub id: String,
    #[serde(default = "default_livemode")]
    pub livemode: bool,
    /// `succeeded`, `processing`, `requires_*` or `canceled`.
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub created: i64,
    #[serde(default, deserialize_with = "null_map")]
    pub metadata: HashMap<String, String>,
    #[serde(default, deserialize_with = "id")]
    pub latest_charge: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Charge {
    pub id: String,
    /// Refunded in full (a partial refund leaves it `false`).
    #[serde(default)]
    pub refunded: bool,
    #[serde(default)]
    pub disputed: bool,
    #[serde(default, deserialize_with = "id")]
    pub payment_intent: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Dispute {
    pub id: String,
    /// `needs_response`, `under_review`, `won`, `lost`, or for an inquiry
    /// `warning_needs_response`, `warning_under_review`, `warning_closed`.
    #[serde(default)]
    pub status: String,
    #[serde(default, deserialize_with = "id")]
    pub charge: Option<String>,
    #[serde(default, deserialize_with = "id")]
    pub payment_intent: Option<String>,
}

/// A webhook event. Only its id and its object's id and type are used:
/// the object itself is re-read.
#[derive(Debug, Clone, Deserialize)]
pub struct Event {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub data: EventData,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EventData {
    pub object: EventObject,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EventObject {
    pub id: String,
    /// `checkout.session`, `subscription`, `invoice`, `payment_intent`,
    /// `charge`, `dispute`, …
    #[serde(default)]
    pub object: String,
}

// ---- the API ---------------------------------------------------------------

/// A Checkout Session to create.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckoutRequest {
    pub account: String,
    pub customer: String,
    pub product: Product,
    /// The price whose `lookup_key` is the product id.
    pub price: String,
    pub trial_days: Option<u32>,
    pub success_url: String,
    pub cancel_url: String,
    pub seller: Seller,
}

impl CheckoutRequest {
    /// The form `POST /v1/checkout/sessions` takes: the account in
    /// `client_reference_id` and in the metadata of the session and of the
    /// subscription or payment intent it makes, and who sells:
    /// - Managed Payments: `managed_payments[enabled]=true`, and nothing
    ///   it refuses (`automatic_tax`, `customer_update`, a descriptor
    ///   suffix): it collects the buyer's name and address itself;
    /// - the studio: `managed_payments[enabled]=false` said outright
    ///   (an account Stripe set up with Managed Payments on uses it for
    ///   every session that doesn't, as a sandbox did on
    ///   2026-10-27), Stripe Tax if asked, and a one-time payment's
    ///   statement suffix.
    pub fn form(&self) -> Vec<(String, String)> {
        let p = self.product.id();
        let mut f: Vec<(String, String)> = vec![
            ("customer".into(), self.customer.clone()),
            ("client_reference_id".into(), self.account.clone()),
            (format!("metadata[{META_ACCOUNT}]"), self.account.clone()),
            (format!("metadata[{META_PRODUCT}]"), p.into()),
            ("line_items[0][price]".into(), self.price.clone()),
            ("line_items[0][quantity]".into(), "1".into()),
            ("success_url".into(), self.success_url.clone()),
            ("cancel_url".into(), self.cancel_url.clone()),
        ];
        let studio_tax = match self.seller {
            Seller::Managed => {
                f.push(("managed_payments[enabled]".into(), "true".into()));
                false
            }
            Seller::Studio { automatic_tax } => {
                f.push(("managed_payments[enabled]".into(), "false".into()));
                automatic_tax
            }
        };
        if studio_tax {
            f.push(("automatic_tax[enabled]".into(), "true".into()));
            // Stripe Tax needs the address; it's saved on the customer.
            f.push(("customer_update[address]".into(), "auto".into()));
        }
        if self.product.is_subscription() {
            f.push(("mode".into(), "subscription".into()));
            f.push((
                format!("subscription_data[metadata][{META_ACCOUNT}]"),
                self.account.clone(),
            ));
            f.push((
                format!("subscription_data[metadata][{META_PRODUCT}]"),
                p.into(),
            ));
            if let Some(days) = self.trial_days {
                f.push((
                    "subscription_data[trial_period_days]".into(),
                    days.to_string(),
                ));
            }
        } else {
            f.push(("mode".into(), "payment".into()));
            f.push((
                format!("payment_intent_data[metadata][{META_ACCOUNT}]"),
                self.account.clone(),
            ));
            f.push((
                format!("payment_intent_data[metadata][{META_PRODUCT}]"),
                p.into(),
            ));
            if self.seller != Seller::Managed {
                f.push((
                    "payment_intent_data[statement_descriptor_suffix]".into(),
                    STATEMENT_SUFFIX.into(),
                ));
            }
        }
        f
    }
}

/// What the cloud asks Stripe. [`HttpStripe`] in Camstead cloud,
/// [`crate::fakes::FakeStripe`] locally and in tests. An unknown id
/// answers `404 not_found`; Stripe failing, `502 provider_error`.
#[async_trait]
pub trait StripeApi: Send + Sync {
    /// The active price whose `lookup_key` is our product id.
    async fn price(&self, lookup_key: &str) -> Result<Price, ApiError>;
    /// Active prices for `lookup_keys` (at most 10 per Stripe's API).
    async fn prices(&self, lookup_keys: &[&str]) -> Result<Vec<Price>, ApiError>;
    /// A customer for the account (`metadata.accountId`); idempotent per
    /// account for a day.
    async fn create_customer(&self, account: &str) -> Result<String, ApiError>;
    async fn create_checkout(&self, req: &CheckoutRequest) -> Result<CheckoutSession, ApiError>;
    /// A Customer Portal session's URL.
    async fn create_portal(&self, customer: &str, return_url: &str) -> Result<String, ApiError>;
    async fn checkout_session(&self, id: &str) -> Result<CheckoutSession, ApiError>;
    async fn subscription(&self, id: &str) -> Result<Subscription, ApiError>;
    async fn invoice(&self, id: &str) -> Result<Invoice, ApiError>;
    /// What paid an invoice.
    async fn invoice_payments(&self, invoice: &str) -> Result<Vec<InvoicePayment>, ApiError>;
    /// The invoice a payment intent paid, if it paid one.
    async fn payment_invoice(&self, payment_intent: &str) -> Result<Option<String>, ApiError>;
    async fn payment_intent(&self, id: &str) -> Result<PaymentIntent, ApiError>;
    async fn charge(&self, id: &str) -> Result<Charge, ApiError>;
    async fn dispute(&self, id: &str) -> Result<Dispute, ApiError>;
    /// The disputes of a charge.
    async fn disputes(&self, charge: &str) -> Result<Vec<Dispute>, ApiError>;
}

/// Stripe's REST API over reqwest.
pub struct HttpStripe {
    http: reqwest::Client,
    key: String,
    base: String,
    clock: Arc<dyn Clock>,
    prices: RwLock<HashMap<String, (Price, i64)>>,
    listed_prices: RwLock<Option<(Vec<Price>, i64)>>,
}

impl HttpStripe {
    /// `key`: a restricted key (`rk_…`) or secret key (`sk_…`).
    pub fn new(
        key: impl Into<String>,
        base: impl Into<String>,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, ApiError> {
        Ok(Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(5))
                .build()
                .map_err(ApiError::internal)?,
            key: key.into(),
            base: base.into(),
            clock,
            prices: RwLock::new(HashMap::new()),
            listed_prices: RwLock::new(None),
        })
    }

    fn req(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        self.http
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(&self.key)
            .header("Stripe-Version", API_VERSION)
    }

    async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<T, ApiError> {
        answer(
            path,
            self.req(reqwest::Method::GET, path)
                .query(query)
                .send()
                .await,
        )
        .await
    }

    async fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        form: &[(String, String)],
        idempotency_key: Option<&str>,
    ) -> Result<T, ApiError> {
        let mut r = self.req(reqwest::Method::POST, path).form(form);
        if let Some(k) = idempotency_key {
            r = r.header("Idempotency-Key", k);
        }
        answer(path, r.send().await).await
    }
}

/// Stripe ids are letters, digits and `_`; anything else never reaches a
/// URL path.
fn path_id(id: &str) -> Result<&str, ApiError> {
    if !id.is_empty()
        && id.len() <= 255
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        Ok(id)
    } else {
        Err(ApiError::bad_request("Invalid Stripe id"))
    }
}

#[derive(Deserialize)]
struct StripeErrorBody {
    error: StripeError,
}

#[derive(Deserialize)]
struct StripeError {
    #[serde(default, rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    message: Option<String>,
}

async fn answer<T: DeserializeOwned>(
    path: &str,
    sent: Result<reqwest::Response, reqwest::Error>,
) -> Result<T, ApiError> {
    let resp = sent.map_err(|e| ApiError::provider(format!("Stripe {path}: {e}")))?;
    let status = resp.status();
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| ApiError::provider(format!("Stripe {path}: {e}")))?;
    if status.is_success() {
        return serde_json::from_slice(&bytes)
            .map_err(|e| ApiError::provider(format!("Stripe {path}: unexpected answer: {e}")));
    }
    let err = serde_json::from_slice::<StripeErrorBody>(&bytes).ok();
    let (kind, code, message) = err
        .map(|b| (b.error.kind, b.error.code, b.error.message))
        .unwrap_or_default();
    if status == reqwest::StatusCode::NOT_FOUND {
        tracing::info!(path, ?code, "Stripe: no such object");
        return Err(ApiError::not_found());
    }
    Err(ApiError::provider(format!(
        "Stripe {path}: {status} {} {} {}",
        kind.unwrap_or_default(),
        code.unwrap_or_default(),
        message.unwrap_or_default()
    )))
}

#[derive(Deserialize)]
struct Created {
    id: String,
    #[serde(default)]
    url: Option<String>,
}

#[async_trait]
impl StripeApi for HttpStripe {
    async fn price(&self, lookup_key: &str) -> Result<Price, ApiError> {
        let now = self.clock.now_secs();
        if let Some((p, at)) = self.prices.read().await.get(lookup_key)
            && now - at < PRICE_CACHE_SECS
        {
            return Ok(p.clone());
        }
        let list: List<Price> = self
            .get(
                "/v1/prices",
                &[
                    ("lookup_keys[]", lookup_key),
                    ("active", "true"),
                    ("limit", "1"),
                ],
            )
            .await?;
        let price = list.data.into_iter().next().ok_or_else(|| {
            ApiError::provider(format!("Stripe has no active price {lookup_key}"))
        })?;
        self.prices
            .write()
            .await
            .insert(lookup_key.to_string(), (price.clone(), now));
        Ok(price)
    }

    async fn prices(&self, lookup_keys: &[&str]) -> Result<Vec<Price>, ApiError> {
        let now = self.clock.now_secs();
        if let Some((cached, at)) = &*self.listed_prices.read().await
            && now - at < PRICE_CACHE_SECS
        {
            return Ok(cached.clone());
        }
        // Stripe takes at most 10 lookup keys a request.
        let mut data: Vec<Price> = Vec::new();
        for chunk in lookup_keys.chunks(10) {
            let mut query = Vec::with_capacity(chunk.len() + 2);
            query.push(("active", "true"));
            query.push(("limit", "20"));
            for k in chunk {
                query.push(("lookup_keys[]", k));
            }
            let list: List<Price> = self.get("/v1/prices", &query).await?;
            data.extend(list.data);
        }
        let list = List { data };
        {
            let mut cache = self.prices.write().await;
            for p in &list.data {
                if let Some(k) = &p.lookup_key {
                    cache.insert(k.clone(), (p.clone(), now));
                }
            }
        }
        *self.listed_prices.write().await = Some((list.data.clone(), now));
        Ok(list.data)
    }

    async fn create_customer(&self, account: &str) -> Result<String, ApiError> {
        let c: Created = self
            .post(
                "/v1/customers",
                &[(format!("metadata[{META_ACCOUNT}]"), account.to_string())],
                Some(&format!("camstead-customer-{account}")),
            )
            .await?;
        Ok(c.id)
    }

    async fn create_checkout(&self, req: &CheckoutRequest) -> Result<CheckoutSession, ApiError> {
        self.post("/v1/checkout/sessions", &req.form(), None).await
    }

    async fn create_portal(&self, customer: &str, return_url: &str) -> Result<String, ApiError> {
        let s: Created = self
            .post(
                "/v1/billing_portal/sessions",
                &[
                    ("customer".into(), customer.to_string()),
                    ("return_url".into(), return_url.to_string()),
                ],
                None,
            )
            .await?;
        s.url
            .ok_or_else(|| ApiError::provider(format!("Stripe portal {} has no url", s.id)))
    }

    async fn checkout_session(&self, id: &str) -> Result<CheckoutSession, ApiError> {
        self.get(&format!("/v1/checkout/sessions/{}", path_id(id)?), &[])
            .await
    }

    async fn subscription(&self, id: &str) -> Result<Subscription, ApiError> {
        self.get(&format!("/v1/subscriptions/{}", path_id(id)?), &[])
            .await
    }

    async fn invoice(&self, id: &str) -> Result<Invoice, ApiError> {
        self.get(&format!("/v1/invoices/{}", path_id(id)?), &[])
            .await
    }

    async fn invoice_payments(&self, invoice: &str) -> Result<Vec<InvoicePayment>, ApiError> {
        let list: List<InvoicePayment> = self
            .get(
                "/v1/invoice_payments",
                &[("invoice", path_id(invoice)?), ("limit", "10")],
            )
            .await?;
        Ok(list.data)
    }

    async fn payment_invoice(&self, payment_intent: &str) -> Result<Option<String>, ApiError> {
        let list: List<InvoicePayment> = self
            .get(
                "/v1/invoice_payments",
                &[
                    ("payment[type]", "payment_intent"),
                    ("payment[payment_intent]", path_id(payment_intent)?),
                    ("limit", "1"),
                ],
            )
            .await?;
        Ok(list.data.into_iter().find_map(|p| p.invoice))
    }

    async fn payment_intent(&self, id: &str) -> Result<PaymentIntent, ApiError> {
        self.get(&format!("/v1/payment_intents/{}", path_id(id)?), &[])
            .await
    }

    async fn charge(&self, id: &str) -> Result<Charge, ApiError> {
        self.get(&format!("/v1/charges/{}", path_id(id)?), &[])
            .await
    }

    async fn dispute(&self, id: &str) -> Result<Dispute, ApiError> {
        self.get(&format!("/v1/disputes/{}", path_id(id)?), &[])
            .await
    }

    async fn disputes(&self, charge: &str) -> Result<Vec<Dispute>, ApiError> {
        let list: List<Dispute> = self
            .get(
                "/v1/disputes",
                &[("charge", path_id(charge)?), ("limit", "10")],
            )
            .await?;
        Ok(list.data)
    }
}

// ---- what Stripe's objects mean ----------------------------------------------

/// A formal dispute takes the payment back until it is won; an inquiry
/// (`warning_*`) doesn't.
pub fn dispute_takes_back(status: &str) -> bool {
    matches!(status, "needs_response" | "under_review" | "lost")
}

/// A subscription as a purchase, read at `now` (`contracts/purchases.md`
/// → Stripe): `trialing` → trial, `active` → active, `past_due` → grace,
/// `unpaid` and `paused` → hold, `canceled` and `incomplete_expired` →
/// expired; `incomplete` (the first payment isn't through) is pending.
/// `revoked_at`: the latest invoice's payment was refunded in full or
/// disputed.
pub fn purchase_from_subscription(
    sub: &Subscription,
    revoked_at: Option<i64>,
    now: i64,
) -> Result<VerifiedPurchase, ApiError> {
    let item = sub
        .items
        .data
        .first()
        .ok_or_else(|| ApiError::bad_request("Stripe subscription without items"))?;
    let product = item
        .price
        .lookup_key
        .as_deref()
        .and_then(Product::from_id)
        .filter(|p| p.is_subscription())
        .ok_or_else(|| ApiError::bad_request("Unknown product"))?;
    let (start, end) = (item.current_period_start, item.current_period_end);
    let renews = !sub.cancel_at_period_end && sub.cancel_at.is_none();
    // A failed renewal: paid until the period that failed began.
    let retry_ends = start + RETRY_SECS;
    let (expires_at, trial, renewal) = match sub.status.as_str() {
        "trialing" => (
            sub.trial_end.unwrap_or(end).max(end),
            true,
            Renewal {
                renews,
                grace_until: None,
                hold_until: None,
            },
        ),
        "active" => (
            end,
            false,
            Renewal {
                renews,
                grace_until: None,
                hold_until: None,
            },
        ),
        // Unpaid now: never paid past our clock, even when Stripe's runs
        // ahead (a test clock's periods start in our future).
        "past_due" => (
            start.min(now),
            false,
            Renewal {
                renews,
                grace_until: Some(retry_ends),
                hold_until: Some(retry_ends + HOLD_SECS),
            },
        ),
        "unpaid" | "paused" => (
            start.min(now),
            false,
            Renewal {
                renews,
                grace_until: None,
                hold_until: Some(retry_ends + HOLD_SECS),
            },
        ),
        "canceled" | "incomplete_expired" => (
            sub.ended_at.or(sub.canceled_at).unwrap_or(now).min(now),
            false,
            Renewal {
                renews: false,
                grace_until: None,
                hold_until: None,
            },
        ),
        "incomplete" => return Err(ApiError::new(ErrorCode::PurchasePending)),
        other => {
            return Err(ApiError::bad_request(format!(
                "Unknown subscription status {other}"
            )));
        }
    };
    Ok(VerifiedPurchase {
        store: StoreName::Stripe,
        product,
        transaction_id: sub.latest_invoice.clone().unwrap_or_else(|| sub.id.clone()),
        original_id: sub.id.clone(),
        linked_original_id: None,
        purchased_at: sub.start_date.min(now),
        expires_at: Some(expires_at),
        trial,
        renewal: Some(renewal),
        revoked_at,
        account_token: sub.metadata.get(META_ACCOUNT).cloned(),
        signed_at: now,
        current: true,
        sandbox: !sub.livemode,
    })
}

/// A one-time product's payment intent as a purchase: `succeeded` only
/// (`processing` and `requires_*` are pending).
pub fn purchase_from_payment(
    pi: &PaymentIntent,
    revoked_at: Option<i64>,
    now: i64,
) -> Result<VerifiedPurchase, ApiError> {
    let product = pi
        .metadata
        .get(META_PRODUCT)
        .and_then(|p| Product::from_id(p))
        .filter(|p| !p.is_subscription())
        .ok_or_else(|| ApiError::bad_request("Unknown product"))?;
    match pi.status.as_str() {
        "succeeded" => {}
        "canceled" => return Err(ApiError::bad_request("Payment canceled")),
        _ => return Err(ApiError::new(ErrorCode::PurchasePending)),
    }
    Ok(VerifiedPurchase {
        store: StoreName::Stripe,
        product,
        transaction_id: pi.id.clone(),
        original_id: pi.id.clone(),
        linked_original_id: None,
        purchased_at: pi.created.min(now),
        expires_at: None,
        trial: false,
        renewal: None,
        revoked_at,
        account_token: pi.metadata.get(META_ACCOUNT).cloned(),
        signed_at: now,
        current: true,
        sandbox: !pi.livemode,
    })
}

/// When a charge was taken back: refunded in full, or under a formal
/// dispute that isn't won.
pub async fn charge_revoked(
    api: &dyn StripeApi,
    charge: Option<&str>,
    now: i64,
) -> Result<Option<i64>, ApiError> {
    let Some(id) = charge else {
        return Ok(None);
    };
    let ch = api.charge(id).await?;
    if ch.refunded {
        return Ok(Some(now));
    }
    if ch.disputed
        && api
            .disputes(&ch.id)
            .await?
            .iter()
            .any(|d| dispute_takes_back(&d.status))
    {
        return Ok(Some(now));
    }
    Ok(None)
}

/// Whether the payment of a subscription's latest invoice was taken back.
async fn invoice_revoked(
    api: &dyn StripeApi,
    invoice: &str,
    now: i64,
) -> Result<Option<i64>, ApiError> {
    for paid in api
        .invoice_payments(invoice)
        .await?
        .iter()
        .filter(|p| p.status == "paid")
    {
        if let Some(pi) = &paid.payment.payment_intent {
            let pi = api.payment_intent(pi).await?;
            if let Some(at) = charge_revoked(api, pi.latest_charge.as_deref(), now).await? {
                return Ok(Some(at));
            }
        }
    }
    Ok(None)
}

/// A subscription's state now, from Stripe.
pub async fn read_subscription(
    api: &dyn StripeApi,
    id: &str,
    now: i64,
) -> Result<VerifiedPurchase, ApiError> {
    let sub = api.subscription(id).await?;
    let revoked = match &sub.latest_invoice {
        Some(inv) => invoice_revoked(api, inv, now).await?,
        None => None,
    };
    purchase_from_subscription(&sub, revoked, now)
}

/// A one-time product's payment now, from Stripe.
pub async fn read_payment(
    api: &dyn StripeApi,
    pi: &PaymentIntent,
    now: i64,
) -> Result<VerifiedPurchase, ApiError> {
    let revoked = charge_revoked(api, pi.latest_charge.as_deref(), now).await?;
    purchase_from_payment(pi, revoked, now)
}

/// What a payment belongs to: a one-time product, or a subscription's
/// invoice.
enum Paid {
    OneTime(PaymentIntent),
    Subscription(String),
    Nothing,
}

async fn payment_target(api: &dyn StripeApi, pi: &str) -> Result<Paid, ApiError> {
    let intent = api.payment_intent(pi).await?;
    let one_time = intent
        .metadata
        .get(META_PRODUCT)
        .and_then(|p| Product::from_id(p))
        .is_some_and(|p| !p.is_subscription());
    if one_time {
        return Ok(Paid::OneTime(intent));
    }
    Ok(match api.payment_invoice(pi).await? {
        Some(inv) => match api.invoice(&inv).await?.subscription() {
            Some(sub) => Paid::Subscription(sub.to_string()),
            None => Paid::Nothing,
        },
        None => Paid::Nothing,
    })
}

/// The purchase an event is about, re-read from Stripe now; `None` for an
/// event about nothing we sell (or a session not paid yet).
pub async fn event_purchase(
    api: &dyn StripeApi,
    event: &Event,
    now: i64,
) -> Result<Option<VerifiedPurchase>, ApiError> {
    let obj = &event.data.object;
    let target = match obj.object.as_str() {
        "checkout.session" => {
            let s = api.checkout_session(&obj.id).await?;
            match (s.mode.as_str(), s.subscription, s.payment_intent) {
                ("subscription", Some(sub), _) => Paid::Subscription(sub),
                ("payment", _, Some(pi)) => payment_target(api, &pi).await?,
                _ => Paid::Nothing,
            }
        }
        "subscription" => Paid::Subscription(obj.id.clone()),
        "invoice" => match api.invoice(&obj.id).await?.subscription() {
            Some(sub) => Paid::Subscription(sub.to_string()),
            None => Paid::Nothing,
        },
        "payment_intent" => payment_target(api, &obj.id).await?,
        "charge" => match api.charge(&obj.id).await?.payment_intent {
            Some(pi) => payment_target(api, &pi).await?,
            None => Paid::Nothing,
        },
        "dispute" => {
            let d = api.dispute(&obj.id).await?;
            let pi = match (d.payment_intent, d.charge) {
                (Some(pi), _) => Some(pi),
                (None, Some(ch)) => api.charge(&ch).await?.payment_intent,
                (None, None) => None,
            };
            match pi {
                Some(pi) => payment_target(api, &pi).await?,
                None => Paid::Nothing,
            }
        }
        _ => Paid::Nothing,
    };
    Ok(match target {
        Paid::Subscription(id) => Some(read_subscription(api, &id, now).await?),
        Paid::OneTime(pi) => Some(read_payment(api, &pi, now).await?),
        Paid::Nothing => None,
    })
}

// ---- buying -------------------------------------------------------------------

/// Whether the account may buy `product` through Stripe now: not a plan
/// that already renews (`409 plan_elsewhere` from another store, `409
/// conflict` from Stripe: the portal changes it), nor a second Lifetime
/// Plus.
pub fn check_clash(rows: &[EntRow], product: Product, now: i64) -> Result<(), ApiError> {
    let kind = product.kind();
    match kind {
        Kind::Plus | Kind::Extra => {
            if let Some(r) = rows
                .iter()
                .find(|r| r.kind == kind && r.renewing(now) && r.store != StoreName::Promo)
            {
                return Err(if r.store == StoreName::Stripe {
                    ApiError::with_message(
                        ErrorCode::Conflict,
                        "It already renews: change it in the billing portal",
                    )
                } else {
                    ApiError::new(ErrorCode::PlanElsewhere)
                });
            }
        }
        Kind::Lifetime => {
            if rows.iter().any(|r| r.kind == Kind::Lifetime && r.paid(now)) {
                return Err(ApiError::with_message(
                    ErrorCode::Conflict,
                    "You already have Lifetime Plus",
                ));
            }
        }
        Kind::Topup | Kind::Recording => {}
    }
    Ok(())
}

/// Plus monthly's free month, only for an account that never had Plus or
/// Lifetime Plus in any store (an expired or refunded row still counts).
pub fn trial_days(rows: &[EntRow], product: Product) -> Option<u32> {
    (crate::catalog::has_free_month(product) && !crate::rows::has_had_plan(rows))
        .then_some(TRIAL_DAYS)
}

/// `GET /v1/plans/stripe/prices`: the active Stripe catalogue prices by
/// `lookup_key`.
pub async fn prices(api: &dyn StripeApi) -> Result<camstead_domain::plans::StripePrices, ApiError> {
    let keys: Vec<&str> = crate::catalog::ALL
        .iter()
        .copied()
        .chain(crate::catalog::cloud_products())
        .filter(|p| sold(*p))
        .map(Product::id)
        .collect();
    let list = api.prices(&keys).await?;
    let mut currency: Option<String> = None;
    let mut prices = std::collections::BTreeMap::new();
    for p in list {
        let Some(key) = p.lookup_key.as_deref() else {
            continue;
        };
        if Product::from_id(key).is_none_or(|prod| !sold(prod)) {
            continue;
        }
        let Some(amount) = p.unit_amount.filter(|a| *a >= 0) else {
            continue;
        };
        let cur = p.currency.trim().to_ascii_uppercase();
        if cur.is_empty() {
            continue;
        }
        match &currency {
            None => currency = Some(cur),
            Some(c) if *c != cur => continue,
            Some(_) => {}
        }
        prices.insert(key.to_string(), amount);
    }
    let currency = currency.ok_or_else(|| ApiError::provider("Stripe has no active prices"))?;
    Ok(camstead_domain::plans::StripePrices { currency, prices })
}

/// Where Checkout and the portal send the browser back (mycamstead.com's
/// static pages, ADR 0110; env `STRIPE_SUCCESS_URL`, `STRIPE_CANCEL_URL`,
/// `STRIPE_PORTAL_RETURN_URL`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StripeUrls {
    pub success: String,
    pub cancel: String,
    pub portal_return: String,
}

impl Default for StripeUrls {
    fn default() -> Self {
        Self {
            success: "https://mycamstead.com/plus/done".into(),
            cancel: "https://mycamstead.com/plus/canceled".into(),
            portal_return: "https://mycamstead.com/plus".into(),
        }
    }
}

/// Stripe in the commerce Lambda. Each part is optional (SSM
/// `stripe/api_key`, `stripe/webhook_secret`): without the key, checkout
/// and the portal answer `502 provider_error`; without the secret the
/// webhook answers `401`.
#[derive(Clone, Default)]
pub struct StripeState {
    pub api: Option<Arc<dyn StripeApi>>,
    pub webhook_secret: Option<String>,
    pub urls: StripeUrls,
    /// Who sells: Managed Payments unless the settings say otherwise.
    pub seller: Seller,
    /// The local fake (`make local`, tests): `/_local/stripe/*`.
    pub fake: Option<Arc<crate::fakes::FakeStripe>>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::purchases::merge;
    use crate::rows::tests::{NOW, row};
    use camstead_domain::plans::PlanState;

    const SECRET: &str = "whsec_test_secret";
    const DAY: i64 = 86_400;

    #[test]
    fn signatures() {
        let body = br#"{"id":"evt_1","type":"customer.subscription.updated"}"#;
        let header = sign(body, SECRET, NOW);
        assert!(verify_signature(&header, body, SECRET, NOW).is_ok());
        assert!(verify_signature(&header, body, SECRET, NOW + TOLERANCE_SECS).is_ok());
        // A bad one: another secret, another body, a broken header.
        let other = sign(body, "whsec_other", NOW);
        let bad = verify_signature(&other, body, SECRET, NOW).unwrap_err();
        assert_eq!(bad.code, ErrorCode::BadSignature);
        assert!(verify_signature(&header, b"{}", SECRET, NOW).is_err());
        assert!(verify_signature("v1=abc", body, SECRET, NOW).is_err());
        assert!(verify_signature(&format!("t={NOW}"), body, SECRET, NOW).is_err());
        assert!(verify_signature(&header, body, "", NOW).is_err());
        // Past the tolerance, either way.
        assert!(verify_signature(&header, body, SECRET, NOW + TOLERANCE_SECS + 1).is_err());
        assert!(verify_signature(&header, body, SECRET, NOW - TOLERANCE_SECS - 1).is_err());
        // Several v1 (a secret being rolled) and a v0: any v1 may match.
        let good = header.split_once(",v1=").unwrap().1;
        let several = format!("t={NOW},v1={},v1={good},v0=00ff", "ab".repeat(32));
        assert!(verify_signature(&several, body, SECRET, NOW).is_ok());
        let none_good = format!("t={NOW},v1={},v0={good}", "ab".repeat(32));
        assert!(verify_signature(&none_good, body, SECRET, NOW).is_err());
        // Spaces after commas are fine.
        let spaced = format!("t={NOW}, v1={good}");
        assert!(verify_signature(&spaced, body, SECRET, NOW).is_ok());
    }

    fn sub(status: &str) -> Subscription {
        Subscription {
            id: "sub_1".into(),
            status: status.into(),
            customer: Some("cus_1".into()),
            start_date: NOW - 40 * DAY,
            latest_invoice: Some("in_2".into()),
            metadata: [(META_ACCOUNT.to_string(), "acct-1".to_string())].into(),
            items: List {
                data: vec![SubscriptionItem {
                    price: Price {
                        id: "price_1".into(),
                        lookup_key: Some("plus.monthly".into()),
                        kind: "recurring".into(),
                        ..Price::default()
                    },
                    current_period_start: NOW - 10 * DAY,
                    current_period_end: NOW + 20 * DAY,
                }],
            },
            ..Subscription::default()
        }
    }

    fn state(s: &Subscription, revoked: Option<i64>, at: i64) -> (PlanState, bool) {
        let p = purchase_from_subscription(s, revoked, NOW).unwrap();
        let r = merge(None, &p, NOW);
        (r.state(at), r.renewing(at))
    }

    #[test]
    fn every_subscription_status_maps_to_a_state() {
        let mut t = sub("trialing");
        t.trial_end = Some(NOW + 20 * DAY);
        assert_eq!(state(&t, None, NOW), (PlanState::Trial, true));
        assert_eq!(state(&sub("active"), None, NOW), (PlanState::Active, true));
        // Paid until the failed period began; grace while Stripe retries.
        let p = purchase_from_subscription(&sub("past_due"), None, NOW).unwrap();
        assert_eq!(p.expires_at, Some(NOW - 10 * DAY));
        assert_eq!(state(&sub("past_due"), None, NOW), (PlanState::Grace, true));
        assert_eq!(
            state(&sub("past_due"), None, NOW + 6 * DAY).0,
            PlanState::Hold,
            "retries over and no word from Stripe: hold"
        );
        assert_eq!(state(&sub("unpaid"), None, NOW), (PlanState::Hold, true));
        assert_eq!(state(&sub("paused"), None, NOW).0, PlanState::Hold);
        // Stripe's clock ahead of ours (a test clock, 2026-10-27): the
        // period that failed starts in our future, and unpaid still holds.
        let mut ahead = sub("unpaid");
        ahead.items.data[0].current_period_start = NOW + 30 * DAY;
        ahead.items.data[0].current_period_end = NOW + 60 * DAY;
        let p = purchase_from_subscription(&ahead, None, NOW).unwrap();
        assert_eq!(p.expires_at, Some(NOW));
        assert_eq!(state(&ahead, None, NOW).0, PlanState::Hold);
        ahead.status = "past_due".into();
        assert_eq!(state(&ahead, None, NOW).0, PlanState::Grace);
        let mut c = sub("canceled");
        c.ended_at = Some(NOW - DAY);
        assert_eq!(state(&c, None, NOW), (PlanState::Expired, false));
        assert_eq!(
            state(&sub("incomplete_expired"), None, NOW),
            (PlanState::Expired, false)
        );
        let pending = purchase_from_subscription(&sub("incomplete"), None, NOW).unwrap_err();
        assert_eq!(pending.code, ErrorCode::PurchasePending);
        assert!(purchase_from_subscription(&sub("weird"), None, NOW).is_err());
        // Refunded in full or disputed: revoked (refunded on the wire).
        assert_eq!(
            state(&sub("active"), Some(NOW), NOW),
            (PlanState::Refunded, false)
        );
        // Cancelled in the portal: active until the end, not renewing.
        let mut ending = sub("active");
        ending.cancel_at_period_end = true;
        assert_eq!(state(&ending, None, NOW), (PlanState::Active, false));
        let mut later = sub("active");
        later.cancel_at = Some(NOW + 20 * DAY);
        assert_eq!(state(&later, None, NOW), (PlanState::Active, false));
        // The account and product come from the subscription.
        let p = purchase_from_subscription(&sub("active"), None, NOW).unwrap();
        assert_eq!(
            (p.account_token.as_deref(), p.product, p.store),
            (Some("acct-1"), Product::PlusMonthly, StoreName::Stripe)
        );
        assert_eq!((p.original_id.as_str(), p.current), ("sub_1", true));
        // Not ours: a price without our lookup key, or a one-time one.
        let mut foreign = sub("active");
        foreign.items.data[0].price.lookup_key = Some("plus.lifetime".into());
        assert!(purchase_from_subscription(&foreign, None, NOW).is_err());
        foreign.items.data.clear();
        assert!(purchase_from_subscription(&foreign, None, NOW).is_err());
    }

    #[test]
    fn one_time_payments() {
        let pi = |status: &str, product: &str| PaymentIntent {
            id: "pi_1".into(),
            livemode: true,
            status: status.into(),
            created: NOW,
            metadata: [
                (META_ACCOUNT.to_string(), "acct-1".to_string()),
                (META_PRODUCT.to_string(), product.to_string()),
            ]
            .into(),
            latest_charge: Some("ch_1".into()),
        };
        let p =
            purchase_from_payment(&pi("succeeded", "plus.lifetime.founder"), None, NOW).unwrap();
        assert_eq!(
            (p.product, p.expires_at, p.original_id.as_str()),
            (Product::LifetimeFounder, None, "pi_1")
        );
        assert_eq!(merge(None, &p, NOW).state(NOW), PlanState::Active);
        let p = purchase_from_payment(&pi("succeeded", "plus.lifetime"), Some(NOW), NOW).unwrap();
        assert_eq!(merge(None, &p, NOW).state(NOW), PlanState::Refunded);
        let err =
            purchase_from_payment(&pi("processing", "relay.topup.10"), None, NOW).unwrap_err();
        assert_eq!(err.code, ErrorCode::PurchasePending);
        assert!(purchase_from_payment(&pi("canceled", "relay.topup.10"), None, NOW).is_err());
        assert!(purchase_from_payment(&pi("succeeded", "plus.monthly"), None, NOW).is_err());
        assert!(purchase_from_payment(&pi("succeeded", "nope"), None, NOW).is_err());
    }

    #[test]
    fn disputes_take_back_until_won() {
        for s in ["needs_response", "under_review", "lost"] {
            assert!(dispute_takes_back(s), "{s}");
        }
        for s in [
            "won",
            "warning_needs_response",
            "warning_under_review",
            "warning_closed",
        ] {
            assert!(!dispute_takes_back(s), "{s}");
        }
    }

    #[test]
    fn checkout_forms() {
        let req = CheckoutRequest {
            account: "acct-1".into(),
            customer: "cus_1".into(),
            product: Product::PlusMonthly,
            price: "price_1".into(),
            trial_days: Some(30),
            success_url: "https://mycamstead.com/plus/done".into(),
            cancel_url: "https://mycamstead.com/plus/canceled".into(),
            seller: Seller::Managed,
        };
        let f: HashMap<String, String> = req.form().into_iter().collect();
        for (k, v) in [
            ("mode", "subscription"),
            ("customer", "cus_1"),
            ("client_reference_id", "acct-1"),
            ("metadata[accountId]", "acct-1"),
            ("metadata[productId]", "plus.monthly"),
            ("line_items[0][price]", "price_1"),
            ("line_items[0][quantity]", "1"),
            ("managed_payments[enabled]", "true"),
            ("subscription_data[metadata][accountId]", "acct-1"),
            ("subscription_data[metadata][productId]", "plus.monthly"),
            ("subscription_data[trial_period_days]", "30"),
            ("success_url", "https://mycamstead.com/plus/done"),
        ] {
            assert_eq!(f.get(k).map(String::as_str), Some(v), "{k}");
        }
        // What Managed Payments refuses (its guide; the suffix by a 400 in
        // the sandbox): it does tax and the address itself.
        for k in [
            "automatic_tax[enabled]",
            "customer_update[address]",
            "payment_intent_data[metadata][accountId]",
        ] {
            assert!(!f.contains_key(k), "{k}");
        }
        let one_time = CheckoutRequest {
            product: Product::Topup10,
            trial_days: None,
            ..req.clone()
        };
        let f: HashMap<String, String> = one_time.form().into_iter().collect();
        assert_eq!(f["mode"], "payment");
        assert_eq!(f["managed_payments[enabled]"], "true");
        assert_eq!(f["payment_intent_data[metadata][accountId]"], "acct-1");
        assert_eq!(
            f["payment_intent_data[metadata][productId]"],
            "relay.topup.10"
        );
        assert!(!f.keys().any(|k| k.starts_with("subscription_data")));
        assert!(!f.contains_key("payment_intent_data[statement_descriptor_suffix]"));

        // The studio sells: Managed Payments off outright, Stripe Tax and
        // the address, and a one-time payment's statement suffix.
        let studio = CheckoutRequest {
            seller: Seller::Studio {
                automatic_tax: true,
            },
            ..req.clone()
        };
        let f: HashMap<String, String> = studio.form().into_iter().collect();
        assert_eq!(f["managed_payments[enabled]"], "false");
        assert_eq!(f["automatic_tax[enabled]"], "true");
        assert_eq!(f["customer_update[address]"], "auto");
        assert!(!f.contains_key("payment_intent_data[statement_descriptor_suffix]"));
        let studio_top_up = CheckoutRequest {
            product: Product::Topup10,
            trial_days: None,
            ..studio
        };
        let f: HashMap<String, String> = studio_top_up.form().into_iter().collect();
        assert_eq!(
            f["payment_intent_data[statement_descriptor_suffix]"],
            "CAMSTEAD"
        );
        // Without Stripe Tax (a sandbox with no head office address).
        let untaxed = CheckoutRequest {
            seller: Seller::Studio {
                automatic_tax: false,
            },
            ..req
        };
        let f: HashMap<String, String> = untaxed.form().into_iter().collect();
        assert_eq!(f["managed_payments[enabled]"], "false");
        assert!(!f.contains_key("automatic_tax[enabled]"));
        assert!(!f.contains_key("customer_update[address]"));
    }

    #[test]
    fn the_seller_comes_from_two_settings() {
        assert_eq!(Seller::from_settings(None, None), Seller::Managed);
        assert_eq!(
            Seller::from_settings(Some("true"), Some("false")),
            Seller::Managed
        );
        assert_eq!(
            Seller::from_settings(Some(" weird "), None),
            Seller::Managed
        );
        assert_eq!(
            Seller::from_settings(Some("false"), None),
            Seller::Studio {
                automatic_tax: true
            }
        );
        assert_eq!(
            Seller::from_settings(Some("0"), Some("No")),
            Seller::Studio {
                automatic_tax: false
            }
        );
        assert_eq!(Seller::default().label(), "managed");
        assert_eq!(
            Seller::Studio {
                automatic_tax: false
            }
            .label(),
            "studio-no-tax"
        );
        // A statement holds 22 characters, the shortened prefix included
        // (the sandbox's one-time payment read `LIGHTNING ST* CAMSTEAD`).
        assert!(format!("LIGHTNING ST* {STATEMENT_SUFFIX}").len() <= 22);
    }

    #[test]
    fn a_plan_that_renews_elsewhere_is_refused() {
        let apple = row(Product::PlusMonthly, "o1");
        let err = check_clash(std::slice::from_ref(&apple), Product::PlusYearly, NOW).unwrap_err();
        assert_eq!(err.code, ErrorCode::PlanElsewhere);
        let mut on_stripe = apple.clone();
        on_stripe.store = StoreName::Stripe;
        let err = check_clash(&[on_stripe], Product::PlusMonthly, NOW).unwrap_err();
        assert_eq!(err.code, ErrorCode::Conflict);
        // Not renewing any more (cancelled in the store): fine.
        let mut ending = apple.clone();
        ending.renews = false;
        assert!(check_clash(&[ending], Product::PlusMonthly, NOW).is_ok());
        // Another family is fine; Extra relay clashes with Extra relay.
        assert!(check_clash(std::slice::from_ref(&apple), Product::Extra(25), NOW).is_ok());
        let extra = row(Product::Extra(50), "x1");
        assert_eq!(
            check_clash(&[extra], Product::Extra(100), NOW)
                .unwrap_err()
                .code,
            ErrorCode::PlanElsewhere
        );
        // The App Review promo never blocks; top-ups never clash.
        let mut promo = apple.clone();
        promo.store = StoreName::Promo;
        assert!(check_clash(&[promo], Product::PlusMonthly, NOW).is_ok());
        assert!(check_clash(std::slice::from_ref(&apple), Product::Topup10, NOW).is_ok());
        // A second Lifetime Plus.
        let life = row(Product::LifetimeFounder, "l1");
        assert_eq!(
            check_clash(&[life], Product::Lifetime, NOW)
                .unwrap_err()
                .code,
            ErrorCode::Conflict
        );
    }

    #[test]
    fn the_free_month_only_for_accounts_that_never_had_plus() {
        assert_eq!(trial_days(&[], Product::PlusMonthly), Some(TRIAL_DAYS));
        assert_eq!(trial_days(&[], Product::PlusYearly), None);
        let mut old = row(Product::PlusYearly, "o1");
        old.store = StoreName::Google;
        old.expires_at = Some(NOW - 100 * DAY);
        assert_eq!(trial_days(&[old], Product::PlusMonthly), None);
        let extra = row(Product::Extra(25), "x1");
        assert_eq!(trial_days(&[extra], Product::PlusMonthly), Some(TRIAL_DAYS));
        assert!(!sold(Product::Recording(129)));
        assert!(sold(Product::Topup10));
    }

    /// The client against a stand-in for api.stripe.com: the version
    /// header, the key, the query and form shapes, Stripe's answers
    /// (shaped as in its API reference) and its errors.
    #[tokio::test]
    async fn the_http_client_speaks_stripes_api() {
        use camstead_platform::clock::FakeClock;
        use wiremock::matchers::{body_string_contains, header, method, path, query_param};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        let clock = Arc::new(FakeClock::at_rfc3339("2026-10-26T12:00:00Z"));
        let api = HttpStripe::new("rk_test_key", server.uri(), clock.clone()).unwrap();
        Mock::given(method("GET"))
            .and(path("/v1/prices"))
            .and(query_param("lookup_keys[]", "plus.monthly"))
            .and(query_param("active", "true"))
            .and(header("stripe-version", API_VERSION))
            .and(header("authorization", "Bearer rk_test_key"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "object": "list", "url": "/v1/prices", "has_more": false,
                "data": [{"id": "price_1", "object": "price", "lookup_key": "plus.monthly",
                    "type": "recurring", "unit_amount": 199, "currency": "usd",
                    "recurring": {"interval": "month", "interval_count": 1}}]
            })))
            .expect(1)
            .mount(&server)
            .await;
        assert_eq!(api.price("plus.monthly").await.unwrap().id, "price_1");
        // Cached: the second lookup doesn't call Stripe (`expect(1)`).
        assert_eq!(api.price("plus.monthly").await.unwrap().kind, "recurring");

        Mock::given(method("POST"))
            .and(path("/v1/checkout/sessions"))
            .and(body_string_contains("mode=subscription"))
            .and(body_string_contains("managed_payments%5Benabled%5D=true"))
            .and(body_string_contains(
                "subscription_data%5Bmetadata%5D%5BaccountId%5D=acct-1",
            ))
            // The sandbox's answer (2026-10-27): Managed Payments on, and
            // Stripe's own tax with it.
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "id": "cs_test_1", "object": "checkout.session", "mode": "subscription",
                "status": "open", "url": "https://checkout.stripe.com/c/pay/cs_test_1",
                "client_reference_id": "acct-1", "metadata": {"accountId": "acct-1"},
                "subscription": null, "payment_intent": null,
                "automatic_tax": {"enabled": true, "liability": null, "provider": null, "status": null},
                "managed_payments": {"enabled": true}
            })))
            .mount(&server)
            .await;
        let s = api
            .create_checkout(&CheckoutRequest {
                account: "acct-1".into(),
                customer: "cus_1".into(),
                product: Product::PlusMonthly,
                price: "price_1".into(),
                trial_days: None,
                success_url: "https://mycamstead.com/plus/done".into(),
                cancel_url: "https://mycamstead.com/plus/canceled".into(),
                seller: Seller::Managed,
            })
            .await
            .unwrap();
        assert_eq!(
            s.url.as_deref(),
            Some("https://checkout.stripe.com/c/pay/cs_test_1")
        );
        assert_eq!(s.managed_payments, Some(ManagedPayments { enabled: true }));
        // Its refusal of a suffix with Managed Payments comes back as a 502
        // (Stripe's message goes to the log only).
        Mock::given(method("POST"))
            .and(path("/v1/checkout/sessions"))
            .and(body_string_contains("statement_descriptor_suffix"))
            .respond_with(ResponseTemplate::new(400).set_body_json(serde_json::json!({
                "error": {"type": "invalid_request_error",
                    "message": "You cannot use payment_intent_data.statement_descriptor_suffix with Managed Payments."}
            })))
            .with_priority(1)
            .mount(&server)
            .await;
        let err = api
            .create_checkout(&CheckoutRequest {
                account: "acct-1".into(),
                customer: "cus_1".into(),
                product: Product::Topup10,
                price: "price_2".into(),
                trial_days: None,
                success_url: "https://mycamstead.com/plus/done".into(),
                cancel_url: "https://mycamstead.com/plus/canceled".into(),
                seller: Seller::Studio {
                    automatic_tax: false,
                },
            })
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::ProviderError);

        Mock::given(method("POST"))
            .and(path("/v1/customers"))
            .and(header("idempotency-key", "camstead-customer-acct-1"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"id": "cus_1", "object": "customer"})),
            )
            .mount(&server)
            .await;
        assert_eq!(api.create_customer("acct-1").await.unwrap(), "cus_1");

        // A subscription as the API reference shows it (period on the item).
        Mock::given(method("GET"))
            .and(path("/v1/subscriptions/sub_1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "id": "sub_1", "object": "subscription", "status": "active",
                "customer": "cus_1", "cancel_at_period_end": false, "cancel_at": null,
                "canceled_at": null, "ended_at": null, "trial_end": null, "trial_start": null,
                "start_date": 1_791_000_000, "latest_invoice": "in_1",
                "metadata": {"accountId": "acct-1", "productId": "plus.monthly"},
                "items": {"object": "list", "data": [{
                    "id": "si_1", "object": "subscription_item",
                    "current_period_start": 1_791_000_000, "current_period_end": 1_793_592_000,
                    "price": {"id": "price_1", "object": "price", "lookup_key": "plus.monthly", "type": "recurring"}
                }]}
            })))
            .mount(&server)
            .await;
        let sub = api.subscription("sub_1").await.unwrap();
        let p = purchase_from_subscription(&sub, None, 1_791_100_000).unwrap();
        assert_eq!(
            (p.product, p.expires_at, p.account_token.as_deref()),
            (Product::PlusMonthly, Some(1_793_592_000), Some("acct-1"))
        );

        // An invoice's subscription is under `parent` (since 2025-03-31).
        Mock::given(method("GET"))
            .and(path("/v1/invoices/in_1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "id": "in_1", "object": "invoice", "status": "paid",
                "parent": {"type": "subscription_details", "quote_details": null,
                    "subscription_details": {"subscription": "sub_1", "metadata": {}}}
            })))
            .mount(&server)
            .await;
        assert_eq!(
            api.invoice("in_1").await.unwrap().subscription(),
            Some("sub_1")
        );
        Mock::given(method("GET"))
            .and(path("/v1/invoice_payments"))
            .and(query_param("payment[payment_intent]", "pi_1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "object": "list", "data": [{"id": "inpay_1", "object": "invoice_payment",
                    "invoice": "in_1", "status": "paid", "is_default": true,
                    "payment": {"type": "payment_intent", "payment_intent": "pi_1"}}]
            })))
            .mount(&server)
            .await;
        assert_eq!(
            api.payment_invoice("pi_1").await.unwrap().as_deref(),
            Some("in_1")
        );

        // Stripe's errors: a missing object is 404; the rest are 502.
        Mock::given(method("GET"))
            .and(path("/v1/charges/ch_missing"))
            .respond_with(ResponseTemplate::new(404).set_body_json(serde_json::json!({
                "error": {"type": "invalid_request_error", "code": "resource_missing",
                    "message": "No such charge: 'ch_missing'"}
            })))
            .mount(&server)
            .await;
        assert_eq!(
            api.charge("ch_missing").await.unwrap_err().code,
            ErrorCode::NotFound
        );
        Mock::given(method("GET"))
            .and(path("/v1/disputes"))
            .respond_with(ResponseTemplate::new(401).set_body_json(serde_json::json!({
                "error": {"type": "invalid_request_error", "message": "Invalid API Key provided"}
            })))
            .mount(&server)
            .await;
        assert_eq!(
            api.disputes("ch_1").await.unwrap_err().code,
            ErrorCode::ProviderError
        );
        // Ids never reach a path unchecked.
        assert_eq!(
            api.subscription("sub_1/../x").await.unwrap_err().code,
            ErrorCode::BadRequest
        );
    }

    #[test]
    fn expandable_ids_parse_as_ids() {
        let s: CheckoutSession = serde_json::from_value(serde_json::json!({
            "id": "cs_1", "mode": "subscription", "metadata": null,
            "subscription": {"id": "sub_1", "object": "subscription"},
            "payment_intent": null
        }))
        .unwrap();
        assert_eq!(
            (s.subscription.as_deref(), s.payment_intent),
            (Some("sub_1"), None)
        );
        assert!(path_id("sub_1AbC").is_ok());
        assert!(path_id("../charges").is_err());
        assert!(path_id("").is_err());
    }
}
