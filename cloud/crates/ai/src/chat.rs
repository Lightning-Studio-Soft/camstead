//! Ask (`POST /v1/ai/chat`, ADR 0116 "Ask's scope"): questions about the
//! account's own described events, answered through two tools that read
//! only that history. Per question: at most [`MAX_ROUNDS`] model calls,
//! 500 characters, 6 earlier turns, and the plan's questions a day.
//!
//! Inside one question the assistant's content goes back unmodified with
//! the tool results (thinking blocks included, as Haiku 5.5 requires);
//! earlier questions come back as plain text, so nothing is ever edited.

use std::collections::BTreeMap;

use camstead_domain::ai::{
    ChatAnswer, ChatRequest, ChatRole, EVENT_DAYS, MAX_HISTORY_TURNS, MAX_QUESTION_CHARS,
};
use camstead_platform::error::{ApiError, ErrorCode};
use chrono::{NaiveDateTime, TimeZone};
use serde_json::{Value, json};

use crate::anthropic::{AiError, Usage};
use crate::prompts;
use crate::service::{AiService, local_time, offset, utc_day};
use crate::store::{AiEvent, DayUsage, HomeAi};

/// Model calls per question (tool rounds plus the answer).
pub const MAX_ROUNDS: usize = 4;
const MAX_TURN_CHARS: usize = 2000;
const SEARCH_MAX: usize = 50;
const SCAN_MAX: usize = 2000;

pub const REFUSED: &str = "I can't help with that one. Ask me about what your cameras saw.";
pub const UNFINISHED: &str = "I couldn't finish looking that up. Try a narrower question.";

#[derive(Debug, Default, Clone)]
struct Filter {
    from_ms: i64,
    to_ms: i64,
    camera: Option<String>,
    kind: Option<String>,
    text: Option<String>,
}

