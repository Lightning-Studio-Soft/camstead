//! A vacuum camera's live view (go2rtc's `pkg/roborock/client.go`, MIT;
//! python-roborock's `CAMERA_PROTOCOL.md`, Apache-2.0, for facts):
//!
//! 1. `get_homesec_connect_status`: a viewer of the hub's own left over is
//!    stopped; another viewer (the Roborock app) is left alone: the camera
//!    takes one at a time.
//! 2. `check_homesec_password` with the pattern's MD5, when there is one.
//! 3. `start_camera_preview` (HD).
//! 4. WebRTC: the hub's offer (`send_sdp_to_robot`, base64 JSON), the
//!    vacuum's answer polled (`get_device_sdp`, "retry" until it's there),
//!    candidates both ways (`send_ice_to_robot`, `get_device_ice`).
//!    **Only candidates on the home network are taken** and no STUN or TURN
//!    is used, never Roborock's relay (`get_turn_server` isn't asked):
//!    video stays on the LAN (ADR 0060).
//! 5. `start_voice_chat` (the vacuum's microphone only, nothing played).
//! 6. When it ends: `stop_camera_preview`, always.

use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine as _;
use camstead_cloudkeys::session::MakerStream;
use camstead_cloudkeys::webrtc::rtc::{self, Role, RtcStream, SignalIn, SignalOut};
use camstead_cloudkeys::{FeedError, Unit};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tracing::{debug, info};

use crate::rpc::{Rpc, RpcError};

/// The client id the hub's previews carry ("camstd" in hex).
pub const CLIENT_ID: &str = "63616d737464";

/// Whether an address is on the home network.
pub fn on_lan(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local(),
        IpAddr::V6(v6) => v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00 || (v6.segments()[0] & 0xffc0) == 0xfe80,
    }
}

/// A candidate line's address, if it's on the home network.
pub fn lan_candidate(c: &str) -> bool {
    let line = c.trim().trim_start_matches("a=").trim_start_matches("candidate:");
    line.split_whitespace()
        .nth(4)
        .and_then(|a| a.parse::<IpAddr>().ok())
        .is_some_and(on_lan)
}

/// An SDP with only its home-network candidates.
pub fn lan_only(sdp: &str) -> String {
    let eol = if sdp.contains("\r\n") { "\r\n" } else { "\n" };
    let mut s = sdp
        .lines()
        .filter(|l| !l.starts_with("a=candidate:") || lan_candidate(l))
        .collect::<Vec<_>>()
        .join(eol);
    s.push_str(eol);
    s
}

fn b64(v: &Value) -> String {
    base64::engine::general_purpose::STANDARD.encode(v.to_string())
}

fn unb64(s: &str) -> Option<Value> {
    serde_json::from_slice(&base64::engine::general_purpose::STANDARD.decode(s.trim()).ok()?).ok()
}

fn camera_error(e: RpcError) -> FeedError {
    match e {
        RpcError::Broker(m) => FeedError::CloudDown(m),
        RpcError::Refused => FeedError::Refused,
        RpcError::Timeout => FeedError::Camera("the vacuum didn't answer through Roborock's servers".into()),
        RpcError::Device(_, m) if m.to_ascii_lowercase().contains("password") => FeedError::Refused,
        e => FeedError::Camera(e.to_string()),
    }
}

/// A preview in progress; ending it stops the vacuum's camera.
pub struct Preview {
    rtc: RtcStream,
    rpc: Arc<Rpc>,
}

#[async_trait]
impl MakerStream for Preview {
    async fn next(&mut self) -> Result<Unit, FeedError> {
        self.rtc.next().await
    }

    async fn end(self: Box<Self>) {
        let Preview { rtc, rpc } = *self;
        Box::new(rtc).end().await;
        let _ = rpc.call("stop_camera_preview", json!({ "client_id": CLIENT_ID })).await;
        debug!("the vacuum's camera stopped");
    }
}

/// The first `a=mid:` of an SDP.
fn first_mid(sdp: &str) -> String {
    sdp.lines().find_map(|l| l.strip_prefix("a=mid:")).unwrap_or("0").trim().to_string()
}

/// How a preview is started.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub first_frame: Duration,
    /// Between polls of the vacuum's answer and candidates.
    pub poll: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            first_frame: Duration::from_secs(20),
            poll: Duration::from_secs(1),
        }
    }
}

