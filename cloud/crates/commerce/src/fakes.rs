//! The local fake store (`make local`, `CAMSTEAD_DEV=1`; never deployed):
//! `fake:<base64 JSON>` purchases and `POST /_local/store/notify`
//! (`contracts/purchases.md` → Local development).
//!
//! [`FakeStripe`]: Stripe in memory, for the local server and the tests.
//! `/_local/stripe/*` pays a Checkout Session and changes what it made
//! (renewals, failed payments, cancels, refunds, disputes), then delivers
//! the events Stripe would send, signed, to the real webhook handler.

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use base64::Engine as _;
use camstead_platform::Response;
use camstead_platform::body::json;
use camstead_platform::error::ApiError;
use camstead_platform::ids::{new_ulid, sha256_hex};
use camstead_platform::router::Ctx;
use serde::Deserialize;

use crate::CommerceState;
use crate::catalog::Product;
use crate::google::token_key;
use crate::purchases::{StoreUpdate, VerifiedPurchase};
use crate::rows::StoreName;
use crate::stripe::{
    Charge, CheckoutRequest, CheckoutSession, Dispute, Invoice, InvoiceParent, InvoicePayment,
    InvoicePaymentRef, List, META_ACCOUNT, META_PRODUCT, ManagedPayments, PaymentIntent, Price,
    Seller, StripeApi, StripeState, StripeUrls, Subscription, SubscriptionDetails,
    SubscriptionItem,
};

pub const PREFIX: &str = "fake:";

fn decode(encoded: &str) -> Result<serde_json::Value, ApiError> {
    let e = base64::engine::general_purpose::STANDARD;
    let u = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let bytes = e
        .decode(encoded)
        .or_else(|_| u.decode(encoded.trim_end_matches('=')))
        .map_err(|_| ApiError::bad_request("Invalid fake purchase"))?;
    serde_json::from_slice(&bytes).map_err(|_| ApiError::bad_request("Invalid fake purchase"))
}

