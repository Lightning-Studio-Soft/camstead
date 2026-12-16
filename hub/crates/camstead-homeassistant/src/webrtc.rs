//! Live video from Home Assistant over WebRTC (Home Assistant 2024.11 and
//! later): the hub is the WebRTC client (str0m), Home Assistant's camera
//! (its own WebRTC, or go2rtc's for any camera with a stream) the sender.
//!
//! The offer carries every candidate of the hub's (no trickle from this
//! side), receive-only audio and video and an `app` data channel (go2rtc's
//! own client sends one: Nest cameras in Home Assistant want it), and goes
//! as `camera/webrtc/offer` on the WebSocket. Home Assistant answers with
//! events on that subscription: `session`, then `answer` (go2rtc's has no
//! candidates), then each of its `candidate`s, or `error`. The session
//! lives as long as the subscription: dropping it (unsubscribing) or the
//! WebSocket closing ends it.
//!
//! Offered: H.264 and H.265 (the camera's own codec passes through
//! go2rtc), and G.711 A-law, µ-law and Opus for sound (Home Assistant
//! adds an Opus copy of AAC sound for WebRTC).

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use camstead_cloudkeys::VideoCodec;
use camstead_core::driver::DriverError;
use serde_json::{Value, json};
use str0m::change::SdpAnswer;
use str0m::format::Codec;
use str0m::media::{Direction, KeyframeRequestKind, MediaKind, Mid};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc, RtcConfig};
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, oneshot, watch};
use tracing::{debug, info};

use crate::client::{Error, Server};
use crate::live::{Call, Sample, Sound};
use crate::ws::Subscription;

const KEYFRAME_EVERY: Duration = Duration::from_secs(4);

#[derive(Debug, Clone)]
pub struct CallConfig {
    /// How long Home Assistant may take to answer the offer.
    pub answer: Duration,
    /// How long the first picture may take (under the 20 s the media
    /// engine gives a frame source to open).
    pub first_frame: Duration,
}

impl Default for CallConfig {
    fn default() -> Self {
        Self {
            answer: Duration::from_secs(10),
            first_frame: Duration::from_secs(15),
        }
    }
}

/// The address the hub reaches `host` from (no packet is sent).
async fn local_ip_toward(host: &str, port: u16) -> IpAddr {
    let probe = async {
        let target = tokio::net::lookup_host((host, port)).await.ok()?.find(SocketAddr::is_ipv4)?;
        if target.ip().is_loopback() {
            return Some(IpAddr::V4(Ipv4Addr::LOCALHOST));
        }
        let s = camstead_udp::bind("0.0.0.0:0").await.ok()?;
        s.connect(target).await.ok()?;
        s.local_addr().ok().map(|a| a.ip())
    };
    probe.await.unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
}

