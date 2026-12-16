//! The Claude API over HTTP (Rust has no official SDK), as the
//! `claude-api` skill documents it (`curl/examples.md`): `POST
//! /v1/messages`, `POST /v1/messages/count_tokens` and the Message Batches
//! endpoints, with `x-api-key` and `anthropic-version: 2026-10-21`.
//!
//! - Responses are read by block `type`, never by position: Haiku 5.5
//!   thinks by default, so a reply can start with `thinking` blocks.
//! - `429`, `5xx` and `529` (overloaded) are retried with backoff, honouring
//!   `retry-after`; other `4xx` aren't (the request itself is wrong).
//! - The key is never logged ([`HttpAnthropic`]'s `Debug` hides it).

use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The model chosen in ADR 0116. Exact id, no date suffix.
pub const MODEL: &str = "claude-haiku-5-5";
/// The API version every request sends.
pub const API_VERSION: &str = "2026-10-21";
pub const DEFAULT_BASE: &str = "https://api.anthropic.com";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiError {
    /// Down, overloaded, rate limited after the retries, or unreachable.
    Unavailable(String),
    /// The API refused the request itself (a `4xx` other than `429`):
    /// a bug on our side, or a bad key.
    Rejected(u16, String),
}

impl std::fmt::Display for AiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AiError::Unavailable(m) => write!(f, "unavailable: {m}"),
            AiError::Rejected(s, m) => write!(f, "rejected {s}: {m}"),
        }
    }
}

/// `usage` on a message. `input_tokens` is the uncached remainder only.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub cache_creation_input_tokens: u64,
    #[serde(default)]
    pub cache_read_input_tokens: u64,
}

impl Usage {
    /// Cost in billionths of a dollar on Haiku 5.5's card for prompts up
    /// to 100k tokens ($0.10 in, $0.50 out per million; cache reads 0.1×,
    /// 5-minute cache writes 1.25×), halved for Message Batches.
    pub fn nano_usd(&self, batch: bool) -> u64 {
        let n = self.input_tokens * 100
            + self.output_tokens * 500
            + self.cache_read_input_tokens * 10
            + self.cache_creation_input_tokens * 125;
        if batch { n / 2 } else { n }
    }

    pub fn add(&mut self, other: &Usage) {
        self.input_tokens += other.input_tokens;
        self.output_tokens += other.output_tokens;
        self.cache_creation_input_tokens += other.cache_creation_input_tokens;
        self.cache_read_input_tokens += other.cache_read_input_tokens;
    }
}

/// A Messages API reply.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub content: Vec<Value>,
    #[serde(default)]
    pub stop_reason: Option<String>,
    #[serde(default)]
    pub stop_details: Option<Value>,
    #[serde(default)]
    pub usage: Usage,
}

/// A tool call in a reply.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolUse {
    pub id: String,
    pub name: String,
    pub input: Value,
}

impl Message {
    pub fn stop(&self) -> &str {
        self.stop_reason.as_deref().unwrap_or("")
    }

    /// Every `text` block joined, thinking and tool blocks skipped.
    pub fn text(&self) -> String {
        self.content
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("")
    }

    pub fn tool_uses(&self) -> Vec<ToolUse> {
        self.content
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_use"))
            .filter_map(|b| {
                Some(ToolUse {
                    id: b.get("id")?.as_str()?.to_string(),
                    name: b.get("name")?.as_str()?.to_string(),
                    input: b.get("input").cloned().unwrap_or(Value::Null),
                })
            })
            .collect()
    }
}

/// One request in a batch: `custom_id` 1 to 64 of `[A-Za-z0-9_-]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BatchRequest {
    pub custom_id: String,
    pub params: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Batch {
    pub id: String,
    /// `in_progress`, `canceling` or `ended`.
    pub processing_status: String,
    #[serde(default)]
    pub results_url: Option<String>,
}

impl Batch {
    pub fn ended(&self) -> bool {
        self.processing_status == "ended"
    }
}

/// One line of a batch's results (`.jsonl`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BatchResult {
    pub custom_id: String,
    pub result: BatchOutcome,
}

