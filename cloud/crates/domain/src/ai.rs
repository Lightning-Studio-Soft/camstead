//! Cloud AI (ADR 0116, `contracts/ai.md`): event captions, the daily
//! summary and "Ask". Wire types only; the service is `camstead-cloud-ai`
//! (hosted only: the self-hosted helper never links it).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::Timestamp;

/// Frames a hub may send with one event.
pub const MAX_FRAMES: usize = 3;
/// Bytes of one JPEG frame (decoded) at most.
pub const MAX_FRAME_BYTES: usize = 200 * 1024;
/// The longest edge of a frame, in pixels.
pub const MAX_FRAME_EDGE: u32 = 1280;
/// Event ids that may share a description's caption (`also`, ADR 0123).
pub const MAX_ALSO: usize = 4;
/// Kinds `skipped` may count, and the most of each.
pub const MAX_SKIPPED_KINDS: usize = 16;
pub const MAX_SKIPPED: u32 = 100_000;
/// What busy kinds ([`busy_kind`]) may use of a day's descriptions and
/// spend, in percent: the rest is kept for the others (ADR 0123 §4).
pub const BUSY_PERCENT: u32 = 60;
/// The longest question, in characters.
pub const MAX_QUESTION_CHARS: usize = 500;
/// Earlier turns an "Ask" request may carry.
pub const MAX_HISTORY_TURNS: usize = 6;
/// Days the cloud keeps a described event (metadata and caption).
pub const EVENT_DAYS: i64 = 30;

/// What a plan's Cloud AI may use in a UTC day (ADR 0116 §8, ADR 0123 §5).
/// Past it, descriptions answer `capped` and questions `rate_limited`. The
/// one place these numbers are set; which tier has which is
/// [`crate::plans::CloudTier::ai_limits`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AiLimits {
    /// Described events.
    pub descriptions: u32,
    /// "Ask" questions.
    pub questions: u32,
    /// Everything AI costs us, in billionths of a dollar.
    pub spend_nano_usd: u64,
}

impl AiLimits {
    /// Cloud AI: $0.30 a day, at most $9.30 in a month.
    pub const CLOUD_AI: AiLimits = AiLimits {
        descriptions: 500,
        questions: 50,
        spend_nano_usd: 300_000_000,
    };
    /// Cloud AI Max (ADR 0123): $0.50 a day, at most $15.50 in a month.
    pub const MAX: AiLimits = AiLimits {
        descriptions: 2_000,
        questions: 200,
        spend_nano_usd: 500_000_000,
    };

    /// The account's limits now, `None` without Cloud AI. The counts are the
    /// entitlements' (a sandbox purchase's are capped there); the spend is
    /// that of the smallest plan that gives as many questions, so a sandbox
    /// Max spends no more than Cloud AI.
    pub fn of(e: &crate::plans::Entitlements) -> Option<AiLimits> {
        if !e.allows(crate::plans::Feature::Ai) {
            return None;
        }
        let f = &e.features;
        Some(AiLimits {
            descriptions: f.ai_events_per_day,
            questions: f.ai_questions_per_day,
            spend_nano_usd: if f.ai_questions_per_day > Self::CLOUD_AI.questions {
                Self::MAX.spend_nano_usd
            } else {
                Self::CLOUD_AI.spend_nano_usd
            },
        })
    }

    /// Descriptions of busy kinds.
    pub fn busy_descriptions(&self) -> u32 {
        (u64::from(self.descriptions) * u64::from(BUSY_PERCENT) / 100) as u32
    }

    /// Spend on busy kinds.
    pub fn busy_spend(&self) -> u64 {
        self.spend_nano_usd / 100 * u64::from(BUSY_PERCENT)
    }
}

/// Kinds a street or the wind raises all day. The hub sends few of them
/// (`camstead_core::notify::Scenes`); the cloud keeps part of the day from
/// them whatever the hub's version.
pub fn busy_kind(kind: &str) -> bool {
    matches!(kind, "motion" | "vehicle" | "sound")
}

/// Who wrote an event's caption: the hub itself (free, on capable hubs)
/// or Cloud AI. The app shows the cloud's when both exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CaptionSource {
    Hub,
    Cloud,
}

/// One line about what an event's pictures show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Caption {
    pub text: String,
    pub source: CaptionSource,
    /// What the frames show: `person`, `vehicle`, `animal`, `package`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

