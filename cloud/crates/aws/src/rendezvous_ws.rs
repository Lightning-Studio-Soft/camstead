//! The AWS adapter: an API Gateway WebSocket API routes `$connect`,
//! `$disconnect` and `$default` to one Lambda (`functions/rendezvous-ws`),
//! connections and routes live in DynamoDB ([`DdbRegistry`]) and frames go
//! out through the API Gateway Management API (`PostToConnection`).
//!
//! Two things differ from a plain socket server:
//!
//! - **Role.** A WebSocket API has one URL per stage, so the endpoint can't
//!   come from the path the way `/v1/hub` and `/v1/device` do locally. The
//!   `$connect` handler reads `?role=hub|device` (or the
//!   `X-Camstead-Role` header). Clients that always add `?role=` work with
//!   both deployments.
//! - **Challenge.** Nothing can be sent before `$connect` returns, so for
//!   hubs it async-invokes this same function with a [`GreetEvent`], which
//!   posts the challenge (retrying briefly until the connection is up). A
//!   hub that sends `ping` before `hello` also gets the challenge again.
//! - **Plan notices.** Purchases (the commerce Lambda) async-invoke this
//!   function with a [`PlanEvent`] ([`InvokePlanNotices`]); it lists the
//!   account's linked hubs (`ACCT#<id>`/`HOME#…` on the hubs table) and
//!   posts `{"type":"plan"}` to each one connected
//!   ([`Rendezvous::notify_plan`]).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use aws_lambda_events::apigw::ApiGatewayWebsocketProxyRequest;
use aws_sdk_apigatewaymanagement::primitives::Blob;
use camstead_platform::clock::{Clock, SystemClock};
use camstead_platform::config::Env;
use lambda_runtime::{LambdaEvent, service_fn};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::config::Tables;
use crate::homes::DdbHomes;
use crate::hub_keys::DdbHubKeys;
use crate::registry::DdbRegistry;
use camstead_homes::store::HomeStore;
use camstead_platform::hooks::PlanNotices;
use camstead_rendezvous::engine::{Flow, Limits, Outbox, Rendezvous, Role};

/// `PostToConnection` / `DeleteConnection`.
pub struct ApiGwOutbox {
    client: aws_sdk_apigatewaymanagement::Client,
}

impl ApiGwOutbox {
    pub fn new(sdk: &aws_config::SdkConfig, endpoint: &str) -> Self {
        let conf = aws_sdk_apigatewaymanagement::config::Builder::from(sdk)
            .endpoint_url(endpoint)
            .build();
        Self {
            client: aws_sdk_apigatewaymanagement::Client::from_conf(conf),
        }
    }
}

#[async_trait]
impl Outbox for ApiGwOutbox {
    async fn send(&self, conn_id: &str, text: String) -> bool {
        let result = self
            .client
            .post_to_connection()
            .connection_id(conn_id)
            .data(Blob::new(text.into_bytes()))
            .send()
            .await;
        match result {
            Ok(_) => true,
            Err(e) => {
                let gone = e
                    .as_service_error()
                    .is_some_and(|se| se.is_gone_exception());
                if !gone {
                    tracing::warn!(conn = %conn_id, error = ?e, "post to connection failed");
                }
                false
            }
        }
    }

    async fn close(&self, conn_id: &str) {
        if let Err(e) = self
            .client
            .delete_connection()
            .connection_id(conn_id)
            .send()
            .await
        {
            tracing::debug!(conn = %conn_id, error = ?e, "delete connection failed");
        }
    }
}

/// Direct-invoke payload that sends a hub its challenge after `$connect`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GreetEvent {
    /// Always `"greet"`.
    pub camstead_rv: String,
    pub connection_id: String,
    pub endpoint: String,
}

/// Direct-invoke payload from purchases: tell `account_id`'s linked hubs
/// that its plan may have changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanEvent {
    /// Always `"plan"`.
    pub camstead_rv: String,
    pub account_id: String,
    /// The stage's management endpoint (`RV_MANAGEMENT_ENDPOINT` where the
    /// event is sent: this function's own would be a circular reference).
    pub endpoint: String,
}