/// RFC 3339 string or epoch milliseconds.
fn when(v: Option<&serde_json::Value>) -> Option<i64> {
    match v? {
        serde_json::Value::Number(n) => n.as_i64().map(|ms| ms / 1000),
        serde_json::Value::String(s) => chrono::DateTime::parse_from_rfc3339(s)
            .ok()
            .map(|d| d.timestamp()),
        _ => None,
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FakeApple {
    product_id: String,
    #[serde(default)]
    transaction_id: Option<String>,
    #[serde(default)]
    original_transaction_id: Option<String>,
    #[serde(default)]
    app_account_token: Option<String>,
    #[serde(default)]
    purchase_date: Option<serde_json::Value>,
    #[serde(default)]
    expires_date: Option<serde_json::Value>,
    #[serde(default)]
    trial: bool,
}

/// `fake:` signed transactions.
pub fn apple(encoded: &str, now: i64) -> Result<VerifiedPurchase, ApiError> {
    let f: FakeApple = serde_json::from_value(decode(encoded)?)
        .map_err(|_| ApiError::bad_request("Invalid fake purchase"))?;
    let product =
        Product::from_id(&f.product_id).ok_or_else(|| ApiError::bad_request("Unknown product"))?;
    let transaction_id = f
        .transaction_id
        .unwrap_or_else(|| format!("fake-{}", camstead_platform::ids::new_ulid()));
    let purchased_at = when(f.purchase_date.as_ref()).unwrap_or(now);
    Ok(VerifiedPurchase {
        store: StoreName::Apple,
        product,
        original_id: f
            .original_transaction_id
            .unwrap_or_else(|| transaction_id.clone()),
        transaction_id,
        linked_original_id: None,
        purchased_at,
        expires_at: when(f.expires_date.as_ref())
            .or_else(|| product.period_secs().map(|p| purchased_at + p)),
        trial: f.trial,
        renewal: None,
        revoked_at: None,
        account_token: f.app_account_token,
        signed_at: now,
        current: false,
        sandbox: true,
    })
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FakeGoogle {
    #[serde(default)]
    order_id: Option<String>,
    #[serde(default)]
    obfuscated_account_id: Option<String>,
    #[serde(default)]
    expiry_time: Option<serde_json::Value>,
    #[serde(default)]
    trial: bool,
    #[serde(default)]
    linked_purchase_token: Option<String>,
}

/// `fake:` purchase tokens (the product comes from the request).
pub fn google(product_id: &str, token: &str, now: i64) -> Result<VerifiedPurchase, ApiError> {
    let product =
        Product::from_id(product_id).ok_or_else(|| ApiError::bad_request("Unknown product"))?;
    let rest = token.strip_prefix(PREFIX).unwrap_or(token);
    let f: FakeGoogle = if rest.is_empty() {
        FakeGoogle::default()
    } else {
        serde_json::from_value(decode(rest)?)
            .map_err(|_| ApiError::bad_request("Invalid fake purchase"))?
    };
    let key = token_key(token);
    Ok(VerifiedPurchase {
        store: StoreName::Google,
        product,
        transaction_id: f
            .order_id
            .unwrap_or_else(|| format!("GPA.fake-{}", &key[..16])),
        original_id: key,
        linked_original_id: f.linked_purchase_token.as_deref().map(token_key),
        purchased_at: now,
        expires_at: if product.is_subscription() {
            when(f.expiry_time.as_ref()).or_else(|| product.period_secs().map(|p| now + p))
        } else {
            None
        },
        trial: f.trial,
        renewal: None,
        revoked_at: None,
        account_token: f.obfuscated_account_id,
        signed_at: now,
        current: true,
        sandbox: true,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NotifyRequest {
    store: String,
    /// Apple: the original transaction id (fake purchases: the
    /// `originalTransactionId` or transaction id sent).
    #[serde(default)]
    original_transaction_id: Option<String>,
    /// Google: the purchase token as sent (hashed here).
    #[serde(default)]
    purchase_token: Option<String>,
    event: String,
    #[serde(default)]
    expires_date: Option<String>,
}

/// `POST /_local/store/notify`: a store notification for a purchase
/// already sent. 404 unless the fake store is on.
pub async fn notify(ctx: Ctx<CommerceState>) -> Result<Response, ApiError> {
    let st = &ctx.state;
    if !st.config.fake_store {
        return Err(ApiError::not_found());
    }
    let req: NotifyRequest = ctx.json()?;
    let store =
        StoreName::parse(&req.store).ok_or_else(|| ApiError::bad_request("Unknown store"))?;
    let original_id = match (&req.original_transaction_id, &req.purchase_token) {
        (Some(o), _) => o.clone(),
        (None, Some(t)) => token_key(t),
        (None, None) => {
            return Err(ApiError::bad_request(
                "originalTransactionId or purchaseToken required",
            ));
        }
    };
    let now = st.commerce.clock.now_secs();
    let expires = req
        .expires_date
        .as_deref()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.timestamp());
    let update = match req.event.as_str() {
        "renew" => StoreUpdate::Renewed {
            expires_at: expires.unwrap_or(now + 30 * 86_400),
        },
        "cancel" => StoreUpdate::Renews(false),
        "grace" => StoreUpdate::Grace {
            until: expires.unwrap_or(now + 16 * 86_400),
        },
        "hold" => StoreUpdate::Hold {
            until: expires.unwrap_or(now + 60 * 86_400),
        },
        "expire" => StoreUpdate::Expired,
        "refund" => StoreUpdate::Refunded,
        "restore" => StoreUpdate::RefundReversed,
        _ => return Err(ApiError::bad_request("Unknown event")),
    };
    st.commerce.update(store, &original_id, update).await?;
    json(&serde_json::json!({ "ok": true }))
}

// ---- the fake Stripe ---------------------------------------------------------

/// The fake Stripe's webhook secret: its deliveries are signed and checked
/// like Stripe's.
pub const FAKE_STRIPE_SECRET: &str = "whsec_camstead_local_fake";

const DAY: i64 = 86_400;

/// An event the fake Stripe sends: its type and its object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeEvent {
    pub kind: &'static str,
    pub object: &'static str,
    pub id: String,
}

impl FakeEvent {
    fn new(kind: &'static str, object: &'static str, id: &str) -> Self {
        Self {
            kind,
            object,
            id: id.to_string(),
        }
    }
}

#[derive(Default)]
struct FakeState {
    sessions: HashMap<String, (CheckoutSession, CheckoutRequest)>,
    subscriptions: HashMap<String, Subscription>,
    invoices: HashMap<String, Invoice>,
    /// invoice → what paid it.
    invoice_payments: HashMap<String, Vec<InvoicePayment>>,
    /// payment intent → the invoice it paid.
    paid_invoice: HashMap<String, String>,
    intents: HashMap<String, PaymentIntent>,
    charges: HashMap<String, Charge>,
    disputes: HashMap<String, Dispute>,
    /// Delivered events' bodies, for `/_local/stripe/resend`.
    events: HashMap<String, Vec<u8>>,
}

/// Stripe in memory. Ids are unique across restarts (ULIDs): the local
/// server's purchases live on in DynamoDB Local.
pub struct FakeStripe {
    base_url: String,
    state: Mutex<FakeState>,
}

fn fake_id(prefix: &str) -> String {
    format!("{prefix}_fake{}", new_ulid())
}

fn not_found() -> ApiError {
    ApiError::not_found()
}

impl FakeStripe {
    /// `base_url`: where the local server answers (Checkout URLs point at
    /// its `/_local/stripe/checkout/{id}`).
    pub fn new(base_url: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            state: Mutex::new(FakeState::default()),
        }
    }

    /// Stripe for the commerce state: this fake, its secret, `urls`.
    pub fn state(base_url: impl Into<String>, urls: StripeUrls) -> StripeState {
        let fake = std::sync::Arc::new(Self::new(base_url));
        StripeState {
            api: Some(fake.clone()),
            webhook_secret: Some(FAKE_STRIPE_SECRET.into()),
            urls,
            seller: Seller::default(),
            fake: Some(fake),
        }
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, FakeState>, ApiError> {
        self.state
            .lock()
            .map_err(|_| ApiError::internal("fake Stripe lock"))
    }

    /// What the cloud asked for a session (tests).
    pub fn checkout_request(&self, session: &str) -> Result<CheckoutRequest, ApiError> {
        self.lock()?
            .sessions
            .get(session)
            .map(|(_, req)| req.clone())
            .ok_or_else(not_found)
    }

    /// The buyer pays a Checkout Session: a subscription (trialing when
    /// the session has a trial) or a one-time payment.
    pub fn pay(&self, session: &str, now: i64) -> Result<Vec<FakeEvent>, ApiError> {
        let mut st = self.lock()?;
        let (s, req) = st.sessions.get(session).cloned().ok_or_else(not_found)?;
        if s.status.as_deref() == Some("complete") {
            return Ok(Vec::new());
        }
        let meta: HashMap<String, String> = [
            (META_ACCOUNT.to_string(), req.account.clone()),
            (META_PRODUCT.to_string(), req.product.id().to_string()),
        ]
        .into();
        let mut done = s.clone();
        done.status = Some("complete".into());
        if req.product.is_subscription() {
            let sub_id = fake_id("sub");
            let trial = req.trial_days.map(|d| i64::from(d) * DAY);
            let period = trial.unwrap_or_else(|| req.product.period_secs().unwrap_or(30 * DAY));
            let invoice = new_invoice(&mut st, &sub_id, trial.is_none(), now);
            st.subscriptions.insert(
                sub_id.clone(),
                Subscription {
                    id: sub_id.clone(),
                    status: if trial.is_some() {
                        "trialing"
                    } else {
                        "active"
                    }
                    .into(),
                    customer: Some(req.customer.clone()),
                    trial_end: trial.map(|t| now + t),
                    start_date: now,
                    latest_invoice: Some(invoice),
                    metadata: meta,
                    items: List {
                        data: vec![SubscriptionItem {
                            price: price_for(req.product),
                            current_period_start: now,
                            current_period_end: now + period,
                        }],
                    },
                    ..Subscription::default()
                },
            );
            done.subscription = Some(sub_id);
        } else {
            done.payment_intent = Some(new_payment(&mut st, meta, now));
        }
        st.sessions.insert(session.to_string(), (done, req));
        Ok(vec![FakeEvent::new(
            "checkout.session.completed",
            "checkout.session",
            session,
        )])
    }

    /// What Stripe would do to a subscription (`sub_…`) or a one-time
    /// payment (`pi_…`): `renew`, `past_due`, `unpaid`, `cancel` (at the
    /// period's end), `resume`, `expire` (canceled now), `refund`,
    /// `dispute`, `dispute_won`, `dispute_lost`.
    pub fn change(&self, id: &str, event: &str, now: i64) -> Result<Vec<FakeEvent>, ApiError> {
        let mut st = self.lock()?;
        let is_sub = st.subscriptions.contains_key(id);
        if !is_sub && !st.intents.contains_key(id) {
            return Err(not_found());
        }
        let updated =
            |id: &str| FakeEvent::new("customer.subscription.updated", "subscription", id);
        let sub_only = || ApiError::bad_request("Only for subscriptions");
        Ok(match event {
            "renew" | "past_due" => {
                if !is_sub {
                    return Err(sub_only());
                }
                let paid = event == "renew";
                let invoice = new_invoice(&mut st, id, paid, now);
                let sub = st.subscriptions.get_mut(id).ok_or_else(not_found)?;
                let product = sub.items.data[0]
                    .price
                    .lookup_key
                    .as_deref()
                    .and_then(Product::from_id)
                    .unwrap_or(Product::PlusMonthly);
                let item = &mut sub.items.data[0];
                item.current_period_start = now;
                item.current_period_end = now + product.period_secs().unwrap_or(30 * DAY);
                sub.status = if paid { "active" } else { "past_due" }.into();
                sub.latest_invoice = Some(invoice.clone());
                let kind = if paid {
                    "invoice.paid"
                } else {
                    "invoice.payment_failed"
                };
                vec![FakeEvent::new(kind, "invoice", &invoice), updated(id)]
            }
            "unpaid" | "cancel" | "resume" | "expire" => {
                let sub = st.subscriptions.get_mut(id).ok_or_else(sub_only)?;
                match event {
                    "unpaid" => sub.status = "unpaid".into(),
                    "cancel" => sub.cancel_at_period_end = true,
                    "resume" => sub.cancel_at_period_end = false,
                    _ => {
                        sub.status = "canceled".into();
                        sub.canceled_at = Some(now);
                        sub.ended_at = Some(now);
                        return Ok(vec![FakeEvent::new(
                            "customer.subscription.deleted",
                            "subscription",
                            id,
                        )]);
                    }
                }
                vec![updated(id)]
            }
            "refund" | "dispute" | "dispute_won" | "dispute_lost" => {
                let charge = paid_charge(&st, id)
                    .ok_or_else(|| ApiError::bad_request("Nothing paid to refund or dispute"))?;
                let pi = st
                    .charges
                    .get(&charge)
                    .and_then(|c| c.payment_intent.clone());
                match event {
                    "refund" => {
                        if let Some(c) = st.charges.get_mut(&charge) {
                            c.refunded = true;
                        }
                        vec![FakeEvent::new("charge.refunded", "charge", &charge)]
                    }
                    "dispute" => {
                        let d = fake_id("dp");
                        st.disputes.insert(
                            d.clone(),
                            Dispute {
                                id: d.clone(),
                                status: "needs_response".into(),
                                charge: Some(charge.clone()),
                                payment_intent: pi,
                            },
                        );
                        if let Some(c) = st.charges.get_mut(&charge) {
                            c.disputed = true;
                        }
                        vec![FakeEvent::new("charge.dispute.created", "dispute", &d)]
                    }
                    _ => {
                        let status = if event == "dispute_won" {
                            "won"
                        } else {
                            "lost"
                        };
                        let mut closed = Vec::new();
                        for d in st
                            .disputes
                            .values_mut()
                            .filter(|d| d.charge.as_deref() == Some(charge.as_str()))
                        {
                            d.status = status.into();
                            closed.push(FakeEvent::new("charge.dispute.closed", "dispute", &d.id));
                        }
                        closed
                    }
                }
            }
            _ => return Err(ApiError::bad_request("Unknown event")),
        })
    }

    /// A Stripe event's body for `e`, remembered for a resend.
    pub fn event_body(&self, e: &FakeEvent, now: i64) -> Result<(String, Vec<u8>), ApiError> {
        let id = fake_id("evt");
        let body = serde_json::to_vec(&serde_json::json!({
            "id": id, "object": "event", "type": e.kind, "created": now,
            "livemode": false, "api_version": crate::stripe::API_VERSION,
            "data": { "object": { "id": e.id, "object": e.object } },
        }))
        .map_err(ApiError::internal)?;
        self.lock()?.events.insert(id.clone(), body.clone());
        Ok((id, body))
    }

    /// A delivered event's body, to send again.
    pub fn delivered(&self, event_id: &str) -> Result<Vec<u8>, ApiError> {
        self.lock()?
            .events
            .get(event_id)
            .cloned()
            .ok_or_else(not_found)
    }
}

fn us_cents(product: Product) -> i64 {
    match product {
        Product::PlusMonthly => 249,
        Product::PlusYearly => 1999,
        Product::Lifetime => 7999,
        Product::LifetimeFounder => 5999,
        Product::Extra(25) => 249,
        Product::Extra(50) => 499,
        Product::Extra(100) => 999,
        Product::Topup10 => 99,
        Product::Cloud(t, y) => i64::from(crate::catalog::cloud_cents(t, y)),
        Product::Extra(_) | Product::Recording(_) => 0,
    }
}

fn price_for(product: Product) -> Price {
    Price {
        id: format!("price_fake_{}", product.id().replace('.', "_")),
        lookup_key: Some(product.id().into()),
        kind: if product.is_subscription() {
            "recurring"
        } else {
            "one_time"
        }
        .into(),
        unit_amount: Some(us_cents(product)),
        currency: "usd".into(),
    }
}

/// A paid payment intent with its charge.
fn new_payment(st: &mut FakeState, metadata: HashMap<String, String>, now: i64) -> String {
    let (pi, ch) = (fake_id("pi"), fake_id("ch"));
    st.charges.insert(
        ch.clone(),
        Charge {
            id: ch.clone(),
            payment_intent: Some(pi.clone()),
            ..Charge::default()
        },
    );
    st.intents.insert(
        pi.clone(),
        PaymentIntent {
            id: pi.clone(),
            livemode: false,
            status: "succeeded".into(),
            created: now,
            metadata,
            latest_charge: Some(ch),
        },
    );
    pi
}

/// A subscription's invoice, paid (with its payment) or left open.
fn new_invoice(st: &mut FakeState, sub: &str, paid: bool, now: i64) -> String {
    let id = fake_id("in");
    st.invoices.insert(
        id.clone(),
        Invoice {
            id: id.clone(),
            status: Some(if paid { "paid" } else { "open" }.into()),
            parent: Some(InvoiceParent {
                subscription_details: Some(SubscriptionDetails {
                    subscription: Some(sub.to_string()),
                }),
            }),
        },
    );
    let mut payments = Vec::new();
    if paid {
        // A subscription's payment intents carry no metadata of ours.
        let pi = new_payment(st, HashMap::new(), now);
        st.paid_invoice.insert(pi.clone(), id.clone());
        payments.push(InvoicePayment {
            invoice: Some(id.clone()),
            status: "paid".into(),
            payment: InvoicePaymentRef {
                kind: "payment_intent".into(),
                payment_intent: Some(pi),
            },
        });
    }
    st.invoice_payments.insert(id.clone(), payments);
    id
}

/// The charge that paid a one-time payment, or a subscription's latest
/// invoice.
fn paid_charge(st: &FakeState, id: &str) -> Option<String> {
    let pi = match st.subscriptions.get(id) {
        Some(sub) => st
            .invoice_payments
            .get(sub.latest_invoice.as_deref()?)?
            .iter()
            .find(|p| p.status == "paid")?
            .payment
            .payment_intent
            .clone()?,
        None => id.to_string(),
    };
    st.intents.get(&pi)?.latest_charge.clone()
}

#[async_trait]
impl StripeApi for FakeStripe {
    async fn price(&self, lookup_key: &str) -> Result<Price, ApiError> {
        Product::from_id(lookup_key)
            .filter(|p| crate::stripe::sold(*p))
            .map(price_for)
            .ok_or_else(|| ApiError::provider(format!("Stripe has no active price {lookup_key}")))
    }

    async fn prices(&self, lookup_keys: &[&str]) -> Result<Vec<Price>, ApiError> {
        Ok(lookup_keys
            .iter()
            .filter_map(|k| Product::from_id(k))
            .filter(|p| crate::stripe::sold(*p))
            .map(price_for)
            .collect())
    }

    async fn create_customer(&self, account: &str) -> Result<String, ApiError> {
        Ok(format!("cus_fake{}", &sha256_hex(account)[..16]))
    }

    async fn create_checkout(&self, req: &CheckoutRequest) -> Result<CheckoutSession, ApiError> {
        // What real Stripe refused in the sandbox (2026-10-27): a suffix
        // with Managed Payments (and, per its guide, Stripe Tax and
        // customer_update, which it does itself).
        let form: HashMap<String, String> = req.form().into_iter().collect();
        let managed = form.get("managed_payments[enabled]").map(String::as_str) != Some("false");
        if managed
            && [
                "payment_intent_data[statement_descriptor_suffix]",
                "automatic_tax[enabled]",
                "customer_update[address]",
            ]
            .iter()
            .any(|k| form.contains_key(*k))
        {
            return Err(ApiError::provider(
                "Stripe /v1/checkout/sessions: 400 invalid_request_error  not allowed with Managed Payments",
            ));
        }
        let id = fake_id("cs");
        let s = CheckoutSession {
            id: id.clone(),
            url: Some(format!("{}/_local/stripe/checkout/{id}", self.base_url)),
            mode: if req.product.is_subscription() {
                "subscription"
            } else {
                "payment"
            }
            .into(),
            status: Some("open".into()),
            client_reference_id: Some(req.account.clone()),
            metadata: [
                (META_ACCOUNT.to_string(), req.account.clone()),
                (META_PRODUCT.to_string(), req.product.id().to_string()),
            ]
            .into(),
            subscription: None,
            payment_intent: None,
            managed_payments: Some(ManagedPayments { enabled: managed }),
        };
        self.lock()?.sessions.insert(id, (s.clone(), req.clone()));
        Ok(s)
    }

    async fn create_portal(&self, customer: &str, _return_url: &str) -> Result<String, ApiError> {
        Ok(format!(
            "{}/_local/stripe/portal?customer={customer}",
            self.base_url
        ))
    }

    async fn checkout_session(&self, id: &str) -> Result<CheckoutSession, ApiError> {
        let st = self.lock()?;
        st.sessions
            .get(id)
            .map(|s| s.0.clone())
            .ok_or_else(not_found)
    }

    async fn subscription(&self, id: &str) -> Result<Subscription, ApiError> {
        self.lock()?
            .subscriptions
            .get(id)
            .cloned()
            .ok_or_else(not_found)
    }

    async fn invoice(&self, id: &str) -> Result<Invoice, ApiError> {
        self.lock()?.invoices.get(id).cloned().ok_or_else(not_found)
    }

    async fn invoice_payments(&self, invoice: &str) -> Result<Vec<InvoicePayment>, ApiError> {
        Ok(self
            .lock()?
            .invoice_payments
            .get(invoice)
            .cloned()
            .unwrap_or_default())
    }

    async fn payment_invoice(&self, payment_intent: &str) -> Result<Option<String>, ApiError> {
        Ok(self.lock()?.paid_invoice.get(payment_intent).cloned())
    }

    async fn payment_intent(&self, id: &str) -> Result<PaymentIntent, ApiError> {
        self.lock()?.intents.get(id).cloned().ok_or_else(not_found)
    }

    async fn charge(&self, id: &str) -> Result<Charge, ApiError> {
        self.lock()?.charges.get(id).cloned().ok_or_else(not_found)
    }

    async fn dispute(&self, id: &str) -> Result<Dispute, ApiError> {
        self.lock()?.disputes.get(id).cloned().ok_or_else(not_found)
    }

    async fn disputes(&self, charge: &str) -> Result<Vec<Dispute>, ApiError> {
        Ok(self
            .lock()?
            .disputes
            .values()
            .filter(|d| d.charge.as_deref() == Some(charge))
            .cloned()
            .collect())
    }
}

// ---- /_local/stripe/* ----------------------------------------------------------

fn fake_stripe(st: &CommerceState) -> Result<&FakeStripe, ApiError> {
    st.stripe.fake.as_deref().ok_or_else(ApiError::not_found)
}

/// Sends the fake's events, signed, through the real webhook handler;
/// answers their ids.
async fn deliver(st: &CommerceState, events: &[FakeEvent]) -> Result<Vec<String>, ApiError> {
    let fake = fake_stripe(st)?;
    let now = st.commerce.clock.now_secs();
    let mut ids = Vec::new();
    for e in events {
        let (id, body) = fake.event_body(e, now)?;
        send(st, &body, now).await?;
        ids.push(id);
    }
    Ok(ids)
}

async fn send(st: &CommerceState, body: &[u8], now: i64) -> Result<(), ApiError> {
    let secret = st
        .stripe
        .webhook_secret
        .as_deref()
        .ok_or_else(ApiError::unauthorized)?;
    let header = crate::stripe::sign(body, secret, now);
    crate::stripe_webhook(st, Some(&header), body).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PayRequest {
    session_id: String,
}

/// `POST /_local/stripe/pay {sessionId}`: the buyer pays.
pub async fn stripe_pay(ctx: Ctx<CommerceState>) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let fake = fake_stripe(st)?;
    let req: PayRequest = ctx.json()?;
    let events = fake.pay(&req.session_id, st.commerce.clock.now_secs())?;
    let ids = deliver(st, &events).await?;
    let s = fake.checkout_session(&req.session_id).await?;
    json(&serde_json::json!({
        "events": ids,
        "subscriptionId": s.subscription,
        "paymentIntentId": s.payment_intent,
    }))
}

/// `GET /_local/stripe/checkout/{id}`: the Checkout URL, paid on opening,
/// then back to the success page (for trying the desktop app locally).
pub async fn stripe_checkout_page(ctx: Ctx<CommerceState>) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let fake = fake_stripe(st)?;
    let id = ctx.param("id")?.to_string();
    let events = fake.pay(&id, st.commerce.clock.now_secs())?;
    deliver(st, &events).await?;
    redirect(&st.stripe.urls.success)
}

/// `GET /_local/stripe/portal`: the portal URL, straight back.
pub async fn stripe_portal_page(ctx: Ctx<CommerceState>) -> Result<Response, ApiError> {
    let st = &ctx.state;
    fake_stripe(st)?;
    redirect(&st.stripe.urls.portal_return)
}

fn redirect(to: &str) -> Result<Response, ApiError> {
    http::Response::builder()
        .status(http::StatusCode::SEE_OTHER)
        .header(http::header::LOCATION, to)
        .body(camstead_platform::body::Body::Empty)
        .map_err(ApiError::internal)
}

#[derive(Deserialize)]
struct ChangeRequest {
    id: String,
    event: String,
}

/// `POST /_local/stripe/event {id, event}`: a change to a subscription or
/// payment ([`FakeStripe::change`]), and its events.
pub async fn stripe_event(ctx: Ctx<CommerceState>) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let fake = fake_stripe(st)?;
    let req: ChangeRequest = ctx.json()?;
    let events = fake.change(&req.id, &req.event, st.commerce.clock.now_secs())?;
    json(&serde_json::json!({ "events": deliver(st, &events).await? }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResendRequest {
    event_id: String,
}

/// `POST /_local/stripe/resend {eventId}`: an event delivered again (as
/// Stripe retries).
pub async fn stripe_resend(ctx: Ctx<CommerceState>) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let body = fake_stripe(st)?.delivered(&ctx.json::<ResendRequest>()?.event_id)?;
    send(st, &body, st.commerce.clock.now_secs()).await?;
    json(&serde_json::json!({ "ok": true }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enc(v: serde_json::Value) -> String {
        base64::engine::general_purpose::STANDARD.encode(v.to_string())
    }

    #[test]
    fn fake_purchases() {
        let p = apple(
            &enc(serde_json::json!({"productId": "plus.monthly", "transactionId": "t1", "appAccountToken": "a", "trial": true})),
            1_000,
        )
        .unwrap();
        assert_eq!(
            (p.original_id.as_str(), p.trial, p.expires_at),
            ("t1", true, Some(1_000 + 30 * 86_400))
        );
        assert_eq!(p.account_token.as_deref(), Some("a"));
        assert!(apple(&enc(serde_json::json!({"productId": "nope"})), 0).is_err());
        let g = google("relay.topup.10", "fake:", 5).unwrap();
        assert_eq!((g.store, g.expires_at), (StoreName::Google, None));
        assert_eq!(g.original_id, token_key("fake:"));
        let g = google(
            "plus.yearly",
            &format!("fake:{}", enc(serde_json::json!({"obfuscatedAccountId": "b", "linkedPurchaseToken": "fake:old"}))),
            5,
        )
        .unwrap();
        assert_eq!(g.linked_original_id, Some(token_key("fake:old")));
        assert_eq!(g.account_token.as_deref(), Some("b"));
    }
}