/// Starts a WebRTC stream from `entity`.
pub async fn start(server: Arc<Server>, entity: String, cfg: &CallConfig) -> Result<Call, DriverError> {
    let ep = server.endpoint().clone();
    let local_ip = local_ip_toward(&ep.host, ep.port).await;
    let socket = camstead_udp::bind(SocketAddr::new(local_ip, 0))
        .await
        .map_err(|e| DriverError::Other(format!("a UDP socket for live view: {e}")))?;
    let local = socket.local_addr().map_err(|e| DriverError::Other(e.to_string()))?;
    let mut rtc = RtcConfig::new()
        .clear_codecs()
        .enable_h264(true)
        .enable_h265(true)
        .enable_pcma(true, false)
        .enable_pcmu(true, false)
        .enable_opus(true, false)
        .build(Instant::now());
    if let Ok(c) = Candidate::host(local, "udp") {
        rtc.add_local_candidate(c);
    }
    let mut change = rtc.sdp_api();
    let audio = change.add_media(MediaKind::Audio, Direction::RecvOnly, None, None, None);
    let video = change.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None);
    change.add_channel("app".to_string());
    let (offer, pending) = change.apply().ok_or_else(|| DriverError::Other("no offer to make".into()))?;
    let conn = server.conn().await?;
    let mut sub = conn
        .subscribe(json!({ "type": "camera/webrtc/offer", "entity_id": entity, "offer": offer.to_sdp_string() }))
        .await
        .map_err(|e| match e {
            Error::Command { code, message } if code.contains("webrtc") => {
                DriverError::Unsupported(format!("Home Assistant has no WebRTC for this camera ({message})"))
            }
            e => e.into(),
        })?;
    // Its session, its answer, and maybe candidates before the media starts.
    let deadline = tokio::time::Instant::now() + cfg.answer;
    let mut session = None;
    let mut early = Vec::new();
    let answer = loop {
        let ev = tokio::time::timeout_at(deadline, sub.next())
            .await
            .map_err(|_| DriverError::Offline("Home Assistant didn't answer the WebRTC offer in time".into()))?
            .ok_or_else(|| DriverError::Offline("Home Assistant's WebSocket closed during the offer".into()))?;
        match ev["type"].as_str() {
            Some("session") => session = ev["session_id"].as_str().map(str::to_string),
            Some("answer") => break ev["answer"].as_str().unwrap_or_default().to_string(),
            Some("candidate") => early.push(ev),
            Some("error") => return Err(offer_error(&ev)),
            _ => {}
        }
    };
    let answer =
        SdpAnswer::from_sdp_string(&answer).map_err(|e| DriverError::Other(format!("Home Assistant's answer didn't read: {e}")))?;
    rtc.sdp_api()
        .accept_answer(pending, answer)
        .map_err(|e| DriverError::Other(format!("Home Assistant's answer: {e}")))?;
    for ev in &early {
        add_candidate(&mut rtc, ev);
    }
    info!(camera = %entity, local = %local, session = session.is_some(), "live view through Home Assistant: WebRTC");
    let (tx, rx) = mpsc::channel(256);
    let (ended_tx, ended_rx) = watch::channel(None);
    let (stop_tx, stop_rx) = oneshot::channel();
    let run = Run {
        rtc,
        socket,
        local,
        video,
        audio,
        tx,
        params: Params::default(),
        first_frame: cfg.first_frame,
        video_base: None,
        audio_base: None,
        waiting_keyframe: true,
    };
    tokio::spawn(async move {
        let reason = run.drive(stop_rx, sub).await;
        info!(camera = %entity, %reason, "live view through Home Assistant ended");
        let _ = ended_tx.send(Some(reason));
    });
    Ok(Call {
        samples: rx,
        ended: ended_rx,
        stop: stop_tx,
    })
}

fn offer_error(ev: &Value) -> DriverError {
    let code = ev["code"].as_str().unwrap_or_default();
    let message = ev["message"].as_str().unwrap_or_default();
    DriverError::Offline(format!("Home Assistant's WebRTC: {code}: {message}"))
}

/// A `candidate` event's candidate, added (an empty one ends them).
fn add_candidate(rtc: &mut Rtc, ev: &Value) {
    let raw = ev["candidate"]["candidate"]
        .as_str()
        .or_else(|| ev["candidate"].as_str())
        .unwrap_or_default();
    let raw = raw.trim().trim_start_matches("a=");
    if raw.is_empty() {
        return;
    }
    // Only UDP: the hub speaks no ICE over TCP.
    if !raw.split_whitespace().nth(2).is_some_and(|t| t.eq_ignore_ascii_case("udp")) {
        return;
    }
    match Candidate::from_sdp_string(raw) {
        Ok(c) => rtc.add_remote_candidate(c),
        Err(e) => debug!("a candidate from Home Assistant didn't read: {e}"),
    }
}

struct Run {
    rtc: Rtc,
    socket: UdpSocket,
    local: SocketAddr,
    video: Mid,
    audio: Mid,
    tx: mpsc::Sender<Sample>,
    params: Params,
    first_frame: Duration,
    video_base: Option<u64>,
    audio_base: Option<u64>,
    waiting_keyframe: bool,
}

