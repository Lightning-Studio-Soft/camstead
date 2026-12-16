//! Turning a store purchase the cloud checked into entitlements, and
//! applying the stores' later changes (renewals, billing problems,
//! refunds).
//!
//! - **One account holds a purchase** (`TXN#`): the first binder wins.
//!   Anyone else gets `403 other_account` unless they restore, which moves
//!   it (subscriptions and Lifetime Plus; top-ups stay where they were
//!   credited).
//! - **Older store data never rolls a row back**: each row remembers when
//!   the store signed what it was set from, so a late notification or an
//!   old receipt can't undo a renewal or a refund, and an expiry only grows.

use std::sync::Arc;

use camstead_domain::plans::{Entitlements, FounderOffer, PlanOffer, PurchaseResult};
use camstead_platform::clock::Clock;
use camstead_platform::error::{ApiError, ErrorCode};
use camstead_platform::hooks::PlanNotices;

use crate::catalog::{
    FOUNDER_DAYS, FOUNDER_LIMIT, Kind, PLUS_LIFETIME, Product, SANDBOX_TOPUP_BYTES, TOPUP_BYTES,
};
use crate::rows::{EntRow, StoreName, entitlements_in};
use crate::store::{CommerceStore, TxnOwner};

/// What the store said about renewing (absent from a bare transaction).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Renewal {
    pub renews: bool,
    pub grace_until: Option<i64>,
    pub hold_until: Option<i64>,
}

/// A purchase whose signature or token was checked with the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedPurchase {
    pub store: StoreName,
    pub product: Product,
    /// This purchase event (Apple transaction id, Play order id).
    pub transaction_id: String,
    /// The purchase (Apple original transaction id, SHA-256 of the Play
    /// token).
    pub original_id: String,
    /// The purchase this one replaces (Play `linkedPurchaseToken`).
    pub linked_original_id: Option<String>,
    pub purchased_at: i64,
    pub expires_at: Option<i64>,
    pub trial: bool,
    pub renewal: Option<Renewal>,
    pub revoked_at: Option<i64>,
    /// `appAccountToken` / `obfuscatedExternalAccountId`.
    pub account_token: Option<String>,
    /// When the store signed (or we read) this data.
    pub signed_at: i64,
    /// The store's current state of the purchase (a Play API read, an App
    /// Store notification or status), not one transaction the app kept:
    /// its expiry replaces the row's instead of only extending it.
    pub current: bool,
    /// True for sandbox / test-mode transactions (App Store Sandbox/Xcode,
    /// Play test purchases, Stripe test mode): never decrements the production
    /// Founder cap.
    pub sandbox: bool,
}

/// A store change to a purchase we hold (Play's voided purchases, the
/// local fake store's notifications).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreUpdate {
    Renewed { expires_at: i64 },
    Renews(bool),
    Grace { until: i64 },
    Hold { until: i64 },
    Expired,
    Refunded,
    RefundReversed,
}

/// Which account ids exist in this environment. A store notification for
/// a purchase the app never sent binds it to the account it names only if
/// that account exists here: Play sends every notification of the app to
/// both dev and prod, and Apple's sandbox ones may reach either.
#[async_trait::async_trait]
pub trait Accounts: Send + Sync {
    async fn exists(&self, account_id: &str) -> Result<bool, ApiError>;
}

/// Every account exists (tests).
pub struct AnyAccount;

#[async_trait::async_trait]
impl Accounts for AnyAccount {
    async fn exists(&self, _account_id: &str) -> Result<bool, ApiError> {
        Ok(true)
    }
}

/// Members in the identity table (`USER#<id>`/`PROFILE`, not deleted).
pub struct DdbAccounts {
    pub client: aws_sdk_dynamodb::Client,
    pub identity_table: String,
}

#[async_trait::async_trait]
impl Accounts for DdbAccounts {
    async fn exists(&self, account_id: &str) -> Result<bool, ApiError> {
        use camstead_aws::ddb;
        let item = self
            .client
            .get_item()
            .table_name(&self.identity_table)
            .set_key(Some(ddb::key(format!("USER#{account_id}"), "PROFILE")))
            .send()
            .await
            .map_err(ddb::sdk_err("commerce account"))?
            .item;
        Ok(item.is_some_and(|i| !ddb::get_bool(&i, "deleted")))
    }
}

