//! A camera's live view through SimpliSafe's LiveKit servers (the
//! provider SimpliSafe calls `mist`): the live-view call gives a LiveKit
//! address and a token for the camera's room (`{uuid}_{sid}`); the hub
//! joins it as a subscriber, the server offers the subscriber connection
//! with the camera's tracks, the hub answers ([`crate::rtc`]).
//!
//! The flow follows scrypted-simplisafe (MIT, see NOTICE) and LiveKit's own
//! client SDKs; the messages are LiveKit's `SignalRequest` and
//! `SignalResponse` (livekit/protocol, Apache-2.0), binary WebSocket frames
//! in Protocol Buffers ([`crate::proto`]): `join` (the ICE servers and the
//! ping interval), `offer`, `answer` (with the offer's id), `trickle`
//! (candidates as JSON, for the subscriber connection), `ping`, `leave`.
//! SimpliSafe's token lasts ten minutes and the server ends the session
//! then (`leave`); the hub's engine opens the next while someone watches.

use std::time::Duration;

use camstead_cloudkeys::FeedError;
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tracing::{debug, info};

use crate::api::IceServer;
use crate::auth::USER_AGENT;
use crate::proto::{self, Value as P, Writer};
use crate::rtc::{self, Role, RtcStream, SignalIn, SignalOut};

/// The signalling protocol version the hub speaks (LiveKit's clients' 15).
pub const PROTOCOL: u32 = 15;
const CONNECT_WAIT: Duration = Duration::from_secs(12);
const JOIN_WAIT: Duration = Duration::from_secs(10);
/// `SignalTarget.SUBSCRIBER`.
pub const SUBSCRIBER: u64 = 1;

/// What the server said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    Join { ice: Vec<IceServer>, ping_interval: u32 },
    Offer { sdp: String, id: u32 },
    Answer { sdp: String, id: u32 },
    Trickle { candidate: String, target: u64 },
    Leave { reason: u64 },
    Other(u32),
}

/// What a client said (the fake reads these).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Answer { sdp: String, id: u32 },
    Offer { sdp: String, id: u32 },
    Trickle { candidate: String, target: u64 },
    Ping,
    Leave,
    Other(u32),
}

fn session_description(kind: &str, sdp: &str, id: u32) -> Writer {
    let mut w = Writer::new();
    w.string(1, kind).string(2, sdp).uint(3, u64::from(id));
    w
}

fn read_sd(b: &[u8]) -> Option<(String, String, u32)> {
    let f = proto::fields(b)?;
    Some((
        proto::get(&f, 1).and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default(),
        proto::get(&f, 2)?.as_str()?.to_string(),
        proto::get(&f, 3)
            .and_then(|v| v.as_u64())
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(0),
    ))
}

fn trickle_msg(candidate: &str, target: u64) -> Writer {
    let init = json!({ "candidate": candidate, "sdpMid": "0", "sdpMLineIndex": 0 }).to_string();
    let mut t = Writer::new();
    t.string(1, &init).uint(2, target);
    t
}

/// The candidate line in a trickle's `candidateInit` (JSON).
fn trickle_candidate(b: &[u8]) -> Option<(String, u64)> {
    let f = proto::fields(b)?;
    let init = proto::get(&f, 1)?.as_str()?.to_string();
    let target = proto::get(&f, 2).and_then(|v| v.as_u64()).unwrap_or(0);
    let v: Value = serde_json::from_str(&init).ok()?;
    Some((v["candidate"].as_str()?.to_string(), target))
}

pub mod request {
    use super::*;

    /// `SignalRequest.answer`.
    pub fn answer(sdp: &str, id: u32) -> Vec<u8> {
        let mut w = Writer::new();
        w.message(2, &session_description("answer", sdp, id));
        w.finish()
    }

    /// `SignalRequest.trickle`.
    pub fn trickle(candidate: &str, target: u64) -> Vec<u8> {
        let mut w = Writer::new();
        w.message(3, &trickle_msg(candidate, target));
        w.finish()
    }

