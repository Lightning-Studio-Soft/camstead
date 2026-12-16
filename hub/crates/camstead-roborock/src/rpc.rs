//! A vacuum's camera commands over Roborock's broker (go2rtc's
//! `pkg/roborock`, MIT): each a JSON request `{"id","method","params"}` in
//! `dps.101` of a "1.0" message sealed with the device's local key,
//! published to `rr/m/i/<u>/<user>/<duid>`; the answer in `dps.102` of one
//! published back to `rr/m/o/…`, matched by its id.
//!
//! **Only the camera's own commands are ever sent** ([`CAMERA_METHODS`]):
//! never one that moves, docks, cleans or drives the vacuum. Anything else
//! is refused before it leaves the hub.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;
use tracing::debug;

use crate::cloud::Rriot;
use crate::crypto;
use crate::mqtt::Mqtt;

/// Every command the hub sends a vacuum: its camera's, nothing else.
pub const CAMERA_METHODS: [&str; 10] = [
    "get_homesec_connect_status",
    "check_homesec_password",
    "start_camera_preview",
    "stop_camera_preview",
    "send_sdp_to_robot",
    "get_device_sdp",
    "send_ice_to_robot",
    "get_device_ice",
    "start_voice_chat",
    "switch_video_quality",
];

/// How long an answer may take.
pub const WAIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RpcError {
    /// A command the hub never sends (the vacuum's moves).
    #[error("the hub doesn't send {0}")]
    NotCamera(String),
    /// The vacuum answered an error (`code`, `message`).
    #[error("the vacuum answered {1} ({0})")]
    Device(i64, String),
    #[error("the vacuum didn't answer")]
    Timeout,
    #[error("Roborock's broker: {0}")]
    Broker(String),
    /// The broker refused the account's keys: its sign-in was revoked.
    #[error("Roborock's broker refused the account's keys")]
    Refused,
}

/// One vacuum's commands.
pub struct Rpc {
    mqtt: Arc<Mqtt>,
    to: String,
    from: String,
    local_key: String,
}

impl std::fmt::Debug for Rpc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Rpc").finish_non_exhaustive()
    }
}

/// The topics a device's commands go to and come back on.
pub fn topics(rriot: &Rriot, mqtt_user: &str, duid: &str) -> (String, String) {
    (
        format!("rr/m/i/{}/{mqtt_user}/{duid}", rriot.u),
        format!("rr/m/o/{}/{mqtt_user}/{duid}", rriot.u),
    )
}

/// The request's JSON in `dps.101`.
pub fn request(id: u32, method: &str, params: &Value, t: u32) -> Vec<u8> {
    let inner = json!({ "id": id, "method": method, "params": params }).to_string();
    json!({ "dps": { "101": inner }, "t": t }).to_string().into_bytes()
}

/// An answer: its id, and its result or the error's code and message.
pub type Answer = (u64, Result<Value, (i64, String)>);

/// An answer's id and result (or error) from its `dps.102`.
pub fn answer(payload: &[u8]) -> Option<Answer> {
    let v: Value = serde_json::from_slice(payload).ok()?;
    let inner: Value = serde_json::from_str(v["dps"]["102"].as_str()?).ok()?;
    let id = inner["id"].as_u64()?;
    if let Some(e) = inner.get("error").filter(|e| !e.is_null()) {
        return Some((
            id,
            Err((
                e["code"].as_i64().unwrap_or(-1),
                e["message"].as_str().unwrap_or("error").to_string(),
            )),
        ));
    }
    Some((id, Ok(inner["result"].clone())))
}

fn now() -> u32 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u32::try_from(d.as_secs()).unwrap_or(u32::MAX))
}

impl Rpc {
    /// Subscribes to the device's answers on `mqtt`.
    pub async fn new(mqtt: Arc<Mqtt>, rriot: &Rriot, mqtt_user: &str, duid: &str, local_key: &str) -> Result<Self, RpcError> {
        let (to, from) = topics(rriot, mqtt_user, duid);
        mqtt.subscribe(&from).await.map_err(|e| RpcError::Broker(e.to_string()))?;
        Ok(Self {
            mqtt,
            to,
            from,
            local_key: local_key.to_string(),
        })
    }

    pub fn closed(&self) -> bool {
        self.mqtt.closed()
    }

    /// Sends one camera command and waits for its answer.
    pub async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        if !CAMERA_METHODS.contains(&method) {
            return Err(RpcError::NotCamera(method.to_string()));
        }
        let mut answers = self.mqtt.messages();
        let id = rand::random::<u32>() % 900_000 + 100_000;
        let t = now();
        let msg = crypto::seal(
            &request(id, method, &params, t),
            &self.local_key,
            t,
            rand::random(),
            t,
            crypto::REQUEST,
        );
        self.mqtt
            .publish(&self.to, &msg)
            .await
            .map_err(|e| RpcError::Broker(e.to_string()))?;
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let got = tokio::time::timeout_at(deadline, answers.recv())
                .await
                .map_err(|_| RpcError::Timeout)?;
            let (topic, payload) = match got {
                Ok(m) => m,
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => return Err(RpcError::Broker("the connection closed".into())),
            };
            if topic != self.from {
                continue;
            }
            let Some((crypto::ANSWER, body)) = crypto::open(&payload, &self.local_key) else {
                continue;
            };
            match answer(&body) {
                Some((got, r)) if got == u64::from(id) => {
                    debug!(method, ok = r.is_ok(), "Roborock camera command");
                    return r.map_err(|(c, m)| RpcError::Device(c, m));
                }
                _ => continue,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_and_answers_as_the_vacuum_has_them() {
        let r: Value = serde_json::from_slice(&request(315_003, "get_device_sdp", &json!([]), 9)).unwrap();
        let inner: Value = serde_json::from_str(r["dps"]["101"].as_str().unwrap()).unwrap();
        assert_eq!(
            (inner["id"].as_u64(), inner["method"].as_str()),
            (Some(315_003), Some("get_device_sdp"))
        );
        let ok = br#"{"t":1676871268,"dps":{"102":"{\"id\":315003,\"result\":[\"ok\"]}"}}"#;
        assert_eq!(answer(ok), Some((315_003, Ok(json!(["ok"])))));
        let err = br#"{"dps":{"102":"{\"id\":4,\"error\":{\"code\":-1,\"message\":\"password error\"}}"}}"#;
        assert_eq!(answer(err), Some((4, Err((-1, "password error".into())))));
    }

    #[test]
    fn nothing_that_moves_the_vacuum_is_on_the_list() {
        for m in CAMERA_METHODS {
            assert!(!m.starts_with("app_"), "{m}");
        }
    }
}
