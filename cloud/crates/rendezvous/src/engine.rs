//! The transport-agnostic rendezvous protocol.
//!
//! Adapters call [`Rendezvous::open`] when a socket connects,
//! [`Rendezvous::greet`] once the server may write to it (sends the hub
//! challenge), [`Rendezvous::frame`] for every text frame, and
//! [`Rendezvous::close`] when it goes away. Time comes from the injected
//! [`Clock`].

use std::sync::Arc;

use async_trait::async_trait;
use camstead_domain::rendezvous::{ClientFrame, ServerFrame, codes, hub_hello_message};
use camstead_platform::clock::Clock;
use camstead_platform::ed25519;
use camstead_platform::error::ApiError;
use camstead_platform::ids::random_token;
use serde_json::Value;

use crate::hub_keys::{HubKeys, KeyCheck};

/// Which endpoint a connection came in on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// `/v1/hub`
    Hub,
    /// `/v1/device`
    Device,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Hub => "hub",
            Role::Device => "device",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "hub" => Some(Role::Hub),
            "device" => Some(Role::Device),
            _ => None,
        }
    }
}

/// Server limits (contract defaults).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Largest accepted text frame.
    pub max_frame_bytes: usize,
    /// Frames per connection per second; more are dropped.
    pub frames_per_second: u32,
    /// A session is forgotten after this much silence.
    pub session_idle_ms: i64,
    /// A connection that sends nothing for this long is closed (adapters).
    pub idle_timeout_ms: i64,
    /// Plan notices per hub per minute ([`Rendezvous::notify_plan`]); more
    /// are dropped, so a burst of store events can't storm a hub.
    pub plan_notices_per_minute: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_frame_bytes: 64 * 1024,
            frames_per_second: 20,
            session_idle_ms: 2 * 60 * 1000,
            idle_timeout_ms: 10 * 60 * 1000,
            plan_notices_per_minute: 10,
        }
    }
}

/// What the adapter should do with the connection after a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    Continue,
    /// Close it (after delivering frames already queued for it).
    Close,
}

/// One live connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnState {
    pub id: String,
    pub role: Role,
    /// The challenge nonce (hubs).
    pub nonce: Option<String>,
    /// Set once the hub's `hello` was accepted.
    pub hub_id: Option<String>,
    pub opened_at_ms: i64,
}

/// One remote session: which device and which hub connection it joins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    pub session_id: String,
    pub hub_id: String,
    pub device_conn: String,
    pub hub_conn: String,
    pub last_active_ms: i64,
}

/// Delivers frames. Implementations: axum channels (local), API Gateway
/// PostToConnection (AWS), a recorder (tests).
#[async_trait]
pub trait Outbox: Send + Sync {
    /// Queues a text frame; `false` if the connection is gone.
    async fn send(&self, conn_id: &str, text: String) -> bool;
    /// Closes the connection after the frames already queued.
    async fn close(&self, conn_id: &str);
}

/// Connection and session state.
#[async_trait]
pub trait Registry: Send + Sync {
    async fn insert(&self, conn: ConnState) -> Result<(), ApiError>;
    async fn get(&self, conn_id: &str) -> Result<Option<ConnState>, ApiError>;
    /// Marks a hub connection as authenticated for `hub_id`.
    async fn mark_ready(&self, conn_id: &str, hub_id: &str) -> Result<(), ApiError>;
    /// Forgets a connection (its routes are removed separately).
    async fn remove(&self, conn_id: &str) -> Result<(), ApiError>;
    /// Points `hub_id` at `conn_id`; returns the connection it pointed at
    /// before, if any.
    async fn bind_hub(&self, hub_id: &str, conn_id: &str) -> Result<Option<String>, ApiError>;
    async fn hub_conn(&self, hub_id: &str) -> Result<Option<String>, ApiError>;
    /// Removes the binding only if it still points at `conn_id`.
    async fn unbind_hub(&self, hub_id: &str, conn_id: &str) -> Result<(), ApiError>;
    async fn put_route(&self, route: Route) -> Result<(), ApiError>;
    async fn route(&self, session_id: &str) -> Result<Option<Route>, ApiError>;
    async fn touch_route(&self, session_id: &str, now_ms: i64) -> Result<(), ApiError>;
    async fn remove_route(&self, session_id: &str) -> Result<(), ApiError>;
    /// Routes in which `conn_id` takes part (either side).
    async fn routes_of(&self, conn_id: &str) -> Result<Vec<Route>, ApiError>;
    /// Routes silent since before `before_ms` (for [`Rendezvous::sweep`];
    /// stores with native expiry may return nothing).
    async fn idle_routes(&self, _before_ms: i64) -> Result<Vec<Route>, ApiError> {
        Ok(vec![])
    }
    /// Counts a frame in the connection's current one-second window and
    /// returns the count so far (including this one).
    async fn count_frame(&self, conn_id: &str, now_ms: i64) -> Result<u32, ApiError>;
    /// Counts a plan notice to `hub_id` in its current one-minute window
    /// and returns the count so far (including this one).
    async fn count_notice(&self, hub_id: &str, now_ms: i64) -> Result<u32, ApiError>;
}