/// `succeeded` carries the message; `errored`, `canceled` and `expired`
/// aren't billed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum BatchOutcome {
    Succeeded {
        message: Message,
    },
    Errored {
        #[serde(default)]
        error: Value,
    },
    Canceled,
    Expired,
}

pub fn valid_custom_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

#[async_trait]
pub trait Anthropic: Send + Sync {
    async fn messages(&self, body: &Value) -> Result<Message, AiError>;
    /// `input_tokens` for the request as sent (same model, same blocks).
    async fn count_tokens(&self, body: &Value) -> Result<u64, AiError>;
    async fn create_batch(&self, requests: &[BatchRequest]) -> Result<Batch, AiError>;
    async fn batch(&self, id: &str) -> Result<Batch, AiError>;
    async fn batch_results(&self, id: &str) -> Result<Vec<BatchResult>, AiError>;
}

/// The real API (or the fake one on a local port).
pub struct HttpAnthropic {
    http: reqwest::Client,
    base: String,
    key: String,
    /// Retries after the first try, for 429/5xx/529 and network errors.
    pub retries: u32,
    /// The first backoff; it doubles each retry.
    pub backoff: Duration,
}

impl std::fmt::Debug for HttpAnthropic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpAnthropic")
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

/// Longest wait a `retry-after` may ask for before we give up instead.
const MAX_RETRY_AFTER: Duration = Duration::from_secs(20);

pub fn retryable(status: u16) -> bool {
    status == 429 || status == 529 || (500..600).contains(&status)
}

impl HttpAnthropic {
    pub fn new(base: &str, key: &str, timeout: Duration) -> Result<Self, AiError> {
        let http = reqwest::Client::builder()
            .timeout(timeout)
            .build()
            .map_err(|e| AiError::Unavailable(format!("client: {e}")))?;
        Ok(Self {
            http,
            base: base.trim_end_matches('/').to_string(),
            key: key.to_string(),
            retries: 2,
            backoff: Duration::from_millis(500),
        })
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base, path)
    }

    async fn send(
        &self,
        method: reqwest::Method,
        url: &str,
        body: Option<&Value>,
    ) -> Result<String, AiError> {
        let mut wait = self.backoff;
        let mut last = String::new();
        for attempt in 0..=self.retries {
            if attempt > 0 {
                tokio::time::sleep(wait).await;
                wait *= 2;
            }
            let mut req = self
                .http
                .request(method.clone(), url)
                .header("x-api-key", &self.key)
                .header("anthropic-version", API_VERSION);
            if let Some(b) = body {
                req = req.json(b);
            }
            let resp = match req.send().await {
                Ok(r) => r,
                Err(e) => {
                    last = format!("network: {}", e.without_url());
                    continue;
                }
            };
            let status = resp.status().as_u16();
            let retry_after = resp
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse::<u64>().ok())
                .map(Duration::from_secs);
            let text = resp
                .text()
                .await
                .map_err(|e| AiError::Unavailable(format!("read: {}", e.without_url())))?;
            if (200..300).contains(&status) {
                return Ok(text);
            }
            let kind = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| {
                    v.pointer("/error/type")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .unwrap_or_default();
            if !retryable(status) {
                return Err(AiError::Rejected(status, kind));
            }
            last = format!("{status} {kind}");
            if let Some(after) = retry_after {
                if after > MAX_RETRY_AFTER {
                    break;
                }
                wait = wait.max(after);
            }
        }
        Err(AiError::Unavailable(last))
    }
}

fn parse<T: serde::de::DeserializeOwned>(b: &str) -> Result<T, AiError> {
    serde_json::from_str(b).map_err(|e| AiError::Unavailable(format!("bad reply: {e}")))
}

/// Parses a batch's `.jsonl` results; blank lines skipped, a bad line is
/// an error (the whole file is retried later).
pub fn parse_results(jsonl: &str) -> Result<Vec<BatchResult>, AiError> {
    jsonl
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            serde_json::from_str(l).map_err(|e| AiError::Unavailable(format!("bad result: {e}")))
        })
        .collect()
}

#[async_trait]
impl Anthropic for HttpAnthropic {
    async fn messages(&self, body: &Value) -> Result<Message, AiError> {
        let b = self
            .send(reqwest::Method::POST, &self.url("/v1/messages"), Some(body))
            .await?;
        parse(&b)
    }

