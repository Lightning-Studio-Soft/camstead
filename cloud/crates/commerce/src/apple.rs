//! App Store: StoreKit 2 signed transactions, App Store Server
//! Notifications V2 and the App Store Server API.
//!
//! Signatures are checked in-process with `app-store-server-library`
//! against Apple's bundled root certificates (the `x5c` chain: leaf with
//! Apple's receipt-signing OID, the WWDR intermediate, Apple Root CA G3).
//! Production servers also accept sandbox data (TestFlight, App Review).
//! The App Store Server API (an In-App Purchase key, SSM `apple/iap_key`)
//! looks up a transaction by id, a subscription's current status and a
//! customer's refunds; its answers are signed data, checked the same way.

use std::sync::Arc;
use std::time::Duration;

use app_store_server_library::models::app_store_environment::Environment;
use app_store_server_library::models::auto_renew_status::AutoRenewStatus;
use app_store_server_library::models::in_app_ownership_type::InAppOwnershipType;
use app_store_server_library::models::jws_renewal_info_decoded_payload::JWSRenewalInfoDecodedPayload;
use app_store_server_library::models::jws_transaction_decoded_payload::JWSTransactionDecodedPayload;
use app_store_server_library::models::notification_type_v2::NotificationTypeV2;
use app_store_server_library::models::offer_type::OfferType;
use app_store_server_library::models::refund_history_response::RefundHistoryResponse;
use app_store_server_library::models::response_body_v2_decoded_payload::ResponseBodyV2DecodedPayload;
use app_store_server_library::models::status_response::StatusResponse;
use app_store_server_library::models::transaction_info_response::TransactionInfoResponse;
use app_store_server_library::signed_data_verifier::{SignedDataVerifier, SignedDataVerifierError};
use async_trait::async_trait;
use camstead_platform::clock::Clock;
use camstead_platform::error::ApiError;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use serde::{Deserialize, Serialize};

use crate::catalog::Product;
use crate::purchases::{Renewal, VerifiedPurchase};
use crate::rows::{HOLD_SECS, StoreName};

/// Apple's roots (https://www.apple.com/certificateauthority/). StoreKit
/// signs under G3; G2 is trusted too.
pub const ROOT_G3: &[u8] = include_bytes!("../certs/AppleRootCA-G3.cer");
pub const ROOT_G2: &[u8] = include_bytes!("../certs/AppleRootCA-G2.cer");

pub const API_PRODUCTION: &str = "https://api.storekit.itunes.apple.com";
pub const API_SANDBOX: &str = "https://api.storekit-sandbox.itunes.apple.com";

fn bad_signature() -> ApiError {
    ApiError::bad_request("Invalid App Store signature")
}

/// Checks Apple's signed data for one app.
pub struct AppleVerifier {
    verifiers: Vec<SignedDataVerifier>,
}

impl AppleVerifier {
    /// Production (when the numeric app id is known) and sandbox, against
    /// `roots`; `xcode` also accepts Xcode's local StoreKit testing, which
    /// is unsigned (the local fake store only, never deployed).
    pub fn new(
        roots: Vec<Vec<u8>>,
        bundle_id: &str,
        app_apple_id: Option<i64>,
        xcode: bool,
    ) -> Self {
        let make = |env: Environment| {
            SignedDataVerifier::new(
                roots.clone(),
                env,
                bundle_id.to_string(),
                app_apple_id,
                true,
            )
            .map_err(|e| tracing::info!(error = %e, "an App Store verifier is off"))
            .ok()
        };
        let mut verifiers: Vec<SignedDataVerifier> =
            [Environment::Production, Environment::Sandbox]
                .into_iter()
                .filter_map(make)
                .collect();
        if xcode {
            verifiers.extend(make(Environment::Xcode));
        }
        Self { verifiers }
    }