/// Starts the vacuum's camera and its WebRTC view. `loopback`: the
/// vacuum is a fake on the loopback (the hub's candidate there).
pub async fn start(
    rpc: Arc<Rpc>,
    pattern: Option<String>,
    label: String,
    timing: Timing,
    loopback: bool,
) -> Result<Box<dyn MakerStream>, FeedError> {
    let (first_frame, poll) = (timing.first_frame, timing.poll);
    // 1. One viewer at a time: ours left over is stopped, another's waits.
    for _ in 0..3 {
        let status = rpc.call("get_homesec_connect_status", json!([])).await.map_err(camera_error)?;
        let client = status["client_id"].as_str().unwrap_or("none");
        if client == "none" || client.is_empty() {
            break;
        }
        if client != CLIENT_ID {
            return Err(FeedError::Camera("the vacuum's camera is being watched in the Roborock app".into()));
        }
        rpc.call("stop_camera_preview", json!({ "client_id": CLIENT_ID }))
            .await
            .map_err(camera_error)?;
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let password = pattern.clone().unwrap_or_default();
    // 2. The pattern, once.
    if pattern.is_some() {
        match rpc.call("check_homesec_password", json!({ "password": password })).await {
            Ok(_) => {}
            Err(RpcError::Device(_, _)) => return Err(FeedError::Refused),
            Err(e) => return Err(camera_error(e)),
        }
    }
    // 3. The camera on.
    rpc.call(
        "start_camera_preview",
        json!({ "client_id": CLIENT_ID, "quality": "HD", "password": password }),
    )
    .await
    .map_err(camera_error)?;
    info!(camera = %label, "the vacuum's camera started");
    // 4. WebRTC, on the home network only.
    let (in_tx, in_rx) = mpsc::channel(32);
    let (out_tx, mut out_rx) = mpsc::channel(32);
    let sig = Arc::clone(&rpc);
    let signalling = tokio::spawn(async move {
        let mut mid = "0".to_string();
        let mut answered = false;
        let mut ice_tries = 0u32;
        loop {
            tokio::select! {
                m = out_rx.recv() => match m {
                    Some(SignalOut::Offer(sdp)) => {
                        mid = first_mid(&sdp);
                        let offer = json!({ "type": "offer", "sdp": sdp });
                        if let Err(e) = sig.call("send_sdp_to_robot", json!({ "app_sdp": b64(&offer) })).await {
                            let _ = in_tx.send(SignalIn::Ended(format!("the offer: {e}"))).await;
                            return;
                        }
                        // The answer, polled.
                        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
                        loop {
                            tokio::time::sleep(poll).await;
                            match sig.call("get_device_sdp", json!([])).await {
                                Ok(v) => match v["dev_sdp"].as_str() {
                                    Some("retry") | None => {}
                                    Some(s) => {
                                        let Some(sdp) = unb64(s).and_then(|j| j["sdp"].as_str().map(str::to_string)) else {
                                            let _ = in_tx.send(SignalIn::Ended("the vacuum's answer didn't read".into())).await;
                                            return;
                                        };
                                        let _ = in_tx.send(SignalIn::Answer(lan_only(&sdp))).await;
                                        answered = true;
                                        break;
                                    }
                                },
                                Err(e) => {
                                    let _ = in_tx.send(SignalIn::Ended(format!("the answer: {e}"))).await;
                                    return;
                                }
                            }
                            if tokio::time::Instant::now() >= deadline {
                                let _ = in_tx.send(SignalIn::Ended("the vacuum sent no answer".into())).await;
                                return;
                            }
                        }
                    }
                    Some(SignalOut::Candidate(c)) => {
                        // Only a candidate on the home network goes.
                        if lan_candidate(&c) {
                            let ice = json!({ "candidate": c, "sdpMLineIndex": 0, "sdpMid": mid });
                            let _ = sig.call("send_ice_to_robot", json!({ "app_ice": b64(&ice) })).await;
                        }
                    }
                    Some(SignalOut::Answer { .. }) => {}
                    None => return,
                },
                // The vacuum's candidates, polled a while after its answer.
                () = tokio::time::sleep(poll), if answered && ice_tries < 15 => {
                    ice_tries += 1;
                    if let Ok(v) = sig.call("get_device_ice", json!([])).await
                        && let Some(list) = v["dev_ice"].as_array()
                    {
                        for c in list.iter().filter_map(|c| c.as_str()).filter_map(unb64) {
                            if let Some(line) = c["candidate"].as_str()
                                && lan_candidate(line)
                                && in_tx.send(SignalIn::Candidate(line.to_string())).await.is_err()
                            {
                                return;
                            }
                        }
                    }
                }
            }
        }
    });
    let cfg = rtc::Config {
        ice: Vec::new(),
        loopback,
        first_frame,
        data_channel: false,
        audio: true,
    };
    let peer = match rtc::start(Role::Offer, cfg, in_rx, out_tx, label.clone()).await {
        Ok(p) => p,
        Err(e) => {
            signalling.abort();
            let _ = rpc.call("stop_camera_preview", json!({ "client_id": CLIENT_ID })).await;
            return Err(e);
        }
    };
    // 5. Its sound (the microphone; nothing is played on the vacuum).
    if let Err(e) = rpc.call("start_voice_chat", json!({ "record": true, "play": false })).await {
        debug!(camera = %label, "no sound from the vacuum: {e}");
    }
    Ok(Box::new(Preview {
        rtc: RtcStream {
            peer,
            signalling,
            bye: None,
            label,
        },
        rpc,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_home_network_candidates() {
        assert!(lan_candidate("candidate:1 1 udp 2122260223 192.168.1.40 50000 typ host"));
        assert!(lan_candidate("a=candidate:1 1 udp 1 10.0.0.9 5 typ host"));
        assert!(!lan_candidate(
            "candidate:2 1 udp 1686052607 203.0.113.9 50000 typ srflx raddr 0.0.0.0 rport 0"
        ));
        assert!(!lan_candidate("candidate:3 1 udp 41885439 198.51.100.7 3478 typ relay"));
        let sdp = "v=0\r\na=candidate:1 1 udp 1 192.168.1.40 5 typ host\r\na=candidate:2 1 udp 1 203.0.113.9 5 typ srflx\r\na=mid:0\r\n";
        let lan = lan_only(sdp);
        assert!(lan.contains("192.168.1.40") && !lan.contains("203.0.113.9"));
        assert_eq!(first_mid(sdp), "0");
    }
}
