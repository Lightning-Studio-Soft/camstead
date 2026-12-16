//! The one place services are assembled. Lambda binaries (`functions/*`)
//! and the local server call these; adding a service means a few lines here.

use std::sync::Arc;

use camstead_auth::browser::{BrowserClient, BrowserSignIn};
use camstead_auth::email::{FakeMailer, Mailer, SesMailer};
use camstead_auth::oidc::{AppleClient, AppleClientConfig, OidcVerifier};
use camstead_auth::state::DEFAULT_E2E_EMAIL_DOMAIN;
use camstead_auth::{AuthState, PurgeMode, ReviewAccount};
use camstead_aws::config::ssm_prefix;
use camstead_aws::{
    DdbAccounts, DdbAlertChannels, DdbHomes, DdbHubKeys, DdbPictures, SesHomeMail, Shared, Ssm,
    Tables, idempotency, rate_limiter,
};
use camstead_commerce::{
    AccountAllowances, AppleApi, AppleVerifier, Commerce, CommerceConfig, CommerceEntitlements,
    CommerceHooks, CommerceState, DdbCommerce, HttpAppleApi, HttpStripe, IapKey, PlayApi,
    PlayClient, PushAuth, RtdnConfig, StripeApi, StripeState, StripeUrls,
};
use camstead_homes::{HomeMail, HomesHooks, HomesLimits, HomesState, HomesSweeper, StoreOwners};
use camstead_metering::status::DEFAULT_BUDGET_USD;
use camstead_metering::{
    Allowances, CloudflareConfig, DdbStore, FileUsage, IceLimits, IceState, MeteringStore, NoUsage,
    Poller, UsageSource,
};
use camstead_plans::{EntitlementSource, HubOwners, HubPlans};
use camstead_platform::clock::{Clock, SystemClock};
use camstead_platform::config::{Env, env_list};
use camstead_platform::hooks::AccountHooks;
use camstead_platform::{ApiError, App};
use camstead_relay::turn::stun_urls_from_env;
use camstead_relay::{
    AlertLimits, AlertsState, CoturnRest, DisabledFcm, FcmSender, HelperState, HttpFcm, NoTurn,
    PictureLimits, PicturesState, PushLimits, PushState, ServiceAccount, TurnProvider, TurnState,
};

/// Every service that stores per-user data: consulted on export, merge and
/// purge (and the App Review account on each sign-in): purchases
/// (`camstead-commerce`) and homes (linked hubs with their alert history
/// and alert channels, claims, join requests, backups, settings;
/// `camstead-homes`).
pub fn account_hooks(shared: &Shared) -> Vec<Arc<dyn AccountHooks>> {
    vec![
        Arc::new(CommerceHooks(commerce(
            &shared.ddb,
            &shared.tables,
            shared.clock.clone(),
            None,
        ))),
        Arc::new(HomesHooks {
            store: homes_store(&shared.ddb, &shared.tables),
            channels: alert_channels(&shared.ddb, &shared.tables),
            clock: shared.clock.clone(),
        }),
        Arc::new(camstead_recording::RecordingHooks {
            store: Arc::new(camstead_recording::DdbRecordingStore::new(
                shared.ddb.clone(),
                shared.tables.hubs.clone(),
            )),
            clock: shared.clock.clone(),
        }),
        Arc::new(camstead_cloud_ai::AiHooks {
            store: ai_store(&shared.ddb, &shared.tables),
        }),
    ]
}

// ---- purchases (contracts/purchases.md, ADR 0027) -----------------------

/// Hosted: purchases tell the account's linked hubs through the rendezvous
/// function (`camstead_aws::rendezvous_ws::InvokePlanNotices`); nothing
/// without `RV_MANAGEMENT_ENDPOINT`.
pub fn attach_plan_notices(commerce: &Commerce, shared: &Shared) {
    let Some(sdk) = &shared.aws else { return };
    if let Some(n) = camstead_aws::rendezvous_ws::InvokePlanNotices::from_env(sdk, shared.env) {
        let _ = commerce.notices.set(Arc::new(n));
    }
}

/// Which account a hub is linked to (ADR 0014 §4): hub linking's records
/// on the hubs table (`contracts/homes.md` §1).
pub fn hub_owners(ddb: &aws_sdk_dynamodb::Client, tables: &Tables) -> Arc<dyn HubOwners> {
    Arc::new(StoreOwners(homes_store(ddb, tables)))
}

/// Purchases on the commerce table; notifications bind only to accounts
/// in this environment's identity table.
pub fn commerce(
    ddb: &aws_sdk_dynamodb::Client,
    tables: &Tables,
    clock: Arc<dyn Clock>,
    launch_at: Option<i64>,
) -> Arc<Commerce> {
    let mut c = Commerce::new(
        Arc::new(DdbCommerce::new(ddb.clone(), tables.commerce.clone())),
        Arc::new(camstead_commerce::DdbAccounts {
            client: ddb.clone(),
            identity_table: tables.identity.clone(),
        }),
        clock,
    );
    c.launch_at = launch_at;
    c.prod = Env::from_env() == Env::Prod;
    c.ai_testers = std::env::var("AI_TESTERS")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|a| !a.is_empty())
        .map(String::from)
        .collect();
    Arc::new(c)
}

/// The relay allowance: a linked hub gets its owner's paid relay
/// (`AccountAllowances`), every other hub the free 1 GB.
pub fn allowances(
    ddb: &aws_sdk_dynamodb::Client,
    tables: &Tables,
    owners: Arc<dyn HubOwners>,
    clock: Arc<dyn Clock>,
) -> Arc<dyn Allowances> {
    Arc::new(AccountAllowances::new(
        owners,
        commerce(ddb, tables, clock, None),
    ))
}

/// An RFC 3339 launch date (SSM `plans/launch_at`, `PLANS_LAUNCH_AT`).
fn parse_launch(raw: &str) -> Option<i64> {
    match chrono::DateTime::parse_from_rfc3339(raw.trim()) {
        Ok(t) => Some(t.timestamp()),
        Err(e) => {
            tracing::error!(error = %e, "bad plans/launch_at; the Founder window starts at the first sale");
            None
        }
    }
}

fn env_i64(key: &str) -> Option<i64> {
    std::env::var(key).ok().and_then(|v| v.trim().parse().ok())
}

fn commerce_config(fake_store: bool) -> CommerceConfig {
    CommerceConfig {
        fake_store,
        bundle_id: env_or("APPLE_BUNDLE_ID", camstead_commerce::APP_ID),
        app_apple_id: env_i64("APPLE_APP_ID"),
        package: env_or("GOOGLE_PACKAGE", camstead_commerce::APP_ID),
    }
}

fn json_param<T: serde::de::DeserializeOwned>(raw: Option<String>, name: &str) -> Option<T> {
    let raw = raw?;
    serde_json::from_str(&raw)
        .map_err(|e| tracing::error!(error = %e, parameter = name, "bad parameter; that store feature is off"))
        .ok()
}