    /// Apple's roots.
    pub fn apple(bundle_id: &str, app_apple_id: Option<i64>, xcode: bool) -> Self {
        Self::new(
            vec![ROOT_G3.to_vec(), ROOT_G2.to_vec()],
            bundle_id,
            app_apple_id,
            xcode,
        )
    }

    fn first_ok<T>(
        &self,
        f: impl Fn(&SignedDataVerifier) -> Result<T, SignedDataVerifierError>,
    ) -> Result<T, ApiError> {
        let mut last = None;
        for v in &self.verifiers {
            match f(v) {
                Ok(t) => return Ok(t),
                Err(e) => last = Some(e),
            }
        }
        tracing::warn!(error = ?last, "App Store signed data refused");
        Err(bad_signature())
    }

    pub fn transaction(&self, jws: &str) -> Result<JWSTransactionDecodedPayload, ApiError> {
        self.first_ok(|v| v.verify_and_decode_signed_transaction(jws))
    }

    pub fn renewal(&self, jws: &str) -> Result<JWSRenewalInfoDecodedPayload, ApiError> {
        self.first_ok(|v| v.verify_and_decode_renewal_info(jws))
    }

    pub fn notification(&self, jws: &str) -> Result<ResponseBodyV2DecodedPayload, ApiError> {
        self.first_ok(|v| v.verify_and_decode_notification(jws))
    }
}

fn secs(t: Option<chrono::DateTime<chrono::Utc>>) -> Option<i64> {
    t.map(|t| t.timestamp())
}

/// True for sandbox (and Xcode) data: App Store Server API calls go to the
/// sandbox host.
pub fn is_sandbox(tx: &JWSTransactionDecodedPayload) -> bool {
    !matches!(tx.environment, Some(Environment::Production))
}

/// What the renewal info says, around the transaction's expiry.
pub fn renewal_from(
    r: &JWSRenewalInfoDecodedPayload,
    expires_at: Option<i64>,
    now: i64,
) -> Renewal {
    let grace_until = secs(r.grace_period_expires_date);
    Renewal {
        renews: !matches!(r.auto_renew_status, Some(AutoRenewStatus::Off)),
        grace_until,
        hold_until: (r.is_in_billing_retry_period == Some(true))
            .then(|| expires_at.unwrap_or(now).max(grace_until.unwrap_or(0)) + HOLD_SECS),
    }
}

/// A checked StoreKit transaction (and its renewal info) as a purchase.
pub fn purchase_from(
    tx: &JWSTransactionDecodedPayload,
    renewal: Option<&JWSRenewalInfoDecodedPayload>,
    signed_at: Option<i64>,
    now: i64,
) -> Result<VerifiedPurchase, ApiError> {
    if matches!(
        tx.in_app_ownership_type,
        Some(InAppOwnershipType::FamilyShared)
    ) {
        return Err(ApiError::bad_request("Family Sharing isn't supported"));
    }
    let product_id = tx
        .product_id
        .as_deref()
        .ok_or_else(|| ApiError::bad_request("Transaction has no product"))?;
    let product =
        Product::from_id(product_id).ok_or_else(|| ApiError::bad_request("Unknown product"))?;
    let transaction_id = tx
        .transaction_id
        .clone()
        .ok_or_else(|| ApiError::bad_request("Transaction has no id"))?;
    let expires_at = secs(tx.expires_date);
    let signed = [
        signed_at,
        secs(tx.signed_date),
        renewal.and_then(|r| secs(r.signed_date)),
    ]
    .into_iter()
    .flatten()
    .max()
    .unwrap_or(now);
    // A transaction the user upgraded from (Plus to a cloud bundle in the
    // same group, ADR 0118) shares the purchase's original id with the
    // higher product's transaction, which sets the row. The old one must
    // never change it: no expiry (its period may run later than the new
    // one's), no revocation, and data older than anything.
    if tx.is_upgraded == Some(true) {
        return Ok(VerifiedPurchase {
            store: StoreName::Apple,
            product,
            original_id: tx
                .original_transaction_id
                .clone()
                .unwrap_or_else(|| transaction_id.clone()),
            transaction_id,
            linked_original_id: None,
            purchased_at: secs(tx.purchase_date).unwrap_or(now),
            expires_at: None,
            trial: false,
            renewal: None,
            revoked_at: None,
            account_token: tx.app_account_token.map(|u| u.to_string()),
            signed_at: 0,
            current: false,
            sandbox: is_sandbox(tx),
        });
    }
    Ok(VerifiedPurchase {
        store: StoreName::Apple,
        product,
        original_id: tx
            .original_transaction_id
            .clone()
            .unwrap_or_else(|| transaction_id.clone()),
        transaction_id,
        linked_original_id: None,
        purchased_at: secs(tx.purchase_date).unwrap_or(now),
        expires_at,
        trial: matches!(tx.offer_type, Some(OfferType::IntroductoryOffer)),
        renewal: renewal
            .filter(|_| product.is_subscription())
            .map(|r| renewal_from(r, expires_at, now)),
        revoked_at: secs(tx.revocation_date),
        account_token: tx.app_account_token.map(|u| u.to_string()),
        signed_at: signed,
        current: false,
        sandbox: is_sandbox(tx),
    })
}