/// What [`Rendezvous::notify_plan`] did, hub by hub.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlanNoticeCount {
    /// Delivered to the hub's live connection.
    pub sent: usize,
    /// Not connected (or its connection had gone): it asks when it's back.
    pub offline: usize,
    /// Over [`Limits::plan_notices_per_minute`].
    pub limited: usize,
    /// The registry failed (logged).
    pub failed: usize,
}

pub struct Rendezvous {
    registry: Arc<dyn Registry>,
    outbox: Arc<dyn Outbox>,
    hub_keys: Arc<dyn HubKeys>,
    clock: Arc<dyn Clock>,
    limits: Limits,
}

enum Notice {
    Sent,
    Offline,
    Limited,
}

fn valid_uuid(s: &str) -> bool {
    uuid::Uuid::parse_str(s).is_ok()
}

/// Session ids are uuids in the contract; accept any short token-like id.
fn valid_session_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

impl Rendezvous {
    pub fn new(
        registry: Arc<dyn Registry>,
        outbox: Arc<dyn Outbox>,
        hub_keys: Arc<dyn HubKeys>,
        clock: Arc<dyn Clock>,
        limits: Limits,
    ) -> Self {
        Self {
            registry,
            outbox,
            hub_keys,
            clock,
            limits,
        }
    }

    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    fn now_ms(&self) -> i64 {
        self.clock.now_millis()
    }

    async fn send(&self, conn_id: &str, frame: &ServerFrame) -> bool {
        match serde_json::to_string(frame) {
            Ok(text) => self.outbox.send(conn_id, text).await,
            Err(e) => {
                tracing::error!(error = %e, "encode frame");
                false
            }
        }
    }

    /// Registers a new connection (hubs get a challenge nonce).
    pub async fn open(&self, conn_id: &str, role: Role) -> Result<(), ApiError> {
        let nonce = (role == Role::Hub).then(|| random_token(32));
        self.registry
            .insert(ConnState {
                id: conn_id.to_string(),
                role,
                nonce,
                hub_id: None,
                opened_at_ms: self.now_ms(),
            })
            .await?;
        tracing::debug!(conn = %conn_id, role = role.as_str(), "rendezvous connection opened");
        Ok(())
    }

    /// Sends the challenge to a hub that hasn't said `hello` yet. `Ok(false)`
    /// when the connection is unknown or can't be written to yet.
    pub async fn greet(&self, conn_id: &str) -> Result<bool, ApiError> {
        let Some(conn) = self.registry.get(conn_id).await? else {
            return Ok(false);
        };
        match (conn.role, conn.nonce, conn.hub_id) {
            (Role::Hub, Some(nonce), None) => {
                Ok(self.send(conn_id, &ServerFrame::Challenge { nonce }).await)
            }
            _ => Ok(true),
        }
    }

    /// Handles one text frame.
    pub async fn frame(&self, conn_id: &str, text: &str) -> Flow {
        match self.try_frame(conn_id, text).await {
            Ok(flow) => flow,
            Err(e) => {
                tracing::error!(conn = %conn_id, error = %e, "rendezvous frame failed");
                Flow::Continue
            }
        }
    }

