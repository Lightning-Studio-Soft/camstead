//! The hub as a WebRTC client (str0m) of a maker camera's live view, for
//! both signalling paths: a server offers and the hub answers (SimpliSafe's
//! LiveKit) ([`Role::Answer`]); a Kinesis camera is the master and the
//! hub offers ([`Role::Offer`]). Receive only: H.264 video and Opus (or
//! G.711) sound, which become the feed's units (Opus as G.711 A-law, as the
//! media engine takes it).
//!
//! Candidates: the host one on the address the hub reaches the internet
//! from (the loopback for a fake on the loopback), the server-reflexive one
//! from the first STUN server that answers, and a relayed one from the
//! first UDP TURN server that allocates ([`super::turn`]). A keyframe is
//! asked for every 4 s while video comes.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use bytes::Bytes;
use str0m::change::{SdpAnswer, SdpOffer};
use str0m::format::Codec;
use str0m::media::{Direction, KeyframeRequestKind, MediaKind, Mid};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc, RtcConfig};
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tracing::{debug, info};

use super::IceServer;
use super::turn::{self, Relay};
use crate::session::MakerStream;
use crate::sound::OpusToAlaw;
use crate::{AudioCodec, AudioFormat, FeedError, Unit, VideoCodec};

const KEYFRAME_EVERY: Duration = Duration::from_secs(4);
const STUN_WAIT: Duration = Duration::from_millis(1500);
/// How long the server's offer may take after the hub joined.
const OFFER_WAIT: Duration = Duration::from_secs(10);

/// Who offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The hub offers (Kinesis: the camera is the master).
    Offer,
    /// The server offers (LiveKit's subscriber connection).
    Answer,
}

/// From the signalling channel to the session.
#[derive(Debug)]
pub enum SignalIn {
    /// The server's offer, and the id to answer it with.
    Offer {
        sdp: String,
        id: u32,
    },
    Answer(String),
    /// A remote candidate (`candidate:…`, with or without its prefix).
    Candidate(String),
    /// The signalling ended: why.
    Ended(String),
}

/// From the session to the signalling channel.
#[derive(Debug)]
pub enum SignalOut {
    Offer(String),
    Answer {
        sdp: String,
        id: u32,
    },
    /// A local candidate (`candidate:…`).
    Candidate(String),
}

#[derive(Debug, Clone)]
pub struct Config {
    pub ice: Vec<IceServer>,
    /// The server is on the loopback (the fake): candidates on it, no STUN.
    pub loopback: bool,
    /// How long the first picture may take (a battery camera wakes).
    pub first_frame: Duration,
    /// The offer carries a data channel (Kinesis masters may want one).
    pub data_channel: bool,
    /// The offer asks for sound too (a camera without any, a Creality
    /// printer's, answers a video-only offer: ADR 0093).
    pub audio: bool,
}

/// The address the hub reaches the internet from (no packet is sent).
pub async fn outbound_ip() -> IpAddr {
    let probe = async {
        let s = camstead_udp::bind("0.0.0.0:0").await.ok()?;
        s.connect("192.0.2.1:9").await.ok()?;
        s.local_addr().ok().map(|a| a.ip())
    };
    probe.await.unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
}

/// The public address a STUN server sees.
async fn stun_public(socket: &UdpSocket, server: &str) -> Option<SocketAddr> {
    let addr = tokio::time::timeout(STUN_WAIT, tokio::net::lookup_host(server))
        .await
        .ok()?
        .ok()?
        .find(SocketAddr::is_ipv4)?;
    let id = super::stun::new_id();
    socket.send_to(&super::stun::binding_request(id), addr).await.ok()?;
    let mut buf = [0u8; 512];
    let deadline = tokio::time::Instant::now() + STUN_WAIT;
    loop {
        let (n, from) = tokio::time::timeout_at(deadline, socket.recv_from(&mut buf)).await.ok()?.ok()?;
        if from != addr {
            continue;
        }
        let Some(p) = super::stun::Parsed::parse(&buf[..n]) else { continue };
        if p.id == id {
            return p.address(super::stun::attr::XOR_MAPPED_ADDRESS);
        }
    }
}

