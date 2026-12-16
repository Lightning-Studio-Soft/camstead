//! A camera's own rules (ADR 0042, `contracts/hub-api.md` → "The camera's
//! own rules"): the "when this, do that" rules some cameras keep
//! themselves, made in their maker's app (Reolink's smart linking,
//! `supportIfttt` / the Baichuan `linkages` ability). The hub lists them and
//! switches them on or off; what they do can't be read, so it can't be
//! changed (the hub's own automations do that for every camera).

use serde::{Deserialize, Serialize};

/// One of the camera's own rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraRule {
    /// The camera's own number for it.
    pub id: u32,
    /// As the camera names it (made in its maker's app).
    pub name: String,
    pub enabled: bool,
}

/// `GET /v1/cameras/{id}/camera-rules`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraRules {
    pub rules: Vec<CameraRule>,
}

/// `PUT /v1/cameras/{id}/camera-rules/{ruleId}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraRulePatch {
    pub enabled: bool,
}