/// [`PlanNotices`] for the hosted cloud: an async invoke of the rendezvous
/// function (`camstead-rendezvous-ws-<env>`) with a [`PlanEvent`], so only
/// that function posts to sockets. Failures are logged, never returned.
pub struct InvokePlanNotices {
    lambda: aws_sdk_lambda::Client,
    function: String,
    endpoint: String,
}

impl InvokePlanNotices {
    /// `None` (no notices, said once in the log) without
    /// `RV_MANAGEMENT_ENDPOINT`.
    pub fn from_env(sdk: &aws_config::SdkConfig, env: Env) -> Option<Self> {
        let endpoint = std::env::var("RV_MANAGEMENT_ENDPOINT")
            .ok()
            .filter(|e| !e.is_empty());
        let Some(endpoint) = endpoint else {
            tracing::warn!("RV_MANAGEMENT_ENDPOINT not set: hubs aren't told of plan changes");
            return None;
        };
        Some(Self {
            lambda: aws_sdk_lambda::Client::new(sdk),
            function: format!("camstead-rendezvous-ws-{}", env.as_str()),
            endpoint,
        })
    }
}

#[async_trait]
impl PlanNotices for InvokePlanNotices {
    async fn plan_changed(&self, account_id: &str) {
        let event = PlanEvent {
            camstead_rv: "plan".into(),
            account_id: account_id.to_string(),
            endpoint: self.endpoint.clone(),
        };
        let Ok(bytes) = serde_json::to_vec(&event) else {
            return;
        };
        if let Err(e) = self
            .lambda
            .invoke()
            .function_name(&self.function)
            .invocation_type(aws_sdk_lambda::types::InvocationType::Event)
            .payload(aws_sdk_lambda::primitives::Blob::new(bytes))
            .send()
            .await
        {
            tracing::warn!(account = %account_id, error = ?e, "plan notice invoke failed; the hubs ask on their own");
        }
    }
}

struct Engine {
    rv: Rendezvous,
    outbox: Arc<ApiGwOutbox>,
}

/// Process-wide dependencies of the Lambda.
pub struct AwsDeps {
    ddb: aws_sdk_dynamodb::Client,
    tables: Tables,
    clock: Arc<dyn Clock>,
    sdk: aws_config::SdkConfig,
    lambda: aws_sdk_lambda::Client,
    /// This function's name (set by the Lambda runtime).
    function_name: Option<String>,
    limits: Limits,
    engines: Mutex<HashMap<String, Arc<Engine>>>,
}

impl AwsDeps {
    pub async fn from_env() -> Self {
        let env = Env::from_env();
        let sdk = crate::config::aws_config().await;
        let endpoint = std::env::var("DYNAMODB_ENDPOINT")
            .ok()
            .filter(|s| !s.is_empty());
        Self {
            ddb: crate::ddb::client(endpoint.as_deref()).await,
            tables: Tables::from_env(env),
            clock: Arc::new(SystemClock),
            lambda: aws_sdk_lambda::Client::new(&sdk),
            sdk,
            function_name: std::env::var("AWS_LAMBDA_FUNCTION_NAME").ok(),
            limits: Limits::default(),
            engines: Mutex::new(HashMap::new()),
        }
    }

    /// The engine for one management endpoint (one per API stage; cached).
    async fn engine(&self, endpoint: &str) -> Arc<Engine> {
        let mut engines = self.engines.lock().await;
        if let Some(e) = engines.get(endpoint) {
            return e.clone();
        }
        let outbox = Arc::new(ApiGwOutbox::new(&self.sdk, endpoint));
        let rv = Rendezvous::new(
            Arc::new(DdbRegistry::new(
                self.ddb.clone(),
                self.tables.connections.clone(),
                self.limits.session_idle_ms,
                self.clock.clone(),
            )),
            outbox.clone(),
            Arc::new(DdbHubKeys::new(self.ddb.clone(), self.tables.hubs.clone())),
            self.clock.clone(),
            self.limits,
        );
        let engine = Arc::new(Engine { rv, outbox });
        engines.insert(endpoint.to_string(), engine.clone());
        engine
    }
}

/// Serves WebSocket events until the Lambda runtime shuts down.
pub async fn run() -> Result<(), lambda_runtime::Error> {
    let deps = Arc::new(AwsDeps::from_env().await);
    lambda_runtime::run(service_fn(move |event: LambdaEvent<Value>| {
        let deps = deps.clone();
        async move { handle(&deps, event.payload).await }
    }))
    .await
}