/// A live view in progress: its units until it ends. Dropping it ends it.
pub struct Peer {
    pub units: mpsc::Receiver<Unit>,
    pub ended: watch::Receiver<Option<String>>,
    stop: Option<oneshot::Sender<()>>,
    task: JoinHandle<()>,
}

impl Peer {
    pub fn stop(&mut self) {
        self.stop.take();
    }

    /// Waits a little for the session to end once stopped.
    pub async fn finished(&mut self) {
        let _ = tokio::time::timeout(Duration::from_secs(2), &mut self.task).await;
    }
}

/// Starts a session: gathers the candidates, then offers or waits for the
/// server's offer.
pub async fn start(
    role: Role,
    cfg: Config,
    sig_in: mpsc::Receiver<SignalIn>,
    sig_out: mpsc::Sender<SignalOut>,
    label: String,
) -> Result<Peer, FeedError> {
    let local_ip = if cfg.loopback {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    } else {
        outbound_ip().await
    };
    let socket = camstead_udp::bind(SocketAddr::new(local_ip, 0))
        .await
        .map_err(|e| FeedError::Camera(format!("a UDP socket for live view: {}", e.kind())))?;
    let local = socket.local_addr().map_err(|e| FeedError::Camera(e.to_string()))?;
    let mut rtc = RtcConfig::new()
        .clear_codecs()
        .enable_h264(true)
        .enable_opus(true, false)
        .enable_pcmu(true, false)
        .build(Instant::now());
    let mut candidates = Vec::new();
    if let Ok(c) = Candidate::host(local, "udp") {
        candidates.push(c.to_sdp_string());
        rtc.add_local_candidate(c);
    }
    if !cfg.loopback {
        for url in cfg.ice.iter().flat_map(|s| s.urls.iter()) {
            let Some(server) = turn::stun_server(url) else { continue };
            if let Some(public) = stun_public(&socket, &server).await {
                if public != local
                    && let Ok(c) = Candidate::server_reflexive(public, local, "udp")
                {
                    candidates.push(c.to_sdp_string());
                    rtc.add_local_candidate(c);
                }
                break;
            }
        }
    }
    let mut relay = None;
    for s in cfg.ice.iter().flat_map(|s| turn::udp_servers(&s.urls, &s.username, &s.credential)) {
        match Relay::allocate(&s, local_ip).await {
            Ok(r) => {
                if let Ok(c) = Candidate::relayed(r.relayed(), r.local().unwrap_or(local), "udp") {
                    candidates.push(c.to_sdp_string());
                    rtc.add_local_candidate(c);
                }
                relay = Some(r);
                break;
            }
            Err(e) => debug!(camera = %label, "a TURN server: {e}"),
        }
    }
    let mut sig_in = sig_in;
    let (video, audio) = match role {
        Role::Offer => {
            let mut change = rtc.sdp_api();
            let audio = cfg
                .audio
                .then(|| change.add_media(MediaKind::Audio, Direction::RecvOnly, None, None, None));
            let video = change.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None);
            if cfg.data_channel {
                change.add_channel("kvsDataChannel".to_string());
            }
            let (offer, pending) = change.apply().ok_or_else(|| FeedError::Camera("no offer to make".into()))?;
            sig_out
                .send(SignalOut::Offer(offer.to_sdp_string()))
                .await
                .map_err(|_| FeedError::CloudDown("the live view's signalling closed".into()))?;
            let answer = loop {
                match tokio::time::timeout(OFFER_WAIT, sig_in.recv()).await {
                    Err(_) => return Err(FeedError::Camera("the camera didn't answer the live view".into())),
                    Ok(None) => return Err(FeedError::CloudDown("the live view's signalling closed".into())),
                    Ok(Some(SignalIn::Answer(sdp))) => break sdp,
                    Ok(Some(SignalIn::Candidate(c))) => add_remote(&mut rtc, &c),
                    Ok(Some(SignalIn::Ended(why))) => return Err(FeedError::Camera(why)),
                    Ok(Some(SignalIn::Offer { .. })) => {}
                }
            };
            let answer =
                SdpAnswer::from_sdp_string(&answer).map_err(|e| FeedError::Camera(format!("the camera's answer didn't read: {e}")))?;
            rtc.sdp_api()
                .accept_answer(pending, answer)
                .map_err(|e| FeedError::Camera(format!("the camera's answer: {e}")))?;
            (Some(video), audio)
        }
        Role::Answer => {
            let (offer, id) = loop {
                match tokio::time::timeout(OFFER_WAIT, sig_in.recv()).await {
                    Err(_) => return Err(FeedError::Camera("the live view sent no offer".into())),
                    Ok(None) => return Err(FeedError::CloudDown("the live view's signalling closed".into())),
                    Ok(Some(SignalIn::Offer { sdp, id })) => break (sdp, id),
                    Ok(Some(SignalIn::Candidate(c))) => add_remote(&mut rtc, &c),
                    Ok(Some(SignalIn::Ended(why))) => return Err(FeedError::Camera(why)),
                    Ok(Some(SignalIn::Answer(_))) => {}
                }
            };
            let offer = SdpOffer::from_sdp_string(&offer).map_err(|e| FeedError::Camera(format!("the offer didn't read: {e}")))?;
            let answer = rtc
                .sdp_api()
                .accept_offer(offer)
                .map_err(|e| FeedError::Camera(format!("the offer: {e}")))?;
            sig_out
                .send(SignalOut::Answer {
                    sdp: answer.to_sdp_string(),
                    id,
                })
                .await
                .map_err(|_| FeedError::CloudDown("the live view's signalling closed".into()))?;
            (None, None)
        }
    };
    for c in candidates {
        let _ = sig_out.send(SignalOut::Candidate(c)).await;
    }
    info!(camera = %label, local = %local, relayed = relay.is_some(), "live view: WebRTC negotiated");
    let (tx, rx) = mpsc::channel(256);
    let (ended_tx, ended_rx) = watch::channel(None);
    let (stop_tx, stop_rx) = oneshot::channel();
    let run = Run {
        rtc,
        socket,
        local,
        relay,
        video,
        audio,
        tx,
        params: Params::default(),
        opus: None,
        first_frame: cfg.first_frame,
        video_base: None,
        audio_base: None,
        waiting_keyframe: true,
        label: label.clone(),
    };
    let task = tokio::spawn(async move {
        let reason = run.drive(sig_in, stop_rx).await;
        debug!(camera = %label, %reason, "the WebRTC session ended");
        let _ = ended_tx.send(Some(reason));
    });
    Ok(Peer {
        units: rx,
        ended: ended_rx,
        stop: Some(stop_tx),
        task,
    })
}

