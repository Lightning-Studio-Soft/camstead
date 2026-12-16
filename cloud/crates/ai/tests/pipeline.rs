//! Cloud AI end to end in process: the description pipeline, caps and
//! failures, Ask's tool loop, and the summary batch, against the fake API
//! (`FakeAnthropic`, recorded-shape fixtures). Never calls the real API.

use std::collections::BTreeMap;
use std::sync::Arc;

use base64::Engine;
use camstead_cloud_ai::anthropic::AiError;
use camstead_cloud_ai::store::DayUsage;
use camstead_cloud_ai::{AiService, AiStore, FakeAnthropic, FixedAi, MemoryAiStore, SummaryJob};
use camstead_domain::ai::{
    AiHomeUpdate, AiLimits, CaptionSource, ChatRequest, ChatRole, ChatTurn, DescribeRequest,
    DescribeStatus, SummaryState,
};
use camstead_plans::MemoryHubOwners;
use camstead_platform::clock::FakeClock;
use chrono::{Duration, TimeZone, Utc};
use serde_json::Value;

const HUB: &str = "0192f3a4-5b6c-7d8e-9f00-112233445566";
const OWNER: &str = "acct-owner";

fn jpeg() -> String {
    // SOI, a baseline SOF0 of 640×360, EOI.
    let mut b = vec![
        0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x01, 0x68, 0x02, 0x80,
    ];
    b.extend_from_slice(&[0x01, 0x01, 0x11, 0x00, 0xFF, 0xD9]);
    base64::engine::general_purpose::STANDARD.encode(b)
}

struct World {
    svc: Arc<AiService>,
    store: Arc<MemoryAiStore>,
    api: Arc<FakeAnthropic>,
    access: Arc<FixedAi>,
    owners: Arc<MemoryHubOwners>,
    clock: Arc<FakeClock>,
}

fn world() -> World {
    let store = Arc::new(MemoryAiStore::default());
    let api = Arc::new(FakeAnthropic::default());
    let access = Arc::new(FixedAi::default());
    let owners = Arc::new(MemoryHubOwners::default());
    owners.link(HUB, OWNER);
    access.grant(OWNER);
    let clock = Arc::new(FakeClock::new(
        Utc.with_ymd_and_hms(2026, 12, 4, 14, 0, 0).unwrap(),
    ));
    let svc = Arc::new(AiService {
        store: store.clone(),
        owners: owners.clone(),
        access: access.clone(),
        anthropic: Some(api.clone()),
        clock: clock.clone(),
    });
    World {
        svc,
        store,
        api,
        access,
        owners,
        clock,
    }
}

fn event(id: &str, camera: &str, kind: &str, w: &World) -> DescribeRequest {
    DescribeRequest {
        event_id: id.into(),
        camera_id: "cam-1".into(),
        camera_name: camera.into(),
        kind: kind.into(),
        at: w.clock_now(),
        also: vec![],
        skipped: BTreeMap::new(),
        frames: vec![jpeg()],
    }
}

impl World {
    fn clock_now(&self) -> chrono::DateTime<Utc> {
        use camstead_platform::clock::Clock;
        self.clock.now()
    }