pub struct Commerce {
    pub store: Arc<dyn CommerceStore>,
    pub accounts: Arc<dyn Accounts>,
    pub clock: Arc<dyn Clock>,
    /// The Founder window's start (SSM `plans/launch_at`); `None`: the
    /// first Founder sale.
    pub launch_at: Option<i64>,
    /// In production (`Env::Prod`), sandbox/test transactions grant the test
    /// buyer's entitlement without decrementing the 1,000 Founder counter.
    pub prod: bool,
    /// Accounts of ours whose test purchases give Cloud AI's full
    /// descriptions a day in production (the stack's `AiTesters`): the
    /// other sandbox caps and the spend ceiling stay.
    pub ai_testers: std::collections::HashSet<String>,
    /// Fills `recording` in the entitlements (`camstead-recording`, set by
    /// the wiring once both exist; empty where recording isn't set up).
    pub recording: std::sync::OnceLock<Arc<dyn RecordingView>>,
    /// Tells the account's linked hubs after each change
    /// ([`Commerce::plan_changed`]; set by the wiring where hubs can be
    /// reached, nothing elsewhere).
    pub notices: std::sync::OnceLock<Arc<dyn PlanNotices>>,
}

/// The account's cloud recording plans, as `recording` in the
/// entitlements (`contracts/recording.md`).
#[async_trait::async_trait]
pub trait RecordingView: Send + Sync {
    async fn recording(
        &self,
        account: &str,
    ) -> Result<camstead_domain::recording::RecordingEntitlement, ApiError>;
}

fn other_account() -> ApiError {
    ApiError::new(ErrorCode::OtherAccount)
}

