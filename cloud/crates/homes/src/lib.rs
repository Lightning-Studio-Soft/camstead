//! Homes (`contracts/homes.md`, ADR 0014 §4–§5, ADR 0016, ADR 0028): what
//! Camstead cloud keeps about an account's hubs.
//!
//! - §1 [`link`]: a hub linked to its owner's account (ticket from the app,
//!   hub-signed link, the keys the hub pins), `GET /v1/me/homes`.
//! - §1a [`link`]: the other accounts of a home (ADR 0126).
//! - §2 [`link`]: rejoin tokens for a new phone of the owner account or a
//!   member's.
//! - §3 [`claims`]: cameras claimed by a salted hash, "Ask to join" and
//!   taking over after a factory reset.
//! - §4 [`backup`]: sealed hub backups (Plus), restorable 90 days after the
//!   plan ends; [`sweep`] deletes them then.
//! - §5 [`settings`]: the app's settings across the account's phones (Plus).
//! - §6 [`history`]: sealed alerts kept 30 days (Plus).
//! - §8 [`hub_setup`]: the hub setup link, emailed to the account's own
//!   address (ADR 0103).
//! - §9 [`plan`]: the hub's view of its owner's plan (Cloud AI, ADR 0118).
//!
//! Hosted only: the self-hosted helper has no accounts. AWS-free: stores
//! are [`store::HomeStore`] (memory here, DynamoDB in `camstead-aws`), the
//! owner's email comes from [`accounts::Accounts`], plans from
//! `camstead_plans::EntitlementSource`.

pub mod accounts;
pub mod backup;
pub mod claims;
pub mod history;
pub mod hooks;
pub mod hub_setup;
pub mod link;
pub mod mail;
pub mod memory;
pub mod placeholders;
pub mod plan;
pub mod settings;
pub mod store;
pub mod sweep;
pub mod testing;
pub mod tokens;

use std::sync::Arc;

use camstead_domain::Timestamp;
use camstead_domain::plans::Entitlements;
use camstead_plans::EntitlementSource;
use camstead_platform::auth::AuthCtx;
use camstead_platform::clock::Clock;
use camstead_platform::error::{ApiError, ErrorCode};
use camstead_platform::jwt::KeySet;
use camstead_platform::rate_limit::RateLimiter;
use camstead_platform::{Ctx, Router};
use camstead_relay::hub_auth;
use camstead_rendezvous::HubKeys;

pub use accounts::{Accounts, MemoryAccounts};
pub use hooks::HomesHooks;
pub use mail::{FakeHomeMail, HomeEmail, HomeMail};
pub use memory::MemoryHomes;
pub use store::{HomeStore, StoreOwners};
pub use sweep::{HomesSweepReport, HomesSweeper};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HomesLimits {
    /// Allowed clock difference on hub-signed requests.
    pub timestamp_window_secs: i64,
    /// Hub-signed requests per source address a minute (before any crypto).
    pub hub_per_ip_minute: u32,
    /// Rejoin tokens per account an hour.
    pub rejoin_per_hour: u32,
    /// Link tickets per account an hour.
    pub tickets_per_hour: u32,
    /// Pending join requests an account may have made.
    pub pending_joins: usize,
    /// History reads per source address a minute.
    pub history_reads_per_ip_minute: u32,
    /// Sealed backup bytes.
    pub backup_max_bytes: usize,
    /// Synced settings, serialized.
    pub settings_max_bytes: usize,
    /// History entries per upload.
    pub history_batch: usize,
    /// Hub setup emails (§8) per account a UTC day.
    pub hub_setup_emails_per_day: u32,
    /// Hub setup emails (§8) per source address an hour.
    pub hub_setup_emails_per_ip_hour: u32,
    /// Linked hubs an account may hold at once.
    pub max_hubs_per_account: usize,
    /// Accounts that may belong to a hub, and hubs an account may belong to
    /// without owning them (§1a).
    pub max_members_per_hub: usize,
    pub max_memberships_per_account: usize,
    /// Camera claims taken over after a factory reset (§3), per account and
    /// per hub, a day and in 30 days, and of one camera in 30 days.
    pub take_overs_per_day: u32,
    pub take_overs_per_month: u32,
    pub take_overs_per_camera_month: u32,
    /// History entries (§6) one hub may upload a UTC day on a free plan,
    /// and on a paid one (as the push relay's alerts: 500 and 5,000).
    pub history_per_hub_day: u32,
    pub history_per_hub_day_paid: u32,
    /// History entries (§6) all of an account's hubs may upload a UTC day,
    /// free and paid: two busy hubs free, four paid.
    pub history_per_account_day: u32,
    pub history_per_account_day_paid: u32,
}

impl Default for HomesLimits {
    fn default() -> Self {
        Self {
            timestamp_window_secs: hub_auth::DEFAULT_WINDOW_SECS,
            hub_per_ip_minute: 600,
            rejoin_per_hour: 10,
            tickets_per_hour: 30,
            pending_joins: 5,
            history_reads_per_ip_minute: 120,
            backup_max_bytes: 192 * 1024,
            settings_max_bytes: 16 * 1024,
            history_batch: 20,
            hub_setup_emails_per_day: 3,
            hub_setup_emails_per_ip_hour: 20,
            max_hubs_per_account: 16,
            max_members_per_hub: 32,
            max_memberships_per_account: 32,
            take_overs_per_day: 16,
            take_overs_per_month: 32,
            take_overs_per_camera_month: 3,
            history_per_hub_day: 500,
            history_per_hub_day_paid: 5000,
            history_per_account_day: 1000,
            history_per_account_day_paid: 20_000,
        }
    }
}