fn add_remote(rtc: &mut Rtc, c: &str) {
    let line = c.trim().trim_start_matches("a=");
    let line = line
        .strip_prefix("candidate:")
        .map(|r| format!("candidate:{r}"))
        .unwrap_or_else(|| format!("candidate:{line}"));
    // UDP only: the hub speaks no ICE over TCP.
    if !line.split_whitespace().nth(2).is_some_and(|t| t.eq_ignore_ascii_case("udp")) {
        return;
    }
    match Candidate::from_sdp_string(&line) {
        Ok(cand) => rtc.add_remote_candidate(cand),
        Err(e) => debug!("a remote candidate didn't read: {e}"),
    }
}

struct Run {
    rtc: Rtc,
    socket: UdpSocket,
    local: SocketAddr,
    relay: Option<Relay>,
    video: Option<Mid>,
    audio: Option<Mid>,
    tx: mpsc::Sender<Unit>,
    params: Params,
    opus: Option<OpusToAlaw>,
    first_frame: Duration,
    video_base: Option<u64>,
    audio_base: Option<u64>,
    waiting_keyframe: bool,
    label: String,
}

async fn relay_recv(relay: &mut Option<Relay>) -> std::io::Result<Option<(SocketAddr, Vec<u8>)>> {
    match relay {
        Some(r) => r.recv().await,
        None => std::future::pending().await,
    }
}

