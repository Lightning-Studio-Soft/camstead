//! The fakes' WebRTC sender (str0m, feature `testing`): a camera as
//! SimpliSafe's LiveKit server forwards it (the sender offers) or a
//! Kinesis master (it answers). It sends ffmpeg's testsrc2 H.264 at 10
//! fps ([`crate::testing`]) and a 440 Hz Opus tone, asks nothing back,
//! and in relay-only mode takes packets only from the fake TURN server's
//! relayed addresses (as SimpliSafe's LiveKit servers are reached only
//! through their relay, by one client's account).

use std::collections::HashSet;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use str0m::change::{SdpAnswer, SdpOffer};
use str0m::format::Codec;
use str0m::media::{Direction, Frequency, MediaKind, MediaTime, Mid, Pt};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, Input, Output, RtcConfig};
use tokio::sync::{mpsc, oneshot};

use crate::VideoCodec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Offerer,
    Answerer,
}

#[derive(Debug)]
pub enum ToClient {
    Offer(String),
    Answer(String),
    Candidate(String),
}

#[derive(Debug)]
pub enum FromClient {
    Offer(String),
    Answer(String),
    Candidate(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// The client left (or the signalling closed).
    Client,
    /// The session's time ran out.
    Server,
    Failed,
}

/// What the sender counts.
pub trait Counter: Send + Sync {
    fn frames(&self, n: u64);
    fn sound(&self, n: u64);
}

const FPS: u64 = crate::testing::FPS as u64;

/// What a sender offers and how it ends, beyond [`sender`]'s defaults.
#[derive(Debug, Clone, Copy)]
pub struct Media {
    /// The offerer offers sound too (an XProtect session without its
    /// microphone offers video only).
    pub audio: bool,
    /// The session ends once the client's media connection is lost, as a
    /// server that ends a session when its UDP closes (XProtect's API
    /// Gateway); otherwise it lasts its time.
    pub end_on_disconnect: bool,
}

impl Default for Media {
    fn default() -> Self {
        Self {
            audio: true,
            end_on_disconnect: false,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn sender(
    side: Side,
    from: mpsc::Receiver<FromClient>,
    to: mpsc::Sender<ToClient>,
    stop: oneshot::Receiver<()>,
    lasts: Duration,
    relay_only: Option<Arc<Mutex<HashSet<SocketAddr>>>>,
    counter: Arc<dyn Counter>,
) -> Ended {
    sender_with(side, from, to, stop, lasts, relay_only, counter, Media::default()).await
}

/// [`sender`] with `media`'s choices.
#[allow(clippy::too_many_arguments)]
pub async fn sender_with(
    side: Side,
    mut from: mpsc::Receiver<FromClient>,
    to: mpsc::Sender<ToClient>,
    mut stop: oneshot::Receiver<()>,
    lasts: Duration,
    relay_only: Option<Arc<Mutex<HashSet<SocketAddr>>>>,
    counter: Arc<dyn Counter>,
    media: Media,
) -> Ended {
    let Ok(socket) = camstead_udp::bind("127.0.0.1:0").await else {
        return Ended::Failed;
    };
    let Ok(local) = socket.local_addr() else { return Ended::Failed };
    let mut rtc = RtcConfig::new()
        .clear_codecs()
        .enable_h264(true)
        .enable_opus(true, false)
        .build(Instant::now());
    let Ok(candidate) = Candidate::host(local, "udp") else {
        return Ended::Failed;
    };
    let cand = candidate.to_sdp_string();
    rtc.add_local_candidate(candidate);
    let add = |rtc: &mut str0m::Rtc, c: &str| {
        let line = c.trim().trim_start_matches("a=");
        if let Ok(cand) = Candidate::from_sdp_string(line) {
            rtc.add_remote_candidate(cand);
        }
    };
    // The offerer's own media get no `MediaAdded`: their mids, kept here.
    let mut own: Vec<(Mid, MediaKind)> = Vec::new();
    match side {
        Side::Offerer => {
            let mut change = rtc.sdp_api();
            own.push((
                change.add_media(MediaKind::Video, Direction::SendOnly, None, None, None),
                MediaKind::Video,
            ));
            if media.audio {
                own.push((
                    change.add_media(MediaKind::Audio, Direction::SendOnly, None, None, None),
                    MediaKind::Audio,
                ));
            }
            let Some((offer, pending)) = change.apply() else {
                return Ended::Failed;
            };
            if to.send(ToClient::Offer(offer.to_sdp_string())).await.is_err() {
                return Ended::Client;
            }
            let answer = loop {
                match tokio::time::timeout(Duration::from_secs(10), from.recv()).await {
                    Ok(Some(FromClient::Answer(a))) => break a,
                    Ok(Some(FromClient::Candidate(c))) => add(&mut rtc, &c),
                    Ok(Some(FromClient::Offer(_))) => {}
                    Ok(None) => return Ended::Client,
                    Err(_) => return Ended::Failed,
                }
            };
            let Ok(answer) = SdpAnswer::from_sdp_string(&answer) else {
                return Ended::Failed;
            };
            if rtc.sdp_api().accept_answer(pending, answer).is_err() {
                return Ended::Failed;
            }
        }
        Side::Answerer => {
            let offer = loop {
                match tokio::time::timeout(Duration::from_secs(10), from.recv()).await {
                    Ok(Some(FromClient::Offer(o))) => break o,
                    Ok(Some(FromClient::Candidate(c))) => add(&mut rtc, &c),
                    Ok(Some(FromClient::Answer(_))) => {}
                    Ok(None) => return Ended::Client,
                    Err(_) => return Ended::Failed,
                }
            };
            let Ok(offer) = SdpOffer::from_sdp_string(&offer) else {
                return Ended::Failed;
            };
            let Ok(answer) = rtc.sdp_api().accept_offer(offer) else {
                return Ended::Failed;
            };
            if to.send(ToClient::Answer(answer.to_sdp_string())).await.is_err() {
                return Ended::Client;
            }
        }
    }
    let _ = to.send(ToClient::Candidate(cand)).await;

    let aus = crate::testing::pattern(VideoCodec::H264);
    let keys: Vec<bool> = aus.iter().map(|a| crate::feed::is_keyframe(VideoCodec::H264, a)).collect();
    let mut video: Option<(Mid, Pt)> = None;
    let mut audio: Option<(Mid, Pt)> = None;
    for (mid, kind) in own {
        let want = if kind == MediaKind::Video { Codec::H264 } else { Codec::Opus };
        let pt = rtc
            .writer(mid)
            .and_then(|w| w.payload_params().find(|p| p.spec().codec == want).map(|p| p.pt()));
        match (kind, pt) {
            (MediaKind::Video, Some(pt)) => video = Some((mid, pt)),
            (_, Some(pt)) => audio = Some((mid, pt)),
            _ => {}
        }
    }
    let mut opus = opus::Encoder::new(48_000, opus::Channels::Mono, opus::Application::Audio).expect("an Opus encoder");
    let mut connected = false;
    let mut frame_tick = tokio::time::interval(Duration::from_millis(1000 / FPS));
    let mut audio_tick = tokio::time::interval(Duration::from_millis(20));
    let end_at = tokio::time::Instant::now() + lasts;
    let (mut frame, mut sent, mut tone, mut sound) = (0usize, 0u64, 0u64, 0u64);
    let mut buf = vec![0u8; 2048];
    let mut client_open = true;
    let mut lost = false;
    let ended = loop {
        if lost {
            break Ended::Client;
        }
        let wait = loop {
            match rtc.poll_output() {
                Ok(Output::Timeout(t)) => break t.saturating_duration_since(Instant::now()).min(Duration::from_millis(200)),
                Ok(Output::Transmit(t)) => {
                    let _ = socket.send_to(&t.contents, t.destination).await;
                }
                Ok(Output::Event(e)) => match e {
                    Event::Connected => connected = true,
                    Event::IceConnectionStateChange(str0m::IceConnectionState::Disconnected) if media.end_on_disconnect && connected => {
                        lost = true;
                    }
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
                        while !keys[frame % keys.len()] {
                            frame += 1;
                        }
                    }
                    _ => {}
                },
                Err(_) => return Ended::Failed,
            }
        };
        tokio::select! {
            _ = &mut stop => break Ended::Client,
            () = tokio::time::sleep_until(end_at) => break Ended::Server,
            m = from.recv(), if client_open => match m {
                Some(FromClient::Candidate(c)) => add(&mut rtc, &c),
                Some(_) => {}
                None => client_open = false,
            },
            r = socket.recv_from(&mut buf) => {
                let Ok((n, source)) = r else { break Ended::Failed };
                if let Some(allowed) = &relay_only
                    && !allowed.lock().unwrap().contains(&source)
                {
                    continue;
                }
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
                    let au = &aus[frame % aus.len()];
                    let ts = frame as u64 * 90_000 / FPS;
                    if w.write(pt, Instant::now(), MediaTime::from_90khz(ts), au.to_vec()).is_ok() {
                        sent += 1;
                        if sent.is_multiple_of(10) {
                            counter.frames(10);
                        }
                    }
                    frame += 1;
                }
            }
            _ = audio_tick.tick() => {
                if let (true, Some((mid, pt))) = (connected, audio)
                    && let Some(w) = rtc.writer(mid)
                {
                    let pcm: Vec<i16> = (0..960u64)
                        .map(|i| (8000.0 * (2.0 * std::f64::consts::PI * 440.0 * (tone + i) as f64 / 48_000.0).sin()) as i16)
                        .collect();
                    let mut out = vec![0u8; 1275];
                    if let Ok(n) = opus.encode(&pcm, &mut out) {
                        out.truncate(n);
                        if w.write(pt, Instant::now(), MediaTime::new(tone, Frequency::FORTY_EIGHT_KHZ), out).is_ok() {
                            sound += 1;
                            if sound.is_multiple_of(50) {
                                counter.sound(50);
                            }
                        }
                    }
                    tone += 960;
                }
            }
        }
    };
    rtc.disconnect();
    ended
}
