//! The local / self-host adapter: axum WebSockets at `/v1/hub` and
//! `/v1/device`, an in-memory registry, and a background sweeper.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::Response;
use camstead_platform::clock::Clock;
use futures::{SinkExt as _, StreamExt as _};
use tokio::sync::mpsc;

use crate::engine::{Flow, Limits, Outbox, Rendezvous, Role};
use crate::hub_keys::HubKeys;
use crate::memory::MemoryRegistry;

/// Frames queued per connection before it counts as stuck (dropped).
const QUEUE: usize = 256;

enum Out {
    Text(String),
    Close,
}

/// Per-connection channels to the socket writer tasks.
#[derive(Default)]
pub struct ChannelOutbox {
    conns: Mutex<HashMap<String, mpsc::Sender<Out>>>,
}

impl ChannelOutbox {
    fn register(&self, conn: &str, tx: mpsc::Sender<Out>) {
        if let Ok(mut m) = self.conns.lock() {
            m.insert(conn.to_string(), tx);
        }
    }

    fn unregister(&self, conn: &str) {
        if let Ok(mut m) = self.conns.lock() {
            m.remove(conn);
        }
    }

    fn sender(&self, conn: &str) -> Option<mpsc::Sender<Out>> {
        self.conns.lock().ok().and_then(|m| m.get(conn).cloned())
    }
}

#[async_trait]
impl Outbox for ChannelOutbox {
    async fn send(&self, conn_id: &str, text: String) -> bool {
        match self.sender(conn_id) {
            Some(tx) => match tx.try_send(Out::Text(text)) {
                Ok(()) => true,
                Err(mpsc::error::TrySendError::Full(_)) => {
                    tracing::warn!(conn = %conn_id, "rendezvous queue full; frame dropped");
                    false
                }
                Err(mpsc::error::TrySendError::Closed(_)) => false,
            },
            None => false,
        }
    }

    async fn close(&self, conn_id: &str) {
        if let Some(tx) = self.sender(conn_id) {
            // Behind the frames already queued; if the queue is full the
            // writer is stuck anyway and the reader's idle timeout ends it.
            let _ = tx.try_send(Out::Close);
        }
    }
}

/// The rendezvous as the local server runs it.
pub struct LocalRendezvous {
    core: Rendezvous,
    outbox: Arc<ChannelOutbox>,
    registry: Arc<MemoryRegistry>,
    limits: Limits,
}

impl LocalRendezvous {
    pub fn new(hub_keys: Arc<dyn HubKeys>, clock: Arc<dyn Clock>, limits: Limits) -> Arc<Self> {
        let outbox = Arc::new(ChannelOutbox::default());
        let registry = Arc::new(MemoryRegistry::new());
        Arc::new(Self {
            core: Rendezvous::new(registry.clone(), outbox.clone(), hub_keys, clock, limits),
            outbox,
            registry,
            limits,
        })
    }

    /// Tells the hubs that are connected here that their owner's plan may
    /// have changed ([`Rendezvous::notify_plan`]).
    pub async fn notify_plan(&self, hub_ids: &[String]) -> crate::engine::PlanNoticeCount {
        self.core.notify_plan(hub_ids).await
    }

    /// Open connections and sessions (for `/health`-style diagnostics).
    pub fn stats(&self) -> (usize, usize) {
        (self.registry.connections(), self.registry.sessions())
    }

    /// `GET /v1/hub`, `/v1/device` and `/v1/rendezvous?role=` (WebSocket
    /// upgrades).
    pub fn router(self: Arc<Self>) -> axum::Router {
        axum::Router::new()
            .route("/v1/hub", axum::routing::get(hub_ws))
            .route("/v1/device", axum::routing::get(device_ws))
            .route("/v1/rendezvous", axum::routing::get(rendezvous_ws))
            .with_state(self)
    }

