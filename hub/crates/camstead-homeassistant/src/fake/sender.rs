//! The fake's WebRTC sender, answering as Home Assistant's go2rtc does: an
//! answer without candidates (they follow as `candidate` events), then
//! `camstead_cloudkeys::testing`'s H.264 test pattern and a 440 Hz tone,
//! as Opus or G.711 A-law.

use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use str0m::change::SdpOffer;
use str0m::format::Codec;
use str0m::media::{Frequency, MediaKind, MediaTime, Mid, Pt};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, Input, Output, RtcConfig};
use tokio::net::UdpSocket;
use tokio::sync::oneshot;

use super::{Shared, Sound};

/// A session's answer (no candidates), its candidates, and how to end it.
pub struct Answer {
    pub sdp: String,
    pub candidates: Vec<String>,
    pub stop: oneshot::Sender<()>,
}

/// The answer without its candidate lines (go2rtc's has none).
pub fn without_candidates(sdp: &str) -> (String, Vec<String>) {
    let mut out = String::new();
    let mut candidates = Vec::new();
    for line in sdp.lines() {
        let line = line.trim_end_matches('\r');
        if let Some(c) = line.strip_prefix("a=") {
            if c.starts_with("candidate:") {
                candidates.push(c.to_string());
                continue;
            }
            if c == "end-of-candidates" {
                continue;
            }
        }
        out.push_str(line);
        out.push_str("\r\n");
    }
    (out, candidates)
}

/// Answers `offer` and starts sending once the hub connects.
pub(crate) async fn start(s: Arc<Shared>, offer: &str, sound: Sound) -> Result<Answer, String> {
    let socket = camstead_udp::bind("127.0.0.1:0").await.map_err(|e| e.to_string())?;
    let local = socket.local_addr().map_err(|e| e.to_string())?;
    let mut rtc = RtcConfig::new()
        .clear_codecs()
        .enable_h264(true)
        .enable_opus(sound == Sound::Opus, false)
        .enable_pcma(sound == Sound::Pcma, false)
        .build(Instant::now());
    rtc.add_local_candidate(Candidate::host(local, "udp").map_err(|e| e.to_string())?);
    let offer = SdpOffer::from_sdp_string(offer).map_err(|e| format!("the offer: {e}"))?;
    let answer = rtc.sdp_api().accept_offer(offer).map_err(|e| format!("the offer: {e}"))?;
    let (sdp, candidates) = without_candidates(&answer.to_sdp_string());
    let (stop_tx, stop_rx) = oneshot::channel();
    tokio::spawn(run(s, rtc, socket, local, sound, stop_rx));
    Ok(Answer {
        sdp,
        candidates,
        stop: stop_tx,
    })
}

async fn run(
    s: Arc<Shared>,
    mut rtc: str0m::Rtc,
    socket: UdpSocket,
    local: std::net::SocketAddr,
    sound: Sound,
    mut stop: oneshot::Receiver<()>,
) {
    let aus: Vec<(Bytes, bool)> = camstead_cloudkeys::testing::pattern(camstead_cloudkeys::VideoCodec::H264)
        .into_iter()
        .map(|au| {
            let key = camstead_cloudkeys::feed::is_keyframe(camstead_cloudkeys::VideoCodec::H264, &au);
            (au, key)
        })
        .collect();
    let fps = u64::from(camstead_cloudkeys::testing::FPS);
    let mut video: Option<(Mid, Pt)> = None;
    let mut audio: Option<(Mid, Pt)> = None;
    let mut encoder: Option<opus::Encoder> = None;
    let mut connected = false;
    let mut frame_tick = tokio::time::interval(Duration::from_millis(1000 / fps));
    let mut audio_tick = tokio::time::interval(Duration::from_millis(20));
    let mut frame = 0usize;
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
                    Event::Connected => {
                        connected = true;
                        s.stat(|st| st.connected += 1);
                    }
                    Event::MediaAdded(m) => {
                        let want = match (m.kind, sound) {
                            (MediaKind::Video, _) => Codec::H264,
                            (_, Sound::Opus) => Codec::Opus,
                            (_, Sound::Pcma) => Codec::PCMA,
                        };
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
                        while !aus[frame % aus.len()].1 {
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
                    let (au, _) = &aus[frame % aus.len()];
                    let ts = frame as u64 * 90_000 / fps;
                    if w.write(pt, Instant::now(), MediaTime::from_90khz(ts), au.to_vec()).is_ok() {
                        s.stat(|st| st.frames_sent += 1);
                    }
                    frame += 1;
                }
            }
            _ = audio_tick.tick() => {
                if let (true, Some((mid, pt))) = (connected, audio)
                    && let Some(w) = rtc.writer(mid)
                {
                    match sound {
                        Sound::Opus => {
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
                        Sound::Pcma => {
                            let alaw: Vec<u8> = camstead_cloudkeys::testing::tone(8000, 20, tone)
                                .into_iter()
                                .map(camstead_cloudkeys::sound::alaw)
                                .collect();
                            let _ = w.write(pt, Instant::now(), MediaTime::new(tone, Frequency::EIGHT_KHZ), alaw);
                            tone += 160;
                        }
                    }
                }
            }
        }
    }
    rtc.disconnect();
    s.stat(|st| st.sessions_ended += 1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_lose_their_candidates_as_go2rtc_s() {
        let sdp = "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\na=candidate:1 1 udp 2130706431 127.0.0.1 5000 typ host\r\na=end-of-candidates\r\na=sendonly\r\n";
        let (out, c) = without_candidates(sdp);
        assert_eq!(c, ["candidate:1 1 udp 2130706431 127.0.0.1 5000 typ host"]);
        assert!(!out.contains("candidate") && out.contains("a=sendonly\r\n"));
    }
}