impl Commerce {
    pub fn new(
        store: Arc<dyn CommerceStore>,
        accounts: Arc<dyn Accounts>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            store,
            accounts,
            clock,
            launch_at: None,
            prod: false,
            ai_testers: std::collections::HashSet::new(),
            recording: std::sync::OnceLock::new(),
            notices: std::sync::OnceLock::new(),
        }
    }

    /// The one place for "this account's entitlements changed": every
    /// change recorded here (a purchase, a restore, a store's notification,
    /// a refund, a top-up, a grant) ends with it, and the account's linked
    /// hubs that are connected are told to ask for their plan
    /// (`contracts/homes.md` §9). Never fails the change; logged.
    pub async fn plan_changed(&self, account: &str) {
        if let Some(n) = self.notices.get() {
            n.plan_changed(account).await;
        }
    }

    /// `GET /v1/me/entitlements`.
    pub async fn entitlements(&self, account: &str) -> Result<Entitlements, ApiError> {
        let mut e = self.purchased(account).await?;
        if let Some(view) = self.recording.get() {
            e.recording = view.recording(account).await?;
        }
        Ok(e)
    }

    /// What the purchases give, without the recording plans (the relay
    /// allowance reads this on every credential request).
    pub async fn purchased(&self, account: &str) -> Result<Entitlements, ApiError> {
        let (rows, topups, customer) = tokio::join!(
            self.store.rows(account),
            self.store.topups(account),
            self.store.stripe_customer(account),
        );
        let (rows, topups, now) = (rows?, topups?, self.clock.now_secs());
        let mut out = entitlements_in(&rows, topups, now, self.prod);
        if self.prod && self.ai_testers.contains(account) {
            let full = crate::rows::entitlements(&rows, topups, now).features;
            out.features.ai_events_per_day = full.ai_events_per_day;
        }
        if customer?.is_some() {
            out.stripe_customer = true;
        }
        Ok(out)
    }

    /// The account's cloud recording subscription (its tier is the plans'
    /// budget).
    pub async fn recording_subscription(
        &self,
        account: &str,
    ) -> Result<Option<camstead_domain::recording::RecordingSubscription>, ApiError> {
        let rows = self.store.rows(account).await?;
        let mut sub = crate::rows::recording_subscription(&rows, self.clock.now_secs());
        if !self.prod
            && let Some(s) = sub.as_mut()
        {
            s.sandbox = false;
        }
        Ok(sub)
    }

    /// The account's paid cloud bundle (ADR 0118), from its rows alone
    /// (recording reads it without the entitlements' `recording`).
    pub async fn cloud_plan(
        &self,
        account: &str,
    ) -> Result<Option<camstead_domain::plans::CloudPlan>, ApiError> {
        let rows = self.store.rows(account).await?;
        let now = self.clock.now_secs();
        Ok(entitlements_in(&rows, 0, now, self.prod).paid_cloud())
    }

    /// `GET /v1/plans/offer`.
    pub async fn offer(&self) -> Result<PlanOffer, ApiError> {
        let f = self.store.founder().await?;
        let now = self.clock.now_secs();
        let ends_at = self
            .launch_at
            .or(f.opened_at)
            .map(|start| start + FOUNDER_DAYS * 86_400);
        let open = f.count < FOUNDER_LIMIT && ends_at.is_none_or(|e| now < e);
        Ok(if open {
            PlanOffer {
                lifetime_product_id: Product::LifetimeFounder.id().into(),
                founder: Some(FounderOffer {
                    left: FOUNDER_LIMIT - f.count,
                    ends_at: ends_at.and_then(|t| chrono::DateTime::from_timestamp(t, 0)),
                }),
            }
        } else {
            PlanOffer {
                lifetime_product_id: PLUS_LIFETIME.into(),
                founder: None,
            }
        })
    }

    /// A purchase the app sent (`POST /v1/purchases/*`).
    pub async fn purchase(
        &self,
        account: &str,
        p: &VerifiedPurchase,
        restore: bool,
    ) -> Result<PurchaseResult, ApiError> {
        let now = self.clock.now_secs();
        // The account the store names counts until someone holds the
        // purchase: a restored one keeps naming its first buyer.
        let names_another = p
            .account_token
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .is_some_and(|t| !t.eq_ignore_ascii_case(account));
        let mut newly = false;
        let mut settled = false;
        for _ in 0..3 {
            match self.store.owner(p.store, &p.original_id).await? {
                Some(TxnOwner {
                    account_id: Some(holder),
                    ..
                }) if holder == account => {
                    settled = true;
                }
                Some(TxnOwner {
                    account_id: Some(holder),
                    ..
                }) => {
                    if !restore {
                        return Err(other_account());
                    }
                    if p.product.kind() == Kind::Topup {
                        // Credited where it was bought; nothing to move.
                        return self.result(account, p).await;
                    }
                    if self
                        .store
                        .rebind(p.store, &p.original_id, &holder, account, now)
                        .await?
                    {
                        self.move_row(&holder, account, p.store, &p.original_id)
                            .await?;
                        tracing::info!(
                            store = p.store.as_str(),
                            from = %holder,
                            to = %account,
                            product = p.product.id(),
                            "purchase restored to another account"
                        );
                        settled = true;
                    }
                }
                _ => {
                    if names_another && !restore {
                        tracing::info!(store = p.store.as_str(), "purchase names another account");
                        return Err(other_account());
                    }
                    // A Play plan change continues the purchase it replaces.
                    if let Some(linked) = &p.linked_original_id
                        && let Some(TxnOwner {
                            account_id: Some(h),
                            ..
                        }) = self.store.owner(p.store, linked).await?
                        && h != account
                        && !restore
                    {
                        return Err(other_account());
                    }
                    if self
                        .store
                        .bind(p.store, &p.original_id, account, p.product.id(), now)
                        .await?
                    {
                        newly = true;
                        settled = true;
                    }
                }
            }
            if settled {
                break;
            }
        }
        if !settled {
            return Err(ApiError::internal("purchase owner kept changing"));
        }
        self.apply(account, p, newly, now).await?;
        self.result(account, p).await
    }

    async fn result(
        &self,
        account: &str,
        p: &VerifiedPurchase,
    ) -> Result<PurchaseResult, ApiError> {
        Ok(PurchaseResult {
            product_id: p.product.id().into(),
            entitlements: self.entitlements(account).await?,
        })
    }

    /// Moves a purchase's row (restore).
    async fn move_row(
        &self,
        from: &str,
        to: &str,
        store: StoreName,
        original_id: &str,
    ) -> Result<(), ApiError> {
        let rows = self.store.rows(from).await?;
        if let Some(row) = rows
            .into_iter()
            .find(|r| r.store == store && r.original_id == original_id)
        {
            self.store.put_row(to, &row).await?;
            self.store.delete_row(from, store, original_id).await?;
            // `to` hears it once the purchase is applied there.
            self.plan_changed(from).await;
        }
        Ok(())
    }

    /// A purchase the stores told us about: applied to whoever holds it,
    /// or bound to the account it names (or to the holder of the purchase
    /// it replaces). Unknown and released ones wait for the app. Answers
    /// the account it was applied to.
    pub async fn notified(&self, p: &VerifiedPurchase) -> Result<Option<String>, ApiError> {
        let now = self.clock.now_secs();
        let (account, newly) = match self.store.owner(p.store, &p.original_id).await? {
            Some(TxnOwner {
                account_id: Some(a),
                ..
            }) => (a, false),
            Some(_) => {
                tracing::info!(
                    store = p.store.as_str(),
                    product = p.product.id(),
                    "notification for a released purchase; ignored"
                );
                if p.product.kind() == Kind::Topup && p.revoked_at.is_some() {
                    self.store.void_topup(p.store, &p.original_id, now).await?;
                }
                return Ok(None);
            }
            None => {
                let named = match p
                    .account_token
                    .as_deref()
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .map(str::to_ascii_lowercase)
                {
                    Some(a) if self.accounts.exists(&a).await? => Some(a),
                    Some(_) => {
                        tracing::info!(
                            store = p.store.as_str(),
                            "notification names an account that isn't here; ignored"
                        );
                        None
                    }
                    None => None,
                };
                let linked = match &p.linked_original_id {
                    Some(l) => self
                        .store
                        .owner(p.store, l)
                        .await?
                        .and_then(|o| o.account_id),
                    None => None,
                };
                let Some(account) = named.or(linked) else {
                    tracing::warn!(
                        store = p.store.as_str(),
                        product = p.product.id(),
                        "notification for an unknown purchase; the app will send it"
                    );
                    return Ok(None);
                };
                if !self
                    .store
                    .bind(p.store, &p.original_id, &account, p.product.id(), now)
                    .await?
                {
                    // Bound meanwhile (the app sent it): apply it there.
                    return Box::pin(self.notified(p)).await;
                }
                (account, true)
            }
        };
        self.apply(&account, p, newly, now).await?;
        Ok(Some(account))
    }

    /// What a top-up credits: in production, one bought in a sandbox gives
    /// a little, and nothing while the balance is above that.
    async fn topup_bytes(&self, account: &str, p: &VerifiedPurchase) -> Result<u64, ApiError> {
        if !(self.prod && p.sandbox) {
            return Ok(TOPUP_BYTES);
        }
        let balance = self.store.topups(account).await?;
        Ok(if balance < SANDBOX_TOPUP_BYTES {
            SANDBOX_TOPUP_BYTES
        } else {
            0
        })
    }

    /// Writes what a purchase gives.
    async fn apply(
        &self,
        account: &str,
        p: &VerifiedPurchase,
        newly: bool,
        now: i64,
    ) -> Result<(), ApiError> {
        if p.product.kind() == Kind::Topup {
            if p.revoked_at.is_some() {
                self.store
                    .refund_topup(account, p.store, &p.original_id, now)
                    .await?;
            } else if self
                .store
                .credit_topup(
                    account,
                    p.store,
                    &p.original_id,
                    p.product.id(),
                    self.topup_bytes(account, p).await?,
                    now,
                )
                .await?
            {
                tracing::info!(store = p.store.as_str(), "relay top-up credited");
            }
            self.plan_changed(account).await;
            return Ok(());
        }
        let rows = self.store.rows(account).await?;
        let existing = rows
            .iter()
            .find(|r| r.store == p.store && r.original_id == p.original_id);
        let row = merge(existing, p, now);
        self.store.put_row(account, &row).await?;
        if let Some(linked) = &p.linked_original_id
            && let Some(old) = rows
                .iter()
                .find(|r| r.store == p.store && &r.original_id == linked && !r.replaced)
        {
            let mut old = old.clone();
            old.replaced = true;
            old.renews = false;
            old.updated_at = now;
            self.store.put_row(account, &old).await?;
        }
        if newly
            && p.product == Product::LifetimeFounder
            && p.revoked_at.is_none()
            && !(self.prod && p.sandbox)
        {
            let f = self.store.count_founder(now).await?;
            tracing::info!(count = f.count, "Founder purchase");
        }
        self.plan_changed(account).await;
        Ok(())
    }

    /// A store change to a purchase someone holds; unknown ones are logged.
    pub async fn update(
        &self,
        store: StoreName,
        original_id: &str,
        update: StoreUpdate,
    ) -> Result<(), ApiError> {
        let now = self.clock.now_secs();
        let Some(TxnOwner {
            account_id: Some(account),
            product_id,
        }) = self.store.owner(store, original_id).await?
        else {
            tracing::warn!(
                store = store.as_str(),
                ?update,
                "store update for a purchase nobody holds"
            );
            return Ok(());
        };
        if Product::from_id(&product_id).map(Product::kind) == Some(Kind::Topup) {
            if update == StoreUpdate::Refunded {
                let taken = self
                    .store
                    .refund_topup(&account, store, original_id, now)
                    .await?;
                tracing::info!(store = store.as_str(), ?taken, "relay top-up refunded");
                self.plan_changed(&account).await;
            }
            return Ok(());
        }
        let rows = self.store.rows(&account).await?;
        let Some(mut row) = rows
            .into_iter()
            .find(|r| r.store == store && r.original_id == original_id)
        else {
            tracing::warn!(
                store = store.as_str(),
                "store update for a purchase without a row"
            );
            return Ok(());
        };
        match update {
            StoreUpdate::Renewed { expires_at } => {
                row.expires_at = Some(row.expires_at.unwrap_or(0).max(expires_at));
                row.renews = true;
                row.trial = false;
                row.grace_until = None;
                row.hold_until = None;
            }
            StoreUpdate::Renews(renews) => row.renews = renews,
            StoreUpdate::Grace { until } => {
                row.expires_at = row.expires_at.map(|e| e.min(now));
                row.grace_until = Some(until);
                row.hold_until = Some(until + crate::rows::HOLD_SECS);
            }
            StoreUpdate::Hold { until } => {
                row.expires_at = row.expires_at.map(|e| e.min(now));
                row.grace_until = None;
                row.hold_until = Some(until);
            }
            StoreUpdate::Expired => {
                row.expires_at = row.expires_at.map(|e| e.min(now));
                row.renews = false;
                row.grace_until = None;
                row.hold_until = None;
            }
            StoreUpdate::Refunded => row.refunded_at = Some(now),
            StoreUpdate::RefundReversed => row.refunded_at = None,
        }
        row.source_at = row.source_at.max(now);
        row.updated_at = now;
        self.store.put_row(&account, &row).await?;
        self.plan_changed(&account).await;
        Ok(())
    }

    /// The App Review account (`AccountHooks::review_account`): Plus for
    /// 30 days from each sign-in, granted by us (`store: null`).
    pub async fn grant_review(&self, account: &str) -> Result<(), ApiError> {
        let now = self.clock.now_secs();
        let row = EntRow {
            kind: Kind::Plus,
            product_id: Product::PlusMonthly.id().into(),
            store: StoreName::Promo,
            original_id: "app_review".into(),
            started_at: now,
            expires_at: Some(now + 30 * 86_400),
            renews: false,
            trial: false,
            grace_until: None,
            hold_until: None,
            refunded_at: None,
            replaced: false,
            source_at: now,
            updated_at: now,
            sandbox: false,
        };
        self.store.put_row(account, &row).await?;
        self.plan_changed(account).await;
        Ok(())
    }
}