/// What a notification changes, if anything: `None` for notifications
/// that change no purchase (tests, consumption requests, price notices).
pub fn notification_purchase(
    verifier: &AppleVerifier,
    n: &ResponseBodyV2DecodedPayload,
    now: i64,
) -> Result<Option<VerifiedPurchase>, ApiError> {
    use NotificationTypeV2 as N;
    let kind = n.notification_type.clone();
    tracing::info!(?kind, subtype = ?n.subtype, uuid = ?n.notification_uuid, "App Store notification");
    if matches!(
        kind,
        None | Some(
            N::Test
                | N::ConsumptionRequest
                | N::PriceIncrease
                | N::RefundDeclined
                | N::RenewalExtension
                | N::ExternalPurchaseToken
        )
    ) {
        return Ok(None);
    }
    let Some(data) = &n.data else {
        return Ok(None);
    };
    let Some(tx_jws) = data.signed_transaction_info.as_deref() else {
        return Ok(None);
    };
    let tx = verifier.transaction(tx_jws)?;
    if tx
        .product_id
        .as_deref()
        .and_then(Product::from_id)
        .is_none()
    {
        // Not ours to handle yet (cloud recording is phase 4b).
        tracing::warn!(product = ?tx.product_id, "App Store notification for an unknown product");
        return Ok(None);
    }
    let renewal = match data.signed_renewal_info.as_deref() {
        Some(r) => Some(verifier.renewal(r)?),
        None => None,
    };
    let mut p = purchase_from(&tx, renewal.as_ref(), secs(n.signed_date), now)?;
    // A notification carries the purchase's latest transaction.
    p.current = true;
    // A refund or a revocation always carries `revocationDate`; be safe if
    // one ever doesn't.
    if matches!(kind, Some(N::AdvancedCommerceRefund | N::Revoke)) && p.revoked_at.is_none() {
        p.revoked_at = Some(now);
    }
    Ok(Some(p))
}

// ---- App Store Server API ------------------------------------------------

/// The App Store Server API, as signed data still to check.
#[async_trait]
pub trait AppleApi: Send + Sync {
    /// The transaction's signed info (`GET /inApps/v1/transactions/{id}`).
    async fn transaction(
        &self,
        transaction_id: &str,
        sandbox: bool,
    ) -> Result<Option<String>, ApiError>;
    /// The latest signed transaction and renewal info of the subscription
    /// the transaction belongs to (`GET /inApps/v1/subscriptions/{id}`).
    async fn subscription(
        &self,
        transaction_id: &str,
        original_id: &str,
        sandbox: bool,
    ) -> Result<Option<(String, Option<String>)>, ApiError>;
    /// The customer's refunded transactions (`GET /inApps/v2/refund/lookup/{id}`).
    async fn refunds(&self, transaction_id: &str, sandbox: bool) -> Result<Vec<String>, ApiError>;
}