    /// Drops idle sessions every 15 s for the life of the process.
    pub fn spawn_sweeper(self: &Arc<Self>) -> tokio::task::JoinHandle<()> {
        let rv = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(15));
            loop {
                tick.tick().await;
                rv.core.sweep().await;
            }
        })
    }

    fn upgrade(self: Arc<Self>, ws: WebSocketUpgrade, role: Role) -> Response {
        // A hard cap above the protocol limit, so oversized frames get a
        // `frame_too_large` answer instead of a dropped socket.
        let cap = self.limits.max_frame_bytes * 2;
        ws.max_message_size(cap)
            .max_frame_size(cap)
            .on_upgrade(move |socket| self.serve(socket, role))
    }

    async fn serve(self: Arc<Self>, socket: WebSocket, role: Role) {
        let conn = camstead_platform::ids::new_id();
        let (tx, mut rx) = mpsc::channel::<Out>(QUEUE);
        self.outbox.register(&conn, tx);
        let (mut sink, mut stream) = socket.split();
        let mut writer = tokio::spawn(async move {
            while let Some(out) = rx.recv().await {
                match out {
                    Out::Text(t) => {
                        if sink.send(Message::Text(t.into())).await.is_err() {
                            break;
                        }
                    }
                    Out::Close => {
                        let _ = sink.send(Message::Close(None)).await;
                        break;
                    }
                }
            }
            let _ = sink.close().await;
        });
        if let Err(e) = self.core.open(&conn, role).await {
            tracing::error!(error = %e, "rendezvous open failed");
            self.outbox.unregister(&conn);
            writer.abort();
            return;
        }
        let _ = self.core.greet(&conn).await;
        let idle = Duration::from_millis(self.limits.idle_timeout_ms.max(1) as u64);
        let mut writer_done = false;
        loop {
            tokio::select! {
                // The writer ends when the engine closes the connection or
                // the socket can't be written to.
                _ = &mut writer => {
                    writer_done = true;
                    break;
                }
                next = tokio::time::timeout(idle, stream.next()) => match next {
                    Err(_) => {
                        tracing::debug!(conn = %conn, "rendezvous idle timeout");
                        break;
                    }
                    Ok(None) | Ok(Some(Err(_))) | Ok(Some(Ok(Message::Close(_)))) => break,
                    Ok(Some(Ok(Message::Text(text)))) => {
                        if self.core.frame(&conn, text.as_str()).await == Flow::Close {
                            self.outbox.close(&conn).await;
                        }
                    }
                    // Binary frames are ignored; pings are answered by axum.
                    Ok(Some(Ok(_))) => {}
                },
            }
        }
        self.core.close(&conn).await;
        self.outbox.unregister(&conn);
        if !writer_done {
            // Let queued frames (e.g. the error before a close) go out.
            let _ = tokio::time::timeout(Duration::from_secs(1), &mut writer).await;
        }
        writer.abort();
    }
}

async fn hub_ws(State(rv): State<Arc<LocalRendezvous>>, ws: WebSocketUpgrade) -> Response {
    rv.upgrade(ws, Role::Hub)
}

async fn device_ws(State(rv): State<Arc<LocalRendezvous>>, ws: WebSocketUpgrade) -> Response {
    rv.upgrade(ws, Role::Device)
}

#[derive(serde::Deserialize)]
struct RoleQuery {
    role: Option<String>,
}

/// `/v1/rendezvous?role=hub|device`: the URL `GET /v1/helper` names, the same
/// shape as the hosted WebSocket API (which can't route by path).
async fn rendezvous_ws(
    State(rv): State<Arc<LocalRendezvous>>,
    axum::extract::Query(q): axum::extract::Query<RoleQuery>,
    ws: WebSocketUpgrade,
) -> Response {
    match q.role.as_deref() {
        Some("hub") => rv.upgrade(ws, Role::Hub),
        Some("device") => rv.upgrade(ws, Role::Device),
        _ => axum::response::IntoResponse::into_response((
            axum::http::StatusCode::BAD_REQUEST,
            "add ?role=hub or ?role=device",
        )),
    }
}