/// The row after `p`: a new one, or the existing one moved forward by data
/// at least as new as what set it. A transaction the app sent only ever
/// extends the expiry; the store's current state sets it.
pub fn merge(existing: Option<&EntRow>, p: &VerifiedPurchase, now: i64) -> EntRow {
    let newer = existing.is_none_or(|e| p.signed_at >= e.source_at);
    let mut r = existing.cloned().unwrap_or_else(|| EntRow {
        kind: p.product.kind(),
        product_id: p.product.id().into(),
        store: p.store,
        original_id: p.original_id.clone(),
        started_at: p.purchased_at.min(now),
        expires_at: None,
        renews: p.product.is_subscription(),
        trial: false,
        grace_until: None,
        hold_until: None,
        refunded_at: None,
        replaced: false,
        source_at: 0,
        updated_at: now,
        sandbox: p.sandbox,
    });
    if newer {
        r.sandbox = p.sandbox;
    }
    if p.product.kind() == Kind::Lifetime {
        r.expires_at = None;
    } else if let Some(e) = p.expires_at {
        // A newer transaction for another product is a plan change (an
        // Apple upgrade starts a new period now): its expiry replaces the
        // old product's, which the store refunded.
        let changed = r.product_id != p.product.id();
        r.expires_at = Some(match r.expires_at {
            Some(old) if !(newer && (p.current || changed)) => old.max(e),
            _ => e,
        });
    }
    if newer {
        r.kind = p.product.kind();
        r.product_id = p.product.id().into();
        r.trial = p.trial;
        r.refunded_at = p.revoked_at;
        match p.renewal {
            Some(renewal) => {
                r.renews = renewal.renews;
                r.grace_until = renewal.grace_until;
                r.hold_until = renewal.hold_until;
            }
            // A bare transaction that runs into the future: it renewed.
            None if p.expires_at.is_some_and(|e| e > now) => {
                r.grace_until = None;
                r.hold_until = None;
            }
            None => {}
        }
        r.source_at = p.signed_at;
    }
    r.updated_at = now;
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rows::tests::NOW;

    pub fn purchase(product: Product, original_id: &str) -> VerifiedPurchase {
        VerifiedPurchase {
            store: StoreName::Apple,
            product,
            transaction_id: format!("{original_id}-t"),
            original_id: original_id.into(),
            linked_original_id: None,
            purchased_at: NOW,
            expires_at: product.period_secs().map(|p| NOW + p),
            trial: false,
            renewal: None,
            revoked_at: None,
            account_token: None,
            signed_at: NOW,
            current: false,
            sandbox: false,
        }
    }

    #[test]
    fn older_data_never_rolls_a_row_back() {
        let p = purchase(Product::PlusMonthly, "o1");
        let row = merge(None, &p, NOW);
        assert_eq!(row.expires_at, Some(NOW + 30 * 86_400));
        // Renewed (newer data).
        let mut renewed = p.clone();
        renewed.expires_at = Some(NOW + 60 * 86_400);
        renewed.signed_at = NOW + 30 * 86_400;
        let row = merge(Some(&row), &renewed, NOW + 30 * 86_400);
        assert_eq!(row.expires_at, Some(NOW + 60 * 86_400));
        // A refund, then the old receipt again: still refunded and later.
        let mut refund = renewed.clone();
        refund.revoked_at = Some(NOW + 31 * 86_400);
        refund.signed_at = NOW + 31 * 86_400;
        let row = merge(Some(&row), &refund, NOW + 31 * 86_400);
        assert!(row.refunded_at.is_some());
        let row = merge(Some(&row), &p, NOW + 32 * 86_400);
        assert!(
            row.refunded_at.is_some(),
            "an old receipt can't undo a refund"
        );
        assert_eq!(row.expires_at, Some(NOW + 60 * 86_400));
        // The refund is reversed (newer data without a revocation).
        let mut back = renewed.clone();
        back.signed_at = NOW + 40 * 86_400;
        let row = merge(Some(&row), &back, NOW + 40 * 86_400);
        assert_eq!(row.refunded_at, None);
    }

    #[test]
    fn a_renewal_clears_grace_and_hold() {
        let mut p = purchase(Product::PlusMonthly, "o1");
        p.renewal = Some(Renewal {
            renews: true,
            grace_until: Some(NOW + 86_400),
            hold_until: Some(NOW + 60 * 86_400),
        });
        let row = merge(None, &p, NOW);
        assert_eq!(row.grace_until, Some(NOW + 86_400));
        let mut renewed = purchase(Product::PlusMonthly, "o1");
        renewed.signed_at = NOW + 10;
        renewed.expires_at = Some(NOW + 40 * 86_400);
        let row = merge(Some(&row), &renewed, NOW + 10);
        assert_eq!((row.grace_until, row.hold_until), (None, None));
        // An upgrade on Apple keeps the original id and changes the product.
        let mut yearly = purchase(Product::PlusYearly, "o1");
        yearly.signed_at = NOW + 20;
        let row = merge(Some(&row), &yearly, NOW + 20);
        assert_eq!(row.product_id, "plus.yearly");
    }

    #[test]
    fn an_apple_upgrade_to_a_bundle_takes_the_new_period() {
        use camstead_domain::plans::CloudTier;
        let yearly = purchase(Product::PlusYearly, "o1");
        let row = merge(None, &yearly, NOW);
        assert_eq!(row.expires_at, Some(NOW + 365 * 86_400));
        // Ten days in, the app sends the bundle's transaction (same group).
        let mut up = purchase(Product::Cloud(CloudTier::Unlimited30, false), "o1");
        up.signed_at = NOW + 10 * 86_400;
        up.expires_at = Some(NOW + 40 * 86_400);
        let row = merge(Some(&row), &up, NOW + 10 * 86_400);
        assert_eq!(row.product_id, "cloud.unlimited.30.monthly");
        assert_eq!(row.kind, Kind::Plus);
        assert_eq!(
            row.expires_at,
            Some(NOW + 40 * 86_400),
            "not the yearly end"
        );
        // The upgraded-from transaction again (Apple marks it isUpgraded:
        // no expiry, signed at 0) changes nothing.
        let mut old = yearly.clone();
        old.expires_at = None;
        old.signed_at = 0;
        let again = merge(Some(&row), &old, NOW + 11 * 86_400);
        assert_eq!(
            (again.product_id.as_str(), again.expires_at),
            (row.product_id.as_str(), row.expires_at)
        );
        // The same product again with an older expiry only extends.
        let mut stale = up.clone();
        stale.expires_at = Some(NOW + 20 * 86_400);
        stale.signed_at = NOW + 12 * 86_400;
        let row = merge(Some(&row), &stale, NOW + 12 * 86_400);
        assert_eq!(row.expires_at, Some(NOW + 40 * 86_400));
    }

    #[tokio::test]
    async fn only_our_testers_get_the_full_descriptions_from_a_test_purchase() {
        use camstead_domain::ai::AiLimits;
        use camstead_domain::plans::CloudTier;
        let clock = Arc::new(camstead_platform::clock::FakeClock::new(
            chrono::DateTime::from_timestamp(NOW, 0).unwrap(),
        ));
        let store = Arc::new(crate::store::MemoryCommerce::new());
        let mut commerce = Commerce::new(store, Arc::new(AnyAccount), clock);
        commerce.prod = true;
        commerce.ai_testers.insert("ours".into());
        for account in ["ours", "reviewer"] {
            let mut p = purchase(Product::Cloud(CloudTier::Ai, false), account);
            p.sandbox = true;
            p.expires_at = Some(NOW + 86_400);
            commerce.purchase(account, &p, false).await.unwrap();
        }
        let ours = commerce.purchased("ours").await.unwrap();
        let other = commerce.purchased("reviewer").await.unwrap();
        assert_eq!(AiLimits::of(&ours), Some(AiLimits::CLOUD_AI));
        assert_eq!(
            AiLimits::of(&other).unwrap().descriptions,
            crate::catalog::SANDBOX_AI_EVENTS_PER_DAY
        );
        // The storage cap stays for both.
        assert_eq!(ours.cloud, other.cloud);
        // Without a plan the list gives nothing.
        commerce.ai_testers.insert("nobody".into());
        let none = commerce.purchased("nobody").await.unwrap();
        assert_eq!(AiLimits::of(&none), None);
    }

    #[tokio::test]
    async fn sandbox_purchases_do_not_decrement_founder_slots_in_prod() {
        let store = Arc::new(crate::store::MemoryCommerce::new());
        let clock = Arc::new(camstead_platform::clock::FakeClock::new(
            chrono::DateTime::from_timestamp(NOW, 0).unwrap(),
        ));
        let mut commerce = Commerce::new(store, Arc::new(AnyAccount), clock);
        commerce.prod = true;

        let mut sb = purchase(Product::LifetimeFounder, "sb-1");
        sb.sandbox = true;
        commerce.purchase("tester", &sb, false).await.unwrap();
        assert_eq!(
            commerce.offer().await.unwrap().founder.unwrap().left,
            FOUNDER_LIMIT
        );

        let live = purchase(Product::LifetimeFounder, "live-1");
        commerce.purchase("buyer", &live, false).await.unwrap();
        assert_eq!(
            commerce.offer().await.unwrap().founder.unwrap().left,
            FOUNDER_LIMIT - 1
        );
    }

    /// Records which accounts were told, in order.
    #[derive(Default)]
    struct Told(std::sync::Mutex<Vec<String>>);

    #[async_trait::async_trait]
    impl PlanNotices for Told {
        async fn plan_changed(&self, account_id: &str) {
            self.0.lock().unwrap().push(account_id.to_string());
        }
    }

    impl Told {
        fn take(&self) -> Vec<String> {
            std::mem::take(&mut *self.0.lock().unwrap())
        }
    }

    /// Every change it records tells the account's hubs: a purchase, the
    /// store's notifications, a refund, a top-up, a restore (both accounts),
    /// a grant. Nothing for a purchase nobody holds.
    #[tokio::test]
    async fn every_change_tells_the_accounts_hubs() {
        let store = Arc::new(crate::store::MemoryCommerce::new());
        let clock = Arc::new(camstead_platform::clock::FakeClock::new(
            chrono::DateTime::from_timestamp(NOW, 0).unwrap(),
        ));
        let commerce = Commerce::new(store, Arc::new(AnyAccount), clock);
        // Without notices set, changes still work (functions with no hubs).
        commerce
            .purchase("a1", &purchase(Product::PlusMonthly, "early"), false)
            .await
            .unwrap();
        let told = Arc::new(Told::default());
        assert!(commerce.notices.set(told.clone()).is_ok());

        let p = purchase(Product::PlusMonthly, "o1");
        commerce.purchase("a1", &p, false).await.unwrap();
        assert_eq!(told.take(), ["a1"]);
        // The store's notification for it, a renewal, a refund.
        assert_eq!(commerce.notified(&p).await.unwrap().as_deref(), Some("a1"));
        commerce
            .update(StoreName::Apple, "o1", StoreUpdate::Renews(false))
            .await
            .unwrap();
        commerce
            .update(StoreName::Apple, "o1", StoreUpdate::Refunded)
            .await
            .unwrap();
        assert_eq!(told.take(), ["a1", "a1", "a1"]);
        // A top-up, bought and refunded.
        let t = purchase(Product::Topup10, "t1");
        commerce.purchase("a1", &t, false).await.unwrap();
        commerce
            .update(StoreName::Apple, "t1", StoreUpdate::Refunded)
            .await
            .unwrap();
        assert_eq!(told.take(), ["a1", "a1"]);
        // Restored into another account: the one it left, then the new one.
        commerce.purchase("a2", &p, true).await.unwrap();
        assert_eq!(told.take(), ["a1", "a2"]);
        // A grant.
        commerce.grant_review("a3").await.unwrap();
        assert_eq!(told.take(), ["a3"]);
        // Nobody holds it: nothing changed, nobody told.
        commerce
            .update(StoreName::Apple, "nobody", StoreUpdate::Expired)
            .await
            .unwrap();
        assert!(told.take().is_empty());
    }
}
