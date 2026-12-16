//! A camera's live view signalled through Amazon Kinesis Video Streams
//! (SimpliSafe's provider `kvs`, ADR 0068; Wyze's, ADR 0070): the maker
//! gives a signalling channel's address, already signed (no AWS
//! credentials on the hub), and ICE servers. The camera is the channel's
//! master; the hub joins as a viewer and offers ([`super::rtc`]).
//!
//! Messages as AWS documents them (the Kinesis Video Streams WebRTC
//! developer guide; awslabs' JavaScript SDK, Apache-2.0, read): the viewer
//! sends `{"action": "SDP_OFFER" | "ICE_CANDIDATE", "messagePayload":
//! base64(JSON)}` (a viewer's `recipientClientId` isn't needed); the
//! master's come as `{"messageType": "SDP_ANSWER" | "ICE_CANDIDATE" |
//! "GO_AWAY" | "STATUS_RESPONSE", "messagePayload": …}`. Empty frames are
//! skipped. The offer carries a data channel (homebridge-simplisafe3's
//! notes: some masters answer `inactive` without one) and asks for H.264.
//! A master that answers the receive-only offer `a=sendrecv` (Wyze's,
//! ha-wyzeapi's notes) has it read as `a=sendonly`: str0m refuses the
//! answer otherwise.

use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tracing::{debug, info};

use super::rtc::{self, Role, RtcStream, SignalIn, SignalOut};
use super::{IceServer, USER_AGENT};
use crate::FeedError;

const CONNECT_WAIT: Duration = Duration::from_secs(12);
/// Kinesis closes a channel's connection after 10 minutes without traffic.
const PING_EVERY: Duration = Duration::from_secs(30);

/// A viewer's message to the master.
pub fn viewer_message(action: &str, payload: &Value) -> String {
    json!({ "action": action, "messagePayload": B64.encode(payload.to_string()) }).to_string()
}

/// The master's answer to the hub's receive-only offer, a `sendrecv`
/// it shouldn't say read as the `sendonly` it means.
pub fn receive_only(sdp: &str) -> String {
    let mut out = String::with_capacity(sdp.len());
    for line in sdp.lines() {
        let line = line.trim_end_matches('\r');
        out.push_str(if line == "a=sendrecv" { "a=sendonly" } else { line });
        out.push_str("\r\n");
    }
    out
}

/// What the master (or Kinesis) said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FromMaster {
    Answer(String),
    Candidate(String),
    GoAway,
    Status { code: u64, description: String },
    Other,
}

pub fn read(text: &str) -> Option<FromMaster> {
    if text.trim().is_empty() {
        return None;
    }
    let v: Value = serde_json::from_str(text).ok()?;
    let payload = || -> Option<Value> {
        let raw = B64.decode(v["messagePayload"].as_str()?.trim()).ok()?;
        serde_json::from_slice(&raw).ok()
    };
    Some(match v["messageType"].as_str().unwrap_or_default() {
        "SDP_ANSWER" => FromMaster::Answer(receive_only(payload()?["sdp"].as_str()?)),
        "ICE_CANDIDATE" => FromMaster::Candidate(payload()?["candidate"].as_str()?.to_string()),
        "GO_AWAY" => FromMaster::GoAway,
        "STATUS_RESPONSE" => FromMaster::Status {
            code: v["statusResponse"]["statusCode"]
                .as_u64()
                .or(v["statusResponse"]["statusCode"].as_str().and_then(|s| s.parse().ok()))
                .unwrap_or(0),
            description: v["statusResponse"]["description"]
                .as_str()
                .unwrap_or_default()
                .chars()
                .take(120)
                .collect(),
        },
        _ => FromMaster::Other,
    })
}

