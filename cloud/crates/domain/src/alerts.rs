//! Camera alerts (`contracts/alerts.md`, ADR 0018): with no hub running, a
//! camera posts its own alerts to a per-camera address on the cloud, which
//! pushes them, end-to-end encrypted, to the phones the hub named. The hub
//! inside the app sets this up ("Phone only").

use camstead_core::api::{Detection, NotificationSettings, QuietHours};
use serde::{Deserialize, Serialize};

use crate::push::PushProvider;

/// A phone to tell: its push address and its X25519 key (push v1), and
/// what it doesn't want to hear about (the hub's `NotificationSettings`; a
/// phone that muted the camera isn't a target at all).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlertTarget {
    pub provider: PushProvider,
    pub token: String,
    pub public_key: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub muted_kinds: Vec<Detection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_hours: Option<QuietHours>,
}

impl AlertTarget {
    /// Its rules as the hub keeps them (`camstead_core::notify`).
    pub fn settings(&self) -> NotificationSettings {
        NotificationSettings {
            muted_kinds: self.muted_kinds.clone(),
            muted_cameras: Vec::new(),
            quiet_hours: self.quiet_hours.clone(),
            // A camera's webhook carries none.
            pictures: false,
            // The hub folds a camera's own kinds into `muted_kinds`, and
            // these alerts come only in Away.
            ..NotificationSettings::default()
        }
    }
}

/// `POST /v1/alerts/channels`: one per camera.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelRequest {
    /// The hub the phones paired with: alerts are sealed as from it.
    pub hub_id: String,
    pub camera_id: String,
    /// What the phone shows (the camera's own name in its body is ignored).
    pub camera_name: String,
    pub targets: Vec<AlertTarget>,
}

/// `PUT /v1/alerts/channels/{id}`: a new name or new phones.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelUpdate {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub targets: Option<Vec<AlertTarget>>,
}

/// Answer to `POST /v1/alerts/channels`. `path` (with its secret) is where
/// the camera posts, under the cloud's own address; `key` manages the
/// channel. Neither is shown again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelCreated {
    pub id: String,
    pub path: String,
    pub key: String,
}

/// Answer to a camera's post.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlertAnswer {
    /// The camera's own test: nothing was sent.
    #[serde(default)]
    pub test: bool,
    /// Phones that accepted it.
    pub sent: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::de::DeserializeOwned;

    macro_rules! fixture {
        ($name:literal) => {
            include_str!(concat!("../../../../contracts/fixtures/alerts/", $name))
        };
    }

    fn round_trip<T: DeserializeOwned + Serialize>(raw: &str) -> T {
        let original: serde_json::Value = serde_json::from_str(raw).unwrap();
        let typed: T = serde_json::from_str(raw).unwrap();
        assert_eq!(serde_json::to_value(&typed).unwrap(), original);
        typed
    }

    /// The hub sends these (hub/crates/camstead-hub/src/cloud_alerts.rs).
    #[test]
    fn channel_fixtures_round_trip() {
        let req: ChannelRequest = round_trip(fixture!("channel_request.json"));
        assert_eq!(req.targets[0].provider, PushProvider::Fcm);
        assert_eq!(
            req.targets[0].settings(),
            NotificationSettings {
                pictures: false,
                ..NotificationSettings::default()
            },
            "nothing muted, no quiet hours (and no picture: a webhook has none)"
        );
        let quiet = req.targets[1].settings();
        assert_eq!(quiet.muted_kinds, vec![Detection::Motion, Detection::Pet]);
        assert_eq!(quiet.quiet_hours.unwrap().time_zone, "Europe/Paris");
        let created: ChannelCreated = round_trip(fixture!("channel_created.json"));
        assert!(
            created
                .path
                .starts_with(&format!("/v1/alerts/in/{}/", created.id))
        );
    }
}