fn status(code: u16) -> Value {
    json!({ "statusCode": code })
}

/// `?role=` (or `X-Camstead-Role`, or a trailing `/hub` / `/device` path).
pub fn role_of(req: &ApiGatewayWebsocketProxyRequest) -> Option<Role> {
    if let Some(r) = req.query_string_parameters.first("role") {
        return Role::parse(r);
    }
    if let Some(r) = req
        .headers
        .get("x-camstead-role")
        .and_then(|v| v.to_str().ok())
    {
        return Role::parse(r);
    }
    let path = req.path.as_deref().unwrap_or_default();
    if path.ends_with("/hub") {
        Some(Role::Hub)
    } else if path.ends_with("/device") {
        Some(Role::Device)
    } else {
        None
    }
}

/// Where `PostToConnection` goes: `RV_MANAGEMENT_ENDPOINT`, else the
/// execute-api URL of the stage the event came from.
pub fn management_endpoint(req: &ApiGatewayWebsocketProxyRequest) -> String {
    if let Ok(e) = std::env::var("RV_MANAGEMENT_ENDPOINT")
        && !e.is_empty()
    {
        return e;
    }
    let ctx = &req.request_context;
    let stage = ctx.stage.as_deref().unwrap_or("v1");
    match &ctx.apiid {
        Some(api) => {
            let region = std::env::var("AWS_REGION").unwrap_or_else(|_| "us-east-1".into());
            format!("https://{api}.execute-api.{region}.amazonaws.com/{stage}")
        }
        None => format!(
            "https://{}/{stage}",
            ctx.domain_name.as_deref().unwrap_or("localhost")
        ),
    }
}

/// One Lambda invocation: a WebSocket event, a [`GreetEvent`] or a
/// [`PlanEvent`].
pub async fn handle(deps: &AwsDeps, event: Value) -> Result<Value, lambda_runtime::Error> {
    if event.get("camsteadRv").and_then(Value::as_str) == Some("plan") {
        let plan: PlanEvent = serde_json::from_value(event)?;
        let engine = deps.engine(&plan.endpoint).await;
        notify_plan(deps, &engine.rv, &plan.account_id).await;
        return Ok(json!({ "ok": true }));
    }
    if event.get("camsteadRv").and_then(Value::as_str) == Some("greet") {
        let greet: GreetEvent = serde_json::from_value(event)?;
        let engine = deps.engine(&greet.endpoint).await;
        greet_with_retry(&engine.rv, &greet.connection_id).await;
        return Ok(json!({ "ok": true }));
    }
    let req: ApiGatewayWebsocketProxyRequest = serde_json::from_value(event)?;
    let conn = req
        .request_context
        .connection_id
        .clone()
        .unwrap_or_default();
    if conn.is_empty() {
        return Ok(status(400));
    }
    let endpoint = management_endpoint(&req);
    let engine = deps.engine(&endpoint).await;
    match req.request_context.route_key.as_deref() {
        Some("$connect") => {
            let Some(role) = role_of(&req) else {
                return Ok(status(400));
            };
            if let Err(e) = engine.rv.open(&conn, role).await {
                tracing::error!(error = %e, "rendezvous open failed");
                return Ok(status(500));
            }
            if role == Role::Hub {
                invoke_greet(deps, &engine.rv, &conn, &endpoint).await;
            }
            Ok(status(200))
        }
        Some("$disconnect") => {
            engine.rv.close(&conn).await;
            Ok(status(200))
        }
        _ => {
            // Text frames only; binary frames arrive base64-encoded and are ignored.
            if req.is_base64_encoded {
                return Ok(status(200));
            }
            let body = req.body.unwrap_or_default();
            if engine.rv.frame(&conn, &body).await == Flow::Close {
                engine.outbox.close(&conn).await;
            }
            Ok(status(200))
        }
    }
}