/// Joins the camera's signalling channel at `url` and starts its live view.
pub async fn start(url: &str, ice: Vec<IceServer>, first_frame: Duration, label: String) -> Result<RtcStream, FeedError> {
    let loopback = rtc::is_loopback(url);
    let mut req = url
        .into_client_request()
        .map_err(|_| FeedError::Camera("the camera's signalling address".into()))?;
    req.headers_mut().insert("User-Agent", USER_AGENT.parse().expect("a header value"));
    let (ws, _) = tokio::time::timeout(
        CONNECT_WAIT,
        tokio_tungstenite::connect_async_tls_with_config(
            req,
            None,
            false,
            camstead_core::tls::client_config().ok().map(tokio_tungstenite::Connector::Rustls),
        ),
    )
    .await
    .map_err(|_| FeedError::CloudDown("the camera's signalling didn't answer".into()))?
    .map_err(|e| FeedError::CloudDown(format!("the camera's signalling: {}", super::ws_error(&e))))?;
    let (mut sink, mut stream) = ws.split();
    let (in_tx, in_rx) = mpsc::channel::<SignalIn>(64);
    let (out_tx, mut out_rx) = mpsc::channel::<SignalOut>(64);
    let (bye_tx, mut bye_rx) = oneshot::channel::<()>();
    let task_label = label.clone();
    let signalling = tokio::spawn(async move {
        let mut ping = tokio::time::interval_at(tokio::time::Instant::now() + PING_EVERY, PING_EVERY);
        loop {
            tokio::select! {
                m = stream.next() => {
                    let text = match m {
                        Some(Ok(Message::Text(t))) => t.to_string(),
                        Some(Ok(Message::Close(_))) | None | Some(Err(_)) => {
                            let _ = in_tx.send(SignalIn::Ended("the camera's signalling closed".into())).await;
                            return;
                        }
                        Some(Ok(_)) => continue,
                    };
                    match read(&text) {
                        Some(FromMaster::Answer(sdp)) => {
                            let _ = in_tx.send(SignalIn::Answer(sdp)).await;
                        }
                        Some(FromMaster::Candidate(c)) => {
                            let _ = in_tx.send(SignalIn::Candidate(c)).await;
                        }
                        Some(FromMaster::GoAway) => {
                            let _ = in_tx.send(SignalIn::Ended("Kinesis ended the camera's signalling".into())).await;
                            return;
                        }
                        Some(FromMaster::Status { code, description }) if code >= 400 => {
                            debug!(camera = %task_label, code, %description, "Kinesis refused a message");
                            let _ = in_tx.send(SignalIn::Ended(format!("Kinesis refused the live view ({code})"))).await;
                            return;
                        }
                        _ => {}
                    }
                }
                o = out_rx.recv() => {
                    let text = match o {
                        Some(SignalOut::Offer(sdp)) => viewer_message("SDP_OFFER", &json!({ "type": "offer", "sdp": sdp })),
                        Some(SignalOut::Candidate(c)) => viewer_message("ICE_CANDIDATE", &json!({ "candidate": c, "sdpMid": "0", "sdpMLineIndex": 0 })),
                        Some(SignalOut::Answer { .. }) | None => continue,
                    };
                    if sink.send(Message::Text(text.into())).await.is_err() {
                        let _ = in_tx.send(SignalIn::Ended("the camera's signalling closed".into())).await;
                        return;
                    }
                }
                _ = ping.tick() => {
                    if sink.send(Message::Ping(Vec::new().into())).await.is_err() {
                        return;
                    }
                }
                _ = &mut bye_rx => {
                    let _ = sink.close().await;
                    return;
                }
            }
        }
    });
    let cfg = rtc::Config {
        ice,
        loopback,
        first_frame,
        data_channel: true,
        audio: true,
    };
    match rtc::start(Role::Offer, cfg, in_rx, out_tx, label.clone()).await {
        Ok(peer) => {
            info!(camera = %label, "live view: Kinesis");
            Ok(RtcStream {
                peer,
                signalling,
                bye: Some(bye_tx),
                label,
            })
        }
        Err(e) => {
            let _ = bye_tx.send(());
            let _ = tokio::time::timeout(Duration::from_secs(1), signalling).await;
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_both_ways() {
        let m: Value = serde_json::from_str(&viewer_message("SDP_OFFER", &json!({"type": "offer", "sdp": "v=0"}))).unwrap();
        assert_eq!(m["action"], "SDP_OFFER");
        let p: Value = serde_json::from_slice(&B64.decode(m["messagePayload"].as_str().unwrap()).unwrap()).unwrap();
        assert_eq!(p["sdp"], "v=0");
        let answer = json!({"senderClientId": "", "messageType": "SDP_ANSWER",
            "messagePayload": B64.encode(json!({"type": "answer", "sdp": "v=0 answer"}).to_string())});
        assert_eq!(read(&answer.to_string()), Some(FromMaster::Answer("v=0 answer\r\n".into())));
        // A master answering the receive-only offer sendrecv (Wyze's).
        let wyze = json!({"messageType": "SDP_ANSWER",
            "messagePayload": B64.encode(json!({"type": "answer", "sdp": "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\na=sendrecv\r\n"}).to_string())});
        assert_eq!(
            read(&wyze.to_string()),
            Some(FromMaster::Answer("v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\na=sendonly\r\n".into()))
        );
        let cand = json!({"messageType": "ICE_CANDIDATE",
            "messagePayload": B64.encode(json!({"candidate": "candidate:1 1 udp 1 192.0.2.1 1 typ host", "sdpMid": "0"}).to_string())});
        assert!(matches!(read(&cand.to_string()), Some(FromMaster::Candidate(_))));
        assert_eq!(read(""), None, "Kinesis's empty frames");
        assert_eq!(read(r#"{"messageType":"GO_AWAY"}"#), Some(FromMaster::GoAway));
        let st = json!({"messageType": "STATUS_RESPONSE", "statusResponse": {"correlationId": "x", "errorType": "InvalidArgument", "statusCode": "400", "description": "bad"}});
        assert_eq!(
            read(&st.to_string()),
            Some(FromMaster::Status {
                code: 400,
                description: "bad".into()
            })
        );
    }
}