/// The commerce Lambda's state: SSM `apple/iap_key`, `google/play_service_account`,
/// `google/rtdn` and `plans/launch_at` (each optional: what's missing is
/// off and says so), env `APPLE_APP_ID`, `APPLE_BUNDLE_ID`, `GOOGLE_PACKAGE`.
pub async fn commerce_state_aws(shared: &Shared) -> Result<CommerceState, ApiError> {
    let config = commerce_config(false);
    if config.app_apple_id.is_none() {
        tracing::warn!("APPLE_APP_ID not set: only sandbox App Store purchases are accepted");
    }
    let launch_at = shared
        .param("plans/launch_at")
        .await?
        .and_then(|raw| parse_launch(&raw));
    let apple_api: Option<Arc<dyn AppleApi>> =
        match json_param::<IapKey>(shared.param("apple/iap_key").await?, "apple/iap_key") {
            Some(key) => Some(Arc::new(HttpAppleApi::new(
                &key,
                &config.bundle_id,
                shared.clock.clone(),
            )?)),
            None => {
                tracing::warn!("apple/iap_key not set: no App Store Server API");
                None
            }
        };
    let play: Option<Arc<dyn PlayApi>> = match json_param::<camstead_commerce::ServiceAccount>(
        shared.param("google/play_service_account").await?,
        "google/play_service_account",
    ) {
        Some(account) => Some(Arc::new(PlayClient::new(
            account,
            config.package.clone(),
            camstead_commerce::google::PLAY_API,
            shared.clock.clone(),
        )?)),
        None => {
            tracing::warn!("google/play_service_account not set: Play purchases answer 502");
            None
        }
    };
    let push_auth = json_param::<RtdnConfig>(shared.param("google/rtdn").await?, "google/rtdn")
        .map(|c| PushAuth::new(&c));
    let stripe = stripe_state(
        secret_param(shared.param("stripe/api_key").await?),
        secret_param(shared.param("stripe/webhook_secret").await?),
        shared.clock.clone(),
    )?;
    if stripe.api.is_none() {
        tracing::warn!("stripe/api_key not set: Stripe Checkout answers 502");
    }
    if stripe.webhook_secret.is_none() {
        tracing::warn!("stripe/webhook_secret not set: Stripe's webhook answers 401");
    }
    Ok(CommerceState {
        commerce: commerce(&shared.ddb, &shared.tables, shared.clock.clone(), launch_at),
        keys: shared.keys.clone(),
        apple: AppleVerifier::apple(&config.bundle_id, config.app_apple_id, false),
        config,
        apple_api,
        play,
        push_auth,
        stripe,
        rate: rate_limiter(shared.ddb.clone(), shared.tables.commerce.clone()),
    })
}

/// A secret kept as plain text (Stripe's keys): trimmed, empty = unset.
fn secret_param(raw: Option<String>) -> Option<String> {
    raw.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Where Checkout and the portal send the browser back (ADR 0110):
/// `STRIPE_SUCCESS_URL`, `STRIPE_CANCEL_URL`, `STRIPE_PORTAL_RETURN_URL`,
/// else mycamstead.com's `/plus/done`, `/plus/canceled` and `/plus`.
fn stripe_urls() -> StripeUrls {
    let d = StripeUrls::default();
    StripeUrls {
        success: env_or("STRIPE_SUCCESS_URL", &d.success),
        cancel: env_or("STRIPE_CANCEL_URL", &d.cancel),
        portal_return: env_or("STRIPE_PORTAL_RETURN_URL", &d.portal_return),
    }
}

/// Stripe with its API key (`rk_…`/`sk_…`) and webhook secret, each
/// optional.
fn stripe_state(
    api_key: Option<String>,
    webhook_secret: Option<String>,
    clock: Arc<dyn Clock>,
) -> Result<StripeState, ApiError> {
    let api: Option<Arc<dyn StripeApi>> = match api_key {
        Some(key) => Some(Arc::new(HttpStripe::new(
            key,
            env_or("STRIPE_API_BASE", camstead_commerce::stripe::API_BASE),
            clock,
        )?)),
        None => None,
    };
    let seller = stripe_seller();
    tracing::info!(seller = seller.label(), "Stripe Checkout's seller");
    Ok(StripeState {
        api,
        webhook_secret,
        urls: stripe_urls(),
        seller,
        fake: None,
    })
}

/// Who sells through Checkout (ADR 0110): Managed Payments unless
/// `STRIPE_MANAGED_PAYMENTS=false`; then Stripe Tax unless
/// `STRIPE_AUTOMATIC_TAX=false`.
fn stripe_seller() -> camstead_commerce::stripe::Seller {
    camstead_commerce::stripe::Seller::from_settings(
        std::env::var("STRIPE_MANAGED_PAYMENTS").ok().as_deref(),
        std::env::var("STRIPE_AUTOMATIC_TAX").ok().as_deref(),
    )
}

/// The local server's: the fake store (`fake:` purchases, Xcode's StoreKit
/// testing, `/_local/store/notify`) with `CAMSTEAD_DEV=1`, and the real
/// stores when their files are given (`APPLE_IAP_KEY_FILE`,
/// `PLAY_SERVICE_ACCOUNT_FILE`, `GOOGLE_RTDN_FILE`); `PLANS_LAUNCH_AT`.
pub fn commerce_state_local(shared: &Shared, fake_store: bool) -> Result<CommerceState, ApiError> {
    let config = commerce_config(fake_store);
    let file = |key: &str| {
        std::env::var(key)
            .ok()
            .filter(|p| !p.trim().is_empty())
            .and_then(|p| {
                std::fs::read_to_string(&p)
                    .map_err(|e| tracing::error!(error = %e, path = %p, "unreadable {key}"))
                    .ok()
            })
    };
    let apple_api: Option<Arc<dyn AppleApi>> =
        match json_param::<IapKey>(file("APPLE_IAP_KEY_FILE"), "APPLE_IAP_KEY_FILE") {
            Some(key) => Some(Arc::new(HttpAppleApi::new(
                &key,
                &config.bundle_id,
                shared.clock.clone(),
            )?)),
            None => None,
        };
    let play: Option<Arc<dyn PlayApi>> = match json_param::<camstead_commerce::ServiceAccount>(
        file("PLAY_SERVICE_ACCOUNT_FILE"),
        "PLAY_SERVICE_ACCOUNT_FILE",
    ) {
        Some(account) => Some(Arc::new(PlayClient::new(
            account,
            config.package.clone(),
            camstead_commerce::google::PLAY_API,
            shared.clock.clone(),
        )?)),
        None => None,
    };
    let launch_at = std::env::var("PLANS_LAUNCH_AT")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .and_then(|v| parse_launch(&v));
    // Stripe test mode with its keys in files (the webhook secret from
    // `stripe listen`), else the fake Stripe with the fake store.
    let stripe = match secret_param(file("STRIPE_API_KEY_FILE")) {
        Some(key) => stripe_state(
            Some(key),
            secret_param(file("STRIPE_WEBHOOK_SECRET_FILE")),
            shared.clock.clone(),
        )?,
        None if fake_store => StripeState {
            seller: stripe_seller(),
            ..camstead_commerce::fakes::FakeStripe::state(local_base_url(), stripe_urls())
        },
        None => StripeState::default(),
    };
    Ok(CommerceState {
        commerce: commerce(&shared.ddb, &shared.tables, shared.clock.clone(), launch_at),
        keys: shared.keys.clone(),
        apple: AppleVerifier::apple(&config.bundle_id, config.app_apple_id, fake_store),
        config,
        apple_api,
        play,
        push_auth: json_param::<RtdnConfig>(file("GOOGLE_RTDN_FILE"), "GOOGLE_RTDN_FILE")
            .map(|c| PushAuth::new(&c)),
        stripe,
        rate: rate_limiter(shared.ddb.clone(), shared.tables.commerce.clone()),
    })
}

/// The local server's own address, for the fake Stripe's Checkout URLs
/// (`LOCAL_BASE_URL`, else `http://127.0.0.1:$PORT`).
fn local_base_url() -> String {
    std::env::var("LOCAL_BASE_URL")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| format!("http://127.0.0.1:{}", env_or("PORT", "8787")))
}

// ---- homes (contracts/homes.md, ADR 0028) -----------------------------------