/// SSM `apple/iap_key`: an App Store Connect In-App Purchase key.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IapKey {
    pub issuer_id: String,
    pub key_id: String,
    /// The `.p8` (PKCS#8 PEM).
    pub private_key: String,
}

#[derive(Serialize)]
struct ApiClaims<'a> {
    iss: &'a str,
    iat: i64,
    exp: i64,
    aud: &'a str,
    bid: &'a str,
}

/// The App Store Server API over HTTPS, with a JWT signed by the key.
pub struct HttpAppleApi {
    http: reqwest::Client,
    key: EncodingKey,
    key_id: String,
    issuer_id: String,
    bundle_id: String,
    production: String,
    sandbox: String,
    clock: Arc<dyn Clock>,
}

impl HttpAppleApi {
    pub fn new(key: &IapKey, bundle_id: &str, clock: Arc<dyn Clock>) -> Result<Self, ApiError> {
        Ok(Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(8))
                .build()
                .map_err(ApiError::internal)?,
            key: EncodingKey::from_ec_pem(key.private_key.as_bytes())
                .map_err(|e| ApiError::internal(format!("apple/iap_key: {e}")))?,
            key_id: key.key_id.clone(),
            issuer_id: key.issuer_id.clone(),
            bundle_id: bundle_id.to_string(),
            production: API_PRODUCTION.into(),
            sandbox: API_SANDBOX.into(),
            clock,
        })
    }

    /// Points both hosts elsewhere (tests).
    pub fn with_base(mut self, base: &str) -> Self {
        self.production = format!("{base}/production");
        self.sandbox = format!("{base}/sandbox");
        self
    }

    fn token(&self) -> Result<String, ApiError> {
        let now = self.clock.now_secs();
        let mut header = Header::new(Algorithm::ES256);
        header.kid = Some(self.key_id.clone());
        header.typ = Some("JWT".into());
        jsonwebtoken::encode(
            &header,
            &ApiClaims {
                iss: &self.issuer_id,
                iat: now,
                exp: now + 20 * 60,
                aud: "appstoreconnect-v1",
                bid: &self.bundle_id,
            },
            &self.key,
        )
        .map_err(|e| ApiError::internal(format!("App Store API token: {e}")))
    }

    /// `GET`s a path; `None` on 404.
    async fn get<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        sandbox: bool,
    ) -> Result<Option<T>, ApiError> {
        let base = if sandbox {
            &self.sandbox
        } else {
            &self.production
        };
        let resp = self
            .http
            .get(format!("{base}{path}"))
            .bearer_auth(self.token()?)
            .send()
            .await
            .map_err(ApiError::provider)?;
        match resp.status().as_u16() {
            200 => resp.json().await.map(Some).map_err(ApiError::provider),
            404 => Ok(None),
            400 => Err(ApiError::bad_request("Unknown App Store transaction")),
            s => Err(ApiError::provider(format!(
                "App Store Server API {path}: {s}"
            ))),
        }
    }
}

fn path_id(id: &str) -> Result<&str, ApiError> {
    if !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric()) {
        Ok(id)
    } else {
        Err(ApiError::bad_request("Invalid transactionId"))
    }
}

#[async_trait]
impl AppleApi for HttpAppleApi {
    async fn transaction(
        &self,
        transaction_id: &str,
        sandbox: bool,
    ) -> Result<Option<String>, ApiError> {
        let id = path_id(transaction_id)?;
        Ok(self
            .get::<TransactionInfoResponse>(&format!("/inApps/v1/transactions/{id}"), sandbox)
            .await?
            .and_then(|r| r.signed_transaction_info))
    }

