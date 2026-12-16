//! `POST /v1/relay/ice` (`contracts/relay.md`): TURN credentials for a
//! hub's paired phones, and where the home stands with its free relay
//! allowance (ADR 0015). Signed by the hub like the push relay
//! ([`crate::push::push_signing_input`]).

use serde::{Deserialize, Serialize};

use crate::Timestamp;
use crate::turn::IceServer;

/// Request body: the paired device the hub asks for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayIceRequest {
    pub device_id: String,
}

/// Where a home stands with Camstead's relay this month.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RelayState {
    Ok,
    /// 80 % of the allowance used.
    Warning,
    /// The allowance is used up: relayed video waits until `resetsAt`;
    /// controls keep working within the control budget.
    Limited,
    /// Free relay is paused for every free home (the monthly budget guard).
    Paused,
    /// No TURN provider is set up.
    Unavailable,
}

impl RelayState {
    pub fn as_str(self) -> &'static str {
        match self {
            RelayState::Ok => "ok",
            RelayState::Warning => "warning",
            RelayState::Limited => "limited",
            RelayState::Paused => "paused",
            RelayState::Unavailable => "unavailable",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "ok" => RelayState::Ok,
            "warning" => RelayState::Warning,
            "limited" => RelayState::Limited,
            "paused" => RelayState::Paused,
            "unavailable" => RelayState::Unavailable,
            _ => return None,
        })
    }
}

/// `relay` in [`IceConfig`]. The numbers are absent when `unavailable`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayStatus {
    pub state: RelayState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_bytes: Option<u64>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "millis::option"
    )]
    pub resets_at: Option<Timestamp>,
}

impl RelayStatus {
    pub fn unavailable() -> Self {
        Self {
            state: RelayState::Unavailable,
            used_bytes: None,
            limit_bytes: None,
            resets_at: None,
        }
    }
}

/// Response of `POST /v1/relay/ice` (the same shape as the hub's
/// `GET /v1/ice`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IceConfig {
    /// STUN first, then TURN with credentials when the state allows it.
    pub ice_servers: Vec<IceServer>,
    /// When the credentials stop working (ask again before then).
    #[serde(with = "millis")]
    pub expires_at: Timestamp,
    pub relay: RelayStatus,
}

/// RFC 3339 UTC with milliseconds (`2026-10-10T12:00:00.000Z`), as the hub
/// and the app write times; any RFC 3339 time is accepted.
pub mod millis {
    use chrono::{DateTime, SecondsFormat, Utc};
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn format(t: &DateTime<Utc>) -> String {
        t.to_rfc3339_opts(SecondsFormat::Millis, true)
    }

    pub fn serialize<S: Serializer>(t: &DateTime<Utc>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&format(t))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<DateTime<Utc>, D::Error> {
        let raw = String::deserialize(d)?;
        DateTime::parse_from_rfc3339(&raw)
            .map(|t| t.with_timezone(&Utc))
            .map_err(serde::de::Error::custom)
    }

    pub mod option {
        use super::*;

        pub fn serialize<S: Serializer>(
            t: &Option<DateTime<Utc>>,
            s: S,
        ) -> Result<S::Ok, S::Error> {
            match t {
                Some(t) => s.serialize_str(&format(t)),
                None => s.serialize_none(),
            }
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(
            d: D,
        ) -> Result<Option<DateTime<Utc>>, D::Error> {
            match Option::<String>::deserialize(d)? {
                Some(raw) => DateTime::parse_from_rfc3339(&raw)
                    .map(|t| Some(t.with_timezone(&Utc)))
                    .map_err(serde::de::Error::custom),
                None => Ok(None),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn round_trip<T: Serialize + serde::de::DeserializeOwned>(raw: &str) -> T {
        let parsed: T = serde_json::from_str(raw).unwrap();
        assert_eq!(
            serde_json::to_value(&parsed).unwrap(),
            serde_json::from_str::<Value>(raw).unwrap(),
            "round trip of {raw}"
        );
        parsed
    }

    #[test]
    fn relay_fixture_round_trips() {
        let c: IceConfig = round_trip(include_str!(
            "../../../../contracts/fixtures/hub/ice_config_relay.json"
        ));
        assert_eq!(c.relay.state, RelayState::Warning);
        assert_eq!(c.relay.used_bytes, Some(820_000_000));
        assert_eq!(c.relay.limit_bytes, Some(1_000_000_000));
        assert_eq!(c.ice_servers.len(), 2);
        assert!(c.ice_servers[0].username.is_none());
        assert!(c.ice_servers[1].credential.is_some());
        assert_eq!(millis::format(&c.expires_at), "2026-10-10T12:00:00.000Z");
    }

    #[test]
    fn limited_fixture_round_trips() {
        let c: IceConfig = round_trip(include_str!(
            "../../../../contracts/fixtures/hub/ice_config_limited.json"
        ));
        assert_eq!(c.relay.state, RelayState::Limited);
        assert_eq!(c.ice_servers.len(), 1, "STUN only");
        assert_eq!(
            c.relay.resets_at.map(|t| millis::format(&t)).as_deref(),
            Some("2026-11-01T00:00:00.000Z")
        );
    }

    #[test]
    fn unavailable_fixture_round_trips() {
        let c: IceConfig = round_trip(include_str!(
            "../../../../contracts/fixtures/hub/ice_config_unavailable.json"
        ));
        assert_eq!(c.relay, RelayStatus::unavailable());
    }

    #[test]
    fn request_fixture_round_trips() {
        let r: RelayIceRequest = round_trip(include_str!(
            "../../../../contracts/fixtures/hub/relay_ice_request.json"
        ));
        assert_eq!(r.device_id, "0192a8f0-0000-7000-8000-0000000000d2");
    }

    /// The ICE reply a hub sends through the rendezvous is this shape plus
    /// `"kind": "ice"`.
    #[test]
    fn signaling_reply_is_an_ice_config() {
        let raw: Value = serde_json::from_str(include_str!(
            "../../../../contracts/fixtures/signaling/ice.json"
        ))
        .unwrap();
        let mut reply = raw["reply"].clone();
        assert_eq!(reply["kind"], "ice");
        reply.as_object_mut().unwrap().remove("kind");
        let c: IceConfig = serde_json::from_value(reply.clone()).unwrap();
        assert_eq!(c.relay.state, RelayState::Ok);
        assert_eq!(serde_json::to_value(&c).unwrap(), reply);
    }

    #[test]
    fn states_have_wire_names() {
        for s in [
            RelayState::Ok,
            RelayState::Warning,
            RelayState::Limited,
            RelayState::Paused,
            RelayState::Unavailable,
        ] {
            assert_eq!(serde_json::to_value(s).unwrap(), s.as_str());
            assert_eq!(RelayState::parse(s.as_str()), Some(s));
        }
    }
}
