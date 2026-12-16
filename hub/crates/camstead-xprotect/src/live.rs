//! A camera's live stream through the API Gateway's WebRTC (REST
//! signalling, XProtect 2023 R1 and later; a stream picked by its
//! reference id from 2023 R3; sound from the related microphone from 2025
//! R2): the gateway offers, the hub answers with its str0m client
//! (`camstead_cloudkeys::webrtc::rtc`, H.264 and Opus or G.711), the
//! candidates go both ways (the server's polled, as Milestone's sample
//! does), and the session's token is renewed before it runs out. The
//! gateway ends a session when its media stops, so dropping the stream is
//! the goodbye.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use camstead_cloudkeys::FeedError;
use camstead_cloudkeys::webrtc::rtc::{self, Role, RtcStream, SignalIn, SignalOut};
use tokio::sync::{mpsc, oneshot};
use tracing::debug;

use crate::api::{Error, Server, candidate_json};

/// The first `a=mid` of an SDP: the media the hub's candidates are for.
pub fn first_mid(sdp: &str) -> String {
    sdp.lines()
        .find_map(|l| l.trim().strip_prefix("a=mid:"))
        .map(|m| m.trim().to_string())
        .unwrap_or_else(|| "0".into())
}

/// Whether an offer carries sound to the hub (an audio line not refused).
pub fn offers_sound(sdp: &str) -> bool {
    let mut audio = false;
    let mut on = false;
    for l in sdp.lines().map(str::trim) {
        if let Some(m) = l.strip_prefix("m=") {
            if audio && on {
                return true;
            }
            audio = m.starts_with("audio ") && !m.starts_with("audio 0 ");
            on = true;
        } else if audio && (l == "a=inactive" || l == "a=recvonly") {
            on = false;
        }
    }
    audio && on
}

/// A started session: the stream and whether its offer had sound.
pub struct Live {
    pub stream: RtcStream,
    pub sound: bool,
}

/// Starts a session for `camera`'s `stream` and answers it.
pub async fn start(
    server: Arc<Server>,
    camera: String,
    stream: Option<String>,
    first_frame: Duration,
    label: String,
) -> Result<Live, FeedError> {
    let session = server.start_session(&camera, stream.as_deref(), true).await?;
    let sound = offers_sound(&session.offer);
    let mid = first_mid(&session.offer);
    let loopback = rtc::is_loopback(&server.endpoint().base());
    let (in_tx, in_rx) = mpsc::channel::<SignalIn>(64);
    let (out_tx, mut out_rx) = mpsc::channel::<SignalOut>(64);
    let (bye_tx, mut bye_rx) = oneshot::channel::<()>();
    in_tx
        .send(SignalIn::Offer {
            sdp: session.offer.clone(),
            id: 0,
        })
        .await
        .map_err(|_| FeedError::Camera("the live view's signalling closed".into()))?;
    let timing = server.timing();
    let task_label = label.clone();
    let signalling = tokio::spawn(async move {
        let id = session.id;
        let started = tokio::time::Instant::now();
        let mut poll = tokio::time::interval(timing.candidates_every);
        let mut seen: HashSet<String> = HashSet::new();
        let renew_at = |until: Option<tokio::time::Instant>| {
            until.map_or(tokio::time::Instant::now() + Duration::from_secs(300), |u| {
                u.checked_sub(timing.renew_before / 2).unwrap_or(u)
            })
        };
        let mut renew = renew_at(server.token_until().await);
        let ended = |why: String| {
            let tx = in_tx.clone();
            async move {
                let _ = tx.send(SignalIn::Ended(why)).await;
            }
        };
        // The client stops sending once it has answered and given its
        // candidates; the task lasts until the stream ends (its goodbye,
        // or its drop).
        let mut out_open = true;
        loop {
            tokio::select! {
                _ = &mut bye_rx => return,
                o = out_rx.recv(), if out_open => match o {
                    Some(SignalOut::Answer { sdp, .. }) => {
                        if let Err(e) = server.answer(&id, &sdp).await {
                            ended(format!("XProtect didn't take the answer: {e}")).await;
                            return;
                        }
                    }
                    Some(SignalOut::Candidate(c)) => {
                        if let Err(e) = server.send_candidates(&id, &[candidate_json(&c, &mid)]).await {
                            debug!(camera = %task_label, "XProtect: a candidate: {e}");
                        }
                    }
                    Some(SignalOut::Offer(_)) => {}
                    None => out_open = false,
                },
                _ = poll.tick(), if started.elapsed() < timing.candidates_for => {
                    match server.candidates(&id).await {
                        Ok(lines) => {
                            for line in lines {
                                if seen.insert(line.clone()) {
                                    let _ = in_tx.send(SignalIn::Candidate(line)).await;
                                }
                            }
                        }
                        Err(e) => debug!(camera = %task_label, "XProtect: the server's candidates: {e}"),
                    }
                }
                () = tokio::time::sleep_until(renew) => {
                    match server.renew_session(&id).await {
                        Ok(()) => debug!(camera = %task_label, "XProtect: the session's token renewed"),
                        Err(Error::Refused | Error::Held(_)) => {
                            ended("XProtect refused the login".into()).await;
                            return;
                        }
                        Err(e) => debug!(camera = %task_label, "XProtect: renewing the session's token: {e}"),
                    }
                    renew = renew_at(server.token_until().await).max(tokio::time::Instant::now() + Duration::from_secs(5));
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
    match rtc::start(Role::Answer, cfg, in_rx, out_tx, label.clone()).await {
        Ok(peer) => Ok(Live {
            stream: RtcStream {
                peer,
                signalling,
                bye: Some(bye_tx),
                label,
            },
            sound,
        }),
        Err(e) => {
            signalling.abort();
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_an_offer_says() {
        let both = "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\na=mid:0\r\na=sendonly\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=mid:1\r\na=sendonly\r\n";
        assert_eq!(first_mid(both), "0");
        assert!(offers_sound(both));
        let refused = "v=0\r\nm=video 9 UDP 96\r\na=mid:v\r\nm=audio 0 UDP 0\r\na=mid:a\r\n";
        assert_eq!(first_mid(refused), "v");
        assert!(!offers_sound(refused));
        let inactive = "v=0\r\nm=audio 9 UDP 111\r\na=inactive\r\nm=video 9 UDP 96\r\n";
        assert!(!offers_sound(inactive));
        assert!(!offers_sound("v=0\r\nm=video 9 UDP 96\r\n"));
    }
}