    async fn turn_on(&self) {
        self.svc
            .set_home(
                OWNER,
                HUB,
                &AiHomeUpdate {
                    enabled: true,
                    utc_offset_minutes: Some(60),
                },
            )
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn off_by_default_and_nothing_sent() {
    let w = world();
    assert!(!w.svc.hub_state(HUB).await.unwrap().enabled);
    let r = w
        .svc
        .describe(HUB, &event("e1", "Porch", "person", &w))
        .await
        .unwrap();
    assert_eq!(r.status, DescribeStatus::Off);
    assert!(
        w.api.calls().is_empty(),
        "no frame may leave when AI is off"
    );
    assert!(
        w.store
            .events(HUB, 0, i64::MAX, 10)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn describes_and_keeps_only_the_caption() {
    let w = world();
    w.turn_on().await;
    assert!(w.svc.hub_state(HUB).await.unwrap().enabled);
    let r = w
        .svc
        .describe(HUB, &event("e1", "Porch", "person", &w))
        .await
        .unwrap();
    assert_eq!(r.status, DescribeStatus::Described);
    let c = r.caption.unwrap();
    assert_eq!(c.source, CaptionSource::Cloud);
    assert_eq!(c.text, "A person moves in front of the Porch camera.");
    assert_eq!(c.tags, vec!["person"]);

    // The request: Haiku 5.5, low effort, structured output, cached system.
    let call = &w.api.calls()[0];
    assert_eq!(call["model"], "claude-haiku-5-5");
    assert_eq!(call["output_config"]["effort"], "low");
    assert_eq!(call["output_config"]["format"]["type"], "json_schema");
    assert_eq!(call["system"][0]["cache_control"]["type"], "ephemeral");
    assert!(
        call["messages"][0]["content"][1]["text"]
            .as_str()
            .unwrap()
            .contains("15:00")
    );

    // Kept: metadata and the caption, no frame.
    let kept = w.store.events(HUB, 0, i64::MAX, 10).await.unwrap();
    assert_eq!(kept.len(), 1);
    let json = serde_json::to_string(&kept[0]).unwrap();
    assert!(!json.contains(&jpeg()));
    assert_eq!(
        w.store.usage(OWNER, "2026-12-04").await.unwrap().described,
        1
    );
    assert!(w.store.usage(OWNER, "2026-12-04").await.unwrap().nano_usd > 0);
}

#[tokio::test]
async fn refusals_and_outages_leave_the_alert_alone() {
    let w = world();
    w.turn_on().await;
    let r = w
        .svc
        .describe(HUB, &event("e1", "Refuse cam", "person", &w))
        .await
        .unwrap();
    assert_eq!(r.status, DescribeStatus::Refused);
    assert!(r.caption.is_none());

    w.api
        .push(Err(AiError::Unavailable("529 overloaded_error".into())));
    let r = w
        .svc
        .describe(HUB, &event("e2", "Porch", "person", &w))
        .await
        .unwrap();
    assert_eq!(r.status, DescribeStatus::Unavailable);

    // A reply cut short (max_tokens) is no caption either.
    let mut cut: Value = serde_json::from_str(include_str!(
        "../../../../contracts/fixtures/ai/anthropic/describe_response.json"
    ))
    .unwrap();
    cut["stop_reason"] = "max_tokens".into();
    w.api.push(Ok(cut));
    let r = w
        .svc
        .describe(HUB, &event("e3", "Porch", "person", &w))
        .await
        .unwrap();
    assert_eq!(r.status, DescribeStatus::Unavailable);

    // The refusal and the cut reply were billed; the outage wasn't.
    assert_eq!(
        w.store.usage(OWNER, "2026-12-04").await.unwrap().described,
        2
    );
}

#[tokio::test]
async fn no_plan_no_key_and_the_daily_cap() {
    let w = world();
    w.turn_on().await;
    w.access.revoke(OWNER);
    let r = w
        .svc
        .describe(HUB, &event("e1", "Porch", "person", &w))
        .await
        .unwrap();
    assert_eq!(r.status, DescribeStatus::NotEntitled);
    assert!(!w.svc.hub_state(HUB).await.unwrap().enabled);
    w.access.grant(OWNER);

    w.store
        .add_usage(
            OWNER,
            "2026-12-04",
            &DayUsage {
                described: AiLimits::CLOUD_AI.descriptions,
                ..DayUsage::default()
            },
        )
        .await
        .unwrap();
    let r = w
        .svc
        .describe(HUB, &event("e2", "Porch", "person", &w))
        .await
        .unwrap();
    assert_eq!(r.status, DescribeStatus::Capped);
    assert!(w.api.calls().is_empty());
    // The next UTC day starts over.
    w.clock.advance(Duration::hours(11));
    let r = w
        .svc
        .describe(HUB, &event("e3", "Porch", "person", &w))
        .await
        .unwrap();
    assert_eq!(r.status, DescribeStatus::Described);
    // The spend ceiling caps too, whatever the count (ADR 0116).
    w.store
        .add_usage(
            OWNER,
            "2026-12-05",
            &DayUsage {
                nano_usd: AiLimits::CLOUD_AI.spend_nano_usd,
                ..DayUsage::default()
            },
        )
        .await
        .unwrap();
    let calls = w.api.calls().len();
    let r = w
        .svc
        .describe(HUB, &event("e5", "Porch", "person", &w))
        .await
        .unwrap();
    assert_eq!(r.status, DescribeStatus::Capped);
    assert_eq!(w.api.calls().len(), calls);
    let q = ChatRequest {
        hub_id: None,
        question: "who came?".into(),
        history: vec![],
    };
    assert_eq!(
        w.svc.ask(OWNER, &q).await.unwrap_err().status().as_u16(),
        429
    );

    let keyless = AiService {
        store: w.store.clone(),
        owners: w.svc.owners.clone(),
        access: w.access.clone(),
        anthropic: None,
        clock: w.clock.clone(),
    };
    assert!(!keyless.hub_state(HUB).await.unwrap().enabled);
    let r = keyless
        .describe(HUB, &event("e4", "Porch", "person", &w))
        .await
        .unwrap();
    assert_eq!(r.status, DescribeStatus::Unavailable);
}

#[tokio::test]
async fn only_the_owner_switches_and_on_needs_the_plan() {
    let w = world();
    let on = AiHomeUpdate {
        enabled: true,
        utc_offset_minutes: None,
    };
    assert!(w.svc.set_home("someone-else", HUB, &on).await.is_err());
    w.access.revoke(OWNER);
    let e = w.svc.set_home(OWNER, HUB, &on).await.unwrap_err();
    assert_eq!(e.status().as_u16(), 403);
    let off = AiHomeUpdate {
        enabled: false,
        utc_offset_minutes: None,
    };
    assert!(!w.svc.set_home(OWNER, HUB, &off).await.unwrap().enabled);
}

#[tokio::test]
async fn captions_list_for_the_owner() {
    let w = world();
    w.turn_on().await;
    w.svc
        .describe(HUB, &event("e1", "Porch", "person", &w))
        .await
        .unwrap();
    let list = w.svc.captions(OWNER, HUB, None).await.unwrap();
    assert_eq!(list.captions.len(), 1);
    assert_eq!(list.captions[0].event_id, "e1");
    assert!(w.svc.captions("someone-else", HUB, None).await.is_err());
}

#[tokio::test]
async fn ask_runs_the_tool_loop_and_echoes_thinking() {
    let w = world();
    w.turn_on().await;
    for (i, kind) in ["person", "vehicle", "pet"].iter().enumerate() {
        w.svc
            .describe(HUB, &event(&format!("e{i}"), "Garden", kind, &w))
            .await
            .unwrap();
    }
    let req = ChatRequest {
        hub_id: Some(HUB.into()),
        question: "What happened today?".into(),
        history: vec![
            ChatTurn {
                role: ChatRole::User,
                text: "Hi".into(),
            },
            ChatTurn {
                role: ChatRole::Assistant,
                text: "Hello.".into(),
            },
        ],
    };
    let a = w.svc.ask(OWNER, &req).await.unwrap();
    assert_eq!(a.answer, "I found 3 matching events.");
    assert_eq!(a.event_ids.len(), 3);
    assert_eq!(a.questions_left, AiLimits::CLOUD_AI.questions - 1);
    let calls = w.api.calls();
    let last = calls.last().unwrap();
    assert_eq!(last["tool_choice"]["type"], "auto");
    assert_eq!(last["output_config"]["effort"], "low");
    // The second call carried the assistant turn back with its thinking.
    let msgs = last["messages"].as_array().unwrap();
    assert!(msgs.iter().any(|m| {
        m["role"] == "assistant"
            && m["content"]
                .as_array()
                .is_some_and(|c| c.iter().any(|b| b["type"] == "thinking"))
    }));
    assert_eq!(msgs.last().unwrap()["content"][0]["type"], "tool_result");
}

#[tokio::test]
async fn ask_limits() {
    let w = world();
    w.turn_on().await;
    let long = ChatRequest {
        hub_id: None,
        question: "x".repeat(501),
        history: vec![],
    };
    assert_eq!(
        w.svc.ask(OWNER, &long).await.unwrap_err().status().as_u16(),
        400
    );
    let bad_history = ChatRequest {
        hub_id: None,
        question: "ok?".into(),
        history: vec![ChatTurn {
            role: ChatRole::Assistant,
            text: "hi".into(),
        }],
    };
    assert_eq!(
        w.svc
            .ask(OWNER, &bad_history)
            .await
            .unwrap_err()
            .status()
            .as_u16(),
        400
    );
    w.store
        .add_usage(
            OWNER,
            "2026-12-04",
            &DayUsage {
                questions: AiLimits::CLOUD_AI.questions,
                ..DayUsage::default()
            },
        )
        .await
        .unwrap();
    let q = ChatRequest {
        hub_id: None,
        question: "ok?".into(),
        history: vec![],
    };
    let e = w.svc.ask(OWNER, &q).await.unwrap_err();
    assert_eq!(e.status().as_u16(), 429);
    w.access.revoke(OWNER);
    assert_eq!(
        w.svc.ask(OWNER, &q).await.unwrap_err().status().as_u16(),
        403
    );
}

#[tokio::test]
async fn ask_refusal_is_a_plain_answer() {
    let w = world();
    w.turn_on().await;
    w.api.push(Ok(serde_json::from_str(include_str!(
        "../../../../contracts/fixtures/ai/anthropic/describe_refusal.json"
    ))
    .unwrap()));
    let q = ChatRequest {
        hub_id: None,
        question: "Who is this person?".into(),
        history: vec![],
    };
    let a = w.svc.ask(OWNER, &q).await.unwrap();
    assert_eq!(a.answer, camstead_cloud_ai::chat::REFUSED);
}

#[tokio::test]
async fn summaries_go_through_a_batch() {
    let w = world();
    w.turn_on().await;
    // 14:00 UTC is 15:00 at +01:00: after local noon, so today is due.
    w.svc
        .describe(HUB, &event("e1", "Porch", "person", &w))
        .await
        .unwrap();
    w.api.hold_batches();
    let job = SummaryJob(w.svc.clone());
    let r = job.run().await.unwrap();
    assert_eq!(r.started, 1);
    let s = w.svc.summary(OWNER, HUB, None).await.unwrap();
    assert_eq!(s.state, SummaryState::Pending);
    // Not again while it's open.
    assert_eq!(job.run().await.unwrap().started, 0);
    w.api.end_batches();
    let r = job.run().await.unwrap();
    assert_eq!(r.collected, 1);
    let s = w.svc.summary(OWNER, HUB, None).await.unwrap();
    assert_eq!(s.state, SummaryState::Ready);
    assert_eq!(
        s.text.as_deref(),
        Some("A day with 1 events; nothing unusual.")
    );
    assert_eq!(s.day, "2026-12-04");
    // Within 3 hours, no new summary.
    w.clock.advance(Duration::hours(1));
    w.svc
        .describe(HUB, &event("e2", "Porch", "person", &w))
        .await
        .unwrap();
    assert_eq!(job.run().await.unwrap().started, 0);
    w.clock.advance(Duration::hours(3));
    assert_eq!(job.run().await.unwrap().started, 1);
    let u = w.store.usage(OWNER, "2026-12-04").await.unwrap();
    assert!(u.summaries >= 1);
}

#[tokio::test]
async fn purge_forgets_the_account() {
    let w = world();
    w.turn_on().await;
    w.svc
        .describe(HUB, &event("e1", "Porch", "person", &w))
        .await
        .unwrap();
    w.store.purge_account(OWNER).await.unwrap();
    assert!(w.store.home(HUB).await.unwrap().is_none());
    assert!(
        w.store
            .events(HUB, 0, i64::MAX, 10)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        w.store.usage(OWNER, "2026-12-04").await.unwrap(),
        DayUsage::default()
    );
}

#[tokio::test]
async fn summaries_stay_with_the_account_they_were_written_for() {
    let w = world();
    w.turn_on().await;
    w.svc
        .describe(HUB, &event("e1", "Porch", "person", &w))
        .await
        .unwrap();
    let job = SummaryJob(w.svc.clone());
    assert_eq!(job.run().await.unwrap().started, 1);
    assert_eq!(job.run().await.unwrap().collected, 1);
    let day = Some("2026-12-04");
    assert_eq!(
        w.svc.summary(OWNER, HUB, day).await.unwrap().state,
        SummaryState::Ready
    );

    // The hub changes hands: its next owner never reads the summary
    // written for the previous one.
    const NEXT: &str = "acct-next";
    w.owners.link(HUB, NEXT);
    w.access.grant(NEXT);
    let s = w.svc.summary(NEXT, HUB, day).await.unwrap();
    assert_eq!(s.state, SummaryState::None);
    assert!(s.text.is_none());

    // Nor do the previous owner's events go into the next owner's summary.
    w.svc
        .set_home(
            NEXT,
            HUB,
            &AiHomeUpdate {
                enabled: true,
                utc_offset_minutes: Some(60),
            },
        )
        .await
        .unwrap();
    w.clock.advance(Duration::hours(4));
    w.svc
        .describe(HUB, &event("e2", "Porch", "vehicle", &w))
        .await
        .unwrap();
    assert_eq!(job.run().await.unwrap().started, 1);
    assert_eq!(job.run().await.unwrap().collected, 1);
    let s = w.svc.summary(NEXT, HUB, day).await.unwrap();
    assert_eq!(s.state, SummaryState::Ready);
    assert_eq!(s.events, 1, "only the next owner's own event");

    // A summary stored before summaries named their account is nobody's.
    let mut old = w.store.summary(HUB, "2026-12-04").await.unwrap().unwrap();
    old.account = String::new();
    w.store.put_summary(&old).await.unwrap();
    assert_eq!(
        w.svc.summary(NEXT, HUB, day).await.unwrap().state,
        SummaryState::None
    );
}

/// The fake API, yielding before each answer as a real call would, so
/// parallel describes interleave.
struct Slow(Arc<FakeAnthropic>);

#[async_trait::async_trait]
impl camstead_cloud_ai::Anthropic for Slow {
    async fn messages(
        &self,
        body: &Value,
    ) -> Result<camstead_cloud_ai::anthropic::Message, AiError> {
        tokio::task::yield_now().await;
        self.0.messages(body).await
    }
    async fn count_tokens(&self, body: &Value) -> Result<u64, AiError> {
        self.0.count_tokens(body).await
    }
    async fn create_batch(
        &self,
        requests: &[camstead_cloud_ai::anthropic::BatchRequest],
    ) -> Result<camstead_cloud_ai::anthropic::Batch, AiError> {
        self.0.create_batch(requests).await
    }
    async fn batch(&self, id: &str) -> Result<camstead_cloud_ai::anthropic::Batch, AiError> {
        self.0.batch(id).await
    }
    async fn batch_results(
        &self,
        id: &str,
    ) -> Result<Vec<camstead_cloud_ai::anthropic::BatchResult>, AiError> {
        self.0.batch_results(id).await
    }
}

#[tokio::test]
async fn parallel_events_never_pass_the_daily_cap() {
    let w = world();
    w.turn_on().await;
    let svc = AiService {
        store: w.store.clone(),
        owners: w.svc.owners.clone(),
        access: w.access.clone(),
        anthropic: Some(Arc::new(Slow(w.api.clone()))),
        clock: w.clock.clone(),
    };
    // One description left today.
    w.store
        .add_usage(
            OWNER,
            "2026-12-04",
            &DayUsage {
                described: AiLimits::CLOUD_AI.descriptions - 1,
                ..DayUsage::default()
            },
        )
        .await
        .unwrap();
    let (a, b, c, d) = (
        event("p1", "Porch", "person", &w),
        event("p2", "Porch", "person", &w),
        event("p3", "Porch", "person", &w),
        event("p4", "Porch", "person", &w),
    );
    let all = tokio::join!(
        svc.describe(HUB, &a),
        svc.describe(HUB, &b),
        svc.describe(HUB, &c),
        svc.describe(HUB, &d),
    );
    let statuses = [all.0, all.1, all.2, all.3].map(|r| r.unwrap().status);
    let described = statuses
        .iter()
        .filter(|s| **s == DescribeStatus::Described)
        .count();
    assert_eq!(described, 1, "{statuses:?}");
    assert_eq!(w.api.calls().len(), 1, "one model call past the cap's edge");
    assert_eq!(
        w.store.usage(OWNER, "2026-12-04").await.unwrap().described,
        AiLimits::CLOUD_AI.descriptions
    );

    // A failed call gives its place back.
    w.clock.advance(Duration::days(1));
    w.api
        .push(Err(AiError::Unavailable("529 overloaded_error".into())));
    let r = svc
        .describe(HUB, &event("p5", "Porch", "person", &w))
        .await
        .unwrap();
    assert_eq!(r.status, DescribeStatus::Unavailable);
    assert_eq!(
        w.store.usage(OWNER, "2026-12-05").await.unwrap().described,
        0
    );
}

/// ADR 0123 §4: cars and motion may use 60 % of the day, decided from the
/// kind, so a hub from before the scene rule leaves room for people too.
#[tokio::test]
async fn busy_kinds_leave_part_of_the_day() {
    let w = world();
    w.turn_on().await;
    let limits = AiLimits {
        descriptions: 5,
        ..AiLimits::CLOUD_AI
    };
    w.access.grant_limits(OWNER, limits);
    let mut got = vec![];
    for (i, kind) in [
        "motion", "vehicle", "sound", "motion", "person", "vehicle", "visitor", "pet",
    ]
    .iter()
    .enumerate()
    {
        let r = w
            .svc
            .describe(HUB, &event(&format!("e{i}"), "Porch", kind, &w))
            .await
            .unwrap();
        got.push(r.status == DescribeStatus::Described);
    }
    assert_eq!(
        got,
        [true, true, true, false, true, false, true, false],
        "three busy ones, then people and rings up to the day's five"
    );
    let u = w.svc.status(OWNER).await.unwrap().usage;
    assert_eq!((u.described, u.described_cap), (5, 5));
    assert_eq!((u.busy_described, u.busy_cap), (3, 3));
    assert!(u.limit_reached);
    assert_eq!(u.resets_at.to_rfc3339(), "2026-12-05T00:00:00+00:00");
}

#[tokio::test]
async fn busy_kinds_leave_part_of_the_spend() {
    let w = world();
    w.turn_on().await;
    let spent = AiLimits::CLOUD_AI.busy_spend();
    w.store
        .add_usage(
            OWNER,
            "2026-12-04",
            &DayUsage {
                nano_usd: spent,
                busy_nano_usd: spent,
                ..DayUsage::default()
            },
        )
        .await
        .unwrap();
    let describe = async |id: &str, kind: &str| {
        let r = w.svc.describe(HUB, &event(id, "Porch", kind, &w)).await;
        r.unwrap().status
    };
    assert_eq!(describe("e1", "motion").await, DescribeStatus::Capped);
    assert_eq!(describe("e2", "person").await, DescribeStatus::Described);
    let u = w.store.usage(OWNER, "2026-12-04").await.unwrap();
    assert!(u.nano_usd > u.busy_nano_usd, "a person isn't busy spend");
    assert_eq!(u.busy_nano_usd, spent);
    // A busy one that is described counts in both; one that fails in none.
    w.clock.advance(Duration::days(1));
    assert_eq!(describe("e3", "vehicle").await, DescribeStatus::Described);
    w.api.push(Err(AiError::Unavailable("529".into())));
    assert_eq!(describe("e4", "vehicle").await, DescribeStatus::Unavailable);
    let u = w.store.usage(OWNER, "2026-12-05").await.unwrap();
    assert_eq!((u.described, u.busy_described), (1, 1));
    assert!(u.nano_usd > 0 && u.nano_usd == u.busy_nano_usd);
}

/// The limits are the plan's, and a change counts the same day (ADR 0123 §5).
#[tokio::test]
async fn the_higher_plan_raises_the_day() {
    let w = world();
    w.turn_on().await;
    let full = AiLimits::CLOUD_AI;
    w.store
        .add_usage(
            OWNER,
            "2026-12-04",
            &DayUsage {
                described: full.descriptions,
                questions: full.questions,
                nano_usd: full.spend_nano_usd,
                ..DayUsage::default()
            },
        )
        .await
        .unwrap();
    let person = event("e1", "Porch", "person", &w);
    let ask = ChatRequest {
        hub_id: None,
        question: "Who came?".into(),
        history: vec![],
    };
    let r = w.svc.describe(HUB, &person).await.unwrap();
    assert_eq!(r.status, DescribeStatus::Capped);
    assert!(w.svc.ask(OWNER, &ask).await.is_err());

    w.access.grant_limits(OWNER, AiLimits::MAX);
    let r = w.svc.describe(HUB, &person).await.unwrap();
    assert_eq!(r.status, DescribeStatus::Described);
    let a = w.svc.ask(OWNER, &ask).await.unwrap();
    assert_eq!(a.questions_left, 149);
    let u = w.svc.status(OWNER).await.unwrap().usage;
    assert_eq!(
        (u.described_cap, u.question_cap, u.busy_cap),
        (2000, 200, 1200)
    );
    assert!(!u.limit_reached);
}

/// ADR 0123 §3: the moment's other events show the caption and count once;
/// what wasn't sent still counts in Ask and the summary.
#[tokio::test]
async fn a_moment_counts_once_and_skipped_events_still_count() {
    let w = world();
    w.turn_on().await;
    let mut req = event("e1", "Porch", "person", &w);
    req.also = vec!["e2".into(), "e3".into(), "e2".into(), "e1".into()];
    req.skipped = BTreeMap::from([("motion".into(), 12), ("vehicle".into(), 3)]);
    let r = w.svc.describe(HUB, &req).await.unwrap();
    assert_eq!(r.status, DescribeStatus::Described);

    let list = w.svc.captions(OWNER, HUB, None).await.unwrap().captions;
    let ids: Vec<_> = list.iter().map(|c| c.event_id.as_str()).collect();
    assert_eq!(ids, ["e1", "e2", "e3"]);
    assert!(list.iter().all(|c| c.caption == list[0].caption));
    assert_eq!(w.svc.status(OWNER).await.unwrap().usage.described, 1);

    // Ask: one described, fifteen counted.
    let ask = ChatRequest {
        hub_id: None,
        question: "What happened today?".into(),
        history: vec![],
    };
    let a = w.svc.ask(OWNER, &ask).await.unwrap();
    assert_eq!(a.event_ids, ["e1"]);
    let calls = w.api.calls();
    let result = calls.last().unwrap()["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()["content"][0]["content"]
        .to_string();
    for part in ["\\\"total\\\":16", "\\\"motion\\\":12", "\\\"vehicle\\\":3"] {
        assert!(result.contains(part), "{part} in {result}");
    }

    // The summary covers one described event and says the rest.
    w.api.hold_batches();
    SummaryJob(w.svc.clone()).run().await.unwrap();
    let batch = &w.store.batches().await.unwrap()[0];
    assert_eq!(batch.items[0].events, 1);

    // A bad id is refused; a fifth one is left out.
    req.also = vec!["no/slash".into()];
    assert!(w.svc.describe(HUB, &req).await.is_err());
    req.also = (0..9).map(|i| format!("m{i}")).collect();
    w.svc.describe(HUB, &req).await.unwrap();
    let rows = w.store.events(HUB, 0, i64::MAX, 10).await.unwrap();
    assert_eq!((rows.len(), rows[0].also.len()), (1, 4));
}
