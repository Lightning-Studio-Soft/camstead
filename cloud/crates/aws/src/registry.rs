//! DynamoDB [`Registry`] for the AWS adapter, where every frame is a
//! separate Lambda invocation. Table `camstead-connections-{env}`:
//!
//! | pk | sk | |
//! |---|---|---|
//! | `CONN#<connId>` | `CONN` | role, nonce, hubId, openedAt |
//! | `CONN#<connId>` | `ROUTE#<sessionId>` | pointer, so a disconnect finds its sessions |
//! | `HUB#<hubId>` | `CONN` | connId of the hub's live connection |
//! | `SESSION#<sessionId>` | `ROUTE` | hubId, deviceConn, hubConn, lastActive (ms) |
//! | `RL#rvf#<connId>#<second>` | `RL` | frame counter |
//! | `RL#rvn#<hubId>#<minute>` | `RL` | plan notice counter |
//!
//! Everything carries a `ttl`: connections and pointers 3 h (API Gateway
//! drops connections after 2 h), routes `lastActive` + session idle + 60 s.
//! DynamoDB deletes expired items lazily, so reads still check
//! `lastActive` (the engine does).

use async_trait::async_trait;
use aws_sdk_dynamodb::Client;
use aws_sdk_dynamodb::types::ReturnValue;
use std::sync::Arc;

use crate::ddb::{self, Item};
use camstead_platform::clock::Clock;
use camstead_platform::error::ApiError;

use camstead_rendezvous::engine::{ConnState, Registry, Role, Route};

const CONN_TTL_SECS: i64 = 3 * 3600;

pub struct DdbRegistry {
    client: Client,
    table: String,
    clock: Arc<dyn Clock>,
    /// Route lifetime after the last frame (session idle limit).
    session_idle_ms: i64,
}

fn conn_pk(id: &str) -> String {
    format!("CONN#{id}")
}

fn hub_pk(hub_id: &str) -> String {
    format!("HUB#{hub_id}")
}

fn session_pk(id: &str) -> String {
    format!("SESSION#{id}")
}

fn route_sk(session_id: &str) -> String {
    format!("ROUTE#{session_id}")
}

impl DdbRegistry {
    pub fn new(
        client: Client,
        table: impl Into<String>,
        session_idle_ms: i64,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            client,
            table: table.into(),
            clock,
            session_idle_ms,
        }
    }

    fn route_ttl(&self, last_active_ms: i64) -> i64 {
        (last_active_ms + self.session_idle_ms) / 1000 + 60
    }

    async fn put(&self, item: Item, op: &str) -> Result<(), ApiError> {
        self.client
            .put_item()
            .table_name(&self.table)
            .set_item(Some(item))
            .send()
            .await
            .map_err(ddb::sdk_err(op))?;
        Ok(())
    }

    async fn get_item(&self, pk: String, sk: &str, op: &str) -> Result<Option<Item>, ApiError> {
        Ok(self
            .client
            .get_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(pk, sk)))
            .consistent_read(true)
            .send()
            .await
            .map_err(ddb::sdk_err(op))?
            .item)
    }

    async fn delete(&self, pk: String, sk: String, op: &str) -> Result<(), ApiError> {
        self.client
            .delete_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(pk, sk)))
            .send()
            .await
            .map_err(ddb::sdk_err(op))?;
        Ok(())
    }
}

fn route_from(item: &Item) -> Result<Route, ApiError> {
    Ok(Route {
        session_id: ddb::req_s(item, "sessionId")?,
        hub_id: ddb::req_s(item, "hubId")?,
        device_conn: ddb::req_s(item, "deviceConn")?,
        hub_conn: ddb::req_s(item, "hubConn")?,
        last_active_ms: ddb::get_n(item, "lastActive").unwrap_or(0),
    })
}

#[async_trait]
impl Registry for DdbRegistry {
    async fn insert(&self, conn: ConnState) -> Result<(), ApiError> {
        let mut item = ddb::key(conn_pk(&conn.id), "CONN");
        item.insert("connId".into(), ddb::s(&conn.id));
        item.insert("role".into(), ddb::s(conn.role.as_str()));
        if let Some(n) = &conn.nonce {
            item.insert("nonce".into(), ddb::s(n));
        }
        if let Some(h) = &conn.hub_id {
            item.insert("hubId".into(), ddb::s(h));
        }
        item.insert("openedAt".into(), ddb::n(conn.opened_at_ms));
        item.insert(
            ddb::TTL.into(),
            ddb::n(conn.opened_at_ms / 1000 + CONN_TTL_SECS),
        );
        self.put(item, "put connection").await
    }