/// Hub links, claims, join requests, backups, settings and the alert
/// history, on the hubs table.
pub fn homes_store(ddb: &aws_sdk_dynamodb::Client, tables: &Tables) -> Arc<DdbHomes> {
    Arc::new(DdbHomes::new(ddb.clone(), tables.hubs.clone()))
}

/// What deletes expired backups and deleted accounts' alert history.
pub fn homes_sweeper(
    ddb: &aws_sdk_dynamodb::Client,
    tables: &Tables,
    entitlements: Arc<dyn EntitlementSource>,
    clock: Arc<dyn Clock>,
) -> HomesSweeper {
    HomesSweeper {
        store: homes_store(ddb, tables),
        entitlements,
        clock,
    }
}

/// The same for the `recording-sweep` Lambda: DynamoDB only, so it runs
/// where cloud recording isn't set up too.
pub async fn homes_sweeper_aws() -> HomesSweeper {
    let env = Env::from_env();
    let endpoint = std::env::var("DYNAMODB_ENDPOINT")
        .ok()
        .filter(|s| !s.is_empty());
    let ddb = camstead_aws::ddb::client(endpoint.as_deref()).await;
    let tables = Tables::from_env(env);
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let plans = CommerceEntitlements(commerce(&ddb, &tables, clock.clone(), None));
    homes_sweeper(&ddb, &tables, Arc::new(plans), clock)
}

/// What an account's plan gives it on AWS: its purchases.
pub fn entitlement_source_aws(shared: &Shared) -> Arc<dyn EntitlementSource> {
    Arc::new(CommerceEntitlements(commerce(
        &shared.ddb,
        &shared.tables,
        shared.clock.clone(),
        None,
    )))
}

/// A hub's owner and plan, for the relay's alert limits.
pub fn hub_plans(
    shared: &Shared,
    owners: Arc<dyn HubOwners>,
    entitlements: Arc<dyn EntitlementSource>,
) -> Arc<HubPlans> {
    Arc::new(HubPlans::new(owners, entitlements, shared.clock.clone()))
}

/// The homes service with the given plans and mailer.
pub fn homes_state(
    shared: &Shared,
    entitlements: Arc<dyn EntitlementSource>,
    mail: Arc<dyn HomeMail>,
) -> HomesState {
    HomesState {
        store: homes_store(&shared.ddb, &shared.tables),
        hub_keys: hub_keys(shared),
        keys: shared.keys.clone(),
        entitlements,
        accounts: Arc::new(DdbAccounts::new(
            shared.ddb.clone(),
            shared.tables.identity.clone(),
        )),
        mail,
        rate: rate_limiter(shared.ddb.clone(), shared.tables.hubs.clone()),
        clock: shared.clock.clone(),
        limits: HomesLimits::default(),
    }
}

/// The homes Lambda: SES from `MAIL_FROM`, plans from
/// [`entitlement_source_aws`].
pub fn homes_state_aws(shared: &Shared) -> Result<HomesState, ApiError> {
    let aws = shared
        .aws
        .clone()
        .ok_or_else(|| ApiError::internal("aws config missing"))?;
    let from = env_or("MAIL_FROM", "Camstead <no-reply@camstead.example>");
    let mail: Arc<dyn HomeMail> =
        Arc::new(SesHomeMail::new(aws_sdk_sesv2::Client::new(&aws), from));
    Ok(homes_state(shared, entitlement_source_aws(shared), mail))
}

/// The local server's homes: its plans (purchases under plans set by hand,
/// `/_local/entitlements`), emails kept in memory (`/_local/home-mail`).
pub fn homes_state_local(
    shared: &Shared,
    entitlements: Arc<dyn EntitlementSource>,
    mail: Arc<camstead_homes::FakeHomeMail>,
) -> HomesState {
    homes_state(shared, entitlements, mail)
}

/// The homes Lambda's routes.
pub fn homes_app(homes: Arc<HomesState>) -> App {
    App::new().mount(camstead_homes::router(homes).into_service())
}

/// The app's bundle id (registered 2026-10-11): the default Sign in with
/// Apple audience (`APPLE_AUDIENCES` adds service ids).
const APP_BUNDLE_ID: &str = "com.mycamstead.app";

fn audiences(key: &str, default: &[&str]) -> Vec<String> {
    let v = env_list(key);
    if v.is_empty() {
        default.iter().map(|s| s.to_string()).collect()
    } else {
        v
    }
}

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| default.to_string())
}

fn e2e_domain() -> String {
    env_or("E2E_EMAIL_DOMAIN", DEFAULT_E2E_EMAIL_DOMAIN)
        .trim_start_matches('@')
        .to_lowercase()
}

/// Auth state for Lambda (SES, real Apple/Google JWKS, secrets from SSM).
pub async fn auth_state_aws(shared: &Shared) -> Result<AuthState, ApiError> {
    let aws = shared
        .aws
        .clone()
        .ok_or_else(|| ApiError::internal("aws config missing"))?;
    let from = env_or("MAIL_FROM", "Camstead <no-reply@camstead.example>");
    let mailer: Arc<dyn Mailer> = Arc::new(SesMailer::new(aws_sdk_sesv2::Client::new(&aws), from));
    let otp_pepper = shared
        .param("auth/otp_pepper")
        .await?
        .ok_or_else(|| ApiError::internal("missing SSM auth/otp_pepper"))?;
    let e2e_email_code = if shared.env.is_non_prod() {
        shared.param("e2e/email_code").await?
    } else {
        None
    };
    let review = match shared.param("review/account").await? {
        Some(raw) => {
            match serde_json::from_str::<ReviewAccount>(&raw).map(|r| r.checked_for(shared.env)) {
                Ok(Ok(account)) => Some(account),
                Ok(Err(why)) => {
                    tracing::error!(why, "bad review/account parameter; no review account");
                    None
                }
                Err(e) => {
                    tracing::error!(error = %e, "bad review/account parameter; no review account");
                    None
                }
            }
        }
        None => None,
    };
    let apple_client = match shared.param("apple/signin").await? {
        Some(raw) => match serde_json::from_str::<AppleClientConfig>(&raw) {
            Ok(cfg) => Some(AppleClient::new(cfg)),
            Err(e) => {
                tracing::error!(error = %e, "bad apple/signin parameter; Apple token revocation disabled");
                None
            }
        },
        None => None,
    };
    // A computer's browser sign-in (ADR 0111): each provider is on once
    // its client is named, Apple once the API's origin is known too.
    let browser_client = |key: &str, verifier: fn(Vec<String>) -> OidcVerifier| {
        let id = env_or(key, "");
        (!id.is_empty()).then(|| BrowserClient {
            verifier: Arc::new(verifier(vec![id.clone()])),
            client_id: id,
        })
    };
    let browser = BrowserSignIn::new(
        &env_or("BROWSER_ORIGIN", ""),
        browser_client("BROWSER_GOOGLE_CLIENT_ID", OidcVerifier::google),
        browser_client("BROWSER_APPLE_SERVICES_ID", OidcVerifier::apple),
        &otp_pepper,
    );
    Ok(AuthState {
        ddb: shared.ddb.clone(),
        tables: shared.tables.clone(),
        keys: shared.keys.clone(),
        clock: shared.clock.clone(),
        env: shared.env,
        mailer,
        apple: Arc::new(OidcVerifier::apple(audiences(
            "APPLE_AUDIENCES",
            &[APP_BUNDLE_ID],
        ))),
        google: Arc::new(OidcVerifier::google(env_list("GOOGLE_AUDIENCES"))),
        apple_client,
        browser,
        otp_pepper,
        e2e_email_code,
        e2e_email_domain: e2e_domain(),
        review,
        hooks: account_hooks(shared),
        purge: PurgeMode::Inline,
        rate: rate_limiter(shared.ddb.clone(), shared.tables.identity.clone()),
    })
}