async fn relay_refresh(at: Option<tokio::time::Instant>) {
    match at {
        Some(t) => tokio::time::sleep_until(t).await,
        None => std::future::pending().await,
    }
}

impl Run {
    async fn drive(mut self, mut sig_in: mpsc::Receiver<SignalIn>, mut stop: oneshot::Receiver<()>) -> String {
        let started = tokio::time::Instant::now();
        let mut keyframes = tokio::time::interval(KEYFRAME_EVERY);
        let mut buf = vec![0u8; 2048];
        let mut got_video = false;
        let mut signalling = true;
        let reason = loop {
            let wait = match self.flush().await {
                Ok(w) => w,
                Err(why) => break why,
            };
            let refresh_at = self.relay.as_ref().map(Relay::refresh_at);
            tokio::select! {
                _ = &mut stop => break "nobody watches".to_string(),
                m = sig_in.recv(), if signalling => match m {
                    Some(SignalIn::Candidate(c)) => {
                        add_remote(&mut self.rtc, &c);
                        if let (Some(relay), Some(addr)) = (self.relay.as_mut(), candidate_addr(&c)) {
                            relay.permit(addr).await;
                        }
                    }
                    Some(SignalIn::Ended(why)) => break why,
                    Some(_) => {}
                    // The signalling can end while media flows (Kinesis).
                    None => signalling = false,
                },
                r = self.socket.recv_from(&mut buf) => match r {
                    Ok((n, source)) => self.input(source, self.local, &buf[..n]),
                    Err(e) => break format!("the UDP socket: {}", e.kind()),
                },
                r = relay_recv(&mut self.relay) => match r {
                    Ok(Some((peer, data))) => {
                        if let Some(relayed) = self.relay.as_ref().map(Relay::relayed) {
                            self.input(peer, relayed, &data);
                        }
                    }
                    Ok(None) => {}
                    Err(e) => break format!("the TURN socket: {}", e.kind()),
                },
                () = relay_refresh(refresh_at) => {
                    if let Some(r) = self.relay.as_mut() {
                        r.refresh().await;
                    }
                }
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
        let _ = self.flush().await;
        if let Some(r) = &self.relay {
            r.release().await;
        }
        reason
    }

    fn input(&mut self, source: SocketAddr, destination: SocketAddr, data: &[u8]) {
        let Ok(contents) = data.try_into() else { return };
        let input = Input::Receive(
            Instant::now(),
            Receive {
                proto: Protocol::Udp,
                source,
                destination,
                contents,
            },
        );
        if let Err(e) = self.rtc.handle_input(input) {
            debug!(camera = %self.label, "rtc input: {e}");
        }
    }

    async fn flush(&mut self) -> Result<Duration, String> {
        loop {
            match self.rtc.poll_output() {
                Ok(Output::Timeout(t)) => return Ok(t.saturating_duration_since(Instant::now()).min(Duration::from_millis(500))),
                Ok(Output::Transmit(t)) => {
                    let relayed = self.relay.as_ref().map(Relay::relayed);
                    if Some(t.source) == relayed {
                        if let Some(r) = self.relay.as_mut() {
                            r.send_to(&t.contents, t.destination).await;
                        }
                    } else {
                        let _ = self.socket.send_to(&t.contents, t.destination).await;
                    }
                }
                Ok(Output::Event(e)) => self.event(e)?,
                Err(e) => return Err(format!("rtc: {e}")),
            }
        }
    }

    fn event(&mut self, e: Event) -> Result<(), String> {
        match e {
            Event::Connected => debug!(camera = %self.label, "connected to the live view's media"),
            Event::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                return Err("the live view's media connection was lost".into());
            }
            Event::MediaAdded(m) => match m.kind {
                MediaKind::Video if self.video.is_none() => self.video = Some(m.mid),
                MediaKind::Audio if self.audio.is_none() => self.audio = Some(m.mid),
                _ => {}
            },
            Event::MediaData(d) if Some(d.mid) == self.video => {
                if d.params.spec().codec != Codec::H264 {
                    return Ok(());
                }
                if !d.contiguous && !self.waiting_keyframe {
                    self.waiting_keyframe = true;
                    self.ask_keyframe();
                }
                let (data, keyframe) = self.params.with_params(&d.data);
                if self.waiting_keyframe && !keyframe {
                    return Ok(());
                }
                self.waiting_keyframe = false;
                let t = d.time.numer();
                let base = *self.video_base.get_or_insert(t);
                let _ = self.tx.try_send(Unit::Video {
                    codec: VideoCodec::H264,
                    data: Bytes::from(data),
                    keyframe,
                    ts_ms: t.wrapping_sub(base) / 90,
                });
            }
            Event::MediaData(d) if Some(d.mid) == self.audio => {
                if self.video_base.is_none() {
                    return Ok(());
                }
                let spec = d.params.spec();
                let t = d.time.numer();
                let base = *self.audio_base.get_or_insert(t);
                let rate = u64::from(spec.clock_rate.get().max(1));
                let ts_ms = t.wrapping_sub(base) * 1000 / rate;
                match spec.codec {
                    Codec::Opus => {
                        if self.opus.is_none() {
                            self.opus = OpusToAlaw::new(spec.channels.unwrap_or(2)).ok();
                        }
                        if let Some(alaw) = self.opus.as_mut().and_then(|c| c.convert(&d.data)) {
                            let _ = self.tx.try_send(Unit::Audio {
                                format: OpusToAlaw::format(),
                                data: alaw,
                                ts_ms,
                            });
                        }
                    }
                    Codec::PCMU | Codec::PCMA => {
                        let codec = if spec.codec == Codec::PCMU {
                            AudioCodec::Pcmu
                        } else {
                            AudioCodec::Pcma
                        };
                        let _ = self.tx.try_send(Unit::Audio {
                            format: AudioFormat::g711(codec, 8000, 1),
                            data: Bytes::copy_from_slice(&d.data),
                            ts_ms,
                        });
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// A keyframe: FIR first, else PLI.
    fn ask_keyframe(&mut self) {
        let Some(mid) = self.video else { return };
        if let Some(mut w) = self.rtc.writer(mid) {
            for kind in [KeyframeRequestKind::Fir, KeyframeRequestKind::Pli] {
                if w.is_request_keyframe_possible(kind) {
                    let _ = w.request_keyframe(None, kind);
                    return;
                }
            }
        }
    }
}

/// A candidate line's address (for the TURN permission).
fn candidate_addr(c: &str) -> Option<SocketAddr> {
    let line = c.trim().trim_start_matches("a=").trim_start_matches("candidate:");
    let f: Vec<&str> = line.split_whitespace().collect();
    let ip: IpAddr = f.get(4)?.parse().ok()?;
    let port: u16 = f.get(5)?.parse().ok()?;
    Some(SocketAddr::new(ip, port))
}

/// The NAL units of an Annex B access unit (start codes removed).
pub fn nal_units(au: &[u8]) -> Vec<&[u8]> {
    crate::feed::nals(au)
}

/// Keeps a stream's SPS and PPS and puts them before a keyframe that came
/// without them.
#[derive(Default)]
pub struct Params {
    sps: Option<Vec<u8>>,
    pps: Option<Vec<u8>>,
}

impl Params {
    /// The access unit with the stream's SPS and PPS before an IDR that
    /// came without them; and whether it's a keyframe a decoder can start
    /// from.
    pub fn with_params(&mut self, au: &[u8]) -> (Vec<u8>, bool) {
        let mut idr = false;
        let (mut has_sps, mut has_pps) = (false, false);
        for nal in nal_units(au) {
            match nal.first().map(|b| b & 0x1f) {
                Some(5) => idr = true,
                Some(7) => {
                    has_sps = true;
                    self.sps = Some(nal.to_vec());
                }
                Some(8) => {
                    has_pps = true;
                    self.pps = Some(nal.to_vec());
                }
                _ => {}
            }
        }
        if !idr || (has_sps && has_pps) {
            return (au.to_vec(), idr && has_sps && has_pps);
        }
        let (Some(sps), Some(pps)) = (&self.sps, &self.pps) else {
            return (au.to_vec(), false);
        };
        let mut out = Vec::with_capacity(au.len() + sps.len() + pps.len() + 8);
        for p in [sps, pps] {
            out.extend_from_slice(&[0, 0, 0, 1]);
            out.extend_from_slice(p);
        }
        out.extend_from_slice(au);
        (out, true)
    }
}

/// A WebRTC live view as `camstead_cloudkeys::session`'s stream: the peer
/// and the signalling task that feeds it.
pub struct RtcStream {
    pub peer: Peer,
    pub signalling: JoinHandle<()>,
    /// Tells the signalling to say goodbye (LiveKit's leave).
    pub bye: Option<oneshot::Sender<()>>,
    pub label: String,
}

#[async_trait]
impl MakerStream for RtcStream {
    async fn next(&mut self) -> Result<Unit, FeedError> {
        loop {
            if let Some(why) = self.peer.ended.borrow().clone() {
                // What's queued still goes out.
                if let Ok(u) = self.peer.units.try_recv() {
                    return Ok(u);
                }
                return Err(FeedError::Camera(why));
            }
            tokio::select! {
                u = self.peer.units.recv() => match u {
                    Some(u) => return Ok(u),
                    None => return Err(FeedError::Camera("the live view ended".into())),
                },
                r = self.peer.ended.changed() => {
                    if r.is_err() {
                        return Err(FeedError::Camera("the live view ended".into()));
                    }
                }
            }
        }
    }

    async fn end(mut self: Box<Self>) {
        self.peer.stop();
        self.peer.finished().await;
        if let Some(bye) = self.bye.take() {
            let _ = bye.send(());
        }
        let _ = tokio::time::timeout(Duration::from_secs(2), &mut self.signalling).await;
        self.signalling.abort();
        debug!(camera = %self.label, "the WebRTC live view closed");
    }
}

impl Drop for RtcStream {
    fn drop(&mut self) {
        self.signalling.abort();
    }
}

/// Whether a signalling address is on the loopback (a fake).
pub fn is_loopback(url: &str) -> bool {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .is_some_and(|h| {
            h == "localhost"
                || h.trim_start_matches('[')
                    .trim_end_matches(']')
                    .parse::<IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_keyframe_without_its_parameter_sets_gets_them() {
        let mut p = Params::default();
        let first = [0, 0, 0, 1, 0x67, 1, 0, 0, 0, 1, 0x68, 2, 0, 0, 0, 1, 0x65, 3];
        assert!(p.with_params(&first).1);
        let (with, key) = p.with_params(&[0, 0, 0, 1, 0x65, 4]);
        assert!(key);
        let kinds: Vec<u8> = nal_units(&with).iter().map(|n| n[0] & 0x1f).collect();
        assert_eq!(kinds, [7, 8, 5]);
        assert!(!p.with_params(&[0, 0, 0, 1, 0x41, 5]).1);
    }

    #[test]
    fn candidates_and_loopback() {
        assert_eq!(
            candidate_addr("candidate:1 1 udp 2130706431 192.0.2.7 50000 typ host"),
            Some("192.0.2.7:50000".parse().unwrap())
        );
        assert_eq!(candidate_addr("a=candidate:1 1 udp 1 bad 1 typ host"), None);
        assert!(is_loopback("ws://127.0.0.1:19400/rtc"));
        assert!(!is_loopback("wss://livestream.services.simplisafe.com:7880"));
    }
}