    /// `SignalRequest.ping` (the milliseconds now).
    pub fn ping(ms: i64) -> Vec<u8> {
        let mut w = Writer::new();
        w.int64(14, ms);
        w.finish()
    }

    /// `SignalRequest.leave` (the client's own: `CLIENT_INITIATED`, disconnect).
    pub fn leave() -> Vec<u8> {
        let mut l = Writer::new();
        l.uint(2, 1);
        let mut w = Writer::new();
        w.message(8, &l);
        w.finish()
    }

    pub fn read(b: &[u8]) -> Option<Request> {
        let f = proto::fields(b)?;
        let (field, v) = f.first()?.clone();
        Some(match (field, v) {
            (1, P::Bytes(b)) => {
                let (_, sdp, id) = read_sd(b)?;
                Request::Offer { sdp, id }
            }
            (2, P::Bytes(b)) => {
                let (_, sdp, id) = read_sd(b)?;
                Request::Answer { sdp, id }
            }
            (3, P::Bytes(b)) => {
                let (candidate, target) = trickle_candidate(b)?;
                Request::Trickle { candidate, target }
            }
            (8, _) => Request::Leave,
            (14 | 16, _) => Request::Ping,
            (n, _) => Request::Other(n),
        })
    }
}

pub mod response {
    use super::*;

    /// `SignalResponse.join` with `ice` and `ping_interval` (seconds).
    pub fn join(ice: &[IceServer], ping_interval: u32) -> Vec<u8> {
        let mut j = Writer::new();
        for s in ice {
            let mut i = Writer::new();
            for u in &s.urls {
                i.string(1, u);
            }
            i.string(2, &s.username).string(3, &s.credential);
            j.message(5, &i);
        }
        j.bool(6, true)
            .uint(10, u64::from(ping_interval * 3))
            .uint(11, u64::from(ping_interval));
        let mut w = Writer::new();
        w.message(1, &j);
        w.finish()
    }

    /// `SignalResponse.offer`.
    pub fn offer(sdp: &str, id: u32) -> Vec<u8> {
        let mut w = Writer::new();
        w.message(3, &session_description("offer", sdp, id));
        w.finish()
    }

    /// `SignalResponse.trickle`.
    pub fn trickle(candidate: &str, target: u64) -> Vec<u8> {
        let mut w = Writer::new();
        w.message(4, &trickle_msg(candidate, target));
        w.finish()
    }

    /// `SignalResponse.leave` with `reason` (`DisconnectReason`).
    pub fn leave(reason: u64) -> Vec<u8> {
        let mut l = Writer::new();
        l.uint(2, reason);
        let mut w = Writer::new();
        w.message(8, &l);
        w.finish()
    }

    /// `SignalResponse.pong`.
    pub fn pong(ms: i64) -> Vec<u8> {
        let mut w = Writer::new();
        w.int64(18, ms);
        w.finish()
    }

    pub fn read(b: &[u8]) -> Option<Response> {
        let f = proto::fields(b)?;
        let (field, v) = f.first()?.clone();
        Some(match (field, v) {
            (1, P::Bytes(b)) => {
                let j = proto::fields(b)?;
                let ice = j
                    .iter()
                    .filter(|(n, _)| *n == 5)
                    .filter_map(|(_, v)| {
                        let s = proto::fields(v.as_bytes()?)?;
                        Some(IceServer {
                            urls: s
                                .iter()
                                .filter(|(n, _)| *n == 1)
                                .filter_map(|(_, v)| v.as_str().map(str::to_string))
                                .collect(),
                            username: proto::get(&s, 2).and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default(),
                            credential: proto::get(&s, 3).and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default(),
                        })
                    })
                    .collect();
                let ping_interval = proto::get(&j, 11)
                    .and_then(|v| v.as_u64())
                    .and_then(|v| u32::try_from(v).ok())
                    .unwrap_or(0);
                Response::Join { ice, ping_interval }
            }
            (2, P::Bytes(b)) => {
                let (_, sdp, id) = read_sd(b)?;
                Response::Answer { sdp, id }
            }
            (3, P::Bytes(b)) => {
                let (_, sdp, id) = read_sd(b)?;
                Response::Offer { sdp, id }
            }
            (4, P::Bytes(b)) => {
                let (candidate, target) = trickle_candidate(b)?;
                Response::Trickle { candidate, target }
            }
            (8, P::Bytes(b)) => {
                let l = proto::fields(b)?;
                Response::Leave {
                    reason: proto::get(&l, 2).and_then(|v| v.as_u64()).unwrap_or(0),
                }
            }
            (n, _) => Response::Other(n),
        })
    }
}