/// Local/test settings for the auth service.
pub struct LocalAuth {
    pub mailer: Arc<FakeMailer>,
    /// JWKS URL for fake Apple/Google tokens (the local server serves one).
    pub jwks_url: String,
    pub e2e_email_code: String,
    /// The App Review account (`REVIEW_EMAIL` / `REVIEW_CODE` locally).
    pub review: Option<ReviewAccount>,
    pub purge: PurgeMode,
}

/// The local server's browser sign-in (ADR 0111): on by default, its ID
/// tokens from the fake provider (`/_local/id-token` with the client as
/// `aud`), its origin the server's own (`LOCAL_BASE_URL`).
/// `BROWSER_GOOGLE_CLIENT_ID` and `BROWSER_APPLE_SERVICES_ID` rename the
/// clients; empty turns one off.
fn browser_local(jwks_url: &str, secret: &str) -> BrowserSignIn {
    let client = |key: &str, default: &str, issuers: Vec<String>| {
        let id = std::env::var(key).unwrap_or_else(|_| default.to_string());
        let id = id.trim().to_string();
        (!id.is_empty()).then(|| BrowserClient {
            verifier: Arc::new(OidcVerifier::new(jwks_url, issuers, vec![id.clone()])),
            client_id: id,
        })
    };
    BrowserSignIn::new(
        &local_base_url(),
        client(
            "BROWSER_GOOGLE_CLIENT_ID",
            LOCAL_BROWSER_GOOGLE,
            camstead_auth::oidc::GOOGLE_ISSUERS
                .iter()
                .map(|s| s.to_string())
                .collect(),
        ),
        client(
            "BROWSER_APPLE_SERVICES_ID",
            LOCAL_BROWSER_APPLE,
            vec![camstead_auth::oidc::APPLE_ISSUER.to_string()],
        ),
        secret,
    )
}

/// The local server's browser clients (the fake provider mints for them).
pub const LOCAL_BROWSER_GOOGLE: &str = "local-google-browser";
pub const LOCAL_BROWSER_APPLE: &str = "local.camstead.signin";

/// Auth state for the local server and integration tests.
pub fn auth_state_local(shared: &Shared, local: &LocalAuth) -> AuthState {
    AuthState {
        browser: browser_local(&local.jwks_url, "local-pepper"),
        ddb: shared.ddb.clone(),
        tables: shared.tables.clone(),
        keys: shared.keys.clone(),
        clock: shared.clock.clone(),
        env: shared.env,
        mailer: local.mailer.clone(),
        apple: Arc::new(OidcVerifier::new(
            &local.jwks_url,
            vec![camstead_auth::oidc::APPLE_ISSUER.to_string()],
            audiences("APPLE_AUDIENCES", &[APP_BUNDLE_ID]),
        )),
        google: Arc::new(OidcVerifier::new(
            &local.jwks_url,
            camstead_auth::oidc::GOOGLE_ISSUERS
                .iter()
                .map(|s| s.to_string())
                .collect(),
            audiences("GOOGLE_AUDIENCES", &["local-google-client"]),
        )),
        apple_client: None,
        otp_pepper: "local-pepper".into(),
        e2e_email_code: Some(local.e2e_email_code.clone()),
        e2e_email_domain: e2e_domain(),
        review: local.review.clone(),
        hooks: account_hooks(shared),
        purge: local.purge.clone(),
        rate: rate_limiter(shared.ddb.clone(), shared.tables.identity.clone()),
    }
}

/// The hub key registry (shared by the rendezvous and the push relay).
pub fn hub_keys(shared: &Shared) -> Arc<DdbHubKeys> {
    Arc::new(DdbHubKeys::new(
        shared.ddb.clone(),
        shared.tables.hubs.clone(),
    ))
}

/// Push relay state with the given FCM sender; `plans` gives Plus owners'
/// hubs their higher alert limits.
pub fn push_state(shared: &Shared, fcm: Arc<dyn FcmSender>, plans: Arc<HubPlans>) -> PushState {
    PushState {
        hub_keys: hub_keys(shared),
        fcm,
        rate: rate_limiter(shared.ddb.clone(), shared.tables.hubs.clone()),
        answers: idempotency(shared.ddb.clone(), shared.tables.hubs.clone()),
        clock: shared.clock.clone(),
        limits: PushLimits::default(),
        plans: Some(plans),
    }
}

fn alert_channels(ddb: &aws_sdk_dynamodb::Client, tables: &Tables) -> Arc<DdbAlertChannels> {
    Arc::new(DdbAlertChannels::new(ddb.clone(), tables.hubs.clone()))
}

/// Camera alerts (`contracts/alerts.md`): channels and their counters on the
/// hubs table, sent with the push relay's FCM sender.
pub fn alerts_state(shared: &Shared, fcm: Arc<dyn FcmSender>) -> AlertsState {
    AlertsState {
        channels: alert_channels(&shared.ddb, &shared.tables),
        fcm,
        rate: rate_limiter(shared.ddb.clone(), shared.tables.hubs.clone()),
        clock: shared.clock.clone(),
        limits: AlertLimits::default(),
    }
}

/// Alert pictures (ADR 0019): sealed, on the hubs table with its `ttl`;
/// the same higher limits as pushes.
pub fn pictures_state(shared: &Shared, plans: Option<Arc<HubPlans>>) -> PicturesState {
    PicturesState {
        pictures: Arc::new(DdbPictures::new(
            shared.ddb.clone(),
            shared.tables.hubs.clone(),
        )),
        hub_keys: hub_keys(shared),
        rate: rate_limiter(shared.ddb.clone(), shared.tables.hubs.clone()),
        clock: shared.clock.clone(),
        limits: PictureLimits::default(),
        plans,
    }
}

/// FCM for Lambda: the service account from SSM `fcm/service_account`
/// (the Firebase key JSON). Missing or bad → pushes answer `failed`.
pub async fn fcm_aws(shared: &Shared) -> Result<Arc<dyn FcmSender>, ApiError> {
    Ok(match shared.param("fcm/service_account").await? {
        Some(raw) => match serde_json::from_str::<ServiceAccount>(&raw) {
            Ok(account) => Arc::new(HttpFcm::new(account)?),
            Err(e) => {
                tracing::error!(error = %e, "bad fcm/service_account parameter; push disabled");
                Arc::new(DisabledFcm)
            }
        },
        None => {
            tracing::warn!("fcm/service_account not set; push disabled");
            Arc::new(DisabledFcm)
        }
    })
}

/// `GET /v1/turn`: STUN from `STUN_URLS`, no TURN. Metered relay goes
/// through the hub (`POST /v1/relay/ice`), so signed-in users never get
/// unmetered Cloudflare credentials here.
pub fn turn_state(shared: &Shared) -> TurnState {
    TurnState {
        keys: shared.keys.clone(),
        clock: shared.clock.clone(),
        stun_urls: stun_urls_from_env(),
        ttl_seconds: 86_400,
        provider: Arc::new(NoTurn),
    }
}

/// The relay Lambda's routes: push, camera alerts, alert pictures, relay ICE,
/// TURN and
/// helper.
pub fn relay_app(
    shared: &Shared,
    push: Arc<PushState>,
    alerts: Arc<AlertsState>,
    ice: Arc<IceState>,
) -> App {
    let pictures = Arc::new(pictures_state(shared, push.plans.clone()));
    App::new()
        .mount(camstead_relay::push::router(push).into_service())
        .mount(camstead_relay::alerts::router(alerts).into_service())
        .mount(camstead_relay::pictures::router(pictures).into_service())
        .mount(camstead_metering::ice::router(ice).into_service())
        .mount(camstead_relay::turn::router(Arc::new(turn_state(shared))).into_service())
        .mount(camstead_relay::helper::router(Arc::new(HelperState::from_env())).into_service())
}

