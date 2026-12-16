//! `camstead-cloud`: every cloud route on one port, for development and
//! self-hosting. DynamoDB Local (or any DynamoDB endpoint) for state, the
//! rendezvous WebSockets in memory, a fake mailer and a fake FCM unless a
//! real one is configured.
//!
//!   make local        # DynamoDB Local + this on :8787, dev routes on
//!
//! Env: PORT (8787), BIND (0.0.0.0), DYNAMODB_ENDPOINT (http://localhost:8000),
//! TABLE_SUFFIX (local), CAMSTEAD_DEV (1 = local-only routes below; the
//! Makefile sets it), E2E_EMAIL_CODE (424242), E2E_EMAIL_DOMAIN
//! (e2e.camstead.test), SIGNING_KEYS_JSON (keeps tokens valid across
//! restarts), JWT_ISSUER, JWT_AUDIENCE, APPLE_AUDIENCES, GOOGLE_AUDIENCES,
//! STUN_URLS, FCM_SERVICE_ACCOUNT_FILE (a Firebase service-account JSON:
//! real pushes instead of the fake).
//!
//! Relay (`POST /v1/relay/ice`, contracts/relay.md): RELAY_COTURN_URLS
//! (comma-separated `turn:` URLs) + RELAY_COTURN_SECRET (coturn's
//! `static-auth-secret`) hand out coturn credentials; CLOUDFLARE_TURN_FILE
//! (the SSM JSON in a file) uses real Cloudflare; neither = `unavailable`.
//! RELAY_USAGE_FILE (JSON `{hubId: bytes}`, re-read every pass) fakes the
//! usage, RELAY_BUDGET_USD (50) sets the budget guard, RELAY_POLL_SECS
//! (120) the metering pass period.
//!
//! Cloud recording (contracts/recording.md): RECORDING_S3_ENDPOINT (a local
//! S3 server, or `memory`), RECORDING_S3_BUCKET, RECORDING_S3_KEY,
//! RECORDING_S3_SECRET, RECORDING_S3_REGION; hubs are linked through
//! `/_local/hubs/owner` and tiers bought from the fake store (`local_recording.rs`). Without
//! them the account routes answer `503 recording_unavailable`.
//!
//! Routes: everything in `camstead_wiring::full_app`, plus
//!   GET  /health
//!   WS   /v1/hub, /v1/device             rendezvous (contracts/signaling.md)
//! and with CAMSTEAD_DEV=1 (never expose these: they mint identity tokens
//! and show sign-in codes):
//!   GET  /_local/outbox?email=…          codes the fake mailer "sent"
//!   GET  /_local/jwks                    fake Apple/Google JWKS
//!   POST /_local/id-token                {provider, sub, email?, emailVerified?, nonce?, name?, aud?} → {idToken}
//!   GET/DELETE /_local/fcm/sent          pushes the fake FCM recorded
//!   GET/POST/DELETE /_local/clock        move the server clock forward
//!   POST /_local/relay/poll              run a relay metering pass now
//!   POST /_local/hubs/owner              {hubId, accountId|null}: link a hub by hand (relay
//!                                        allowance, cloud recording; hub linking, contracts/homes.md,
//!                                        does it for real)
//!   POST /_local/store/notify            a store notification (fake store; contracts/purchases.md)
//!   POST /_local/stripe/pay              {sessionId}: the fake Stripe's buyer pays a Checkout Session
//!   GET  /_local/stripe/checkout/{id}    the same from a browser (the fake's Checkout URL), then
//!                                        back to the success page
//!   POST /_local/stripe/event            {id: sub_…|pi_…, event}: renew, past_due, unpaid, cancel,
//!                                        resume, expire, refund, dispute, dispute_won, dispute_lost
//!   POST /_local/stripe/resend           {eventId}: an event delivered again
//!   GET  /_local/stripe/portal           the fake portal: straight back
//!   POST /_local/entitlements            {email | accountId, plan: plus|free|expired}:
//!                                        an account's plan set by hand, over its purchases
//!                                        (homes and the relay's alert limits read it)
//!   GET  /_local/home-mail?email=…       homes emails (camera taken over, join request, hub setup)
//!   POST /_local/homes/sweep             the homes sweep now: expired backups, deleted
//!                                        accounts' alert history (contracts/homes.md §4, §6)
//!   POST /_local/recording/sweep         the cloud recording sweep now (with RECORDING_S3_ENDPOINT)
//!   POST /_local/ai/summary              the Cloud AI summary job now (local_ai.rs)
//!   POST /_local/recording/usage         {accountId, usedBytes, thinned?}: a bundle's measured storage
//!                                        (the cap journey, ADR 0118)
//!
//! Purchases (contracts/purchases.md): with CAMSTEAD_DEV=1 the fake store
//! (`fake:` purchases, Xcode's StoreKit testing). Real stores with
//! APPLE_APP_ID, APPLE_IAP_KEY_FILE, PLAY_SERVICE_ACCOUNT_FILE,
//! GOOGLE_RTDN_FILE (the SSM JSONs in files); PLANS_LAUNCH_AT (RFC 3339)
//! starts the Founder window. Cloud recording tiers are bought the same way.
//! Stripe (ADR 0110): with CAMSTEAD_DEV=1 a fake Stripe (`/_local/stripe/*`;
//! LOCAL_BASE_URL, default http://127.0.0.1:$PORT, is where its Checkout
//! URLs point); Stripe test mode with STRIPE_API_KEY_FILE and
//! STRIPE_WEBHOOK_SECRET_FILE (`stripe listen --forward-to
//! localhost:8787/v1/store/stripe/notifications` prints the secret);
//! STRIPE_SUCCESS_URL, STRIPE_CANCEL_URL, STRIPE_PORTAL_RETURN_URL.