    async fn count_tokens(&self, body: &Value) -> Result<u64, AiError> {
        let mut body = body.clone();
        if let Some(o) = body.as_object_mut() {
            // count_tokens takes the request without max_tokens.
            o.remove("max_tokens");
        }
        let b = self
            .send(
                reqwest::Method::POST,
                &self.url("/v1/messages/count_tokens"),
                Some(&body),
            )
            .await?;
        let v: Value = parse(&b)?;
        v.get("input_tokens")
            .and_then(Value::as_u64)
            .ok_or_else(|| AiError::Unavailable("no input_tokens".into()))
    }

    async fn create_batch(&self, requests: &[BatchRequest]) -> Result<Batch, AiError> {
        let body = serde_json::json!({ "requests": requests });
        let b = self
            .send(
                reqwest::Method::POST,
                &self.url("/v1/messages/batches"),
                Some(&body),
            )
            .await?;
        parse(&b)
    }

    async fn batch(&self, id: &str) -> Result<Batch, AiError> {
        if !valid_batch_id(id) {
            return Err(AiError::Rejected(400, "bad batch id".into()));
        }
        let b = self
            .send(
                reqwest::Method::GET,
                &self.url(&format!("/v1/messages/batches/{id}")),
                None,
            )
            .await?;
        parse(&b)
    }

    async fn batch_results(&self, id: &str) -> Result<Vec<BatchResult>, AiError> {
        if !valid_batch_id(id) {
            return Err(AiError::Rejected(400, "bad batch id".into()));
        }
        let b = self
            .send(
                reqwest::Method::GET,
                &self.url(&format!("/v1/messages/batches/{id}/results")),
                None,
            )
            .await?;
        parse_results(&b)
    }
}

fn valid_batch_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_blocks_by_type() {
        let m: Message = serde_json::from_value(serde_json::json!({
            "id": "msg_1", "model": MODEL,
            "content": [
                {"type": "thinking", "thinking": "", "signature": "sig"},
                {"type": "text", "text": "Hello"},
                {"type": "tool_use", "id": "toolu_1", "name": "search_events", "input": {"limit": 5}}
            ],
            "stop_reason": "tool_use",
            "usage": {"input_tokens": 10, "output_tokens": 5}
        }))
        .unwrap();
        assert_eq!(m.text(), "Hello");
        assert_eq!(m.tool_uses()[0].name, "search_events");
        assert_eq!(m.stop(), "tool_use");
    }

    #[test]
    fn prices_on_haikus_card() {
        let u = Usage {
            input_tokens: 1_000_000,
            output_tokens: 1_000_000,
            ..Usage::default()
        };
        // $0.10 + $0.50 per million, in billionths of a dollar.
        assert_eq!(u.nano_usd(false), 600_000_000);
        assert_eq!(u.nano_usd(true), 300_000_000);
        let cached = Usage {
            cache_read_input_tokens: 1_000_000,
            cache_creation_input_tokens: 1_000_000,
            ..Usage::default()
        };
        assert_eq!(cached.nano_usd(false), 135_000_000);
    }

    #[test]
    fn parses_batch_results() {
        let jsonl = include_str!("../../../../contracts/fixtures/ai/anthropic/batch_results.jsonl");
        let r = parse_results(jsonl).unwrap();
        assert_eq!(r.len(), 3);
        assert!(matches!(r[0].result, BatchOutcome::Succeeded { .. }));
        assert!(matches!(r[1].result, BatchOutcome::Errored { .. }));
        assert!(matches!(r[2].result, BatchOutcome::Expired));
    }

    #[test]
    fn custom_ids() {
        assert!(valid_custom_id("s-0192abc-20261204-12"));
        assert!(!valid_custom_id(""));
        assert!(!valid_custom_id("a b"));
        assert!(!valid_custom_id(&"a".repeat(65)));
    }

    #[test]
    fn what_is_retried() {
        for s in [429, 500, 502, 503, 504, 529] {
            assert!(retryable(s), "{s}");
        }
        for s in [400, 401, 403, 404, 413] {
            assert!(!retryable(s), "{s}");
        }
    }
}