/// Every HTTP route, as the local server serves them (the rendezvous
/// WebSockets are mounted next to it by the local server).
pub fn full_app(
    shared: &Shared,
    auth: Arc<AuthState>,
    push: Arc<PushState>,
    alerts: Arc<AlertsState>,
    ice: Arc<IceState>,
    commerce: Arc<CommerceState>,
    homes: Arc<HomesState>,
) -> App {
    let pictures = Arc::new(pictures_state(shared, push.plans.clone()));
    App::new()
        .mount(camstead_auth::router(auth).into_service())
        .mount(camstead_commerce::router(commerce).into_service())
        .mount(camstead_homes::router(homes).into_service())
        .mount(camstead_relay::push::router(push).into_service())
        .mount(camstead_relay::alerts::router(alerts).into_service())
        .mount(camstead_relay::pictures::router(pictures).into_service())
        .mount(camstead_metering::ice::router(ice).into_service())
        .mount(camstead_relay::turn::router(Arc::new(turn_state(shared))).into_service())
        .mount(camstead_relay::helper::router(Arc::new(HelperState::from_env())).into_service())
}

// ---- relay metering (ADR 0015, contracts/relay.md) ----------------------

/// What `POST /v1/relay/ice` and the metering pass run with, read once at
/// cold start (secrets never logged).
pub struct Metering {
    /// `None`: no TURN provider set up, the state is `unavailable`.
    pub provider: Option<Arc<dyn TurnProvider>>,
    pub usage: Arc<dyn UsageSource>,
    /// Free-relay budget for the month, in dollars.
    pub budget_usd: f64,
}

impl Metering {
    pub fn unavailable() -> Self {
        Self {
            provider: None,
            usage: Arc::new(NoUsage),
            budget_usd: DEFAULT_BUDGET_USD,
        }
    }
}

fn parse_budget(raw: &str, source: &str) -> f64 {
    match raw.trim().parse::<f64>() {
        Ok(v) if v.is_finite() && v >= 0.0 => v,
        _ => {
            tracing::error!(source, "bad relay budget; using the default");
            DEFAULT_BUDGET_USD
        }
    }
}

/// From SSM: `cloudflare/turn` (`{accountId, keyId, keyToken,
/// analyticsToken}`) and `relay/budget_usd` (default 50). A missing or
/// unreadable parameter leaves the relay `unavailable`; it never stops the
/// Lambda (push keeps working).
pub async fn metering_from_ssm(ssm: &Ssm, prefix: &str) -> Metering {
    let read = |name: String| async move {
        ssm.get(&name).await.unwrap_or_else(|e| {
            tracing::error!(parameter = %name, error = %e.message, "SSM read failed");
            None
        })
    };
    let budget_usd = match read(format!("{prefix}/relay/budget_usd")).await {
        Some(raw) => parse_budget(&raw, "relay/budget_usd"),
        None => DEFAULT_BUDGET_USD,
    };
    let cloudflare = match read(format!("{prefix}/cloudflare/turn")).await {
        Some(raw) => match CloudflareConfig::parse(&raw) {
            Ok(cfg) => Some(cfg),
            Err(why) => {
                tracing::error!(why, "bad cloudflare/turn parameter; relay unavailable");
                None
            }
        },
        None => {
            tracing::warn!("cloudflare/turn not set; relay unavailable");
            None
        }
    };
    match cloudflare.map(|c| Ok::<_, ApiError>((c.turn()?, c.analytics()?))) {
        Some(Ok((turn, analytics))) => Metering {
            provider: Some(Arc::new(turn)),
            usage: Arc::new(analytics),
            budget_usd,
        },
        Some(Err(e)) => {
            tracing::error!(error = %e.message, "cloudflare clients; relay unavailable");
            Metering {
                budget_usd,
                ..Metering::unavailable()
            }
        }
        None => Metering {
            budget_usd,
            ..Metering::unavailable()
        },
    }
}

/// For the local server, from env:
/// - `CLOUDFLARE_TURN_FILE`: the SSM JSON in a file (real Cloudflare);
/// - else `RELAY_COTURN_URLS` (comma-separated `turn:` URLs) and
///   `RELAY_COTURN_SECRET` (coturn's `static-auth-secret`): coturn;
/// - else `unavailable`.
///
/// `RELAY_USAGE_FILE` (a JSON map `{hubId: bytes}`, re-read every pass)
/// replaces the usage source; `RELAY_BUDGET_USD` the budget (50).
pub fn metering_from_env(clock: Arc<dyn Clock>) -> Result<Metering, ApiError> {
    let budget_usd = std::env::var("RELAY_BUDGET_USD")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(|v| parse_budget(&v, "RELAY_BUDGET_USD"))
        .unwrap_or(DEFAULT_BUDGET_USD);
    let usage_file = std::env::var("RELAY_USAGE_FILE")
        .ok()
        .filter(|v| !v.trim().is_empty());
    let mut m = Metering {
        budget_usd,
        ..Metering::unavailable()
    };
    let cf_file = std::env::var("CLOUDFLARE_TURN_FILE")
        .ok()
        .filter(|v| !v.trim().is_empty());
    let coturn_urls = env_list("RELAY_COTURN_URLS");
    let coturn_secret = std::env::var("RELAY_COTURN_SECRET").unwrap_or_default();
    if let Some(path) = cf_file {
        let raw = std::fs::read_to_string(&path)
            .map_err(|e| ApiError::internal(format!("CLOUDFLARE_TURN_FILE {path}: {e}")))?;
        let cfg = CloudflareConfig::parse(&raw)
            .map_err(|why| ApiError::internal(format!("CLOUDFLARE_TURN_FILE {path}: {why}")))?;
        tracing::info!(key = %cfg.key_id, "relay: Cloudflare TURN");
        m.provider = Some(Arc::new(cfg.turn()?));
        m.usage = Arc::new(cfg.analytics()?);
    } else if !coturn_urls.is_empty() && !coturn_secret.trim().is_empty() {
        tracing::info!(urls = ?coturn_urls, "relay: coturn (use-auth-secret)");
        m.provider = Some(Arc::new(CoturnRest::new(
            coturn_urls,
            coturn_secret.trim(),
            clock,
        )));
    } else {
        tracing::info!(
            "relay: no TURN provider (RELAY_COTURN_URLS + RELAY_COTURN_SECRET); unavailable"
        );
    }
    if let Some(path) = usage_file {
        tracing::info!(path = %path, "relay usage from a file");
        m.usage = Arc::new(FileUsage::new(path));
    }
    Ok(m)
}

/// Metering state on the hubs table (`RELAY#…` items).
pub fn metering_store(ddb: &aws_sdk_dynamodb::Client, tables: &Tables) -> Arc<DdbStore> {
    Arc::new(DdbStore::new(ddb.clone(), tables.hubs.clone()))
}

/// `POST /v1/relay/ice` state: allowances read live from the hub's owner
/// account, so a purchase counts from the next request.
pub fn ice_state(shared: &Shared, metering: &Metering, owners: Arc<dyn HubOwners>) -> IceState {
    IceState {
        hub_keys: hub_keys(shared),
        provider: metering.provider.clone(),
        store: metering_store(&shared.ddb, &shared.tables),
        allowances: allowances(&shared.ddb, &shared.tables, owners, shared.clock.clone()),
        rate: rate_limiter(shared.ddb.clone(), shared.tables.hubs.clone()),
        clock: shared.clock.clone(),
        stun_urls: stun_urls_from_env(),
        limits: IceLimits::default(),
    }
}

