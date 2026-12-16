//! A fake Claude API, so tests never call the real one (ADR 0116).
//!
//! [`canned`] answers a Messages request the way the API is documented to,
//! built on the recorded-shape fixtures in
//! `contracts/fixtures/ai/anthropic/`:
//! - a description (`output_config.format` set): JSON about the camera and
//!   kind in the note; a camera named with `refuse` gets `stop_reason:
//!   "refusal"`;
//! - Ask (`tools` set): first a `thinking` block and a `search_events`
//!   call; once a `tool_result` is in, an answer quoting its `total`. The
//!   fake checks that the thinking block came back unmodified (400
//!   otherwise), as Haiku 5.5 requires;
//! - a summary: one sentence counting the event lines.
//!
//! [`FakeAnthropic`] serves it in process (with scripted failures);
//! [`server::serve`] (feature `fake-server`) over HTTP on a local port, for
//! [`HttpAnthropic`](crate::HttpAnthropic) tests and the local server.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

use async_trait::async_trait;
use serde_json::{Value, json};

use crate::anthropic::{
    AiError, Anthropic, Batch, BatchOutcome, BatchRequest, BatchResult, Message,
};

pub const SIGNATURE: &str = "fixture-signature";

fn fixture(s: &str) -> Value {
    serde_json::from_str(s).unwrap_or(Value::Null)
}