impl Run {
    async fn drive(mut self, mut stop: oneshot::Receiver<()>, mut sub: Subscription) -> String {
        let started = tokio::time::Instant::now();
        let mut keyframes = tokio::time::interval(KEYFRAME_EVERY);
        let mut buf = vec![0u8; 2048];
        let mut got_video = false;
        let reason = loop {
            let wait = match self.flush().await {
                Ok(w) => w,
                Err(why) => break why,
            };
            tokio::select! {
                _ = &mut stop => break "nobody watches".to_string(),
                ev = sub.next() => match ev {
                    Some(ev) => match ev["type"].as_str() {
                        Some("candidate") => add_candidate(&mut self.rtc, &ev),
                        Some("error") => break offer_error(&ev).to_string(),
                        _ => {}
                    },
                    None => break "Home Assistant's WebSocket closed".to_string(),
                },
                r = self.socket.recv_from(&mut buf) => match r {
                    Ok((n, source)) => {
                        let Ok(contents) = buf[..n].try_into() else { continue };
                        let input = Input::Receive(Instant::now(), Receive {
                            proto: Protocol::Udp,
                            source,
                            destination: self.local,
                            contents,
                        });
                        if let Err(e) = self.rtc.handle_input(input) {
                            debug!("rtc input: {e}");
                        }
                    }
                    Err(e) => break format!("the UDP socket: {e}"),
                },
                _ = tokio::time::sleep(wait) => {
                    if let Err(e) = self.rtc.handle_input(Input::Timeout(Instant::now())) {
                        break format!("rtc: {e}");
                    }
                }
                _ = keyframes.tick() => {
                    if got_video {
                        self.ask_keyframe();
                    } else if started.elapsed() > self.first_frame {
                        break "no picture came".into();
                    }
                }
            }
            if !got_video && self.video_base.is_some() {
                got_video = true;
            }
            if self.tx.is_closed() {
                break "nobody watches".into();
            }
        };
        self.rtc.disconnect();
        // Unsubscribing ends Home Assistant's session.
        drop(sub);
        reason
    }

    async fn flush(&mut self) -> Result<Duration, String> {
        loop {
            match self.rtc.poll_output() {
                Ok(Output::Timeout(t)) => return Ok(t.saturating_duration_since(Instant::now()).min(Duration::from_millis(500))),
                Ok(Output::Transmit(t)) => {
                    let _ = self.socket.send_to(&t.contents, t.destination).await;
                }
                Ok(Output::Event(e)) => self.event(e)?,
                Err(e) => return Err(format!("rtc: {e}")),
            }
        }
    }

    fn event(&mut self, e: Event) -> Result<(), String> {
        match e {
            Event::Connected => debug!("connected to Home Assistant's WebRTC"),
            Event::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                return Err("the WebRTC connection to Home Assistant was lost".into());
            }
            Event::MediaData(d) if d.mid == self.video => {
                let codec = match d.params.spec().codec {
                    Codec::H264 => VideoCodec::H264,
                    Codec::H265 => VideoCodec::H265,
                    _ => return Ok(()),
                };
                if !d.contiguous && !self.waiting_keyframe {
                    self.waiting_keyframe = true;
                    self.ask_keyframe();
                }
                let (data, keyframe) = self.params.with_params(codec, &d.data);
                if self.waiting_keyframe && !keyframe {
                    return Ok(());
                }
                self.waiting_keyframe = false;
                let t = d.time.numer();
                let base = *self.video_base.get_or_insert(t);
                let _ = self.tx.try_send(Sample::Video {
                    codec,
                    data,
                    keyframe,
                    ts90k: t.wrapping_sub(base),
                });
            }
            Event::MediaData(d) if d.mid == self.audio => {
                if self.video_base.is_none() {
                    return Ok(());
                }
                let spec = d.params.spec();
                let sound = match spec.codec {
                    Codec::Opus => Sound::Opus {
                        channels: spec.channels.unwrap_or(2),
                    },
                    Codec::PCMA => Sound::Pcma,
                    Codec::PCMU => Sound::Pcmu,
                    _ => return Ok(()),
                };
                let rate = u64::from(spec.clock_rate.get()).max(1);
                let t = d.time.numer();
                let base = *self.audio_base.get_or_insert(t);
                let _ = self.tx.try_send(Sample::Audio {
                    sound,
                    data: Arc::from(&d.data[..]),
                    ts_ms: t.wrapping_sub(base) * 1000 / rate,
                });
            }
            _ => {}
        }
        Ok(())
    }

    fn ask_keyframe(&mut self) {
        if let Some(mut w) = self.rtc.writer(self.video) {
            for kind in [KeyframeRequestKind::Pli, KeyframeRequestKind::Fir] {
                if w.is_request_keyframe_possible(kind) {
                    let _ = w.request_keyframe(None, kind);
                    return;
                }
            }
        }
    }
}

/// Keeps a stream's parameter sets and puts them before a keyframe that
/// came without them.
#[derive(Default)]
pub struct Params {
    sets: Vec<(u8, Vec<u8>)>,
}