mod fake_idp;
mod local_ai;
mod local_clock;
mod local_recording;

use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{ConnectInfo, Request as AxumRequest, State};
use axum::response::IntoResponse;
use camstead_auth::PurgeMode;
use camstead_auth::email::FakeMailer;
use camstead_auth::profile::{IdentityKey, get_identity};
use camstead_aws::{Shared, Tables, ddb};
use camstead_domain::plans::{Entitlements, Features, GB, Plan, PlanState, RelayEntitlement};
use camstead_homes::FakeHomeMail;
use camstead_metering::Poller;
use camstead_plans::{EntitlementSource, HubOwners, MemoryHubOwners};
use camstead_platform::App;
use camstead_platform::body::Body;
use camstead_platform::clock::Clock;
use camstead_platform::hooks::PlanNotices;
use camstead_platform::jwt::{KeyMaterial, KeySet, TokenSettings};
use camstead_platform::router::SOURCE_IP_HEADER;
use camstead_relay::{FakeFcm, FcmSender, HttpFcm, ServiceAccount};
use camstead_rendezvous::Limits;
use camstead_rendezvous::local::LocalRendezvous;
use camstead_wiring::LocalAuth;

use crate::fake_idp::{FakeIdp, TokenRequest};

/// Links set by hand (`/_local/hubs/owner`) first, then hub linking's.
struct LocalOwners {
    set: MemoryHubOwners,
    real: Arc<dyn HubOwners>,
}

#[async_trait::async_trait]
impl HubOwners for LocalOwners {
    async fn owner_of(&self, hub_id: &str) -> Result<Option<String>, camstead_platform::ApiError> {
        match self.set.owner_of(hub_id).await? {
            Some(a) => Ok(Some(a)),
            None => self.real.owner_of(hub_id).await,
        }
    }
}

/// Plans set by hand (`/_local/entitlements`) first, then the account's
/// purchases.
struct LocalEntitlements {
    set: std::sync::Mutex<std::collections::HashMap<String, Entitlements>>,
    real: Arc<dyn EntitlementSource>,
}

impl LocalEntitlements {
    fn set(&self, account_id: &str, e: Entitlements) {
        if let Ok(mut set) = self.set.lock() {
            set.insert(account_id.to_string(), e);
        }
    }
}

#[async_trait::async_trait]
impl EntitlementSource for LocalEntitlements {
    async fn entitlements(
        &self,
        account_id: &str,
    ) -> Result<Entitlements, camstead_platform::ApiError> {
        let set = self
            .set
            .lock()
            .ok()
            .and_then(|set| set.get(account_id).cloned());
        match set {
            Some(e) => Ok(e),
            None => self.real.entitlements(account_id).await,
        }
    }
}

/// Purchases tell the hubs connected to this server's rendezvous, found
/// through hub linking (as the hosted rendezvous function does).
struct LocalPlanNotices {
    homes: Arc<camstead_aws::DdbHomes>,
    rendezvous: Arc<LocalRendezvous>,
}

