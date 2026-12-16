//! Driver-neutral, allowlisted camera controls. Raw vendor replies never cross
//! this boundary; ids are stable localization keys, not vendor command names.
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraSettings {
    pub section: String,
    pub fields: Vec<CameraSetting>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SettingKind {
    Toggle,
    Number,
    Choice,
    Text,
    Info,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraSetting {
    pub id: String,
    pub kind: SettingKind,
    pub value: Value,
    pub writable: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_length: Option<usize>,
}

impl CameraSetting {
    pub fn accepts(&self, value: &Value) -> bool {
        self.writable
            && match self.kind {
                SettingKind::Toggle => value.is_boolean(),
                SettingKind::Choice => self.options.contains(value),
                SettingKind::Number => value
                    .as_i64()
                    .is_some_and(|n| self.min.is_some_and(|min| n >= min) && self.max.is_some_and(|max| n <= max)),
                SettingKind::Text => value
                    .as_str()
                    .is_some_and(|s| s.chars().count() <= self.max_length.unwrap_or(128) && !s.chars().any(char::is_control)),
                SettingKind::Info => false,
            }
    }
}

/// Fields that change a stream's picture or encoding (2026-10-17): after
/// one the hub reconnects the camera's streams, reads its `streams` again
/// and measures its bit rates again (`contracts/hub-api.md` → "After an
/// encoder change").
pub const ENCODER_FIELDS: [&str; 9] = [
    "recordAudio",
    "hdResolution",
    "hdFps",
    "hdBitrate",
    "hdKeyframe",
    "sdResolution",
    "sdFps",
    "sdBitrate",
    "sdKeyframe",
];

pub fn changes_encoder(field: &str) -> bool {
    ENCODER_FIELDS.contains(&field)
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingPatch {
    pub field: String,
    pub value: Value,
    /// The value the editor loaded. Reject a stale edit instead of overwriting
    /// a change made through another app or paired device.
    pub expected: Value,
}
impl std::fmt::Debug for SettingPatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettingPatch").field("field", &self.field).finish_non_exhaustive()
    }
}