    async fn get(&self, conn_id: &str) -> Result<Option<ConnState>, ApiError> {
        let Some(item) = self
            .get_item(conn_pk(conn_id), "CONN", "get connection")
            .await?
        else {
            return Ok(None);
        };
        let role = ddb::get_s(&item, "role")
            .and_then(Role::parse)
            .ok_or_else(|| ApiError::internal("connection without role"))?;
        Ok(Some(ConnState {
            id: conn_id.to_string(),
            role,
            nonce: ddb::get_s(&item, "nonce").map(str::to_string),
            hub_id: ddb::get_s(&item, "hubId").map(str::to_string),
            opened_at_ms: ddb::get_n(&item, "openedAt").unwrap_or(0),
        }))
    }

    async fn mark_ready(&self, conn_id: &str, hub_id: &str) -> Result<(), ApiError> {
        self.client
            .update_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(conn_pk(conn_id), "CONN")))
            .update_expression("SET hubId = :h")
            .condition_expression("attribute_exists(pk)")
            .expression_attribute_values(":h", ddb::s(hub_id))
            .send()
            .await
            .map_err(ddb::sdk_err("mark hub ready"))?;
        Ok(())
    }

    async fn remove(&self, conn_id: &str) -> Result<(), ApiError> {
        // The connection row and its route pointers.
        ddb::delete_partition(&self.client, &self.table, &conn_pk(conn_id)).await?;
        Ok(())
    }

    async fn bind_hub(&self, hub_id: &str, conn_id: &str) -> Result<Option<String>, ApiError> {
        let now = self.clock.now_secs();
        let mut item = ddb::key(hub_pk(hub_id), "CONN");
        item.insert("connId".into(), ddb::s(conn_id));
        item.insert(ddb::TTL.into(), ddb::n(now + CONN_TTL_SECS));
        let out = self
            .client
            .put_item()
            .table_name(&self.table)
            .set_item(Some(item))
            .return_values(ReturnValue::AllOld)
            .send()
            .await
            .map_err(ddb::sdk_err("bind hub"))?;
        Ok(out
            .attributes()
            .and_then(|a| ddb::get_s(a, "connId"))
            .map(str::to_string))
    }

    async fn hub_conn(&self, hub_id: &str) -> Result<Option<String>, ApiError> {
        Ok(self
            .get_item(hub_pk(hub_id), "CONN", "get hub connection")
            .await?
            .as_ref()
            .and_then(|i| ddb::get_s(i, "connId"))
            .map(str::to_string))
    }

    async fn unbind_hub(&self, hub_id: &str, conn_id: &str) -> Result<(), ApiError> {
        let result = self
            .client
            .delete_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(hub_pk(hub_id), "CONN")))
            .condition_expression("connId = :c")
            .expression_attribute_values(":c", ddb::s(conn_id))
            .send()
            .await;
        match result {
            Ok(_) => Ok(()),
            Err(e) if ddb::is_conditional_failure(&e) => Ok(()),
            Err(e) => Err(ApiError::internal(format!("unbind hub: {e:?}"))),
        }
    }

    async fn put_route(&self, route: Route) -> Result<(), ApiError> {
        let ttl = self.route_ttl(route.last_active_ms);
        let mut item = ddb::key(session_pk(&route.session_id), "ROUTE");
        item.insert("sessionId".into(), ddb::s(&route.session_id));
        item.insert("hubId".into(), ddb::s(&route.hub_id));
        item.insert("deviceConn".into(), ddb::s(&route.device_conn));
        item.insert("hubConn".into(), ddb::s(&route.hub_conn));
        item.insert("lastActive".into(), ddb::n(route.last_active_ms));
        item.insert(ddb::TTL.into(), ddb::n(ttl));
        self.put(item, "put route").await?;
        let pointer_ttl = route.last_active_ms / 1000 + CONN_TTL_SECS;
        for conn in [&route.device_conn, &route.hub_conn] {
            let mut p = ddb::key(conn_pk(conn), route_sk(&route.session_id));
            p.insert("sessionId".into(), ddb::s(&route.session_id));
            p.insert(ddb::TTL.into(), ddb::n(pointer_ttl));
            self.put(p, "put route pointer").await?;
        }
        Ok(())
    }

    async fn route(&self, session_id: &str) -> Result<Option<Route>, ApiError> {
        self.get_item(session_pk(session_id), "ROUTE", "get route")
            .await?
            .as_ref()
            .map(route_from)
            .transpose()
    }

    async fn touch_route(&self, session_id: &str, now_ms: i64) -> Result<(), ApiError> {
        let result = self
            .client
            .update_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(session_pk(session_id), "ROUTE")))
            .update_expression("SET lastActive = :n, #ttl = :ttl")
            .condition_expression("attribute_exists(pk)")
            .expression_attribute_names("#ttl", ddb::TTL)
            .expression_attribute_values(":n", ddb::n(now_ms))
            .expression_attribute_values(":ttl", ddb::n(self.route_ttl(now_ms)))
            .send()
            .await;
        match result {
            Ok(_) => Ok(()),
            Err(e) if ddb::is_conditional_failure(&e) => Ok(()),
            Err(e) => Err(ApiError::internal(format!("touch route: {e:?}"))),
        }
    }

    async fn remove_route(&self, session_id: &str) -> Result<(), ApiError> {
        let Some(route) = self.route(session_id).await? else {
            return Ok(());
        };
        self.delete(session_pk(session_id), "ROUTE".into(), "delete route")
            .await?;
        for conn in [&route.device_conn, &route.hub_conn] {
            self.delete(conn_pk(conn), route_sk(session_id), "delete route pointer")
                .await?;
        }
        Ok(())
    }

    async fn routes_of(&self, conn_id: &str) -> Result<Vec<Route>, ApiError> {
        let out = self
            .client
            .query()
            .table_name(&self.table)
            .key_condition_expression("pk = :pk AND begins_with(sk, :r)")
            .expression_attribute_values(":pk", ddb::s(conn_pk(conn_id)))
            .expression_attribute_values(":r", ddb::s("ROUTE#"))
            .consistent_read(true)
            .send()
            .await
            .map_err(ddb::sdk_err("query routes"))?;
        let mut routes = Vec::new();
        for item in out.items() {
            let sid = ddb::req_s(item, "sessionId")?;
            // A pointer can outlive its route (expired session id reused).
            if let Some(r) = self.route(&sid).await?
                && (r.device_conn == conn_id || r.hub_conn == conn_id)
            {
                routes.push(r);
            }
        }
        Ok(routes)
    }

    async fn count_frame(&self, conn_id: &str, now_ms: i64) -> Result<u32, ApiError> {
        let second = now_ms.div_euclid(1000);
        let out = self
            .client
            .update_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(format!("RL#rvf#{conn_id}#{second}"), "RL")))
            .update_expression("ADD #c :one SET #ttl = if_not_exists(#ttl, :ttl)")
            .expression_attribute_names("#c", "count")
            .expression_attribute_names("#ttl", ddb::TTL)
            .expression_attribute_values(":one", ddb::n(1))
            .expression_attribute_values(":ttl", ddb::n(second + 120))
            .return_values(ReturnValue::UpdatedNew)
            .send()
            .await
            .map_err(ddb::sdk_err("count frame"))?;
        Ok(out
            .attributes()
            .and_then(|a| ddb::get_n(a, "count"))
            .unwrap_or(0))
    }

    async fn count_notice(&self, hub_id: &str, now_ms: i64) -> Result<u32, ApiError> {
        let minute = now_ms.div_euclid(60_000);
        let out = self
            .client
            .update_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(format!("RL#rvn#{hub_id}#{minute}"), "RL")))
            .update_expression("ADD #c :one SET #ttl = if_not_exists(#ttl, :ttl)")
            .expression_attribute_names("#c", "count")
            .expression_attribute_names("#ttl", ddb::TTL)
            .expression_attribute_values(":one", ddb::n(1))
            .expression_attribute_values(":ttl", ddb::n(minute * 60 + 180))
            .return_values(ReturnValue::UpdatedNew)
            .send()
            .await
            .map_err(ddb::sdk_err("count plan notice"))?;
        Ok(out
            .attributes()
            .and_then(|a| ddb::get_n(a, "count"))
            .unwrap_or(0))
    }
}