/// The metering pass, or `None` without a TURN provider (nothing to meter).
/// It settles each hub's allowance (top-ups past the monthly amount).
pub fn poller(
    store: Arc<dyn MeteringStore>,
    metering: &Metering,
    allowances: Arc<dyn Allowances>,
    clock: Arc<dyn Clock>,
) -> Option<Poller> {
    let provider = metering.provider.clone()?;
    let mut p = Poller::new(store, metering.usage.clone(), provider, allowances, clock);
    p.budget_usd = metering.budget_usd;
    Some(p)
}

// ---- cloud recording (ADR 0029, contracts/recording.md) -----------------

/// The bucket side of cloud recording: who mints hub credentials, and how
/// the sweep deletes. `None` where it isn't set up (the routes answer
/// `503`/`404`).
pub struct RecordingSetup {
    pub minter: Arc<dyn camstead_recording::Minter>,
    pub bucket: Arc<dyn camstead_recording::RecordingBucket>,
}

/// From SSM `cloudflare/r2` (`{accountId, bucket, accessKeyId,
/// secretAccessKey, apiToken}`); missing or bad leaves recording off.
pub async fn recording_from_ssm(ssm: &Ssm, prefix: &str) -> Option<RecordingSetup> {
    let raw = match ssm.get(&format!("{prefix}/cloudflare/r2")).await {
        Ok(Some(raw)) => raw,
        Ok(None) => {
            tracing::info!("cloudflare/r2 not set; cloud recording off");
            return None;
        }
        Err(e) => {
            tracing::error!(error = %e.message, "SSM cloudflare/r2; cloud recording off");
            return None;
        }
    };
    let cfg = match camstead_recording::R2Config::parse(&raw) {
        Ok(cfg) => cfg,
        Err(why) => {
            tracing::error!(why, "bad cloudflare/r2 parameter; cloud recording off");
            return None;
        }
    };
    let bucket = camstead_recording::S3Bucket::new(
        &cfg.endpoint(),
        "auto",
        &cfg.bucket,
        &cfg.access_key_id,
        &cfg.secret_access_key,
    )
    .with_root(&cfg.root);
    match camstead_recording::R2Minter::new(cfg) {
        Ok(minter) => Some(RecordingSetup {
            minter: Arc::new(minter),
            bucket: Arc::new(bucket),
        }),
        Err(e) => {
            tracing::error!(error = %e.message, "R2 client; cloud recording off");
            None
        }
    }
}

/// For the local server: `RECORDING_S3_ENDPOINT`, `RECORDING_S3_BUCKET`,
/// `RECORDING_S3_KEY`, `RECORDING_S3_SECRET` (and `RECORDING_S3_REGION`,
/// us-east-1): a local S3 server whose own key every hub gets (nothing is
/// scoped: QA only). `RECORDING_S3_ENDPOINT=memory` keeps a bucket in
/// memory (e2e). Unset: recording off.
pub fn recording_from_env() -> Option<RecordingSetup> {
    let endpoint = std::env::var("RECORDING_S3_ENDPOINT")
        .ok()
        .filter(|v| !v.trim().is_empty())?;
    let bucket = env_or("RECORDING_S3_BUCKET", "camstead-recordings-local");
    let key = env_or("RECORDING_S3_KEY", "local");
    let secret = env_or("RECORDING_S3_SECRET", "local");
    let region = env_or("RECORDING_S3_REGION", "us-east-1");
    let minter = Arc::new(camstead_recording::StaticMinter {
        storage: camstead_recording::RecordingStorage {
            endpoint: endpoint.clone(),
            region: region.clone(),
            bucket: bucket.clone(),
            root: String::new(),
        },
        access_key_id: key.clone(),
        secret_access_key: secret.clone(),
    });
    tracing::warn!(endpoint = %endpoint, bucket = %bucket, "cloud recording on a local S3 server: credentials aren't scoped (QA only)");
    let store: Arc<dyn camstead_recording::RecordingBucket> = if endpoint == "memory" {
        Arc::new(camstead_recording::MemoryBucket::default())
    } else {
        Arc::new(camstead_recording::S3Bucket::new(
            &endpoint, &region, &bucket, &key, &secret,
        ))
    };
    Some(RecordingSetup {
        minter,
        bucket: store,
    })
}

/// The account documents on the hubs table, the hubs' owners, and the
/// recording tier the account bought (its purchases on the commerce table).
pub fn recording_service(
    ddb: &aws_sdk_dynamodb::Client,
    tables: &Tables,
    minter: Arc<dyn camstead_recording::Minter>,
    owners: Arc<dyn HubOwners>,
    commerce: Arc<Commerce>,
    clock: Arc<dyn Clock>,
) -> Arc<camstead_recording::RecordingService> {
    Arc::new(camstead_recording::RecordingService {
        store: Arc::new(camstead_recording::DdbRecordingStore::new(
            ddb.clone(),
            tables.hubs.clone(),
        )),
        subscriptions: Arc::new(camstead_recording::CommerceSubscriptions(commerce)),
        owners,
        minter,
        clock,
    })
}

/// `recording` in `GET /v1/me/entitlements` (and purchase answers):
/// `commerce` asks the account's plans (read only; no bucket needed).
pub fn attach_recording(commerce: &Arc<Commerce>, ddb: &aws_sdk_dynamodb::Client, tables: &Tables) {
    let view = recording_service(
        ddb,
        tables,
        Arc::new(camstead_recording::minter::Unavailable),
        hub_owners(ddb, tables),
        Arc::clone(commerce),
        commerce.clock.clone(),
    );
    let _ = commerce.recording.set(view);
}

/// The recording routes' state (`ftps`: cameras that upload themselves, ADR
/// 0034).
pub fn recording_state(
    shared: &Shared,
    service: Arc<camstead_recording::RecordingService>,
    ftps: Option<camstead_recording::FtpsConfig>,
) -> camstead_recording::RecordingState {
    camstead_recording::RecordingState {
        service,
        keys: shared.keys.clone(),
        hub_keys: hub_keys(shared),
        rate: rate_limiter(shared.ddb.clone(), shared.tables.hubs.clone()),
        ftps,
    }
}

/// The FTPS ingest's address and token, from `{"host","port","serverToken"}`
/// (SSM `ftps`, or `FTPS_*` locally).
pub fn ftps_config(
    host: &str,
    port: u16,
    server_token: &str,
) -> Option<camstead_recording::FtpsConfig> {
    (!host.is_empty() && server_token.len() >= 32).then(|| camstead_recording::FtpsConfig {
        host: host.to_string(),
        port,
        server_token_hash: camstead_platform::ids::sha256_hex(server_token),
    })
}

/// SSM `/camstead/<env>/ftps` (`None`: the FTPS routes answer `404`).
pub async fn ftps_from_ssm(ssm: &Ssm, prefix: &str) -> Option<camstead_recording::FtpsConfig> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Raw {
        host: String,
        port: u16,
        server_token: String,
    }
    let raw = match ssm.get(&format!("{prefix}/ftps")).await {
        Ok(Some(raw)) => raw,
        Ok(None) => return None,
        Err(e) => {
            tracing::error!(error = %e.message, "SSM ftps; cameras can't upload themselves");
            return None;
        }
    };
    match serde_json::from_str::<Raw>(&raw) {
        Ok(r) => ftps_config(&r.host, r.port, &r.server_token),
        Err(_) => {
            tracing::error!("bad ftps parameter; cameras can't upload themselves");
            None
        }
    }
}

