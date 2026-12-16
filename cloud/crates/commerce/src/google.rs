//! Google Play: purchases read with the Play Developer API (subscriptionsv2
//! and products), acknowledged and consumed by the cloud, and Real-time
//! developer notifications through a Pub/Sub push subscription whose OIDC
//! token is checked.
//!
//! The service-account key is SSM `google/play_service_account`; its
//! OAuth token is cached until a minute before it expires.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine as _;
use camstead_auth::oidc::{GOOGLE_ISSUERS, GOOGLE_JWKS_URL, OidcVerifier};
use camstead_platform::clock::Clock;
use camstead_platform::error::{ApiError, ErrorCode};
use camstead_platform::ids::sha256_hex;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

use crate::catalog::{PLAY_PLUS, PLAY_RELAY_EXTRA, Product};
use crate::purchases::{Renewal, VerifiedPurchase};
use crate::rows::{HOLD_SECS, StoreName};

pub const PLAY_API: &str = "https://androidpublisher.googleapis.com/androidpublisher/v3";
const SCOPE: &str = "https://www.googleapis.com/auth/androidpublisher";

/// Our key for a Play purchase token (tokens are long and secret-ish).
pub fn token_key(token: &str) -> String {
    sha256_hex(token)
}

/// Play's acknowledgement API paths per kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayKind {
    Subscription,
    Product,
}