pub struct HomesState {
    pub store: Arc<dyn HomeStore>,
    /// The hub keys the rendezvous registers (and §1 registers on link).
    pub hub_keys: Arc<dyn HubKeys>,
    /// The account service's keys: access tokens, and every ticket here.
    pub keys: Arc<KeySet>,
    pub entitlements: Arc<dyn EntitlementSource>,
    pub accounts: Arc<dyn Accounts>,
    pub mail: Arc<dyn HomeMail>,
    pub rate: RateLimiter,
    pub clock: Arc<dyn Clock>,
    pub limits: HomesLimits,
}

pub type C = Ctx<HomesState>;

/// Every route of `contracts/homes.md` §1–§6, §8 and §9.
pub fn router(state: Arc<HomesState>) -> Router<HomesState> {
    let backup_body = state.limits.backup_max_bytes * 4 / 3 + 4096;
    placeholders::warm_up();
    Router::new(state)
        // §1
        .post("/v1/homes/link-tickets", link::create_ticket)
        .post("/v1/homes/link", link::link)
        .limit(16 * 1024)
        .put("/v1/homes/link", link::update)
        .limit(16 * 1024)
        .delete("/v1/homes/link", link::unlink)
        .get("/v1/me/homes", link::homes)
        .delete("/v1/me/homes/{hubId}", link::forget)
        // §1a
        .post("/v1/homes/member-tickets", link::create_member_ticket)
        .limit(4 * 1024)
        .post("/v1/homes/members", link::add_member)
        .limit(4 * 1024)
        // §2
        .post("/v1/me/homes/{hubId}/rejoin", link::rejoin_token)
        .limit(4 * 1024)
        // §3
        .post("/v1/homes/claims", claims::claim)
        .limit(4 * 1024)
        .delete("/v1/homes/claims/{hash}", claims::release)
        .post("/v1/me/join-requests", claims::ask)
        .limit(8 * 1024)
        .get("/v1/me/join-requests", claims::list)
        .post("/v1/me/join-requests/{id}/deny", claims::deny)
        .post("/v1/me/join-requests/{id}/invite", claims::owner_invite)
        .limit(16 * 1024)
        .delete("/v1/me/join-requests/{id}", claims::remove)
        .get("/v1/homes/join-requests/{id}", claims::hub_read)
        .post("/v1/homes/join-requests/{id}/invite", claims::hub_invite)
        .limit(16 * 1024)
        // §4
        .put("/v1/homes/backup", backup::upload)
        .limit(backup_body)
        .get("/v1/me/backups", backup::list)
        .get("/v1/me/backups/{hubId}", backup::fetch)
        .delete("/v1/me/backups/{hubId}", backup::remove)
        // §5
        .get("/v1/me/settings", settings::read)
        .put("/v1/me/settings", settings::write)
        .limit(64 * 1024)
        .delete("/v1/me/settings", settings::remove)
        // §6
        .post("/v1/homes/history", history::upload)
        .limit(256 * 1024)
        .get("/v1/history/{stream}", history::read)
        // §8
        .post("/v1/me/hub-setup-email", hub_setup::email)
        .limit(4 * 1024)
        // §9
        .get("/v1/homes/plan", plan::read)
}

impl HomesState {
    pub fn now(&self) -> Timestamp {
        self.clock.now()
    }

    /// The signed-in account.
    pub fn account(&self, ctx: &C) -> Result<AuthCtx, ApiError> {
        camstead_platform::auth::require(ctx.headers(), &self.keys, self.clock.as_ref())
    }

    /// A hub-signed request's hub (`push.md`'s signature, any body).
    pub async fn hub(&self, ctx: &C) -> Result<String, ApiError> {
        let now = self.clock.now_secs();
        self.rate
            .hit(
                "homes_hub_ip",
                ctx.source_ip(),
                self.limits.hub_per_ip_minute,
                60,
                now,
            )
            .await?;
        hub_auth::verify(
            self.hub_keys.as_ref(),
            ctx.headers(),
            ctx.req.body(),
            now,
            self.limits.timestamp_window_secs,
        )
        .await
    }

    /// The hub's owner account and its plan, or `409 not_linked`.
    pub async fn owner_plan(&self, hub_id: &str) -> Result<(String, Entitlements), ApiError> {
        let link = self
            .store
            .link(hub_id)
            .await?
            .ok_or_else(|| ApiError::new(ErrorCode::NotLinked))?;
        let e = self.entitlements.entitlements(&link.account_id).await?;
        Ok((link.account_id, e))
    }

    /// The account's email, masked for display (`***` without one).
    pub async fn masked_email(&self, account_id: &str) -> Result<String, ApiError> {
        Ok(camstead_platform::logging::mask_email(
            &self.accounts.email(account_id).await?.unwrap_or_default(),
        ))
    }
}

/// base64url of exactly `n` bytes.
pub(crate) fn is_b64(s: &str, n: usize) -> bool {
    camstead_platform::ed25519::decode_b64url(s).is_some_and(|b| b.len() == n)
}

/// A name a person gave: trimmed, 1–`max` characters, no control
/// characters; `fallback` when empty.
pub(crate) fn name(raw: &str, max: usize, fallback: &str) -> Result<String, ApiError> {
    let n = raw.trim();
    if n.chars().count() > max || n.chars().any(char::is_control) {
        return Err(ApiError::bad_request("Invalid name"));
    }
    Ok(if n.is_empty() {
        fallback.to_string()
    } else {
        n.to_string()
    })
}

/// A hub id (a UUID, as hubs make them).
pub(crate) fn valid_hub_id(id: &str) -> bool {
    id.len() <= 64
        && !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