#[async_trait::async_trait]
impl PlanNotices for LocalPlanNotices {
    async fn plan_changed(&self, account_id: &str) {
        use camstead_homes::store::HomeStore as _;
        match self.homes.links_of(account_id).await {
            Ok(links) => {
                let hubs: Vec<String> = links.into_iter().map(|l| l.hub_id).collect();
                let n = self.rendezvous.notify_plan(&hubs).await;
                tracing::info!(account = %account_id, hubs = hubs.len(), sent = n.sent, "plan notices");
            }
            Err(e) => {
                tracing::warn!(account = %account_id, error = %e.message, "plan notice: linked hubs unknown");
            }
        }
    }
}

struct Local {
    app: App,
    owners: Arc<LocalOwners>,
    mailer: Arc<FakeMailer>,
    auth: Arc<camstead_auth::AuthState>,
    entitlements: Arc<LocalEntitlements>,
    home_mail: Arc<FakeHomeMail>,
    idp: FakeIdp,
    apple_aud: String,
    google_aud: String,
    clock: Arc<local_clock::OffsetClock>,
    fcm: Arc<FakeFcm>,
    rendezvous: Arc<LocalRendezvous>,
    notices: Arc<dyn PlanNotices>,
    poller: Option<Arc<Poller>>,
    homes_sweeper: Arc<camstead_homes::HomesSweeper>,
}