// ---- hub → cloud (hub-signed) ----------------------------------------------

/// `POST /v1/ai/hub`: whether this hub may send frames now. A hub sends
/// none unless `enabled`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HubAiState {
    pub enabled: bool,
    pub max_frames: u32,
    pub max_frame_bytes: u32,
    pub max_frame_edge: u32,
}

/// `POST /v1/ai/events`: one event and its alert pictures.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DescribeRequest {
    pub event_id: String,
    pub camera_id: String,
    pub camera_name: String,
    /// The event's kind as the hub knows it (`person`, `motion`, …).
    pub kind: String,
    pub at: Timestamp,
    /// The moment's other events: they share the caption and count once
    /// (at most [`MAX_ALSO`]; hubs from ADR 0123).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<String>,
    /// This camera's events by kind that weren't sent since its last
    /// request.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub skipped: BTreeMap<String, u32>,
    /// 1 to [`MAX_FRAMES`] JPEGs, base64 (standard alphabet).
    pub frames: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DescribeStatus {
    /// `caption` is set.
    Described,
    /// AI is off for this home, or the hub isn't linked.
    Off,
    /// The owner's plan has no Cloud AI.
    NotEntitled,
    /// The account used today's described events.
    Capped,
    /// The model declined these pictures.
    Refused,
    /// The AI service is down or not set up. The alert stands as it was.
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DescribeResponse {
    pub status: DescribeStatus,
    pub caption: Option<Caption>,
}

// ---- the app (signed in) ---------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiHome {
    pub hub_id: String,
    pub enabled: bool,
    /// The home's offset from UTC when the app last set it; the summary's
    /// day follows it.
    pub utc_offset_minutes: i32,
}

/// `PUT /v1/ai/homes/{hubId}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiHomeUpdate {
    pub enabled: bool,
    #[serde(default)]
    pub utc_offset_minutes: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiUsage {
    /// The UTC day counted (`YYYY-MM-DD`).
    pub day: String,
    pub described: u32,
    pub described_cap: u32,
    /// Of `described`, those of busy kinds, and how many those may use.
    #[serde(default)]
    pub busy_described: u32,
    #[serde(default)]
    pub busy_cap: u32,
    pub questions: u32,
    pub question_cap: u32,
    /// When the day starts over (the next UTC midnight).
    #[serde(with = "crate::relay::millis")]
    pub resets_at: Timestamp,
    /// Nothing more is described today, by count or by spend.
    #[serde(default)]
    pub limit_reached: bool,
}

/// `GET /v1/ai`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiStatus {
    /// The account's plan includes Cloud AI.
    pub entitled: bool,
    /// The server has an AI provider set up.
    pub available: bool,
    pub homes: Vec<AiHome>,
    pub usage: AiUsage,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventCaption {
    pub hub_id: String,
    pub event_id: String,
    pub camera_id: String,
    pub at: Timestamp,
    pub caption: Caption,
}

/// `GET /v1/ai/captions?hubId=&since=`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptionList {
    pub captions: Vec<EventCaption>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SummaryState {
    Ready,
    /// Asked for; it comes within the hour.
    Pending,
    /// Nothing to sum up yet.
    None,
}