fn last_user_text(body: &Value) -> String {
    body["messages"]
        .as_array()
        .and_then(|m| m.last())
        .map(|m| match &m["content"] {
            Value::String(s) => s.clone(),
            Value::Array(blocks) => blocks
                .iter()
                .filter_map(|b| b["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n"),
            _ => String::new(),
        })
        .unwrap_or_default()
}

fn note_field(text: &str, key: &str) -> String {
    text.lines()
        .find_map(|l| l.strip_prefix(key))
        .unwrap_or("")
        .trim()
        .to_string()
}

fn usage_for(body: &Value, out: u64) -> Value {
    let input = (body.to_string().len() / 4) as u64;
    json!({ "input_tokens": input, "output_tokens": out,
            "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0 })
}

/// The fake's answer to a Messages request: `Ok(message)` or
/// `Err((status, error type))`.
pub fn canned(body: &Value) -> Result<Value, (u16, &'static str)> {
    if body["model"] != "claude-haiku-5-5" {
        return Err((400, "invalid_request_error"));
    }
    for banned in ["temperature", "top_p", "top_k"] {
        if body.get(banned).is_some() {
            return Err((400, "invalid_request_error"));
        }
    }
    if body["messages"]
        .as_array()
        .and_then(|m| m.last())
        .map(|m| &m["role"])
        != Some(&json!("user"))
    {
        // Haiku 5.5 rejects an assistant prefill.
        return Err((400, "invalid_request_error"));
    }
    let text = last_user_text(body);
    if body["output_config"].get("format").is_some() {
        let camera = note_field(&text, "Camera:");
        if camera.to_lowercase().contains("overload") {
            return Err((529, "overloaded_error"));
        }
        if camera.to_lowercase().contains("refuse") {
            return Ok(fixture(include_str!(
                "../../../../contracts/fixtures/ai/anthropic/describe_refusal.json"
            )));
        }
        let kind = note_field(&text, "Reported kind:");
        let (subject, tag) = match kind.as_str() {
            "person" | "visitor" => ("A person", Some("person")),
            "vehicle" => ("A car", Some("vehicle")),
            "pet" => ("A cat", Some("animal")),
            _ => ("Something", None),
        };
        let mut m = fixture(include_str!(
            "../../../../contracts/fixtures/ai/anthropic/describe_response.json"
        ));
        m["content"][1]["text"] = json!(
            json!({
                "description": format!("{subject} moves in front of the {camera} camera."),
                "tags": tag.into_iter().collect::<Vec<_>>(),
            })
            .to_string()
        );
        m["usage"] = usage_for(body, 30);
        return Ok(m);
    }
    if body.get("tools").is_some() {
        let messages = body["messages"].as_array().cloned().unwrap_or_default();
        let result = messages.last().and_then(|m| {
            m["content"]
                .as_array()?
                .iter()
                .find(|b| b["type"] == "tool_result")
                .cloned()
        });
        let Some(result) = result else {
            let mut m = fixture(include_str!(
                "../../../../contracts/fixtures/ai/anthropic/chat_tool_use.json"
            ));
            m["content"][1]["input"] = json!({});
            m["usage"] = usage_for(body, 40);
            return Ok(m);
        };
        // The thinking block must come back as it was sent.
        let echoed = messages.iter().any(|m| {
            m["role"] == "assistant"
                && m["content"].as_array().is_some_and(|c| {
                    c.iter()
                        .any(|b| b["type"] == "thinking" && b["signature"] == SIGNATURE)
                })
        });
        if !echoed {
            return Err((400, "invalid_request_error"));
        }
        let total = result["content"]
            .as_str()
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .and_then(|v| v["total"].as_u64())
            .unwrap_or(0);
        let mut m = fixture(include_str!(
            "../../../../contracts/fixtures/ai/anthropic/chat_answer.json"
        ));
        m["content"][0]["text"] = json!(format!("I found {total} matching events."));
        m["usage"] = usage_for(body, 20);
        return Ok(m);
    }
    let lines = text.lines().filter(|l| l.contains(" | ")).count();
    Ok(json!({
        "id": "msg_fake_summary", "type": "message", "role": "assistant",
        "model": "claude-haiku-5-5",
        "content": [{ "type": "text", "text": format!("A day with {lines} events; nothing unusual.") }],
        "stop_reason": "end_turn", "stop_sequence": null,
        "usage": usage_for(body, 25)
    }))
}

/// The fake's batch: every request answered at once, so it has ended by
/// the first read.
pub fn canned_batch(requests: &[BatchRequest]) -> Vec<BatchResult> {
    requests
        .iter()
        .map(|r| BatchResult {
            custom_id: r.custom_id.clone(),
            result: match canned(&r.params) {
                Ok(m) => match serde_json::from_value::<Message>(m) {
                    Ok(message) => BatchOutcome::Succeeded { message },
                    Err(_) => BatchOutcome::Errored { error: Value::Null },
                },
                Err(_) => BatchOutcome::Errored { error: Value::Null },
            },
        })
        .collect()
}

#[derive(Default)]
struct State {
    calls: Vec<Value>,
    /// Scripted answers for the next `messages` calls.
    script: VecDeque<Result<Value, AiError>>,
    batches: HashMap<String, Vec<BatchResult>>,
    open: Vec<String>,
}

/// In-process fake. Without a script it answers with [`canned`].
#[derive(Default)]
pub struct FakeAnthropic(Mutex<State>);

impl FakeAnthropic {
    /// The next `messages` call answers with this (a fixture, or an error).
    pub fn push(&self, answer: Result<Value, AiError>) {
        if let Ok(mut s) = self.0.lock() {
            s.script.push_back(answer);
        }
    }

    pub fn calls(&self) -> Vec<Value> {
        self.0.lock().map(|s| s.calls.clone()).unwrap_or_default()
    }

    /// Keeps the next batches open until [`FakeAnthropic::end_batches`].
    pub fn hold_batches(&self) {
        if let Ok(mut s) = self.0.lock() {
            s.open.push("*".into());
        }
    }

    pub fn end_batches(&self) {
        if let Ok(mut s) = self.0.lock() {
            s.open.clear();
        }
    }
}

#[async_trait]
impl Anthropic for FakeAnthropic {
    async fn messages(&self, body: &Value) -> Result<Message, AiError> {
        let scripted = {
            let mut s = self
                .0
                .lock()
                .map_err(|_| AiError::Unavailable("lock".into()))?;
            s.calls.push(body.clone());
            s.script.pop_front()
        };
        let v = match scripted {
            Some(r) => r?,
            None => canned(body).map_err(|(status, kind)| {
                if crate::anthropic::retryable(status) {
                    AiError::Unavailable(format!("{status} {kind}"))
                } else {
                    AiError::Rejected(status, kind.into())
                }
            })?,
        };
        serde_json::from_value(v).map_err(|e| AiError::Unavailable(e.to_string()))
    }

    async fn count_tokens(&self, body: &Value) -> Result<u64, AiError> {
        Ok((body.to_string().len() / 4) as u64)
    }

    async fn create_batch(&self, requests: &[BatchRequest]) -> Result<Batch, AiError> {
        let mut s = self
            .0
            .lock()
            .map_err(|_| AiError::Unavailable("lock".into()))?;
        let id = format!("msgbatch_fake{}", s.batches.len() + 1);
        s.batches.insert(id.clone(), canned_batch(requests));
        Ok(Batch {
            id,
            processing_status: "in_progress".into(),
            results_url: None,
        })
    }

    async fn batch(&self, id: &str) -> Result<Batch, AiError> {
        let s = self
            .0
            .lock()
            .map_err(|_| AiError::Unavailable("lock".into()))?;
        if !s.batches.contains_key(id) {
            return Err(AiError::Rejected(404, "not_found_error".into()));
        }
        let held = !s.open.is_empty();
        Ok(Batch {
            id: id.into(),
            processing_status: if held { "in_progress" } else { "ended" }.into(),
            results_url: None,
        })
    }

    async fn batch_results(&self, id: &str) -> Result<Vec<BatchResult>, AiError> {
        let s = self
            .0
            .lock()
            .map_err(|_| AiError::Unavailable("lock".into()))?;
        s.batches
            .get(id)
            .cloned()
            .ok_or_else(|| AiError::Rejected(404, "not_found_error".into()))
    }
}

/// The fake over HTTP: `POST /v1/messages`, `/v1/messages/count_tokens`,
/// `/v1/messages/batches`, `GET /v1/messages/batches/{id}` and
/// `/results`. Checks `x-api-key` and `anthropic-version` like the API.
#[cfg(feature = "fake-server")]
pub mod server {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use axum::Json;
    use axum::extract::{Path, State};
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::{IntoResponse, Response};
    use axum::routing::{get, post};
    use serde_json::{Value, json};

    use super::{canned, canned_batch};
    use crate::anthropic::{API_VERSION, BatchRequest};

    #[derive(Default)]
    struct Fake {
        key: String,
        batches: Mutex<HashMap<String, String>>,
    }

    fn error(status: u16, kind: &str) -> Response {
        let code = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        (
            code,
            Json(json!({ "type": "error", "error": { "type": kind, "message": kind } })),
        )
            .into_response()
    }

    fn check(f: &Fake, h: &HeaderMap) -> Option<Response> {
        if h.get("x-api-key").and_then(|v| v.to_str().ok()) != Some(f.key.as_str()) {
            return Some(error(401, "authentication_error"));
        }
        if h.get("anthropic-version").and_then(|v| v.to_str().ok()) != Some(API_VERSION) {
            return Some(error(400, "invalid_request_error"));
        }
        None
    }

    async fn messages(
        State(f): State<Arc<Fake>>,
        h: HeaderMap,
        Json(body): Json<Value>,
    ) -> Response {
        if let Some(r) = check(&f, &h) {
            return r;
        }
        match canned(&body) {
            Ok(m) => Json(m).into_response(),
            Err((s, k)) => error(s, k),
        }
    }

    async fn count(State(f): State<Arc<Fake>>, h: HeaderMap, Json(body): Json<Value>) -> Response {
        if let Some(r) = check(&f, &h) {
            return r;
        }
        if body.get("max_tokens").is_some() {
            return error(400, "invalid_request_error");
        }
        Json(json!({ "input_tokens": body.to_string().len() / 4 })).into_response()
    }

    fn batch_json(id: &str) -> Value {
        json!({ "id": id, "type": "message_batch", "processing_status": "ended",
                "results_url": format!("/v1/messages/batches/{id}/results") })
    }

    async fn create(State(f): State<Arc<Fake>>, h: HeaderMap, Json(body): Json<Value>) -> Response {
        if let Some(r) = check(&f, &h) {
            return r;
        }
        let Ok(reqs) = serde_json::from_value::<Vec<BatchRequest>>(body["requests"].clone()) else {
            return error(400, "invalid_request_error");
        };
        let lines: Vec<String> = canned_batch(&reqs)
            .iter()
            .filter_map(|r| serde_json::to_string(r).ok())
            .collect();
        let Ok(mut b) = f.batches.lock() else {
            return error(500, "api_error");
        };
        let id = format!("msgbatch_fake{}", b.len() + 1);
        b.insert(id.clone(), lines.join("\n"));
        let mut v = batch_json(&id);
        v["processing_status"] = json!("in_progress");
        Json(v).into_response()
    }

    async fn retrieve(
        State(f): State<Arc<Fake>>,
        h: HeaderMap,
        Path(id): Path<String>,
    ) -> Response {
        if let Some(r) = check(&f, &h) {
            return r;
        }
        match f.batches.lock().map(|b| b.contains_key(&id)) {
            Ok(true) => Json(batch_json(&id)).into_response(),
            _ => error(404, "not_found_error"),
        }
    }

    async fn results(State(f): State<Arc<Fake>>, h: HeaderMap, Path(id): Path<String>) -> Response {
        if let Some(r) = check(&f, &h) {
            return r;
        }
        match f.batches.lock().ok().and_then(|b| b.get(&id).cloned()) {
            Some(lines) => lines.into_response(),
            None => error(404, "not_found_error"),
        }
    }

    /// Serves the fake on 127.0.0.1 (a free port) until the process ends;
    /// returns its base URL.
    pub async fn serve(key: &str) -> std::io::Result<String> {
        let state = Arc::new(Fake {
            key: key.to_string(),
            ..Fake::default()
        });
        let app = axum::Router::new()
            .route("/v1/messages", post(messages))
            .route("/v1/messages/count_tokens", post(count))
            .route("/v1/messages/batches", post(create))
            .route("/v1/messages/batches/{id}", get(retrieve))
            .route("/v1/messages/batches/{id}/results", get(results))
            .with_state(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Ok(format!("http://{addr}"))
    }
}