/// Mounts the recording routes on `app`: the real ones, or `503` account
/// routes when recording isn't set up (and no hub route: `404`, as on a
/// self-hosted helper).
pub fn with_recording(app: App, state: Option<Arc<camstead_recording::RecordingState>>) -> App {
    match state {
        Some(state) => app.mount(camstead_recording::router(state).into_service()),
        None => app.mount(camstead_recording::unavailable_router().into_service()),
    }
}

/// The recording routes on Lambda (`None` without `cloudflare/r2`): the
/// hubs' owners from hub linking (`hub_owners`), the tiers from purchases.
pub async fn recording_aws(
    shared: &Shared,
    owners: Arc<dyn HubOwners>,
) -> Option<Arc<camstead_recording::RecordingState>> {
    let ssm = shared.ssm.as_ref()?;
    let setup = recording_from_ssm(ssm, &ssm_prefix(shared.env)).await?;
    let service = recording_service(
        &shared.ddb,
        &shared.tables,
        setup.minter.clone(),
        owners,
        commerce(&shared.ddb, &shared.tables, shared.clock.clone(), None),
        shared.clock.clone(),
    );
    let ftps = ftps_from_ssm(ssm, &ssm_prefix(shared.env)).await;
    Some(Arc::new(recording_state(shared, service, ftps)))
}

/// The `recording-sweep` Lambda's sweeper (`None` without `cloudflare/r2`).
/// DynamoDB and SSM only (no signing keys, no hub keys).
pub async fn sweeper_aws() -> Result<Option<camstead_recording::Sweeper>, ApiError> {
    let env = Env::from_env();
    let aws = camstead_aws::config::aws_config().await;
    let ssm = Ssm::new(&aws);
    let Some(setup) = recording_from_ssm(&ssm, &ssm_prefix(env)).await else {
        return Ok(None);
    };
    let endpoint = std::env::var("DYNAMODB_ENDPOINT")
        .ok()
        .filter(|s| !s.is_empty());
    let ddb = camstead_aws::ddb::client(endpoint.as_deref()).await;
    let tables = Tables::from_env(env);
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let service = recording_service(
        &ddb,
        &tables,
        setup.minter.clone(),
        hub_owners(&ddb, &tables),
        commerce(&ddb, &tables, clock.clone(), None),
        clock,
    );
    Ok(Some(camstead_recording::Sweeper {
        service,
        bucket: setup.bucket,
    }))
}

/// The `relay-meter` Lambda's poller: DynamoDB and SSM only (no signing
/// keys, no hub keys).
pub async fn poller_aws() -> Result<Option<Poller>, ApiError> {
    let env = Env::from_env();
    let aws = camstead_aws::config::aws_config().await;
    let ssm = Ssm::new(&aws);
    let metering = metering_from_ssm(&ssm, &ssm_prefix(env)).await;
    let endpoint = std::env::var("DYNAMODB_ENDPOINT")
        .ok()
        .filter(|s| !s.is_empty());
    let ddb = camstead_aws::ddb::client(endpoint.as_deref()).await;
    let tables = Tables::from_env(env);
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let owners = hub_owners(&ddb, &tables);
    Ok(poller(
        metering_store(&ddb, &tables),
        &metering,
        allowances(&ddb, &tables, owners, clock.clone()),
        clock,
    ))
}

// ---- Cloud AI (ADR 0116, contracts/ai.md) -------------------------------

/// SSM `/camstead/<env>/anthropic/api_key`: the default Claude API key
/// parameter (a plain string or a SecureString). Absent: Cloud AI answers
/// `ai_unavailable` and hubs are told to send nothing.
pub const ANTHROPIC_KEY_PARAM: &str = "anthropic/api_key";

/// The environment variable naming the key's SSM parameter in full (the
/// template's `AnthropicKeyParameter`, ADR 0116); unset or empty:
/// `<prefix>/anthropic/api_key`.
pub const ANTHROPIC_KEY_PARAM_ENV: &str = "ANTHROPIC_KEY_PARAM";

/// SSM `/camstead/<env>/ai/enabled`: the owner's switch for Cloud AI (ADR
/// 0116). Cloud AI runs only when it reads `true` and the key is there;
/// absent (the default in dev and prod) or anything else: off, so `GET /v1/ai`
/// answers `available: false` and the app offers no Cloud AI.
pub const AI_ENABLED_PARAM: &str = "ai/enabled";

/// Whether the `ai/enabled` value turns Cloud AI on: only `true`.
pub fn ai_enabled(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim().eq_ignore_ascii_case("true"))
}

/// The key's full SSM name: `configured` ([`ANTHROPIC_KEY_PARAM_ENV`]) when
/// it is set, else `<prefix>/anthropic/api_key`.
pub fn anthropic_key_name(prefix: &str, configured: Option<&str>) -> String {
    match configured.map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) => name.to_string(),
        None => format!("{prefix}/{ANTHROPIC_KEY_PARAM}"),
    }
}

/// Where Cloud AI's switch and key are read from: SSM on Lambda, a map in
/// tests.
pub trait AiParams {
    fn get(&self, name: &str) -> impl Future<Output = Result<Option<String>, ApiError>> + Send;
}

impl AiParams for Ssm {
    fn get(&self, name: &str) -> impl Future<Output = Result<Option<String>, ApiError>> + Send {
        Ssm::get(self, name)
    }
}

/// The Claude API key, only when the owner turned Cloud AI on (`flag`, read
/// first; the key isn't read while it's off) and `key` holds a non-empty
/// value. Logs parameter names, never the value.
pub async fn ai_key(params: &impl AiParams, flag: &str, key: &str) -> Option<String> {
    match params.get(flag).await {
        Ok(v) if ai_enabled(v.as_deref()) => {}
        Ok(_) => {
            tracing::info!(flag, "ai/enabled not true; Cloud AI off");
            return None;
        }
        Err(e) => {
            tracing::error!(flag, error = %e.message, "SSM ai/enabled; Cloud AI off");
            return None;
        }
    }
    match params.get(key).await {
        Ok(Some(value)) if !value.trim().is_empty() => Some(value.trim().to_string()),
        Ok(_) => {
            tracing::info!(key, "Claude API key not set; Cloud AI off");
            None
        }
        Err(e) => {
            tracing::error!(key, error = %e.message, "SSM Claude API key; Cloud AI off");
            None
        }
    }
}

/// The Claude API client for a key (`ANTHROPIC_BASE_URL` overrides the
/// address, for the fake API).
pub fn anthropic_client(base: &str, key: &str) -> Option<Arc<dyn camstead_cloud_ai::Anthropic>> {
    match camstead_cloud_ai::HttpAnthropic::new(base, key, std::time::Duration::from_secs(30)) {
        Ok(c) => Some(Arc::new(c)),
        Err(e) => {
            tracing::error!(error = %e, "Claude API client; Cloud AI off");
            None
        }
    }
}

/// The Claude API client, only when the owner turned Cloud AI on
/// (`<prefix>/`[`AI_ENABLED_PARAM`]) and the key is stored (the parameter
/// [`anthropic_key_name`] picks).
pub async fn anthropic_from_ssm(
    ssm: &Ssm,
    prefix: &str,
) -> Option<Arc<dyn camstead_cloud_ai::Anthropic>> {
    let configured = std::env::var(ANTHROPIC_KEY_PARAM_ENV).ok();
    let key_name = anthropic_key_name(prefix, configured.as_deref());
    let flag = format!("{prefix}/{AI_ENABLED_PARAM}");
    let key = ai_key(ssm, &flag, &key_name).await?;
    anthropic_client(camstead_cloud_ai::anthropic::DEFAULT_BASE, &key)
}