impl Params {
    /// The access unit, with the stream's parameter sets before a keyframe
    /// that came without them; and whether it's a keyframe a decoder can
    /// start from.
    pub fn with_params(&mut self, codec: VideoCodec, au: &[u8]) -> (Arc<[u8]>, bool) {
        let (needed, is_key): (&[u8], fn(u8) -> bool) = match codec {
            VideoCodec::H264 => (&[7, 8], |t| t == 5),
            VideoCodec::H265 => (&[32, 33, 34], |t| (16..=21).contains(&t)),
        };
        let mut key = false;
        let mut have: Vec<u8> = Vec::new();
        for nal in camstead_cloudkeys::feed::nals(au) {
            let t = camstead_cloudkeys::feed::nal_type(codec, nal);
            if is_key(t) {
                key = true;
            }
            if needed.contains(&t) {
                have.push(t);
                self.sets.retain(|(k, _)| *k != t);
                self.sets.push((t, nal.to_vec()));
            }
        }
        let complete = needed.iter().all(|t| have.contains(t));
        if !key || complete {
            return (Arc::from(au), key && complete);
        }
        if !needed.iter().all(|t| self.sets.iter().any(|(k, _)| k == t)) {
            return (Arc::from(au), false);
        }
        let mut out = Vec::with_capacity(au.len() + 256);
        for t in needed {
            if let Some((_, p)) = self.sets.iter().find(|(k, _)| k == t) {
                out.extend_from_slice(&[0, 0, 0, 1]);
                out.extend_from_slice(p);
            }
        }
        out.extend_from_slice(au);
        (out.into(), true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_keyframe_without_its_parameter_sets_gets_them() {
        let mut p = Params::default();
        let first = [0, 0, 0, 1, 0x67, 1, 0, 0, 0, 1, 0x68, 2, 0, 0, 0, 1, 0x65, 3];
        assert!(p.with_params(VideoCodec::H264, &first).1);
        let (with, key) = p.with_params(VideoCodec::H264, &[0, 0, 0, 1, 0x65, 4]);
        assert!(key);
        let kinds: Vec<u8> = camstead_cloudkeys::feed::nals(&with).iter().map(|n| n[0] & 0x1f).collect();
        assert_eq!(kinds, [7, 8, 5]);
        assert!(!p.with_params(VideoCodec::H264, &[0, 0, 0, 1, 0x41, 5]).1);
        // H.265: VPS, SPS, PPS before an IDR.
        let mut h = Params::default();
        let nal = |t: u8| [0u8, 0, 0, 1, t << 1, 1, 9];
        let full: Vec<u8> = [nal(32), nal(33), nal(34), nal(19)].concat();
        assert!(h.with_params(VideoCodec::H265, &full).1);
        let (with, key) = h.with_params(VideoCodec::H265, &nal(19));
        assert!(key);
        assert_eq!(camstead_cloudkeys::feed::nals(&with).len(), 4);
    }

    #[test]
    fn the_offer_receives_audio_and_video_with_every_codec_and_a_data_channel() {
        let mut rtc = RtcConfig::new()
            .clear_codecs()
            .enable_h264(true)
            .enable_h265(true)
            .enable_pcma(true, false)
            .enable_pcmu(true, false)
            .enable_opus(true, false)
            .build(Instant::now());
        rtc.add_local_candidate(Candidate::host("127.0.0.1:40000".parse().unwrap(), "udp").unwrap());
        let mut change = rtc.sdp_api();
        change.add_media(MediaKind::Audio, Direction::RecvOnly, None, None, None);
        change.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None);
        change.add_channel("app".to_string());
        let sdp = change.apply().unwrap().0.to_sdp_string();
        for want in [
            "H264/90000",
            "H265/90000",
            "PCMA/8000",
            "PCMU/8000",
            "opus/48000",
            "m=application",
            "a=candidate",
            "a=recvonly",
        ] {
            assert!(sdp.contains(want), "{want} in {sdp}");
        }
    }

    #[test]
    fn candidates_from_events() {
        let mut rtc = RtcConfig::new().build(Instant::now());
        add_candidate(
            &mut rtc,
            &json!({ "type": "candidate", "candidate": { "candidate": "candidate:1 1 udp 2130706431 127.0.0.1 5000 typ host", "sdpMLineIndex": 0 } }),
        );
        add_candidate(
            &mut rtc,
            &json!({ "type": "candidate", "candidate": { "candidate": "candidate:2 1 tcp 1 127.0.0.1 18555 typ host tcptype passive" } }),
        );
        add_candidate(&mut rtc, &json!({ "type": "candidate", "candidate": { "candidate": "" } }));
    }
}