const MAX_BODY: usize = 6 * 1024 * 1024;

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| default.to_string())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    camstead_platform::logging::init();
    let port: u16 = env_or("PORT", "8787").parse()?;
    let bind = env_or("BIND", "0.0.0.0");
    let dev = env_or("CAMSTEAD_DEV", "0") == "1";
    let endpoint = env_or("DYNAMODB_ENDPOINT", "http://localhost:8000");
    let tables = Tables::with_suffix(&env_or("TABLE_SUFFIX", "local"));
    let client = ddb::client(Some(&endpoint)).await;
    ddb::ensure_tables(&client, &tables)
        .await
        .map_err(|e| format!("DynamoDB at {endpoint}: {e} (run `make ddb-local`)"))?;

    let settings = TokenSettings::from_env();
    let keys = match std::env::var("SIGNING_KEYS_JSON") {
        Ok(raw) if !raw.is_empty() => {
            KeySet::with_settings(&serde_json::from_str::<Vec<KeyMaterial>>(&raw)?, settings)?
        }
        _ => KeySet::generate_dev_with(settings)?,
    };
    let clock = Arc::new(local_clock::OffsetClock::default());
    let shared = Shared::local(client, tables, Arc::new(keys), clock.clone());

    let mailer = Arc::new(FakeMailer::new());
    let local_auth = LocalAuth {
        mailer: mailer.clone(),
        jwks_url: format!("http://127.0.0.1:{port}/_local/jwks"),
        e2e_email_code: env_or("E2E_EMAIL_CODE", "424242"),
        review: camstead_auth::ReviewAccount {
            email: env_or("REVIEW_EMAIL", "review@local.test"),
            code: env_or("REVIEW_CODE", "135790"),
        }
        .checked()
        .ok(),
        purge: PurgeMode::Spawn,
    };
    let auth = Arc::new(camstead_wiring::auth_state_local(&shared, &local_auth));

    let fake_fcm = Arc::new(FakeFcm::new());
    let fcm: Arc<dyn FcmSender> = match std::env::var("FCM_SERVICE_ACCOUNT_FILE") {
        Ok(path) if !path.is_empty() => {
            let account: ServiceAccount = serde_json::from_str(&std::fs::read_to_string(&path)?)?;
            tracing::info!(project = %account.project_id, "real FCM sender");
            Arc::new(HttpFcm::new(account)?)
        }
        _ => fake_fcm.clone(),
    };
    // Hub owners: what hub linking stores, under links set through
    // `/_local/hubs/owner` (QA, e2e).
    let owners = Arc::new(LocalOwners {
        set: MemoryHubOwners::default(),
        real: camstead_wiring::hub_owners(&shared.ddb, &shared.tables),
    });
    // Plans: the account's purchases (the fake store with CAMSTEAD_DEV=1),
    // under plans set through `/_local/entitlements`. Homes and the relay's
    // alert limits read the same ones.
    let commerce = Arc::new(camstead_wiring::commerce_state_local(&shared, dev)?);
    let entitlements = Arc::new(LocalEntitlements {
        set: Default::default(),
        real: Arc::new(camstead_commerce::CommerceEntitlements(
            commerce.commerce.clone(),
        )),
    });
    let plans = camstead_wiring::hub_plans(&shared, owners.clone(), entitlements.clone());
    let push = Arc::new(camstead_wiring::push_state(&shared, fcm.clone(), plans));
    let alerts = Arc::new(camstead_wiring::alerts_state(&shared, fcm));
    let home_mail = Arc::new(FakeHomeMail::new());
    let homes = Arc::new(camstead_wiring::homes_state_local(
        &shared,
        entitlements.clone(),
        home_mail.clone(),
    ));
    let metering = camstead_wiring::metering_from_env(clock.clone())?;
    let ice = Arc::new(camstead_wiring::ice_state(
        &shared,
        &metering,
        owners.clone(),
    ));
    let poller = camstead_wiring::poller(
        camstead_wiring::metering_store(&shared.ddb, &shared.tables),
        &metering,
        camstead_wiring::allowances(&shared.ddb, &shared.tables, owners.clone(), clock.clone()),
        clock.clone(),
    )
    .map(Arc::new);
    if let Some(p) = &poller {
        let secs: u64 = env_or("RELAY_POLL_SECS", "120").parse()?;
        tracing::info!(
            every_secs = secs,
            budget_usd = p.budget_usd,
            "relay metering"
        );
        p.clone()
            .spawn_interval(std::time::Duration::from_secs(secs));
    }

    let rendezvous = LocalRendezvous::new(
        camstead_wiring::hub_keys(&shared),
        clock.clone(),
        Limits::default(),
    );
    rendezvous.spawn_sweeper();
    // Purchases (and `/_local/entitlements`) tell the account's hubs.
    let notices: Arc<dyn PlanNotices> = Arc::new(LocalPlanNotices {
        homes: camstead_wiring::homes_store(&shared.ddb, &shared.tables),
        rendezvous: rendezvous.clone(),
    });
    let _ = commerce.commerce.notices.set(notices.clone());

    // Backups past their 90 days, deleted accounts' alert history.
    let homes_sweeper = Arc::new(camstead_wiring::homes_sweeper(
        &shared.ddb,
        &shared.tables,
        entitlements.clone(),
        clock.clone(),
    ));
    tokio::spawn({
        let sweeper = homes_sweeper.clone();
        async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(86_400));
            tick.tick().await;
            loop {
                tick.tick().await;
                if let Err(e) = sweeper.run_once().await {
                    tracing::warn!(error = %e.message, "homes sweep failed");
                }
            }
        }
    });

    // Cloud recording (ADR 0029): on with RECORDING_S3_ENDPOINT.
    let recording = local_recording::LocalRecording::from_env(
        &shared,
        owners.clone(),
        commerce.commerce.clone(),
    );

    // Cloud AI (ADR 0116): the fake Claude API unless ANTHROPIC_API_KEY_FILE.
    let ai = local_ai::LocalAi::new(&shared, owners.clone(), entitlements.clone(), dev).await;

    let local = Arc::new(Local {
        app: camstead_wiring::with_ai(
            camstead_wiring::with_recording(
                camstead_wiring::full_app(
                    &shared,
                    auth.clone(),
                    push,
                    alerts,
                    ice,
                    commerce,
                    homes,
                ),
                recording.as_ref().map(|r| r.state.clone()),
            ),
            ai.state.clone(),
        ),
        owners,
        mailer,
        auth,
        entitlements,
        home_mail,
        clock: clock.clone(),
        idp: FakeIdp::generate()?,
        apple_aud: env_or("APPLE_AUDIENCES", "com.mycamstead.app")
            .split(',')
            .next()
            .unwrap_or_default()
            .to_string(),
        google_aud: env_or("GOOGLE_AUDIENCES", "local-google-client")
            .split(',')
            .next()
            .unwrap_or_default()
            .to_string(),
        fcm: fake_fcm,
        rendezvous: rendezvous.clone(),
        notices,
        poller,
        homes_sweeper,
    });

    let mut router = axum::Router::new()
        .route("/health", axum::routing::get(health))
        .fallback(handle)
        .with_state(local.clone())
        .merge(rendezvous.router());
    if dev {
        router = router
            .merge(
                axum::Router::new()
                    .route("/_local/outbox", axum::routing::get(outbox))
                    .route("/_local/jwks", axum::routing::get(jwks))
                    .route("/_local/id-token", axum::routing::post(id_token))
                    .route(
                        "/_local/fcm/sent",
                        axum::routing::get(fcm_sent).delete(fcm_clear),
                    )
                    .route("/_local/relay/poll", axum::routing::post(relay_poll))
                    .route("/_local/homes/sweep", axum::routing::post(homes_sweep))
                    .route("/_local/hubs/owner", axum::routing::post(hub_owner))
                    .route(
                        "/_local/entitlements",
                        axum::routing::post(set_entitlements),
                    )
                    .route("/_local/home-mail", axum::routing::get(home_mail_sent))
                    .with_state(local),
            )
            .merge(local_clock::routes(clock));
        if let Some(r) = &recording {
            router = router.merge(r.routes());
        }
        router = router.merge(ai.routes());
    } else {
        tracing::warn!(
            "CAMSTEAD_DEV is off: no /_local routes, and email codes go nowhere (no mailer configured)"
        );
    }
    let listener = tokio::net::TcpListener::bind((bind.as_str(), port)).await?;
    tracing::info!(port, dev, dynamodb = %endpoint, "camstead cloud listening");
    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await?;
    Ok(())
}