// ---- API shapes (only the fields we use) ------------------------------------

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionV2 {
    #[serde(default)]
    pub line_items: Vec<LineItem>,
    #[serde(default)]
    pub subscription_state: String,
    #[serde(default)]
    pub linked_purchase_token: Option<String>,
    #[serde(default)]
    pub acknowledgement_state: Option<String>,
    #[serde(default)]
    pub latest_order_id: Option<String>,
    #[serde(default)]
    pub start_time: Option<String>,
    #[serde(default)]
    pub external_account_identifiers: Option<ExternalIds>,
    #[serde(default)]
    pub test_purchase: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LineItem {
    #[serde(default)]
    pub product_id: String,
    #[serde(default)]
    pub expiry_time: Option<String>,
    #[serde(default)]
    pub auto_renewing_plan: Option<AutoRenewingPlan>,
    #[serde(default)]
    pub offer_details: Option<OfferDetails>,
    #[serde(default)]
    pub offer_phase: Option<serde_json::Value>,
    #[serde(default)]
    pub latest_successful_order_id: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoRenewingPlan {
    #[serde(default)]
    pub auto_renew_enabled: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OfferDetails {
    #[serde(default)]
    pub base_plan_id: String,
    #[serde(default)]
    pub offer_id: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalIds {
    #[serde(default)]
    pub obfuscated_external_account_id: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductPurchase {
    /// 0 purchased, 1 canceled, 2 pending.
    #[serde(default)]
    pub purchase_state: Option<i64>,
    #[serde(default)]
    pub acknowledgement_state: Option<i64>,
    /// 0 yet to be consumed, 1 consumed.
    #[serde(default)]
    pub consumption_state: Option<i64>,
    #[serde(default)]
    pub order_id: Option<String>,
    #[serde(default)]
    pub purchase_time_millis: Option<String>,
    #[serde(default)]
    pub obfuscated_external_account_id: Option<String>,
    /// 0 = Test, 1 = Promo, 2 = Rewarded (`None` = live purchase).
    #[serde(default)]
    pub purchase_type: Option<i64>,
}

fn rfc(ts: &Option<String>) -> Option<i64> {
    ts.as_deref()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.timestamp())
}

fn pending() -> ApiError {
    ApiError::new(ErrorCode::PurchasePending)
}

/// A subscriptionsv2 answer as a purchase, read at `now`.
pub fn purchase_from_subscription(
    token: &str,
    sub: &SubscriptionV2,
    now: i64,
) -> Result<VerifiedPurchase, ApiError> {
    match sub.subscription_state.as_str() {
        "SUBSCRIPTION_STATE_PENDING" => return Err(pending()),
        "SUBSCRIPTION_STATE_PENDING_PURCHASE_CANCELED" => {
            return Err(ApiError::bad_request("Purchase canceled"));
        }
        _ => {}
    }
    let (item, product) = sub
        .line_items
        .iter()
        .find_map(|l| {
            let base = l.offer_details.as_ref().map(|o| o.base_plan_id.as_str())?;
            Product::from_play(&l.product_id, base).map(|p| (l, p))
        })
        .ok_or_else(|| ApiError::bad_request("Unknown subscription plan"))?;
    let expires_at = rfc(&item.expiry_time);
    let state = sub.subscription_state.as_str();
    let trial = item
        .offer_phase
        .as_ref()
        .is_some_and(|p| p.get("freeTrial").is_some())
        || item
            .offer_details
            .as_ref()
            .and_then(|o| o.offer_id.as_deref())
            .is_some_and(|o| o == "free-month");
    let renews = item
        .auto_renewing_plan
        .as_ref()
        .is_some_and(|p| p.auto_renew_enabled);
    let renewal = Renewal {
        renews,
        // During grace Play extends the expiry to the grace period's end.
        grace_until: (state == "SUBSCRIPTION_STATE_IN_GRACE_PERIOD")
            .then_some(expires_at)
            .flatten(),
        hold_until: matches!(
            state,
            "SUBSCRIPTION_STATE_ON_HOLD" | "SUBSCRIPTION_STATE_PAUSED"
        )
        .then(|| expires_at.unwrap_or(now).max(now) + HOLD_SECS),
    };
    Ok(VerifiedPurchase {
        store: StoreName::Google,
        product,
        transaction_id: item
            .latest_successful_order_id
            .clone()
            .or_else(|| sub.latest_order_id.clone())
            .unwrap_or_else(|| format!("tok-{}", &token_key(token)[..24])),
        original_id: token_key(token),
        linked_original_id: sub.linked_purchase_token.as_deref().map(token_key),
        purchased_at: rfc(&sub.start_time).unwrap_or(now),
        expires_at,
        trial,
        renewal: Some(renewal),
        revoked_at: None,
        account_token: sub
            .external_account_identifiers
            .as_ref()
            .and_then(|e| e.obfuscated_external_account_id.clone()),
        signed_at: now,
        current: true,
        sandbox: sub.test_purchase.is_some(),
    })
}

/// A products answer (Lifetime Plus, a top-up) as a purchase.
pub fn purchase_from_product(
    product: Product,
    token: &str,
    p: &ProductPurchase,
    now: i64,
) -> Result<VerifiedPurchase, ApiError> {
    match p.purchase_state {
        Some(0) => {}
        Some(2) => return Err(pending()),
        _ => return Err(ApiError::bad_request("Purchase canceled")),
    }
    Ok(VerifiedPurchase {
        store: StoreName::Google,
        product,
        transaction_id: p
            .order_id
            .clone()
            .unwrap_or_else(|| format!("tok-{}", &token_key(token)[..24])),
        original_id: token_key(token),
        linked_original_id: None,
        purchased_at: p
            .purchase_time_millis
            .as_deref()
            .and_then(|m| m.parse::<i64>().ok())
            .map_or(now, |ms| ms / 1000),
        expires_at: None,
        trial: false,
        renewal: None,
        revoked_at: None,
        account_token: p.obfuscated_external_account_id.clone(),
        signed_at: now,
        current: true,
        sandbox: p.purchase_type == Some(0),
    })
}

// ---- the Play Developer API ---------------------------------------------------

#[async_trait]
pub trait PlayApi: Send + Sync {
    /// `purchases.subscriptionsv2.get`.
    async fn subscription(&self, token: &str) -> Result<SubscriptionV2, ApiError>;
    /// `purchases.products.get` (`product_id` is Play's).
    async fn product(&self, product_id: &str, token: &str) -> Result<ProductPurchase, ApiError>;
    /// Acknowledges a purchase (Play refunds unacknowledged ones after 3 days).
    async fn acknowledge(
        &self,
        kind: PlayKind,
        product_id: &str,
        token: &str,
    ) -> Result<(), ApiError>;
    /// Consumes a top-up so it can be bought again.
    async fn consume(&self, product_id: &str, token: &str) -> Result<(), ApiError>;
}

/// SSM `google/play_service_account`: a service-account key JSON.
#[derive(Debug, Clone, Deserialize)]
pub struct ServiceAccount {
    pub client_email: String,
    pub private_key: String,
    #[serde(default = "default_token_uri")]
    pub token_uri: String,
}

fn default_token_uri() -> String {
    "https://oauth2.googleapis.com/token".into()
}

#[derive(Serialize)]
struct AssertionClaims<'a> {
    iss: &'a str,
    scope: &'a str,
    aud: &'a str,
    iat: i64,
    exp: i64,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    expires_in: i64,
}

/// The Play Developer API for one package.
pub struct PlayClient {
    http: reqwest::Client,
    base: String,
    package: String,
    account: ServiceAccount,
    clock: Arc<dyn Clock>,
    token: RwLock<Option<(String, i64)>>,
}

fn valid_token(token: &str) -> Result<&str, ApiError> {
    if !token.is_empty()
        && token.len() <= 4096
        && !token.contains("..")
        && token != "."
        && token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
    {
        Ok(token)
    } else {
        Err(ApiError::bad_request("Invalid purchaseToken"))
    }
}

impl PlayClient {
    pub fn new(
        account: ServiceAccount,
        package: impl Into<String>,
        base: impl Into<String>,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, ApiError> {
        Ok(Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(8))
                .build()
                .map_err(ApiError::internal)?,
            base: base.into(),
            package: package.into(),
            account,
            clock,
            token: RwLock::new(None),
        })
    }

    async fn access_token(&self) -> Result<String, ApiError> {
        let now = self.clock.now_secs();
        if let Some((t, exp)) = self.token.read().await.clone()
            && exp - 60 > now
        {
            return Ok(t);
        }
        let claims = AssertionClaims {
            iss: &self.account.client_email,
            scope: SCOPE,
            aud: &self.account.token_uri,
            iat: now,
            exp: now + 3600,
        };
        let key = EncodingKey::from_rsa_pem(self.account.private_key.as_bytes())
            .map_err(|e| ApiError::internal(format!("play key: {e}")))?;
        let assertion = jsonwebtoken::encode(&Header::new(Algorithm::RS256), &claims, &key)
            .map_err(|e| ApiError::internal(format!("play assertion: {e}")))?;
        let resp = self
            .http
            .post(&self.account.token_uri)
            .form(&[
                ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
                ("assertion", assertion.as_str()),
            ])
            .send()
            .await
            .map_err(ApiError::provider)?;
        if !resp.status().is_success() {
            return Err(ApiError::provider(format!("play oauth: {}", resp.status())));
        }
        let tok: TokenResponse = resp.json().await.map_err(ApiError::provider)?;
        *self.token.write().await = Some((tok.access_token.clone(), now + tok.expires_in));
        Ok(tok.access_token)
    }

    async fn call(
        &self,
        method: reqwest::Method,
        path: &str,
    ) -> Result<reqwest::Response, ApiError> {
        let token = self.access_token().await?;
        self.http
            .request(
                method,
                format!("{}/applications/{}{path}", self.base, self.package),
            )
            .bearer_auth(token)
            .header(reqwest::header::CONTENT_LENGTH, "0")
            .send()
            .await
            .map_err(ApiError::provider)
    }

    async fn read<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T, ApiError> {
        let resp = self.call(reqwest::Method::GET, path).await?;
        match resp.status().as_u16() {
            200 => resp.json().await.map_err(ApiError::provider),
            // Another package's token, or none at all.
            400 | 404 | 410 => Err(ApiError::bad_request("Unknown Play purchase")),
            s => Err(ApiError::provider(format!("play {path}: {s}"))),
        }
    }

    async fn post(&self, path: &str) -> Result<(), ApiError> {
        let resp = self.call(reqwest::Method::POST, path).await?;
        // 400: already acknowledged / consumed.
        if resp.status().is_success() || resp.status().as_u16() == 400 {
            Ok(())
        } else {
            Err(ApiError::provider(format!(
                "play {path}: {}",
                resp.status()
            )))
        }
    }
}

#[async_trait]
impl PlayApi for PlayClient {
    async fn subscription(&self, token: &str) -> Result<SubscriptionV2, ApiError> {
        let t = valid_token(token)?;
        self.read(&format!("/purchases/subscriptionsv2/tokens/{t}"))
            .await
    }

    async fn product(&self, product_id: &str, token: &str) -> Result<ProductPurchase, ApiError> {
        let t = valid_token(token)?;
        self.read(&format!("/purchases/products/{product_id}/tokens/{t}"))
            .await
    }

    async fn acknowledge(
        &self,
        kind: PlayKind,
        product_id: &str,
        token: &str,
    ) -> Result<(), ApiError> {
        let t = valid_token(token)?;
        let what = match kind {
            PlayKind::Subscription => "subscriptions",
            PlayKind::Product => "products",
        };
        self.post(&format!(
            "/purchases/{what}/{product_id}/tokens/{t}:acknowledge"
        ))
        .await
    }

    async fn consume(&self, product_id: &str, token: &str) -> Result<(), ApiError> {
        let t = valid_token(token)?;
        self.post(&format!(
            "/purchases/products/{product_id}/tokens/{t}:consume"
        ))
        .await
    }
}

/// Reads a Play purchase for one of our products.
pub async fn read_purchase(
    play: &dyn PlayApi,
    product: Product,
    token: &str,
    now: i64,
) -> Result<VerifiedPurchase, ApiError> {
    if product.is_subscription() {
        let sub = play.subscription(token).await?;
        purchase_from_subscription(token, &sub, now)
    } else {
        let p = play.product(product.play().0, token).await?;
        purchase_from_product(product, token, &p, now)
    }
}

/// After the cloud granted it: acknowledge it, and consume a top-up.
/// Failures are logged; Play keeps them pending and the app retries.
pub async fn settle_with_play(play: &dyn PlayApi, p: &VerifiedPurchase, token: &str) {
    let (play_id, base) = p.product.play();
    let res = if base.is_some() {
        play.acknowledge(PlayKind::Subscription, play_id, token)
            .await
    } else if p.product.kind() == crate::catalog::Kind::Topup {
        play.consume(play_id, token).await
    } else {
        play.acknowledge(PlayKind::Product, play_id, token).await
    };
    if let Err(e) = res {
        tracing::warn!(error = %e.message, product = p.product.id(), "Play acknowledge/consume failed; the app will send it again");
    }
}

// ---- Real-time developer notifications ----------------------------------------

/// SSM `google/rtdn`: who may push notifications.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RtdnConfig {
    /// The push subscription's audience (our notifications URL).
    pub audience: String,
    /// The push subscription's service account.
    pub service_account_email: String,
}

/// Checks the Pub/Sub push OIDC token.
pub struct PushAuth {
    verifier: OidcVerifier,
    email: String,
}

impl PushAuth {
    pub fn new(config: &RtdnConfig) -> Self {
        Self::with_jwks(config, GOOGLE_JWKS_URL)
    }

    pub fn with_jwks(config: &RtdnConfig, jwks_url: &str) -> Self {
        Self {
            verifier: OidcVerifier::new(
                jwks_url,
                GOOGLE_ISSUERS.iter().map(|s| s.to_string()).collect(),
                vec![config.audience.clone()],
            ),
            email: config.service_account_email.clone(),
        }
    }

    pub async fn check(&self, bearer: Option<&str>, now: i64) -> Result<(), ApiError> {
        let token = bearer.ok_or_else(ApiError::unauthorized)?;
        let claims = self
            .verifier
            .verify(token, now)
            .await
            .map_err(|_| ApiError::unauthorized())?;
        if claims.email.as_deref() != Some(self.email.to_ascii_lowercase().as_str())
            || !claims.email_verified
        {
            return Err(ApiError::unauthorized());
        }
        Ok(())
    }
}

/// A Pub/Sub push body.
#[derive(Debug, Deserialize)]
pub struct PubSubPush {
    pub message: PubSubMessage,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PubSubMessage {
    #[serde(default)]
    pub data: String,
    #[serde(default)]
    pub message_id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeveloperNotification {
    #[serde(default)]
    pub package_name: String,
    #[serde(default)]
    pub subscription_notification: Option<SubscriptionNotification>,
    #[serde(default)]
    pub one_time_product_notification: Option<OneTimeNotification>,
    #[serde(default)]
    pub voided_purchase_notification: Option<VoidedNotification>,
    #[serde(default)]
    pub test_notification: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionNotification {
    pub notification_type: i64,
    pub purchase_token: String,
}

/// `SUBSCRIPTION_REVOKED`.
pub const SUB_REVOKED: i64 = 12;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OneTimeNotification {
    /// 1 purchased, 2 canceled.
    pub notification_type: i64,
    pub purchase_token: String,
    pub sku: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoidedNotification {
    pub purchase_token: String,
    #[serde(default)]
    pub order_id: Option<String>,
}

impl PubSubPush {
    pub fn notification(&self) -> Result<DeveloperNotification, ApiError> {
        let data = base64::engine::general_purpose::STANDARD
            .decode(&self.message.data)
            .map_err(|_| ApiError::bad_request("Invalid message data"))?;
        serde_json::from_slice(&data).map_err(|_| ApiError::bad_request("Invalid notification"))
    }
}

/// Our product for a one-time Play product id.
pub fn one_time_product(sku: &str) -> Option<Product> {
    Product::from_id(sku).filter(|p| !p.is_subscription())
}

/// True for our subscription products on Play.
pub fn is_play_subscription(id: &str) -> bool {
    matches!(id, PLAY_PLUS | PLAY_RELAY_EXTRA)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: i64 = 1_791_590_400;

    fn sub(state: &str, base: &str, offer: Option<&str>) -> SubscriptionV2 {
        serde_json::from_value(json!({
            "subscriptionState": state,
            "startTime": "2026-10-09T00:00:00Z",
            "latestOrderId": "GPA.1",
            "externalAccountIdentifiers": { "obfuscatedExternalAccountId": "acct" },
            "lineItems": [{ "productId": "plus", "expiryTime": "2026-11-10T00:00:00Z",
                "autoRenewingPlan": { "autoRenewEnabled": true },
                "offerDetails": { "basePlanId": base, "offerId": offer } }]
        }))
        .unwrap()
    }

    #[test]
    fn subscription_states() {
        let p = purchase_from_subscription(
            "tok",
            &sub("SUBSCRIPTION_STATE_ACTIVE", "monthly", Some("free-month")),
            NOW,
        )
        .unwrap();
        assert_eq!((p.product, p.trial), (Product::PlusMonthly, true));
        assert_eq!(p.original_id, token_key("tok"));
        assert_eq!(p.account_token.as_deref(), Some("acct"));
        let r = p.renewal.unwrap();
        assert_eq!((r.renews, r.grace_until, r.hold_until), (true, None, None));
        let p = purchase_from_subscription(
            "tok",
            &sub("SUBSCRIPTION_STATE_IN_GRACE_PERIOD", "yearly", None),
            NOW,
        )
        .unwrap();
        assert_eq!(p.product, Product::PlusYearly);
        assert_eq!(p.renewal.unwrap().grace_until, p.expires_at);
        let p = purchase_from_subscription(
            "tok",
            &sub("SUBSCRIPTION_STATE_ON_HOLD", "yearly", None),
            NOW,
        )
        .unwrap();
        assert!(p.renewal.unwrap().hold_until.is_some());
        assert_eq!(
            purchase_from_subscription(
                "tok",
                &sub("SUBSCRIPTION_STATE_PENDING", "yearly", None),
                NOW
            )
            .unwrap_err()
            .code,
            ErrorCode::PurchasePending
        );
        assert!(
            purchase_from_subscription(
                "tok",
                &sub("SUBSCRIPTION_STATE_ACTIVE", "weekly", None),
                NOW
            )
            .is_err()
        );
    }

    #[test]
    fn product_states() {
        let p = |state: i64| ProductPurchase {
            purchase_state: Some(state),
            order_id: Some("GPA.9".into()),
            purchase_time_millis: Some("1791590400000".into()),
            ..ProductPurchase::default()
        };
        let ok = purchase_from_product(Product::Topup10, "t", &p(0), NOW).unwrap();
        assert_eq!(
            (ok.transaction_id.as_str(), ok.purchased_at),
            ("GPA.9", NOW)
        );
        assert_eq!(
            purchase_from_product(Product::Topup10, "t", &p(2), NOW)
                .unwrap_err()
                .code,
            ErrorCode::PurchasePending
        );
        assert!(purchase_from_product(Product::Topup10, "t", &p(1), NOW).is_err());
    }

    #[test]
    fn tokens_are_checked_before_they_reach_a_path() {
        assert!(valid_token("abc.DEF-123_x:y").is_ok());
        assert!(valid_token("../x").is_err());
        assert!(valid_token("..").is_err());
        assert!(valid_token(".").is_err());
        assert!(valid_token("a/b").is_err());
        assert!(valid_token("").is_err());
        assert_eq!(one_time_product("relay.topup.10"), Some(Product::Topup10));
        assert_eq!(one_time_product("plus.monthly"), None);
        assert!(is_play_subscription("relay.extra"));
    }
}