fn parse_local(s: Option<&str>, minutes: i32) -> Option<i64> {
    let s = s?.trim();
    let n = NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M")
        .or_else(|_| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M"))
        .ok()?;
    offset(minutes)
        .from_local_datetime(&n)
        .single()
        .map(|t| t.timestamp_millis())
}

fn filter(input: &Value, now_ms: i64, minutes: i32) -> Filter {
    let s = |k: &str| {
        input
            .get(k)
            .and_then(Value::as_str)
            .map(|v| prompts::label(v, 64).to_lowercase())
            .filter(|v| !v.is_empty())
    };
    let oldest = now_ms - EVENT_DAYS * 86_400_000;
    let to = parse_local(input.get("to").and_then(Value::as_str), minutes)
        .unwrap_or(now_ms + 60_000)
        .min(now_ms + 60_000);
    let from = parse_local(input.get("from").and_then(Value::as_str), minutes)
        .unwrap_or(to - 86_400_000)
        .max(oldest);
    Filter {
        from_ms: from,
        to_ms: to,
        camera: s("camera"),
        kind: s("kind"),
        text: s("text"),
    }
}

fn matches(e: &AiEvent, f: &Filter) -> bool {
    f.camera
        .as_ref()
        .is_none_or(|c| e.camera_name.to_lowercase().contains(c))
        && f.kind.as_ref().is_none_or(|k| e.kind.to_lowercase() == *k)
        && f.text.as_ref().is_none_or(|t| {
            e.caption
                .as_ref()
                .is_some_and(|c| c.to_lowercase().contains(t))
                || e.tags.iter().any(|g| g == t)
        })
}

/// Whether a row's `skipped` of `kind` count for `f`: they have no
/// description, so a search for words never finds them.
fn skipped_matches(e: &AiEvent, kind: &str, f: &Filter) -> bool {
    f.text.is_none()
        && f.camera
            .as_ref()
            .is_none_or(|c| e.camera_name.to_lowercase().contains(c))
        && f.kind.as_ref().is_none_or(|k| kind.to_lowercase() == *k)
}

impl AiService {
    /// The account's own rows in the filter's window, newest first.
    async fn scan(&self, homes: &[HomeAi], f: &Filter) -> Result<Vec<AiEvent>, ApiError> {
        let mut all: Vec<AiEvent> = vec![];
        for h in homes {
            all.extend(
                self.store
                    .events(&h.hub_id, f.from_ms, f.to_ms, SCAN_MAX)
                    .await?
                    .into_iter()
                    .filter(|e| e.account == h.account),
            );
        }
        all.sort_by_key(|e| std::cmp::Reverse(e.at_ms));
        Ok(all)
    }

    /// Runs one tool call; the result is JSON text for the model.
    async fn run_tool(
        &self,
        name: &str,
        input: &Value,
        homes: &[HomeAi],
        minutes: i32,
        seen: &mut Vec<String>,
    ) -> Result<String, ApiError> {
        let now = self.clock.now_millis();
        let f = filter(input, now, minutes);
        let rows = self.scan(homes, &f).await?;
        let events: Vec<&AiEvent> = rows.iter().filter(|e| matches(e, &f)).collect();
        // What the hub saw and didn't send (ADR 0123): counted too, at the
        // time of the row that says so.
        let skipped: Vec<(&AiEvent, &str, u32)> = rows
            .iter()
            .flat_map(|e| e.skipped.iter().map(move |(k, n)| (e, k.as_str(), *n)))
            .filter(|(e, kind, _)| skipped_matches(e, kind, &f))
            .collect();
        let uncounted: u32 = skipped.iter().map(|(_, _, n)| n).sum();
        let total = events.len() as u32 + uncounted;
        let out = match name {
            "search_events" => {
                let limit = input
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(20)
                    .clamp(1, SEARCH_MAX as u64) as usize;
                let rows: Vec<Value> = events
                    .iter()
                    .take(limit)
                    .map(|e| {
                        if seen.len() < 20 && !seen.contains(&e.event_id) {
                            seen.push(e.event_id.clone());
                        }
                        json!({
                            "time": local_time(e.at_ms, minutes),
                            "camera": e.camera_name,
                            "kind": e.kind,
                            "description": e.caption,
                        })
                    })
                    .collect();
                let mut not_described: BTreeMap<&str, u32> = BTreeMap::new();
                for (_, kind, n) in &skipped {
                    *not_described.entry(kind).or_default() += n;
                }
                json!({ "total": total, "events": rows, "not_described": not_described })
            }
            "count_events" => {
                let by = input
                    .get("group_by")
                    .and_then(Value::as_str)
                    .unwrap_or("none");
                let mut groups: BTreeMap<String, u32> = BTreeMap::new();
                let described = events.iter().map(|e| (*e, e.kind.as_str(), 1));
                for (e, kind, n) in described.chain(skipped.iter().copied()) {
                    let key = match by {
                        "camera" => e.camera_name.clone(),
                        "kind" => kind.to_string(),
                        "hour" => local_time(e.at_ms, minutes)
                            .get(11..13)
                            .unwrap_or("")
                            .to_string(),
                        _ => "all".into(),
                    };
                    *groups.entry(key).or_default() += n;
                }
                json!({ "total": total, "groups": groups })
            }
            _ => json!({ "error": "unknown tool" }),
        };
        Ok(out.to_string())
    }

    /// `POST /v1/ai/chat`.
    pub async fn ask(&self, account: &str, req: &ChatRequest) -> Result<ChatAnswer, ApiError> {
        let question = req.question.trim();
        if question.is_empty() || question.chars().count() > MAX_QUESTION_CHARS {
            return Err(ApiError::bad_request("Ask in 500 characters or fewer"));
        }
        if req.history.len() > MAX_HISTORY_TURNS
            || req
                .history
                .iter()
                .any(|t| t.text.chars().count() > MAX_TURN_CHARS)
        {
            return Err(ApiError::bad_request("Too much history"));
        }
        // Earlier turns alternate, starting with the user.
        for (i, t) in req.history.iter().enumerate() {
            let want = if i % 2 == 0 {
                ChatRole::User
            } else {
                ChatRole::Assistant
            };
            if t.role != want {
                return Err(ApiError::bad_request("History must alternate"));
            }
        }
        let Some(limits) = self.access.limits(account).await? else {
            return Err(ApiError::new(ErrorCode::PlanRequired));
        };
        let api = self.anthropic()?.clone();
        let mut homes = self.owned_homes(account).await?;
        if let Some(hub) = &req.hub_id {
            self.require_owner(account, hub).await?;
            homes.retain(|h| &h.hub_id == hub);
        }
        let left = self.take_question(account, &limits).await?;
        let minutes = homes.first().map(|h| h.utc_offset_minutes).unwrap_or(0);
        let now = self.clock.now();

        let mut cameras: Vec<String> = vec![];
        let week = self
            .scan(
                &homes,
                &Filter {
                    from_ms: now.timestamp_millis() - 7 * 86_400_000,
                    to_ms: now.timestamp_millis() + 60_000,
                    ..Filter::default()
                },
            )
            .await?;
        for e in &week {
            if !cameras.contains(&e.camera_name) && cameras.len() < 32 {
                cameras.push(e.camera_name.clone());
            }
        }
        let context = format!(
            "Home local time now: {} (UTC{:+03}:{:02}). Cameras seen this week: {}.",
            local_time(now.timestamp_millis(), minutes),
            minutes / 60,
            (minutes % 60).abs(),
            if cameras.is_empty() {
                "none".to_string()
            } else {
                cameras.join(", ")
            }
        );

        let mut messages: Vec<Value> = req
            .history
            .iter()
            .map(|t| {
                json!({
                    "role": if t.role == ChatRole::User { "user" } else { "assistant" },
                    "content": prompts::label(&t.text, MAX_TURN_CHARS),
                })
            })
            .collect();
        messages.push(json!({
            "role": "user",
            "content": [
                { "type": "text", "text": context },
                { "type": "text", "text": question },
            ]
        }));

        let mut usage = Usage::default();
        let mut seen = vec![];
        let mut answer = None;
        for _ in 0..MAX_ROUNDS {
            let m = match api.messages(&prompts::chat_request(&messages)).await {
                Ok(m) => m,
                Err(e) => {
                    self.meter_chat(account, &usage).await?;
                    tracing::warn!(error = %e, "ask unavailable");
                    return Err(match e {
                        AiError::Unavailable(_) => ApiError::new(ErrorCode::AiUnavailable),
                        AiError::Rejected(..) => ApiError::provider("ask rejected"),
                    });
                }
            };
            usage.add(&m.usage);
            match m.stop() {
                "refusal" => {
                    answer = Some(REFUSED.to_string());
                    break;
                }
                "tool_use" => {
                    let calls = m.tool_uses();
                    messages.push(json!({ "role": "assistant", "content": m.content }));
                    let mut results = vec![];
                    for c in calls {
                        let out = self
                            .run_tool(&c.name, &c.input, &homes, minutes, &mut seen)
                            .await?;
                        results.push(json!({
                            "type": "tool_result",
                            "tool_use_id": c.id,
                            "content": out,
                        }));
                    }
                    messages.push(json!({ "role": "user", "content": results }));
                }
                _ => {
                    let text = m.text().trim().to_string();
                    answer = Some(if text.is_empty() {
                        UNFINISHED.to_string()
                    } else {
                        text
                    });
                    break;
                }
            }
        }
        self.meter_chat(account, &usage).await?;
        Ok(ChatAnswer {
            answer: answer.unwrap_or_else(|| UNFINISHED.to_string()),
            event_ids: seen,
            questions_left: left,
        })
    }

    async fn meter_chat(&self, account: &str, usage: &Usage) -> Result<(), ApiError> {
        let mut d = DayUsage::default();
        d.tokens(usage, false);
        self.store
            .add_usage(account, &utc_day(self.clock.now()), &d)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_default_to_a_day_and_stop_at_30_days() {
        let now = 1_800_000_000_000;
        let f = filter(&json!({}), now, 0);
        assert_eq!(f.to_ms, now + 60_000);
        assert_eq!(f.from_ms, now + 60_000 - 86_400_000);
        let f = filter(&json!({ "from": "2000-01-01T00:00" }), now, 0);
        assert_eq!(f.from_ms, now - 30 * 86_400_000);
    }

    #[test]
    fn local_times_parse_with_the_offset() {
        let utc = parse_local(Some("2026-12-04T10:00"), 0).unwrap();
        let plus1 = parse_local(Some("2026-12-04T10:00"), 60).unwrap();
        assert_eq!(utc - plus1, 3_600_000);
        assert!(parse_local(Some("yesterday"), 0).is_none());
    }
}
