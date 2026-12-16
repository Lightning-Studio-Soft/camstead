//! The hub's local AI as the API shows it (ADR 0113;
//! `contracts/hub-api.md` → "Local AI"): what this hub can run, what the
//! owner turned on, the models' downloads and the work waiting. The models
//! themselves are `camstead-ai`'s.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::api::{Detection, Event};

/// What the AI does; each is turned on by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiTask {
    /// People, vehicles and animals, with their boxes.
    Detection,
    /// Finding events by what their picture shows.
    Search,
    /// One line about each event's picture.
    Captions,
}

impl AiTask {
    pub const ALL: [AiTask; 3] = [AiTask::Detection, AiTask::Search, AiTask::Captions];

    /// Its wire name (`detection`, `search`, `captions`).
    pub fn as_str(self) -> &'static str {
        match self {
            AiTask::Detection => "detection",
            AiTask::Search => "search",
            AiTask::Captions => "captions",
        }
    }
}

/// What this hub can afford, from its machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiTier {
    Off,
    Phone,
    Small,
    Desktop,
}

/// A model on the hub.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelState {
    /// Not on the hub.
    Absent,
    Downloading,
    Ready,
    /// The download or the model failed (`error` says why).
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiModel {
    pub id: String,
    pub title: String,
    pub licence: String,
    /// Bytes to download.
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiTaskStatus {
    pub task: AiTask,
    /// The owner turned it on.
    pub on: bool,
    /// This hub's tier runs it.
    pub allowed: bool,
    /// The model it would use; null when not allowed.
    pub model: Option<AiModel>,
    pub state: ModelState,
    /// Bytes on the hub, while it downloads.
    pub downloaded: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiMachine {
    pub cores: u32,
    /// 0 when unknown.
    pub memory_mib: u64,
    pub arch: String,
    pub os: String,
}

/// The work waiting and done since the hub started.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiQueue {
    pub waiting: u32,
    /// Pictures skipped because the AI was busy.
    pub dropped: u64,
    pub analysed: u64,
    /// How long the last picture took, in milliseconds.
    pub last_ms: Option<u32>,
}

/// `GET /v1/ai`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiStatus {
    pub tier: AiTier,
    /// Why, in a few words ("a computer").
    pub tier_reason: String,
    pub machine: AiMachine,
    pub tasks: Vec<AiTaskStatus>,
    pub queue: AiQueue,
}

/// `PUT /v1/ai`: the tasks to turn on or off; one left out stays.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detection: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub captions: Option<bool>,
}

impl AiPatch {
    pub fn get(&self, task: AiTask) -> Option<bool> {
        match task {
            AiTask::Detection => self.detection,
            AiTask::Search => self.search,
            AiTask::Captions => self.captions,
        }
    }
}

/// How a search ranked its events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchBy {
    /// By their pictures (the search model).
    Pictures,
    /// By their labels and captions.
    Words,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub event: Event,
    /// 0–1, higher matches better.
    pub score: f32,
}

/// `GET /v1/events/search`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventSearch {
    pub by: SearchBy,
    pub results: Vec<SearchHit>,
}

/// `GET/PUT /v1/cameras/{id}/ai`: whether the hub's local AI looks at this
/// camera (2026-12-05; ADR 0113 "Later": per-camera switches). On unless
/// the owner turned it off; it does nothing while the hub's AI is off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraAi {
    pub on: bool,
    /// What Cloud AI describes (ADR 0123): always answered; left out of a
    /// `PUT`, it stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub describe: Option<AiDescribe>,
}

impl Default for CameraAi {
    fn default() -> Self {
        Self {
            on: true,
            describe: Some(AiDescribe::default()),
        }
    }
}

/// Which of a camera's events Cloud AI describes (ADR 0123 §2), by the rule
/// of [`crate::notify::Scenes`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AiDescribe {
    #[default]
    Everything,
    /// First kinds (rings, people, pets, crying) and vehicles.
    Vehicles,
    /// First kinds only.
    People,
}

impl AiDescribe {
    pub const ALL: [AiDescribe; 3] = [AiDescribe::Everything, AiDescribe::Vehicles, AiDescribe::People];

    pub fn as_str(self) -> &'static str {
        match self {
            AiDescribe::Everything => "everything",
            AiDescribe::Vehicles => "vehicles",
            AiDescribe::People => "people",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|d| d.as_str() == s)
    }

    /// Whether a `kind` event is worth a description on its own.
    pub fn wants(self, kind: Detection) -> bool {
        match self {
            AiDescribe::Everything => true,
            AiDescribe::Vehicles => !crate::notify::busy_kind(kind) || kind == Detection::Vehicle,
            AiDescribe::People => !crate::notify::busy_kind(kind),
        }
    }
}

/// `GET /v1/events/counts` (ADR 0123): events that started in
/// `since <= startedAt < until`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventCounts {
    #[serde(with = "crate::time")]
    pub since: DateTime<Utc>,
    #[serde(with = "crate::time")]
    pub until: DateTime<Utc>,
    pub cameras: Vec<CameraEventCounts>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraEventCounts {
    pub camera_id: String,
    pub total: u32,
    /// Only kinds with events.
    pub kinds: BTreeMap<Detection, u32>,
}

/// `GET/PUT /v1/ai/cloud` (2026-12-10): whether the owner turned Cloud AI
/// on on this hub. Off until they do; event pictures go to the helper only
/// while it is on, the helper says the home has it on and the camera's AI
/// switch is on (ADR 0116).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudAiSwitch {
    pub on: bool,
}
