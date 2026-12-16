//! In-memory [`Registry`] for the local/self-host server (one process) and
//! unit tests.

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use camstead_platform::error::ApiError;

use crate::engine::{ConnState, Registry, Route};

#[derive(Default)]
struct Inner {
    conns: HashMap<String, ConnState>,
    hubs: HashMap<String, String>,
    routes: HashMap<String, Route>,
    /// conn → (second, count)
    frames: HashMap<String, (i64, u32)>,
    /// Plan notices per hub: (minute, count).
    notices: HashMap<String, (i64, u32)>,
}

#[derive(Default)]
pub struct MemoryRegistry(Mutex<Inner>);

impl MemoryRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    fn with<T>(&self, f: impl FnOnce(&mut Inner) -> T) -> Result<T, ApiError> {
        let mut guard = self
            .0
            .lock()
            .map_err(|_| ApiError::internal("rendezvous registry lock poisoned"))?;
        Ok(f(&mut guard))
    }

    /// Live connection count (tests, metrics).
    pub fn connections(&self) -> usize {
        self.with(|i| i.conns.len()).unwrap_or(0)
    }

    /// Live session count (tests, metrics).
    pub fn sessions(&self) -> usize {
        self.with(|i| i.routes.len()).unwrap_or(0)
    }
}

#[async_trait]
impl Registry for MemoryRegistry {
    async fn insert(&self, conn: ConnState) -> Result<(), ApiError> {
        self.with(|i| {
            i.conns.insert(conn.id.clone(), conn);
        })
    }

    async fn get(&self, conn_id: &str) -> Result<Option<ConnState>, ApiError> {
        self.with(|i| i.conns.get(conn_id).cloned())
    }

    async fn mark_ready(&self, conn_id: &str, hub_id: &str) -> Result<(), ApiError> {
        self.with(|i| {
            if let Some(c) = i.conns.get_mut(conn_id) {
                c.hub_id = Some(hub_id.to_string());
            }
        })
    }

    async fn remove(&self, conn_id: &str) -> Result<(), ApiError> {
        self.with(|i| {
            i.conns.remove(conn_id);
            i.frames.remove(conn_id);
        })
    }

    async fn bind_hub(&self, hub_id: &str, conn_id: &str) -> Result<Option<String>, ApiError> {
        self.with(|i| i.hubs.insert(hub_id.to_string(), conn_id.to_string()))
    }

    async fn hub_conn(&self, hub_id: &str) -> Result<Option<String>, ApiError> {
        self.with(|i| i.hubs.get(hub_id).cloned())
    }

    async fn unbind_hub(&self, hub_id: &str, conn_id: &str) -> Result<(), ApiError> {
        self.with(|i| {
            if i.hubs.get(hub_id).is_some_and(|c| c == conn_id) {
                i.hubs.remove(hub_id);
            }
        })
    }

    async fn put_route(&self, route: Route) -> Result<(), ApiError> {
        self.with(|i| {
            i.routes.insert(route.session_id.clone(), route);
        })
    }

    async fn route(&self, session_id: &str) -> Result<Option<Route>, ApiError> {
        self.with(|i| i.routes.get(session_id).cloned())
    }

    async fn touch_route(&self, session_id: &str, now_ms: i64) -> Result<(), ApiError> {
        self.with(|i| {
            if let Some(r) = i.routes.get_mut(session_id) {
                r.last_active_ms = now_ms;
            }
        })
    }

    async fn remove_route(&self, session_id: &str) -> Result<(), ApiError> {
        self.with(|i| {
            i.routes.remove(session_id);
        })
    }

    async fn routes_of(&self, conn_id: &str) -> Result<Vec<Route>, ApiError> {
        self.with(|i| {
            i.routes
                .values()
                .filter(|r| r.device_conn == conn_id || r.hub_conn == conn_id)
                .cloned()
                .collect()
        })
    }

    async fn idle_routes(&self, before_ms: i64) -> Result<Vec<Route>, ApiError> {
        self.with(|i| {
            i.routes
                .values()
                .filter(|r| r.last_active_ms < before_ms)
                .cloned()
                .collect()
        })
    }

    async fn count_frame(&self, conn_id: &str, now_ms: i64) -> Result<u32, ApiError> {
        let second = now_ms.div_euclid(1000);
        self.with(|i| {
            let entry = i.frames.entry(conn_id.to_string()).or_insert((second, 0));
            if entry.0 != second {
                *entry = (second, 0);
            }
            entry.1 += 1;
            entry.1
        })
    }

    async fn count_notice(&self, hub_id: &str, now_ms: i64) -> Result<u32, ApiError> {
        let minute = now_ms.div_euclid(60_000);
        self.with(|i| {
            let entry = i.notices.entry(hub_id.to_string()).or_insert((minute, 0));
            if entry.0 != minute {
                *entry = (minute, 0);
            }
            entry.1 += 1;
            entry.1
        })
    }
}