/// `GET /v1/ai/summary?hubId=&day=`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub hub_id: String,
    /// The home's local day (`YYYY-MM-DD`).
    pub day: String,
    pub state: SummaryState,
    pub text: Option<String>,
    /// Described events the summary covers.
    pub events: u32,
    pub updated_at: Option<Timestamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatRole {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatTurn {
    pub role: ChatRole,
    pub text: String,
}

/// `POST /v1/ai/chat`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatRequest {
    /// One home, or every home the account owns with AI on.
    #[serde(default)]
    pub hub_id: Option<String>,
    pub question: String,
    #[serde(default)]
    pub history: Vec<ChatTurn>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatAnswer {
    pub answer: String,
    /// Events the answer used, for the app to link.
    pub event_ids: Vec<String>,
    pub questions_left: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip<T: serde::de::DeserializeOwned + Serialize>(raw: &str) -> T {
        let v: T = serde_json::from_str(raw).expect("fixture parses");
        let want: serde_json::Value = serde_json::from_str(raw).unwrap();
        let got = serde_json::to_value(&v).unwrap();
        // Times serialize with the same instant; compare everything else.
        assert_eq!(
            got.as_object()
                .map(|o| o.keys().cloned().collect::<Vec<_>>()),
            want.as_object()
                .map(|o| o.keys().cloned().collect::<Vec<_>>())
        );
        v
    }

    /// A cloud from before ADR 0123 reads a new hub's request.
    #[test]
    fn an_older_cloud_ignores_also_and_skipped() {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        #[allow(dead_code)]
        struct Old {
            event_id: String,
            camera_id: String,
            camera_name: String,
            kind: String,
            at: Timestamp,
            frames: Vec<String>,
        }
        let raw = include_str!("../../../../contracts/fixtures/ai/describe_request.json");
        let old: Old = serde_json::from_str(raw).unwrap();
        assert_eq!((old.kind.as_str(), old.frames.len()), ("person", 1));
    }

    #[test]
    fn limits_follow_the_plan() {
        use crate::plans::Entitlements;
        let of = |raw: &str| AiLimits::of(&serde_json::from_str::<Entitlements>(raw).unwrap());
        let ai = include_str!("../../../../contracts/fixtures/plans/entitlements_cloud_ai.json");
        let max =
            include_str!("../../../../contracts/fixtures/plans/entitlements_cloud_ai_max.json");
        let u30 = include_str!(
            "../../../../contracts/fixtures/plans/entitlements_cloud_unlimited30.json"
        );
        assert_eq!(of(ai), Some(AiLimits::CLOUD_AI));
        assert_eq!(of(max), Some(AiLimits::MAX));
        assert_eq!(of(u30), None);
        assert_eq!(of(&max.replacen("\"active\"", "\"hold\"", 1)), None);
        let l = AiLimits::CLOUD_AI;
        assert_eq!((l.busy_descriptions(), l.busy_spend()), (300, 180_000_000));
        assert!(busy_kind("vehicle") && busy_kind("motion") && busy_kind("sound"));
        for first in ["visitor", "person", "pet", "package", "cry", "new"] {
            assert!(!busy_kind(first), "{first}");
        }
    }

    #[test]
    fn fixtures_parse() {
        let f = |n: &str| {
            std::fs::read_to_string(format!(
                "{}/../../../contracts/fixtures/ai/{n}",
                env!("CARGO_MANIFEST_DIR")
            ))
            .unwrap()
        };
        let s: HubAiState = round_trip(&f("hub_state.json"));
        assert_eq!(s.max_frames as usize, MAX_FRAMES);
        let d: DescribeRequest = round_trip(&f("describe_request.json"));
        assert_eq!(d.frames.len(), 1);
        assert_eq!((d.also.len(), d.skipped["motion"]), (2, 12));
        let old: DescribeRequest = round_trip(&f("describe_request_older_hub.json"));
        assert!(old.also.is_empty() && old.skipped.is_empty());
        let r: DescribeResponse = round_trip(&f("describe_response.json"));
        assert_eq!(r.caption.unwrap().source, CaptionSource::Cloud);
        let r: DescribeResponse = round_trip(&f("describe_response_capped.json"));
        assert_eq!(r.status, DescribeStatus::Capped);
        let c: Caption = serde_json::from_str(&f("hub_caption.json")).unwrap();
        assert_eq!(c.source, CaptionSource::Hub);
        let s: AiStatus = round_trip(&f("status.json"));
        assert_eq!(s.usage.busy_cap, AiLimits::CLOUD_AI.busy_descriptions());
        let want: serde_json::Value = serde_json::from_str(&f("status.json")).unwrap();
        assert_eq!(serde_json::to_value(&s).unwrap(), want);
        let s: AiStatus = round_trip(&f("status_limit.json"));
        assert!(s.usage.limit_reached);
        let _: AiHomeUpdate = round_trip(&f("home_update.json"));
        let _: CaptionList = round_trip(&f("captions.json"));
        let s: Summary = round_trip(&f("summary.json"));
        assert_eq!(s.state, SummaryState::Ready);
        let s: Summary = round_trip(&f("summary_none.json"));
        assert_eq!(s.state, SummaryState::None);
        let c: ChatRequest = round_trip(&f("chat_request.json"));
        assert_eq!(c.history.len(), 2);
        let _: ChatAnswer = round_trip(&f("chat_answer.json"));
    }
}