    async fn subscription(
        &self,
        transaction_id: &str,
        original_id: &str,
        sandbox: bool,
    ) -> Result<Option<(String, Option<String>)>, ApiError> {
        let id = path_id(transaction_id)?;
        let Some(status) = self
            .get::<StatusResponse>(&format!("/inApps/v1/subscriptions/{id}"), sandbox)
            .await?
        else {
            return Ok(None);
        };
        Ok(status
            .data
            .unwrap_or_default()
            .into_iter()
            .flat_map(|g| g.last_transactions.unwrap_or_default())
            .find(|t| t.original_transaction_id.as_deref() == Some(original_id))
            .and_then(|t| Some((t.signed_transaction_info?, t.signed_renewal_info))))
    }

    async fn refunds(&self, transaction_id: &str, sandbox: bool) -> Result<Vec<String>, ApiError> {
        let id = path_id(transaction_id)?;
        let mut out = Vec::new();
        let mut revision: Option<String> = None;
        // A customer has few refunds; stop after a few pages regardless.
        for _ in 0..10 {
            let path = match &revision {
                Some(r) => format!("/inApps/v2/refund/lookup/{id}?revision={}", urlencode(r)),
                None => format!("/inApps/v2/refund/lookup/{id}"),
            };
            let Some(page) = self.get::<RefundHistoryResponse>(&path, sandbox).await? else {
                break;
            };
            out.extend(page.signed_transactions.unwrap_or_default());
            match (page.has_more, page.revision) {
                (Some(true), Some(r)) => revision = Some(r),
                _ => break,
            }
        }
        Ok(out)
    }
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The freshest view of a transaction: the API's current subscription
/// status (renewal info included) or transaction, when the API is set up;
/// else what was sent.
pub async fn freshest(
    verifier: &AppleVerifier,
    api: Option<&dyn AppleApi>,
    tx: JWSTransactionDecodedPayload,
    now: i64,
) -> Result<VerifiedPurchase, ApiError> {
    let sent = purchase_from(&tx, None, None, now)?;
    let Some(api) = api else {
        return Ok(sent);
    };
    let sandbox = is_sandbox(&tx);
    let fetched = if sent.product.is_subscription() {
        match api
            .subscription(&sent.transaction_id, &sent.original_id, sandbox)
            .await
        {
            Ok(Some((t, r))) => {
                let tx = verifier.transaction(&t)?;
                let renewal = match r {
                    Some(r) => Some(verifier.renewal(&r)?),
                    None => None,
                };
                Some(purchase_from(&tx, renewal.as_ref(), None, now)?)
            }
            Ok(None) => None,
            Err(e) => {
                tracing::warn!(error = %e.message, "App Store subscription status failed; using the sent transaction");
                None
            }
        }
    } else {
        match api.transaction(&sent.transaction_id, sandbox).await {
            Ok(Some(t)) => Some(purchase_from(&verifier.transaction(&t)?, None, None, now)?),
            Ok(None) => None,
            Err(e) => {
                tracing::warn!(error = %e.message, "App Store transaction lookup failed; using the sent transaction");
                None
            }
        }
    };
    Ok(fetched
        .map(|p| VerifiedPurchase { current: true, ..p })
        .unwrap_or(sent))
}

/// A transaction id the app sent without its JWS: looked up with the API
/// (production first, then sandbox).
pub async fn by_id(
    verifier: &AppleVerifier,
    api: &dyn AppleApi,
    transaction_id: &str,
    now: i64,
) -> Result<VerifiedPurchase, ApiError> {
    for sandbox in [false, true] {
        if let Some(t) = api.transaction(transaction_id, sandbox).await? {
            let tx = verifier.transaction(&t)?;
            return freshest(verifier, Some(api), tx, now).await;
        }
    }
    Err(ApiError::bad_request("Unknown App Store transaction"))
}
