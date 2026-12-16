//! One WebRTC session with a K2's camera: the hub's complete offer (video
//! only, its host candidate in it, no STUN or TURN: the printer is on the
//! home network), the printer's answer fixed (`api::fix_answer`), then
//! H.264 through `camstead_cloudkeys::webrtc::rtc`.

use std::time::Duration;

use camstead_cloudkeys::FeedError;
use camstead_cloudkeys::webrtc::rtc::{self, Role, RtcStream, SignalIn, SignalOut};
use tokio::sync::mpsc;
use tracing::debug;

use crate::api;

/// Starts a session with the printer at `base`.
pub async fn start(base: &str, label: &str, first_frame: Duration, request: Duration) -> Result<RtcStream, FeedError> {
    let (in_tx, in_rx) = mpsc::channel(16);
    let (out_tx, mut out_rx) = mpsc::channel(16);
    let base_owned = base.to_string();
    let who = label.to_string();
    let signalling = tokio::spawn(async move {
        while let Some(m) = out_rx.recv().await {
            match m {
                SignalOut::Offer(sdp) => {
                    let answer = match api::exchange(&base_owned, &sdp, request).await {
                        Ok(a) => SignalIn::Answer(a),
                        Err(e) => SignalIn::Ended(format!("the printer's camera: {e}")),
                    };
                    if in_tx.send(answer).await.is_err() {
                        return;
                    }
                }
                // The offer carried them: nothing is trickled.
                SignalOut::Candidate(_) | SignalOut::Answer { .. } => {}
            }
        }
        debug!(camera = %who, "the printer's signalling ended");
    });
    let cfg = rtc::Config {
        ice: Vec::new(),
        loopback: rtc::is_loopback(base),
        first_frame,
        data_channel: false,
        audio: false,
    };
    match rtc::start(Role::Offer, cfg, in_rx, out_tx, label.to_string()).await {
        Ok(peer) => Ok(RtcStream {
            peer,
            signalling,
            bye: None,
            label: label.to_string(),
        }),
        Err(e) => {
            signalling.abort();
            Err(e)
        }
    }
}