async fn invoke_greet(deps: &AwsDeps, rv: &Rendezvous, conn: &str, endpoint: &str) {
    let Some(name) = &deps.function_name else {
        // Not in Lambda: try right away (the hub's ping covers a miss).
        let _ = rv.greet(conn).await;
        return;
    };
    let payload = GreetEvent {
        camstead_rv: "greet".into(),
        connection_id: conn.to_string(),
        endpoint: endpoint.to_string(),
    };
    let Ok(bytes) = serde_json::to_vec(&payload) else {
        return;
    };
    if let Err(e) = deps
        .lambda
        .invoke()
        .function_name(name)
        .invocation_type(aws_sdk_lambda::types::InvocationType::Event)
        .payload(aws_sdk_lambda::primitives::Blob::new(bytes))
        .send()
        .await
    {
        tracing::warn!(error = ?e, "greet invoke failed; the hub's ping will fetch the challenge");
    }
}

/// The account's linked hubs, each told if it's connected.
async fn notify_plan(deps: &AwsDeps, rv: &Rendezvous, account_id: &str) {
    let homes = DdbHomes::new(deps.ddb.clone(), deps.tables.hubs.clone());
    let hubs: Vec<String> = match homes.links_of(account_id).await {
        Ok(links) => links.into_iter().map(|l| l.hub_id).collect(),
        Err(e) => {
            tracing::warn!(account = %account_id, error = %e, "plan notice: linked hubs unknown");
            return;
        }
    };
    let n = rv.notify_plan(&hubs).await;
    tracing::info!(
        account = %account_id,
        hubs = hubs.len(),
        sent = n.sent,
        offline = n.offline,
        limited = n.limited,
        failed = n.failed,
        "plan notices"
    );
}

async fn greet_with_retry(rv: &Rendezvous, conn: &str) {
    for delay_ms in [0u64, 100, 200, 400, 800, 1600] {
        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
        match rv.greet(conn).await {
            Ok(true) => return,
            Ok(false) => {}
            Err(e) => tracing::warn!(error = %e, "greet failed"),
        }
    }
    tracing::warn!(conn = %conn, "challenge never delivered");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(route: &str, query: &str) -> ApiGatewayWebsocketProxyRequest {
        let mut v = json!({
            "requestContext": {
                "routeKey": route, "eventType": "CONNECT", "connectionId": "abc=",
                "apiId": "a1b2c3", "stage": "v1", "domainName": "a1b2c3.execute-api.us-east-1.amazonaws.com",
                "connectedAt": 1_759_600_000_000_i64, "requestTimeEpoch": 1_759_600_000_000_i64,
                "identity": { "sourceIp": "203.0.113.9" }
            },
            "isBase64Encoded": false
        });
        if !query.is_empty() {
            v["queryStringParameters"] = json!({ "role": query });
        }
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn role_comes_from_the_query_string() {
        assert_eq!(role_of(&event("$connect", "hub")), Some(Role::Hub));
        assert_eq!(role_of(&event("$connect", "device")), Some(Role::Device));
        assert_eq!(role_of(&event("$connect", "admin")), None);
        assert_eq!(role_of(&event("$connect", "")), None);
    }

    #[test]
    fn management_endpoint_is_the_stage_url() {
        // SAFETY of the env read: RV_MANAGEMENT_ENDPOINT is never set in tests.
        assert_eq!(
            management_endpoint(&event("$default", "")),
            format!(
                "https://a1b2c3.execute-api.{}.amazonaws.com/v1",
                std::env::var("AWS_REGION").unwrap_or_else(|_| "us-east-1".into())
            )
        );
    }

    #[test]
    fn greet_event_round_trips() {
        let g = GreetEvent {
            camstead_rv: "greet".into(),
            connection_id: "c".into(),
            endpoint: "https://x/v1".into(),
        };
        let v = serde_json::to_value(&g).unwrap();
        assert_eq!(v["camsteadRv"], "greet");
        assert_eq!(serde_json::from_value::<GreetEvent>(v).unwrap(), g);
    }

    #[test]
    fn plan_event_round_trips() {
        let p = PlanEvent {
            camstead_rv: "plan".into(),
            account_id: "a1".into(),
            endpoint: "https://x/v1".into(),
        };
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(
            v,
            json!({ "camsteadRv": "plan", "accountId": "a1", "endpoint": "https://x/v1" })
        );
        assert_eq!(serde_json::from_value::<PlanEvent>(v).unwrap(), p);
    }
}