async fn health(State(local): State<Arc<Local>>) -> impl IntoResponse {
    let (connections, sessions) = local.rendezvous.stats();
    axum::Json(serde_json::json!({
        "ok": true,
        "rendezvous": { "connections": connections, "sessions": sessions },
    }))
}

async fn handle(
    State(local): State<Arc<Local>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    req: AxumRequest,
) -> axum::response::Response {
    let (mut parts, body) = req.into_parts();
    let bytes = match axum::body::to_bytes(body, MAX_BODY).await {
        Ok(b) => b,
        Err(_) => return (http::StatusCode::PAYLOAD_TOO_LARGE, "too large").into_response(),
    };
    parts.headers.remove(SOURCE_IP_HEADER);
    if let Ok(ip) = http::HeaderValue::from_str(&addr.ip().to_string()) {
        parts.headers.insert(SOURCE_IP_HEADER, ip);
    }
    let resp = local
        .app
        .handle(http::Request::from_parts(parts, bytes))
        .await;
    let (parts, body) = resp.into_parts();
    let body = match body {
        Body::Empty => axum::body::Body::empty(),
        Body::Full(b) => axum::body::Body::from(b),
        Body::Stream(s) => axum::body::Body::from_stream(s),
    };
    axum::response::Response::from_parts(parts, body)
}

/// The homes sweep now: its report.
async fn homes_sweep(State(local): State<Arc<Local>>) -> axum::response::Response {
    match local.homes_sweeper.run_once().await {
        Ok(report) => axum::Json(report).into_response(),
        Err(e) => (http::StatusCode::INTERNAL_SERVER_ERROR, e.message).into_response(),
    }
}

#[derive(serde::Deserialize)]
struct OutboxQuery {
    email: String,
}

async fn outbox(
    State(local): State<Arc<Local>>,
    axum::extract::Query(q): axum::extract::Query<OutboxQuery>,
) -> impl IntoResponse {
    let codes: Vec<_> = local
        .mailer
        .codes_for(&q.email)
        .into_iter()
        .map(|c| {
            serde_json::json!({
                "code": c.code,
                "at": camstead_platform::clock::rfc3339(c.at),
                "locale": c.locale,
                "subject": c.subject,
                "text": c.text,
            })
        })
        .collect();
    axum::Json(serde_json::json!({ "codes": codes }))
}

async fn jwks(State(local): State<Arc<Local>>) -> impl IntoResponse {
    axum::Json(local.idp.jwks().clone())
}

async fn id_token(
    State(local): State<Arc<Local>>,
    axum::Json(req): axum::Json<TokenRequest>,
) -> axum::response::Response {
    let aud = if req.provider == "apple" {
        &local.apple_aud
    } else {
        &local.google_aud
    };
    match local.idp.mint(&req, aud, local.clock.now_secs()) {
        Ok(token) => axum::Json(serde_json::json!({ "idToken": token })).into_response(),
        Err(e) => (http::StatusCode::BAD_REQUEST, e).into_response(),
    }
}

async fn fcm_sent(State(local): State<Arc<Local>>) -> impl IntoResponse {
    axum::Json(serde_json::json!({ "messages": local.fcm.sent() }))
}