pub fn ai_store(
    ddb: &aws_sdk_dynamodb::Client,
    tables: &Tables,
) -> Arc<dyn camstead_cloud_ai::AiStore> {
    Arc::new(camstead_cloud_ai::DdbAiStore::new(
        ddb.clone(),
        tables.hubs.clone(),
    ))
}

pub fn ai_state(
    shared: &Shared,
    store: Arc<dyn camstead_cloud_ai::AiStore>,
    owners: Arc<dyn HubOwners>,
    access: Arc<dyn camstead_cloud_ai::AiAccess>,
    anthropic: Option<Arc<dyn camstead_cloud_ai::Anthropic>>,
) -> camstead_cloud_ai::AiState {
    camstead_cloud_ai::AiState {
        service: Arc::new(camstead_cloud_ai::AiService {
            store,
            owners,
            access,
            anthropic,
            clock: shared.clock.clone(),
        }),
        keys: shared.keys.clone(),
        hub_keys: hub_keys(shared),
        rate: rate_limiter(shared.ddb.clone(), shared.tables.hubs.clone()),
    }
}

pub fn with_ai(app: App, state: Arc<camstead_cloud_ai::AiState>) -> App {
    app.mount(camstead_cloud_ai::router(state).into_service())
}

/// The AI routes on Lambda: DynamoDB, the owners from hub linking, the
/// `ai` entitlement from purchases, the key from SSM.
pub async fn ai_aws(shared: &Shared) -> Arc<camstead_cloud_ai::AiState> {
    let anthropic = match shared.ssm.as_ref() {
        Some(ssm) => anthropic_from_ssm(ssm, &ssm_prefix(shared.env)).await,
        None => None,
    };
    Arc::new(ai_state(
        shared,
        ai_store(&shared.ddb, &shared.tables),
        hub_owners(&shared.ddb, &shared.tables),
        Arc::new(camstead_cloud_ai::EntitlementAi(entitlement_source_aws(
            shared,
        ))),
        anthropic,
    ))
}

/// The `ai-summary` Lambda's job: DynamoDB and SSM only.
pub async fn ai_summary_aws() -> Result<Option<camstead_cloud_ai::SummaryJob>, ApiError> {
    let env = Env::from_env();
    let aws = camstead_aws::config::aws_config().await;
    let ssm = Ssm::new(&aws);
    let Some(anthropic) = anthropic_from_ssm(&ssm, &ssm_prefix(env)).await else {
        return Ok(None);
    };
    let endpoint = std::env::var("DYNAMODB_ENDPOINT")
        .ok()
        .filter(|s| !s.is_empty());
    let ddb = camstead_aws::ddb::client(endpoint.as_deref()).await;
    let tables = Tables::from_env(env);
    let clock: Arc<dyn Clock> = Arc::new(camstead_platform::clock::SystemClock);
    Ok(Some(camstead_cloud_ai::SummaryJob(Arc::new(
        camstead_cloud_ai::AiService {
            store: ai_store(&ddb, &tables),
            owners: hub_owners(&ddb, &tables),
            access: Arc::new(camstead_cloud_ai::EntitlementAi(Arc::new(
                camstead_commerce::CommerceEntitlements(commerce(
                    &ddb,
                    &tables,
                    clock.clone(),
                    None,
                )),
            ))),
            anthropic: Some(anthropic),
            clock,
        },
    ))))
}

#[cfg(test)]
mod ai_switch_tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use camstead_platform::ApiError;

    use super::{AiParams, ai_enabled, ai_key, anthropic_key_name};

    /// SSM as a map; records every name read.
    #[derive(Default)]
    struct FakeParams {
        values: HashMap<String, String>,
        broken: Option<String>,
        reads: Mutex<Vec<String>>,
    }

    impl FakeParams {
        fn with(values: &[(&str, &str)]) -> Self {
            Self {
                values: values
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
                ..Self::default()
            }
        }
        fn reads(&self) -> Vec<String> {
            self.reads.lock().unwrap().clone()
        }
    }

    impl AiParams for FakeParams {
        async fn get(&self, name: &str) -> Result<Option<String>, ApiError> {
            self.reads.lock().unwrap().push(name.to_string());
            if self.broken.as_deref() == Some(name) {
                return Err(ApiError::internal("ssm down"));
            }
            Ok(self.values.get(name).cloned())
        }
    }

    const FLAG: &str = "/camstead/prod/ai/enabled";
    const ELSEWHERE: &str = "/elsewhere/prod/anthropic/api_key";

    #[test]
    fn the_key_parameter_is_configurable_with_the_env_default() {
        assert_eq!(
            anthropic_key_name("/camstead/dev", None),
            "/camstead/dev/anthropic/api_key"
        );
        assert_eq!(
            anthropic_key_name("/camstead/dev", Some("  ")),
            "/camstead/dev/anthropic/api_key",
            "empty: the default"
        );
        assert_eq!(
            anthropic_key_name("/camstead/prod", Some(ELSEWHERE)),
            ELSEWHERE
        );
    }

    #[tokio::test]
    async fn on_only_with_the_flag_and_the_configured_key() {
        let params = FakeParams::with(&[(FLAG, "true"), (ELSEWHERE, " sk-test\n")]);
        assert_eq!(
            ai_key(&params, FLAG, ELSEWHERE).await.as_deref(),
            Some("sk-test")
        );
        assert_eq!(params.reads(), [FLAG, ELSEWHERE]);
    }

    #[tokio::test]
    async fn the_flag_unset_keeps_it_off_without_reading_the_key() {
        for flag in [None, Some("false"), Some("")] {
            let mut values = vec![(ELSEWHERE, "sk-test")];
            if let Some(v) = flag {
                values.push((FLAG, v));
            }
            let params = FakeParams::with(&values);
            assert_eq!(ai_key(&params, FLAG, ELSEWHERE).await, None, "{flag:?}");
            assert_eq!(params.reads(), [FLAG], "{flag:?}: the key isn't read");
        }
    }

    #[tokio::test]
    async fn no_key_or_a_read_error_keeps_it_off() {
        let dev_key = "/camstead/dev/anthropic/api_key";
        let missing = FakeParams::with(&[(FLAG, "true")]);
        assert_eq!(ai_key(&missing, FLAG, dev_key).await, None);
        let blank = FakeParams::with(&[(FLAG, "true"), (ELSEWHERE, "  ")]);
        assert_eq!(ai_key(&blank, FLAG, ELSEWHERE).await, None);
        let mut broken = FakeParams::with(&[(FLAG, "true"), (ELSEWHERE, "sk-test")]);
        broken.broken = Some(ELSEWHERE.to_string());
        assert_eq!(ai_key(&broken, FLAG, ELSEWHERE).await, None);
        let mut flag_broken = FakeParams::with(&[(FLAG, "true"), (ELSEWHERE, "sk-test")]);
        flag_broken.broken = Some(FLAG.to_string());
        assert_eq!(ai_key(&flag_broken, FLAG, ELSEWHERE).await, None);
    }

    #[test]
    fn cloud_ai_is_off_unless_the_owner_wrote_true() {
        assert!(!ai_enabled(None), "absent: off (the default)");
        for off in ["", "false", "0", "no", "yes", "on"] {
            assert!(!ai_enabled(Some(off)), "{off:?}");
        }
        for on in ["true", "TRUE", " true\n"] {
            assert!(ai_enabled(Some(on)), "{on:?}");
        }
    }
}