    async fn try_frame(&self, conn_id: &str, text: &str) -> Result<Flow, ApiError> {
        let now = self.now_ms();
        let count = self.registry.count_frame(conn_id, now).await?;
        if count > self.limits.frames_per_second {
            // Say it once per window; the rest are dropped silently.
            if count == self.limits.frames_per_second + 1 {
                self.send(conn_id, &ServerFrame::error(codes::RATE_LIMITED))
                    .await;
            }
            return Ok(Flow::Continue);
        }
        if text.len() > self.limits.max_frame_bytes {
            self.send(conn_id, &ServerFrame::error(codes::FRAME_TOO_LARGE))
                .await;
            return Ok(Flow::Continue);
        }
        let Some(conn) = self.registry.get(conn_id).await? else {
            return Ok(Flow::Close);
        };
        let frame: ClientFrame = match serde_json::from_str(text) {
            Ok(f) => f,
            Err(_) => {
                self.send(conn_id, &ServerFrame::error(codes::BAD_FRAME))
                    .await;
                return Ok(Flow::Continue);
            }
        };
        let ready = conn.hub_id.is_some();
        match (conn.role, frame) {
            (_, ClientFrame::Unknown | ClientFrame::Pong) => Ok(Flow::Continue),
            (Role::Hub, ClientFrame::Ping) if !ready => {
                // A hub that missed the challenge (or couldn't receive it yet,
                // e.g. right after an API Gateway $connect) gets it again.
                if let Some(nonce) = conn.nonce {
                    self.send(conn_id, &ServerFrame::Challenge { nonce }).await;
                }
                Ok(Flow::Continue)
            }
            (_, ClientFrame::Ping) => {
                self.send(conn_id, &ServerFrame::Pong).await;
                Ok(Flow::Continue)
            }
            (
                Role::Hub,
                ClientFrame::Hello {
                    hub_id,
                    public_key,
                    signature,
                    version,
                },
            ) => {
                self.hello(&conn, &hub_id, &public_key, &signature, version.as_deref())
                    .await
            }
            (Role::Hub, ClientFrame::Signal { session_id, .. }) if !ready => {
                self.send(
                    conn_id,
                    &ServerFrame::session_error(&session_id, codes::NOT_READY),
                )
                .await;
                Ok(Flow::Continue)
            }
            (
                Role::Device,
                ClientFrame::Connect {
                    hub_id,
                    session_id,
                    envelope,
                },
            ) => self.connect(&conn, &hub_id, &session_id, envelope).await,
            (
                _,
                ClientFrame::Signal {
                    session_id,
                    envelope,
                },
            ) => self.signal(&conn, &session_id, envelope).await,
            (Role::Device, ClientFrame::Hello { .. })
            | (Role::Hub, ClientFrame::Connect { .. }) => {
                self.send(conn_id, &ServerFrame::error(codes::WRONG_ENDPOINT))
                    .await;
                Ok(Flow::Continue)
            }
        }
    }