async fn fcm_clear(State(local): State<Arc<Local>>) -> impl IntoResponse {
    local.fcm.clear();
    http::StatusCode::NO_CONTENT
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct HubOwnerRequest {
    hub_id: String,
    account_id: Option<String>,
}

/// Links a hub to an account (or unlinks it with `accountId: null`) for
/// the relay allowance (QA, e2e; hub linking does it for real).
async fn hub_owner(
    State(local): State<Arc<Local>>,
    axum::Json(req): axum::Json<HubOwnerRequest>,
) -> impl IntoResponse {
    match &req.account_id {
        Some(a) => local.owners.set.link(&req.hub_id, a),
        None => local.owners.set.unlink(&req.hub_id),
    }
    http::StatusCode::NO_CONTENT
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlanRequest {
    email: Option<String>,
    account_id: Option<String>,
    /// `plus`, `free` or `expired` (a Plus that ended now).
    plan: String,
}

/// Sets an account's plan (QA): `{accountId, entitlements}`.
async fn set_entitlements(
    State(local): State<Arc<Local>>,
    axum::Json(req): axum::Json<PlanRequest>,
) -> axum::response::Response {
    let account = match (req.account_id, req.email) {
        (Some(id), _) => id,
        (None, Some(email)) => {
            let Some(email) = camstead_auth::email::normalize_email(&email) else {
                return (http::StatusCode::BAD_REQUEST, "bad email").into_response();
            };
            let key = IdentityKey::Email(camstead_platform::ids::sha256_hex(&email));
            match get_identity(&local.auth, &key).await {
                Ok(Some(row)) => row.uid,
                Ok(None) => {
                    return (http::StatusCode::NOT_FOUND, "no such account").into_response();
                }
                Err(e) => {
                    return (http::StatusCode::INTERNAL_SERVER_ERROR, e.message).into_response();
                }
            }
        }
        (None, None) => {
            return (http::StatusCode::BAD_REQUEST, "email or accountId").into_response();
        }
    };
    let now = local.clock.now();
    let plus = |state: PlanState, expires_at| Entitlements {
        plan: Plan::Plus,
        state,
        store: None,
        renews: state == PlanState::Active,
        expires_at: Some(expires_at),
        product_id: Some("plus.monthly".into()),
        grace_until: None,
        stripe_customer: false,
        trial_eligible: false,
        relay: RelayEntitlement {
            monthly_bytes: 20 * GB,
            extra_bytes: 0,
            topup_bytes: 0,
        },
        features: Features::PLUS,
        recording: Default::default(),
        cloud: None,
    };
    let e = match req.plan.as_str() {
        "plus" => plus(PlanState::Active, now + chrono::Duration::days(30)),
        "expired" => plus(PlanState::Expired, now),
        "free" => Entitlements::free(),
        _ => return (http::StatusCode::BAD_REQUEST, "plan: plus, free or expired").into_response(),
    };
    local.entitlements.set(&account, e.clone());
    // A plan set by hand is a grant: the account's hubs hear of it.
    local.notices.plan_changed(&account).await;
    axum::Json(serde_json::json!({ "accountId": account, "entitlements": e })).into_response()
}

/// Homes emails the fake mailer "sent" to `email` (QA).
async fn home_mail_sent(
    State(local): State<Arc<Local>>,
    axum::extract::Query(q): axum::extract::Query<OutboxQuery>,
) -> impl IntoResponse {
    let emails: Vec<_> = local
        .home_mail
        .sent_to(&q.email)
        .into_iter()
        .map(|m| {
            serde_json::json!({
                "kind": m.kind,
                "subject": m.subject,
                "text": m.text,
                "at": camstead_platform::clock::rfc3339(m.at),
            })
        })
        .collect();
    axum::Json(serde_json::json!({ "emails": emails }))
}

/// Runs a relay metering pass now (QA): its report, or 404 without a TURN
/// provider.
async fn relay_poll(State(local): State<Arc<Local>>) -> axum::response::Response {
    let Some(poller) = &local.poller else {
        return (http::StatusCode::NOT_FOUND, "no TURN provider").into_response();
    };
    match poller.run_once().await {
        Ok(report) => axum::Json(report).into_response(),
        Err(e) => (http::StatusCode::INTERNAL_SERVER_ERROR, e.message).into_response(),
    }
}
