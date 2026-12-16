//! Ring's live-view signalling: one WebSocket per call, JSON messages
//! with a `method`, a `dialog_id` and a `body` naming the device.
//!
//! Ported from ring-client-api's `webrtc-connection.ts` and
//! `streaming-messages.ts` (MIT, see NOTICE): the socket's query
//! (`api_version=4.0`, `auth_type=ring_solutions`, a `ring_site-<uuid>`
//! client id and the ticket), the offer as `live_view`, trickled `ice`,
//! `session_created` with the session id, the `sdp` answer, then
//! `activate_session` (without it Ring ends the stream after ~70 s) and
//! `stream_options`, `ping`/`pong`, `notification`s, and `close` with a
//! reason code (5: authentication, 6: a missed ping).

use serde_json::{Value, json};
use url::Url;

/// The socket's address for a call with `ticket` (never logged: the
/// ticket is a credential).
pub fn socket_url(base: &Url, ticket: &str) -> Url {
    let mut url = base.clone();
    url.query_pairs_mut()
        .append_pair("api_version", "4.0")
        .append_pair("auth_type", "ring_solutions")
        .append_pair("client_id", &format!("ring_site-{}", uuid::Uuid::new_v4()))
        .append_pair("token", ticket);
    url
}

/// The offer: the call starts with it.
pub fn live_view(dialog: &str, doorbot: u64, sdp: &str) -> String {
    json!({
        "method": "live_view",
        "dialog_id": dialog,
        "body": {
            "doorbot_id": doorbot,
            "stream_options": { "audio_enabled": true, "video_enabled": true },
            "sdp": sdp,
        }
    })
    .to_string()
}

/// One of the hub's ICE candidates (`candidate:…`).
pub fn ice(dialog: &str, doorbot: u64, candidate: &str, mline: u32) -> String {
    json!({
        "method": "ice",
        "dialog_id": dialog,
        "body": { "doorbot_id": doorbot, "ice": candidate, "mlineindex": mline }
    })
    .to_string()
}

/// A message about the session once Ring named it: `activate_session`,
/// `stream_options`, `ping`, `pong`.
pub fn session(dialog: &str, doorbot: u64, session: &str, method: &str, extra: Value) -> String {
    let mut body = json!({ "doorbot_id": doorbot, "session_id": session });
    if let (Some(b), Value::Object(e)) = (body.as_object_mut(), extra) {
        b.extend(e);
    }
    json!({ "method": method, "dialog_id": dialog, "body": body }).to_string()
}

/// The hub ends the call (ring-client-api's `callEnded`).
pub fn close() -> String {
    json!({ "reason": { "code": 0, "text": "" }, "method": "close" }).to_string()
}

/// What Ring sends during a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Incoming {
    /// `session_created` / `session_started`, with the session's id.
    Session(String),
    /// Ring's SDP answer.
    Answer(String),
    /// One of Ring's ICE candidates and its m-line.
    Ice {
        candidate: String,
        mline: u32,
    },
    Ping,
    Pong,
    /// `camera_connected`, `PeerConnectionState::kConnected`, …
    Notification(String),
    /// Ring ended the call; `code` 5 is a refused ticket, 6 a missed ping.
    Close {
        code: i64,
        text: String,
    },
    /// `camera_started`, `stream_info` and anything else: nothing to do.
    Other(String),
}

/// A message about `doorbot`, and the session it names. Messages about
/// another device are `None`.
pub fn parse(text: &str, doorbot: u64) -> Option<(Option<String>, Incoming)> {
    let v: Value = serde_json::from_str(text).ok()?;
    let method = v["method"].as_str().unwrap_or_default();
    let body = &v["body"];
    if let Some(id) = body["doorbot_id"].as_u64()
        && id != doorbot
    {
        return None;
    }
    let session = body["session_id"].as_str().map(str::to_string);
    let msg = match method {
        "session_created" | "session_started" => Incoming::Session(session.clone()?),
        "sdp" => Incoming::Answer(body["sdp"].as_str()?.to_string()),
        "ice" => Incoming::Ice {
            candidate: body["ice"].as_str()?.to_string(),
            mline: body["mlineindex"].as_u64().unwrap_or(0) as u32,
        },
        "ping" => Incoming::Ping,
        "pong" => Incoming::Pong,
        "notification" => Incoming::Notification(body["text"].as_str().unwrap_or_default().to_string()),
        "close" => {
            let reason = if body["reason"].is_object() {
                &body["reason"]
            } else {
                &v["reason"]
            };
            Incoming::Close {
                code: reason["code"].as_i64().unwrap_or(0),
                text: reason["text"].as_str().unwrap_or_default().to_string(),
            }
        }
        other => Incoming::Other(other.to_string()),
    };
    Some((session, msg))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_read_and_write_as_ring_client_api_does() {
        let offer: Value = serde_json::from_str(&live_view("d1", 30, "v=0")).unwrap();
        assert_eq!(offer["body"]["doorbot_id"], 30);
        assert_eq!(offer["body"]["stream_options"]["video_enabled"], true);
        let act: Value = serde_json::from_str(&session("d1", 30, "s1", "stream_options", json!({"audio_enabled": true}))).unwrap();
        assert_eq!(act["body"]["session_id"], "s1");
        assert_eq!(act["body"]["audio_enabled"], true);

        let created = r#"{"method":"session_created","dialog_id":"d1","body":{"doorbot_id":30,"session_id":"s1"}}"#;
        assert_eq!(parse(created, 30), Some((Some("s1".into()), Incoming::Session("s1".into()))));
        assert_eq!(parse(created, 31), None, "another device's");
        let ice =
            r#"{"method":"ice","body":{"doorbot_id":30,"session_id":"s1","ice":"candidate:1 1 udp 1 1.2.3.4 5 typ host","mlineindex":1}}"#;
        assert!(matches!(parse(ice, 30), Some((_, Incoming::Ice { mline: 1, .. }))));
        let close =
            r#"{"method":"close","body":{"doorbot_id":30,"session_id":"s1","reason":{"code":6,"text":"Timeout waiting for ping"}}}"#;
        assert_eq!(
            parse(close, 30).unwrap().1,
            Incoming::Close {
                code: 6,
                text: "Timeout waiting for ping".into()
            }
        );
        let url = socket_url(&Url::parse("wss://example.invalid/ws").unwrap(), "t1");
        assert!(url.as_str().contains("api_version=4.0") && url.as_str().contains("token=t1"));
    }
}