    async fn hello(
        &self,
        conn: &ConnState,
        hub_id: &str,
        public_key: &str,
        signature: &str,
        version: Option<&str>,
    ) -> Result<Flow, ApiError> {
        if conn.hub_id.is_some() {
            // Already accepted; a repeated hello changes nothing.
            self.send(&conn.id, &ServerFrame::Ready).await;
            return Ok(Flow::Continue);
        }
        if !valid_uuid(hub_id) {
            self.send(&conn.id, &ServerFrame::error(codes::BAD_FRAME))
                .await;
            return Ok(Flow::Continue);
        }
        let (Some(key), Some(nonce)) = (
            ed25519::canonical_public_key(public_key),
            conn.nonce.as_deref(),
        ) else {
            self.send(&conn.id, &ServerFrame::error(codes::BAD_SIGNATURE))
                .await;
            return Ok(Flow::Close);
        };
        if !ed25519::verify(&key, hub_hello_message(nonce).as_bytes(), signature) {
            tracing::info!(hub = %hub_id, "rendezvous hello: bad signature");
            self.send(&conn.id, &ServerFrame::error(codes::BAD_SIGNATURE))
                .await;
            return Ok(Flow::Close);
        }
        let now_secs = self.clock.now_secs();
        match self
            .hub_keys
            .register_or_check(hub_id, &key, now_secs)
            .await?
        {
            KeyCheck::Mismatch => {
                tracing::warn!(hub = %hub_id, "rendezvous hello: hub key mismatch");
                self.send(&conn.id, &ServerFrame::error(codes::HUB_KEY_MISMATCH))
                    .await;
                return Ok(Flow::Close);
            }
            KeyCheck::Registered => {
                tracing::info!(hub = %hub_id, version = version.unwrap_or(""), "hub registered");
            }
            KeyCheck::Matches => {}
        }
        self.registry.mark_ready(&conn.id, hub_id).await?;
        if let Some(previous) = self.registry.bind_hub(hub_id, &conn.id).await?
            && previous != conn.id
        {
            // The hub reconnected (the old socket is probably half-dead).
            self.send(&previous, &ServerFrame::error(codes::REPLACED))
                .await;
            self.outbox.close(&previous).await;
        }
        self.send(&conn.id, &ServerFrame::Ready).await;
        tracing::debug!(hub = %hub_id, conn = %conn.id, version = version.unwrap_or(""), "hub ready");
        Ok(Flow::Continue)
    }

    fn is_live(&self, route: &Route, now_ms: i64) -> bool {
        now_ms - route.last_active_ms <= self.limits.session_idle_ms
    }

    async fn connect(
        &self,
        conn: &ConnState,
        hub_id: &str,
        session_id: &str,
        envelope: Value,
    ) -> Result<Flow, ApiError> {
        if !valid_uuid(hub_id) || !valid_session_id(session_id) || !envelope.is_object() {
            self.send(&conn.id, &ServerFrame::error(codes::BAD_FRAME))
                .await;
            return Ok(Flow::Continue);
        }
        let now = self.now_ms();
        if let Some(existing) = self.registry.route(session_id).await?
            && existing.device_conn != conn.id
            && self.is_live(&existing, now)
        {
            self.send(
                &conn.id,
                &ServerFrame::session_error(session_id, codes::SESSION_TAKEN),
            )
            .await;
            return Ok(Flow::Continue);
        }
        let Some(hub_conn) = self.registry.hub_conn(hub_id).await? else {
            self.send(
                &conn.id,
                &ServerFrame::session_error(session_id, codes::HUB_OFFLINE),
            )
            .await;
            return Ok(Flow::Continue);
        };
        self.registry
            .put_route(Route {
                session_id: session_id.to_string(),
                hub_id: hub_id.to_string(),
                device_conn: conn.id.clone(),
                hub_conn: hub_conn.clone(),
                last_active_ms: now,
            })
            .await?;
        let delivered = self
            .send(
                &hub_conn,
                &ServerFrame::Connect {
                    session_id: session_id.to_string(),
                    envelope,
                },
            )
            .await;
        if !delivered {
            // A stale binding (the hub vanished without a clean close).
            self.registry.unbind_hub(hub_id, &hub_conn).await?;
            self.registry.remove_route(session_id).await?;
            self.send(
                &conn.id,
                &ServerFrame::session_error(session_id, codes::HUB_OFFLINE),
            )
            .await;
        }
        Ok(Flow::Continue)
    }

    async fn signal(
        &self,
        conn: &ConnState,
        session_id: &str,
        envelope: Value,
    ) -> Result<Flow, ApiError> {
        if !valid_session_id(session_id) || !envelope.is_object() {
            self.send(&conn.id, &ServerFrame::error(codes::BAD_FRAME))
                .await;
            return Ok(Flow::Continue);
        }
        let now = self.now_ms();
        let route = self
            .registry
            .route(session_id)
            .await?
            .filter(|r| self.is_live(r, now));
        let target = route.as_ref().and_then(|r| {
            if r.device_conn == conn.id {
                Some(r.hub_conn.clone())
            } else if r.hub_conn == conn.id {
                Some(r.device_conn.clone())
            } else {
                None
            }
        });
        let Some(target) = target else {
            self.send(
                &conn.id,
                &ServerFrame::session_error(session_id, codes::UNKNOWN_SESSION),
            )
            .await;
            return Ok(Flow::Continue);
        };
        self.registry.touch_route(session_id, now).await?;
        let delivered = self
            .send(
                &target,
                &ServerFrame::Signal {
                    session_id: session_id.to_string(),
                    envelope,
                },
            )
            .await;
        if !delivered {
            self.registry.remove_route(session_id).await?;
            let code = if conn.role == Role::Device {
                codes::HUB_OFFLINE
            } else {
                codes::UNKNOWN_SESSION
            };
            self.send(&conn.id, &ServerFrame::session_error(session_id, code))
                .await;
        }
        Ok(Flow::Continue)
    }

