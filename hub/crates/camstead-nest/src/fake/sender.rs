//! The fake's WebRTC media server: one str0m sender per stream, its
//! answer written the way Google's is (ICE lite, candidates without a
//! foundation, `sendrecv` on audio and video, the old data channel line;
//! Home Assistant issue 135785's), then the test pattern and an Opus tone.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use str0m::change::SdpOffer;
use str0m::format::Codec;
use str0m::media::{Frequency, MediaKind, MediaTime, Mid, Pt};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, Input, Output, RtcConfig};
use tokio::net::UdpSocket;
use tokio::sync::oneshot;

use super::Shared;

/// A stream's answer, and how to end it.
pub struct Answer {
    pub sdp: String,
    pub stop: oneshot::Sender<()>,
}

type Refusal = (StatusCode, &'static str, String);

/// Checks the offer as Google does: audio, video and a data channel, in
/// that order; audio receive only.
pub fn check_offer(offer: &str) -> Result<(), Refusal> {
    let kinds: Vec<&str> = offer
        .lines()
        .filter_map(|l| l.strip_prefix("m="))
        .filter_map(|l| l.split_whitespace().next())
        .collect();
    if kinds != ["audio", "video", "application"] {
        return Err((
            StatusCode::BAD_REQUEST,
            "INVALID_ARGUMENT",
            "Invalid offer SDP: Offer must contain each of audio, video and application m lines in that order.".into(),
        ));
    }
    let audio: String = offer.split("m=").find(|s| s.starts_with("audio")).unwrap_or_default().to_string();
    if !audio.lines().any(|l| l.trim() == "a=recvonly") {
        return Err((
            StatusCode::FORBIDDEN,
            "PERMISSION_DENIED",
            "Invalid offer SDP: audio must be recvonly.".into(),
        ));
    }
    if !offer.ends_with('\n') {
        return Err((StatusCode::BAD_REQUEST, "INVALID_ARGUMENT", "Invalid offer SDP.".into()));
    }
    Ok(())
}

/// str0m's answer, written as Google writes one.
pub fn googleify(answer: &str) -> String {
    let mut out = String::new();
    for line in answer.lines() {
        let line = line.trim_end_matches('\r');
        let line = if let Some(rest) = line.strip_prefix("a=candidate:") {
            // Drop the foundation: `a=candidate: 1 udp …`.
            let rest = rest.split_once(' ').map_or("", |(_, r)| r);
            format!("a=candidate: {rest}")
        } else if line == "a=sendonly" {
            "a=sendrecv".into()
        } else if line.starts_with("m=application ") {
            "m=application 9 DTLS/SCTP 5000".into()
        } else if line.starts_with("a=sctp-port:") {
            "a=sctpmap:5000 webrtc-datachannel 1024".into()
        } else {
            line.to_string()
        };
        out.push_str(&line);
        out.push_str("\r\n");
    }
    out
}

/// Answers `offer` and starts sending once the hub connects.
pub(crate) async fn start(s: Arc<Shared>, offer: &str) -> Result<Answer, Refusal> {
    check_offer(offer)?;
    let internal = |m: &str| (StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL", m.to_string());
    let socket = camstead_udp::bind("127.0.0.1:0").await.map_err(|_| internal("no socket"))?;
    let local = socket.local_addr().map_err(|_| internal("no address"))?;
    let mut rtc = RtcConfig::new()
        .set_ice_lite(true)
        .clear_codecs()
        .enable_h264(true)
        .enable_opus(true, false)
        .build(Instant::now());
    let candidate = Candidate::host(local, "udp").map_err(|_| internal("no candidate"))?;
    rtc.add_local_candidate(candidate);
    let offer =
        SdpOffer::from_sdp_string(offer).map_err(|e| (StatusCode::BAD_REQUEST, "INVALID_ARGUMENT", format!("Invalid offer SDP: {e}")))?;
    let answer = rtc
        .sdp_api()
        .accept_offer(offer)
        .map_err(|e| (StatusCode::BAD_REQUEST, "INVALID_ARGUMENT", format!("Invalid offer SDP: {e}")))?;
    let sdp = googleify(&answer.to_sdp_string());
    let (stop_tx, stop_rx) = oneshot::channel();
    tokio::spawn(run(s, rtc, socket, local, stop_rx));
    Ok(Answer { sdp, stop: stop_tx })
}

async fn run(s: Arc<Shared>, mut rtc: str0m::Rtc, socket: UdpSocket, local: std::net::SocketAddr, mut stop: oneshot::Receiver<()>) {
    let mut video: Option<(Mid, Pt)> = None;
    let mut audio: Option<(Mid, Pt)> = None;
    let mut encoder: Option<opus::Encoder> = None;
    let mut connected = false;
    let mut frame_tick = tokio::time::interval(Duration::from_millis(1000 / u64::from(s.opts.fps.max(1))));
    let mut audio_tick = tokio::time::interval(Duration::from_millis(20));
    let mut frame = 0usize;
    let mut sent = 0u64;
    let mut tone = 0u64;
    let mut buf = vec![0u8; 2048];
    loop {
        let wait = loop {
            match rtc.poll_output() {
                Ok(Output::Timeout(t)) => break t.saturating_duration_since(Instant::now()).min(Duration::from_millis(200)),
                Ok(Output::Transmit(t)) => {
                    let _ = socket.send_to(&t.contents, t.destination).await;
                }
                Ok(Output::Event(e)) => match e {
                    Event::Connected => connected = true,
                    Event::MediaAdded(m) => {
                        let want = if m.kind == MediaKind::Video { Codec::H264 } else { Codec::Opus };
                        let pt = rtc
                            .writer(m.mid)
                            .and_then(|w| w.payload_params().find(|p| p.spec().codec == want).map(|p| p.pt()));
                        if let Some(pt) = pt {
                            if m.kind == MediaKind::Video {
                                video = Some((m.mid, pt));
                            } else {
                                audio = Some((m.mid, pt));
                            }
                        }
                    }
                    Event::KeyframeRequest(_) => {
                        // From the pattern's next keyframe (it carries its
                        // parameter sets, as Google's do for a FIR).
                        while !s.aus[frame % s.aus.len()].1 {
                            frame += 1;
                        }
                    }
                    _ => {}
                },
                Err(_) => return,
            }
        };
        tokio::select! {
            _ = &mut stop => break,
            r = socket.recv_from(&mut buf) => {
                let Ok((n, source)) = r else { break };
                let Ok(contents) = buf[..n].try_into() else { continue };
                let _ = rtc.handle_input(Input::Receive(Instant::now(), Receive { proto: Protocol::Udp, source, destination: local, contents }));
            }
            _ = tokio::time::sleep(wait) => {
                let _ = rtc.handle_input(Input::Timeout(Instant::now()));
            }
            _ = frame_tick.tick() => {
                if let (true, Some((mid, pt))) = (connected, video)
                    && let Some(w) = rtc.writer(mid)
                {
                    let (au, _) = &s.aus[frame % s.aus.len()];
                    let ts = frame as u64 * 90_000 / u64::from(s.opts.fps.max(1));
                    if w.write(pt, Instant::now(), MediaTime::from_90khz(ts), au.clone()).is_ok() {
                        sent += 1;
                        if sent.is_multiple_of(15) {
                            s.stat(|st| st.frames_sent += 15);
                        }
                    }
                    frame += 1;
                }
            }
            _ = audio_tick.tick() => {
                if let (true, Some((mid, pt))) = (connected, audio)
                    && let Some(w) = rtc.writer(mid)
                {
                    // 20 ms of a 440 Hz tone, 48 kHz Opus.
                    let enc = encoder.get_or_insert_with(|| {
                        opus::Encoder::new(48_000, opus::Channels::Mono, opus::Application::Audio).expect("an Opus encoder")
                    });
                    let pcm: Vec<i16> = (0..960u64)
                        .map(|i| (8000.0 * (2.0 * std::f64::consts::PI * 440.0 * (tone + i) as f64 / 48_000.0).sin()) as i16)
                        .collect();
                    let mut out = vec![0u8; 1275];
                    if let Ok(n) = enc.encode(&pcm, &mut out) {
                        out.truncate(n);
                        let _ = w.write(pt, Instant::now(), MediaTime::new(tone, Frequency::FORTY_EIGHT_KHZ), out);
                    }
                    tone += 960;
                }
            }
        }
    }
    rtc.disconnect();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offers_are_checked_as_google_does() {
        let good = "v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=recvonly\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\na=recvonly\r\nm=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\n";
        assert!(check_offer(good).is_ok());
        let no_data = "v=0\r\nm=audio 9 X 111\r\na=recvonly\r\nm=video 9 X 96\r\n";
        assert_eq!(check_offer(no_data).unwrap_err().1, "INVALID_ARGUMENT");
        let talking = good.replacen("a=recvonly", "a=sendrecv", 1);
        assert_eq!(check_offer(&talking).unwrap_err().1, "PERMISSION_DENIED");
    }

    #[test]
    fn answers_look_like_google_s() {
        let str0m = "m=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=candidate:12345 1 udp 2130706431 127.0.0.1 5000 typ host\r\na=sendonly\r\nm=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\na=sctp-port:5000\r\n";
        let g = googleify(str0m);
        assert!(g.contains("a=candidate: 1 udp 2130706431 127.0.0.1 5000 typ host\r\n"), "{g}");
        assert!(g.contains("a=sendrecv") && g.contains("m=application 9 DTLS/SCTP 5000") && g.contains("a=sctpmap:5000"));
        // And the hub's fix reads it back.
        let fixed = crate::webrtc::fix_answer(&g);
        assert!(fixed.contains("a=candidate:1 1 udp 2130706431 127.0.0.1 5000 typ host") && fixed.contains("a=sendonly"));
    }
}
