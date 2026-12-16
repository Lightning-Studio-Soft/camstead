//! The hub's view of its owner's plan (`contracts/homes.md` §9, ADR 0118):
//! whether the cloud AI features are on. `GET /v1/homes/plan` when the hub
//! starts, every [`REFRESH_EVERY`] and after each link refresh; the last
//! answer counts for [`KEEP_FOR`], then the owner counts as free.
//!
//! [`changed`] is the one place for "the owner's plan may have changed": the
//! app says so (`POST /v1/cloud-recording/refresh`), the hub was just linked,
//! the cloud says so on the rendezvous (`{"type":"plan"}`, `crate::remote`),
//! a plan asked for after each rendezvous (re)connection ([`recheck`]) or the
//! cloud's answer to an alert shows it ([`Homes::plan_moved`]). Everything
//! the hub keeps from the plan is asked again then.
//!
//! [`Homes::plan_moved`]: crate::account::Homes::plan_moved
//!
//! Only the cloud features read it: everything the hub does on its own,
//! the free local AI included, works without it (rule 1).

use std::sync::RwLock;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::Value;
use tracing::{info, warn};

use crate::state::AppState;

pub const REFRESH_EVERY: Duration = Duration::from_secs(6 * 3600);
/// How long an answer counts when the cloud can't be reached.
pub const KEEP_FOR: chrono::Duration = chrono::Duration::hours(24);

/// The paid bundle's terms (`cloud` in the answer).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudBundle {
    /// `unlimited30`, `unlimited180` or `ai`.
    pub tier: String,
    pub retention_days: u32,
    pub main_retention_days: u32,
    pub cap_bytes: u64,
}

/// `HubPlan`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnerPlan {
    pub plan: String,
    pub state: String,
    pub ai: bool,
    pub ai_events_per_day: u32,
    pub cloud: Option<CloudBundle>,
}

/// What an answer means for the view.
#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    Plan(OwnerPlan),
    /// `409 not_linked`: free.
    NotLinked,
    /// Anything else: keep the last answer.
    Unknown,
}

pub fn read_answer(status: u16, body: &Value) -> Answer {
    match status {
        200 => serde_json::from_value(body.clone()).map_or(Answer::Unknown, Answer::Plan),
        409 if body["error"]["code"] == "not_linked" => Answer::NotLinked,
        _ => Answer::Unknown,
    }
}

/// The last answer and when it came.
#[derive(Default)]
pub struct PlanView(RwLock<Option<(DateTime<Utc>, OwnerPlan)>>);

impl PlanView {
    pub fn apply(&self, answer: Answer, now: DateTime<Utc>) {
        let Ok(mut last) = self.0.write() else { return };
        match answer {
            Answer::Plan(p) => *last = Some((now, p)),
            Answer::NotLinked => *last = None,
            Answer::Unknown => {}
        }
    }

    /// The owner's plan at `now`; `None` (free) when unknown or stale.
    pub fn current(&self, now: DateTime<Utc>) -> Option<OwnerPlan> {
        let last = self.0.read().ok()?;
        last.as_ref().filter(|(at, _)| now - *at <= KEEP_FOR).map(|(_, p)| p.clone())
    }

    /// Whether the cloud AI features are on at `now`.
    pub fn ai(&self, now: DateTime<Utc>) -> bool {
        self.current(now).is_some_and(|p| p.ai)
    }

    /// The cloud AI's daily event budget at `now` (0 without it).
    pub fn ai_events_per_day(&self, now: DateTime<Utc>) -> u32 {
        self.current(now).filter(|p| p.ai).map_or(0, |p| p.ai_events_per_day)
    }
}

/// Asks the cloud for the owner's plan (a linked hub only).
pub async fn refresh(s: &AppState) {
    let now = s.clock.now();
    if s.homes.link().is_none() {
        s.homes.plan.apply(Answer::NotLinked, now);
        return;
    }
    match s.homes.call(reqwest::Method::GET, "/v1/homes/plan", None).await {
        Ok((status, body)) => {
            let answer = read_answer(status, &body);
            if answer == Answer::Unknown {
                warn!(status, "plan refresh: Camstead cloud answered");
            }
            s.homes.plan.apply(answer, now);
        }
        Err(e) => info!("plan refresh: {e}"),
    }
}

/// The rendezvous (re)connected: a plan notice sent while the hub was away
/// was lost, so the plan is asked for once (one request); everything that
/// follows it is asked again only when it isn't the one the hub had.
pub async fn recheck(s: &AppState) {
    if s.homes.link().is_none() {
        return;
    }
    let before = s.homes.plan.current(s.clock.now());
    refresh(s).await;
    if s.homes.plan.current(s.clock.now()) != before {
        s.homes.plan_moved.notify_one();
    }
}

/// The owner's plan may have changed: what the hub keeps from it, apart
/// from cloud recording (which its callers ask for first), is asked again
/// now instead of at its next turn.
pub async fn changed(s: &AppState) {
    // Cloud AI's last answer and the relay's last status, both kept a while.
    s.cloud_ai.ask_again();
    s.relay.ask_again();
    refresh(s).await;
    // A backup refused for lack of a plan waits a day otherwise.
    crate::backup::retry_refused(s).await;
}

/// Refreshes the plan when the hub starts and every [`REFRESH_EVERY`];
/// everything that follows it when [`crate::account::Homes::plan_moved`]
/// says so.
pub fn spawn(state: AppState) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(REFRESH_EVERY);
        loop {
            tokio::select! {
                _ = tick.tick() => refresh(&state).await,
                () = state.homes.plan_moved.notified() => {
                    info!("the owner's plan may have changed; asking the cloud");
                    state.cloud_recording.poke();
                    changed(&state).await;
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Value {
        let raw = std::fs::read_to_string(format!("{}/../../../contracts/fixtures/plans/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        serde_json::from_str(&raw).unwrap()
    }

    fn at(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    #[test]
    fn cloud_ai_turns_on_and_ages_out() {
        let view = PlanView::default();
        let t0 = at("2026-12-04T12:00:00Z");
        assert!(!view.ai(t0), "free until the cloud says otherwise");
        let ai = read_answer(200, &fixture("hub_plan_ai.json"));
        let Answer::Plan(p) = &ai else { panic!("{ai:?}") };
        assert_eq!(p.cloud.as_ref().map(|c| (c.tier.as_str(), c.retention_days)), Some(("ai", 180)));
        view.apply(ai, t0);
        assert!(view.ai(t0));
        assert_eq!(view.ai_events_per_day(t0), 500);
        // The cloud can't be reached: the last answer holds for 24 hours.
        view.apply(read_answer(503, &Value::Null), t0 + chrono::Duration::hours(6));
        assert!(view.ai(t0 + chrono::Duration::hours(24)));
        assert!(!view.ai(t0 + chrono::Duration::hours(25)), "stale: free");
    }

    #[test]
    fn free_and_unlinked_have_no_cloud_ai() {
        let view = PlanView::default();
        let t0 = at("2026-12-04T12:00:00Z");
        view.apply(read_answer(200, &fixture("hub_plan_ai.json")), t0);
        view.apply(read_answer(200, &fixture("hub_plan_free.json")), t0);
        assert!(!view.ai(t0));
        assert_eq!(view.current(t0).map(|p| p.plan), Some("free".to_string()));
        view.apply(read_answer(200, &fixture("hub_plan_ai.json")), t0);
        let unlinked = serde_json::json!({ "error": { "code": "not_linked", "message": "x" } });
        view.apply(read_answer(409, &unlinked), t0);
        assert!(view.current(t0).is_none());
    }
}