    /// Tells each of `hub_ids` that is connected that its owner's plan may
    /// have changed (`{"type":"plan"}`, nothing else in it): the hub asks
    /// the cloud for its plan. Hubs that aren't connected are skipped (a hub
    /// asks whenever it reconnects); at most
    /// [`Limits::plan_notices_per_minute`] per hub. Never fails.
    pub async fn notify_plan(&self, hub_ids: &[String]) -> PlanNoticeCount {
        let mut n = PlanNoticeCount::default();
        for hub_id in hub_ids {
            match self.notify_one(hub_id).await {
                Ok(Notice::Sent) => n.sent += 1,
                Ok(Notice::Offline) => n.offline += 1,
                Ok(Notice::Limited) => n.limited += 1,
                Err(e) => {
                    tracing::warn!(hub = %hub_id, error = %e, "plan notice failed");
                    n.failed += 1;
                }
            }
        }
        n
    }

    async fn notify_one(&self, hub_id: &str) -> Result<Notice, ApiError> {
        let Some(conn) = self.registry.hub_conn(hub_id).await? else {
            return Ok(Notice::Offline);
        };
        let count = self.registry.count_notice(hub_id, self.now_ms()).await?;
        if count > self.limits.plan_notices_per_minute {
            if count == self.limits.plan_notices_per_minute + 1 {
                tracing::info!(hub = %hub_id, "plan notices rate limited");
            }
            return Ok(Notice::Limited);
        }
        if self.send(&conn, &ServerFrame::Plan).await {
            tracing::debug!(hub = %hub_id, "plan notice sent");
            Ok(Notice::Sent)
        } else {
            // A stale binding (the hub vanished without a clean close).
            self.registry.unbind_hub(hub_id, &conn).await?;
            Ok(Notice::Offline)
        }
    }

    /// Forgets a connection: its hub binding and its sessions. Devices in a
    /// session with a hub that left get `hub_offline`.
    pub async fn close(&self, conn_id: &str) {
        if let Err(e) = self.try_close(conn_id).await {
            tracing::error!(conn = %conn_id, error = %e, "rendezvous close failed");
        }
    }

    async fn try_close(&self, conn_id: &str) -> Result<(), ApiError> {
        let Some(conn) = self.registry.get(conn_id).await? else {
            return Ok(());
        };
        let routes = self.registry.routes_of(conn_id).await?;
        if let Some(hub_id) = &conn.hub_id {
            self.registry.unbind_hub(hub_id, conn_id).await?;
        }
        for route in routes {
            self.registry.remove_route(&route.session_id).await?;
            if route.hub_conn == conn_id {
                self.send(
                    &route.device_conn,
                    &ServerFrame::session_error(&route.session_id, codes::HUB_OFFLINE),
                )
                .await;
            }
        }
        self.registry.remove(conn_id).await?;
        tracing::debug!(conn = %conn_id, role = conn.role.as_str(), "rendezvous connection closed");
        Ok(())
    }

    /// Drops sessions silent for longer than the limit. Returns how many.
    pub async fn sweep(&self) -> usize {
        let before = self.now_ms() - self.limits.session_idle_ms;
        let mut n = 0;
        match self.registry.idle_routes(before).await {
            Ok(routes) => {
                for r in routes {
                    if self.registry.remove_route(&r.session_id).await.is_ok() {
                        n += 1;
                    }
                }
            }
            Err(e) => tracing::error!(error = %e, "rendezvous sweep failed"),
        }
        n
    }
}