/// The address the hub joins `url`'s room at, with `token`.
pub fn join_url(url: &str, token: &str) -> Result<url::Url, FeedError> {
    let mut u = url::Url::parse(url.trim_end_matches('/')).map_err(|_| FeedError::Camera("SimpliSafe's live view address".into()))?;
    if !matches!(u.scheme(), "wss" | "ws") {
        return Err(FeedError::Camera("SimpliSafe's live view address".into()));
    }
    let path = format!("{}/rtc", u.path().trim_end_matches('/'));
    u.set_path(&path);
    u.query_pairs_mut()
        .append_pair("access_token", token)
        .append_pair("auto_subscribe", "1")
        .append_pair("sdk", "rust")
        .append_pair("version", env!("CARGO_PKG_VERSION"))
        .append_pair("protocol", &PROTOCOL.to_string());
    Ok(u)
}

/// Joins the camera's room and starts its live view.
pub async fn start(url: &str, token: &str, first_frame: Duration, label: String) -> Result<RtcStream, FeedError> {
    let loopback = rtc::is_loopback(url);
    let mut req = join_url(url, token)?
        .as_str()
        .into_client_request()
        .map_err(|_| FeedError::Camera("SimpliSafe's live view address".into()))?;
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
    .map_err(|_| FeedError::CloudDown("SimpliSafe's live view didn't answer".into()))?
    .map_err(|e| FeedError::CloudDown(format!("SimpliSafe's live view: {}", crate::events::ws_error(&e))))?;
    let (mut sink, mut stream) = ws.split();
    let (in_tx, in_rx) = mpsc::channel::<SignalIn>(64);
    // The join first: its ICE servers are the session's.
    let (ice, ping_interval) = tokio::time::timeout(JOIN_WAIT, async {
        while let Some(m) = stream.next().await {
            let Ok(Message::Binary(b)) = m else { continue };
            match response::read(&b) {
                Some(Response::Join { ice, ping_interval }) => return Ok((ice, ping_interval)),
                Some(Response::Offer { sdp, id }) => {
                    let _ = in_tx.send(SignalIn::Offer { sdp, id }).await;
                }
                Some(Response::Leave { reason }) => {
                    return Err(FeedError::Camera(format!("SimpliSafe's live view refused the hub ({reason})")));
                }
                _ => {}
            }
        }
        Err(FeedError::CloudDown("SimpliSafe's live view closed".into()))
    })
    .await
    .map_err(|_| FeedError::Camera("SimpliSafe's live view didn't let the hub join".into()))??;
    let (out_tx, mut out_rx) = mpsc::channel::<SignalOut>(64);
    let (bye_tx, mut bye_rx) = oneshot::channel::<()>();
    let every = Duration::from_secs(u64::from(ping_interval.clamp(5, 60)));
    let task_label = label.clone();
    let signalling = tokio::spawn(async move {
        let mut ping = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
        loop {
            tokio::select! {
                m = stream.next() => {
                    let b = match m {
                        Some(Ok(Message::Binary(b))) => b,
                        Some(Ok(Message::Close(_))) | None | Some(Err(_)) => {
                            let _ = in_tx.send(SignalIn::Ended("SimpliSafe's live view closed".into())).await;
                            return;
                        }
                        Some(Ok(_)) => continue,
                    };
                    match response::read(&b) {
                        Some(Response::Offer { sdp, id }) => {
                            let _ = in_tx.send(SignalIn::Offer { sdp, id }).await;
                        }
                        Some(Response::Trickle { candidate, target }) if target == SUBSCRIBER => {
                            let _ = in_tx.send(SignalIn::Candidate(candidate)).await;
                        }
                        Some(Response::Leave { reason }) => {
                            debug!(camera = %task_label, reason, "SimpliSafe's live view: leave");
                            let _ = in_tx.send(SignalIn::Ended("SimpliSafe ended the live view".into())).await;
                            return;
                        }
                        _ => {}
                    }
                }
                o = out_rx.recv() => {
                    let bytes = match o {
                        Some(SignalOut::Answer { sdp, id }) => request::answer(&sdp, id),
                        Some(SignalOut::Candidate(c)) => request::trickle(&c, SUBSCRIBER),
                        Some(SignalOut::Offer(_)) => continue,
                        None => continue,
                    };
                    if sink.send(Message::Binary(bytes.into())).await.is_err() {
                        let _ = in_tx.send(SignalIn::Ended("SimpliSafe's live view closed".into())).await;
                        return;
                    }
                }
                _ = ping.tick() => {
                    let ms = chrono::Utc::now().timestamp_millis();
                    if sink.send(Message::Binary(request::ping(ms).into())).await.is_err() {
                        let _ = in_tx.send(SignalIn::Ended("SimpliSafe's live view closed".into())).await;
                        return;
                    }
                }
                _ = &mut bye_rx => {
                    let _ = sink.send(Message::Binary(request::leave().into())).await;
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
        data_channel: false,
        audio: true,
    };
    match rtc::start(Role::Answer, cfg, in_rx, out_tx, label.clone()).await {
        Ok(peer) => {
            info!(camera = %label, "SimpliSafe's live view: LiveKit");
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
    fn signal_messages_round_trip() {
        let ice = vec![IceServer {
            urls: vec!["turn:turn.example:3478?transport=udp".into()],
            username: "u".into(),
            credential: "c".into(),
        }];
        assert_eq!(
            response::read(&response::join(&ice, 30)),
            Some(Response::Join {
                ice: ice.clone(),
                ping_interval: 30
            })
        );
        assert_eq!(
            response::read(&response::offer("v=0\r\n", 3)),
            Some(Response::Offer {
                sdp: "v=0\r\n".into(),
                id: 3
            })
        );
        let c = "candidate:1 1 udp 2130706431 192.0.2.1 50000 typ host";
        assert_eq!(
            response::read(&response::trickle(c, SUBSCRIBER)),
            Some(Response::Trickle {
                candidate: c.into(),
                target: SUBSCRIBER
            })
        );
        assert_eq!(response::read(&response::leave(4)), Some(Response::Leave { reason: 4 }));
        assert_eq!(
            request::read(&request::answer("v=0", 3)),
            Some(Request::Answer { sdp: "v=0".into(), id: 3 })
        );
        assert_eq!(
            request::read(&request::trickle(c, 1)),
            Some(Request::Trickle {
                candidate: c.into(),
                target: 1
            })
        );
        assert_eq!(request::read(&request::ping(5)), Some(Request::Ping));
        assert_eq!(request::read(&request::leave()), Some(Request::Leave));
    }

    #[test]
    fn the_join_address() {
        let u = join_url("wss://livestream.services.simplisafe.com:7880", "jwt.token").unwrap();
        assert_eq!(u.path(), "/rtc");
        let q: std::collections::HashMap<_, _> = u.query_pairs().into_owned().collect();
        assert_eq!(
            (q["access_token"].as_str(), q["auto_subscribe"].as_str(), q["protocol"].as_str()),
            ("jwt.token", "1", "15")
        );
        assert!(join_url("https://x", "t").is_err());
    }
}
