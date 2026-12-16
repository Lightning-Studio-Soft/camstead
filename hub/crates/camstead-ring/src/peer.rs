//! The hub as the WebRTC client of Ring's media server (str0m), as
//! ring-client-api's `WeriftPeerConnection` is (MIT, see NOTICE): an offer
//! with audio (send and receive) and H.264 video (receive only), Ring's
//! STUN servers, a keyframe asked for every 4 s (so a viewer joining late
//! waits little), and a `ping` every 5 s on the signalling socket.
//!
//! Audio: G.711 µ-law first, then Opus. The hub's media engine takes G.711
//! from its sources today (ADR 0050); Opus is decoded where that's needed
//! ([`crate::live::RingFeeds`]). The phone's voice goes back on the same
//! audio track in whichever of the two Ring's answer has, Opus first, with
//! `camera_options` switching Ring's speaker on and off ([`crate::talk`]).
//!
//! One UDP socket on the address the hub reaches the internet from (the
//! loopback for a cloud on the loopback: the fake), its host candidate and
//! the server-reflexive one STUN gives.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use camstead_core::driver::DriverError;
use futures::{SinkExt, StreamExt};
use serde_json::json;
use str0m::change::{SdpAnswer, SdpPendingOffer};
use str0m::format::Codec;
use str0m::media::{Direction, KeyframeRequestKind, MediaKind, Mid};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc, RtcConfig};
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, oneshot, watch};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tracing::{debug, info, warn};

use crate::auth::{Account, REQUEST_TIMEOUT, USER_AGENT};
use crate::live::{AudioCodec, Sample};
use crate::talk::{self, Talk, Uplink};
use crate::{api, signal};

/// Ring's own list (ring-client-api's `peer-connection.ts`).
pub const RING_STUN: &[&str] = &[
    "stun.kinesisvideo.us-east-1.amazonaws.com:443",
    "stun.kinesisvideo.us-west-2.amazonaws.com:443",
    "stun.l.google.com:19302",
];
const KEYFRAME_EVERY: Duration = Duration::from_secs(4);
const PING_EVERY: Duration = Duration::from_secs(5);
const STUN_WAIT: Duration = Duration::from_millis(1500);

#[derive(Debug, Clone)]
pub struct CallConfig {
    /// STUN servers (`host:port`) for the hub's public address; none on the
    /// loopback.
    pub stun: Vec<String>,
    /// How long the first picture may take (Ring wakes a battery camera).
    /// Under the 20 s the media engine gives a frame source to open: a
    /// session whose picture comes later lingers for the engine's next try.
    pub first_frame: Duration,
}

impl Default for CallConfig {
    fn default() -> Self {
        Self {
            stun: RING_STUN.iter().map(|s| s.to_string()).collect(),
            first_frame: Duration::from_secs(18),
        }
    }
}

/// A call in progress: its samples until it ends. Dropping it ends it
/// (Ring's session is closed).
pub struct Call {
    pub samples: mpsc::Receiver<Sample>,
    /// Why it ended, once it has.
    pub ended: watch::Receiver<Option<String>>,
    /// Two-way talk into the call ([`crate::talk`]).
    pub talk: mpsc::Sender<Talk>,
    _stop: oneshot::Sender<()>,
}

/// 1.3 s of 20 ms frames: the talk path waits when the call falls behind.
const TALK_QUEUE: usize = 64;

/// Starts a live call with Ring's media server for `doorbot`.
pub async fn start(account: &Account, doorbot: u64, cfg: &CallConfig) -> Result<Call, DriverError> {
    let ticket = api::ticket(account).await?;
    let url = signal::socket_url(&account.endpoints().signalling, &ticket);
    let loopback = url
        .host_str()
        .is_some_and(|h| h == "localhost" || h.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback()));
    let mut req = url
        .as_str()
        .into_client_request()
        .map_err(|_| DriverError::Other("Ring's signalling address".into()))?;
    req.headers_mut().insert("User-Agent", USER_AGENT.parse().expect("a header value"));
    let (ws, _) = tokio::time::timeout(
        REQUEST_TIMEOUT,
        tokio_tungstenite::connect_async_tls_with_config(
            req,
            None,
            false,
            camstead_core::tls::client_config().ok().map(tokio_tungstenite::Connector::Rustls),
        ),
    )
    .await
    .map_err(|_| DriverError::Offline("Ring's live view didn't answer".into()))?
    .map_err(|e| DriverError::Offline(format!("Ring's live view: {}", ws_error(&e))))?;

    let local_ip = if loopback {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    } else {
        outbound_ip().await
    };
    let socket = camstead_udp::bind(SocketAddr::new(local_ip, 0))
        .await
        .map_err(|e| DriverError::Other(format!("a UDP socket for live view: {e}")))?;
    let local = socket.local_addr().map_err(|e| DriverError::Other(e.to_string()))?;
    let mut rtc = RtcConfig::new()
        .clear_codecs()
        .enable_h264(true)
        .enable_pcmu(true, false)
        .enable_opus(true, false)
        .build(Instant::now());
    let mut candidates = Vec::new();
    if let Ok(c) = Candidate::host(local, "udp") {
        candidates.push(c.to_sdp_string());
        rtc.add_local_candidate(c);
    }
    if !loopback {
        for server in &cfg.stun {
            if let Some(public) = stun_public(&socket, server).await {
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
    let mut change = rtc.sdp_api();
    let audio = change.add_media(MediaKind::Audio, Direction::SendRecv, None, None, None);
    let video = change.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None);
    let (offer, pending) = change.apply().ok_or_else(|| DriverError::Other("no offer to make".into()))?;
    let dialog = uuid::Uuid::new_v4().to_string();
    let (mut sink, stream) = ws.split();
    let send = |m: String| Message::Text(m.into());
    sink.send(send(signal::live_view(&dialog, doorbot, &offer.to_sdp_string())))
        .await
        .map_err(|e| DriverError::Offline(format!("Ring's live view: {}", ws_error(&e))))?;
    for c in &candidates {
        let _ = sink.send(send(signal::ice(&dialog, doorbot, c, 0))).await;
    }
    info!(device = doorbot, local = %local, "live view through Ring's cloud: offer sent");

    let (tx, rx) = mpsc::channel(256);
    let (ended_tx, ended_rx) = watch::channel(None);
    let (stop_tx, stop_rx) = oneshot::channel();
    let (talk_tx, talk_rx) = mpsc::channel(TALK_QUEUE);
    let run = Run {
        rtc,
        socket,
        local,
        doorbot,
        dialog,
        pending: Some(pending),
        video,
        audio: Some(audio),
        session: None,
        activated: false,
        tx,
        params: Params::default(),
        first_frame: cfg.first_frame,
        video_base: None,
        audio_base: None,
        waiting_keyframe: true,
        talk_rx,
        speaker: Speaker::default(),
        uplink: None,
    };
    tokio::spawn(async move {
        let reason = run.drive(sink, stream, stop_rx).await;
        info!(device = doorbot, %reason, "live view through Ring's cloud ended");
        let _ = ended_tx.send(Some(reason));
    });
    Ok(Call {
        samples: rx,
        ended: ended_rx,
        talk: talk_tx,
        _stop: stop_tx,
    })
}

fn ws_error(e: &tokio_tungstenite::tungstenite::Error) -> String {
    use tokio_tungstenite::tungstenite::Error as E;
    match e {
        // Its URL holds the ticket: never shown.
        E::Http(r) => format!("refused ({})", r.status()),
        E::Io(e) => e.kind().to_string(),
        E::ConnectionClosed | E::AlreadyClosed => "closed".into(),
        _ => "failed".into(),
    }
}

/// The address the hub reaches the internet from (no packet is sent).
async fn outbound_ip() -> IpAddr {
    let probe = async {
        let s = camstead_udp::bind("0.0.0.0:0").await.ok()?;
        s.connect("192.0.2.1:9").await.ok()?;
        s.local_addr().ok().map(|a| a.ip())
    };
    probe.await.unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
}

/// The public address a STUN server sees (RFC 5389 binding, XOR-MAPPED-ADDRESS).
async fn stun_public(socket: &UdpSocket, server: &str) -> Option<SocketAddr> {
    let addr = tokio::time::timeout(STUN_WAIT, tokio::net::lookup_host(server))
        .await
        .ok()?
        .ok()?
        .find(SocketAddr::is_ipv4)?;
    let mut req = [0u8; 20];
    req[0..2].copy_from_slice(&1u16.to_be_bytes());
    req[4..8].copy_from_slice(&0x2112_A442u32.to_be_bytes());
    let id: [u8; 12] = rand::random();
    req[8..20].copy_from_slice(&id);
    socket.send_to(&req, addr).await.ok()?;
    let mut buf = [0u8; 512];
    let deadline = tokio::time::Instant::now() + STUN_WAIT;
    loop {
        let (n, from) = tokio::time::timeout_at(deadline, socket.recv_from(&mut buf)).await.ok()?.ok()?;
        if from != addr || n < 20 || buf[8..20] != id {
            continue;
        }
        return parse_xor_mapped(&buf[..n]);
    }
}

fn parse_xor_mapped(msg: &[u8]) -> Option<SocketAddr> {
    let mut at = 20;
    while at + 4 <= msg.len() {
        let kind = u16::from_be_bytes([msg[at], msg[at + 1]]);
        let len = usize::from(u16::from_be_bytes([msg[at + 2], msg[at + 3]]));
        let value = msg.get(at + 4..at + 4 + len)?;
        if kind == 0x0020 && value.len() >= 8 && value[1] == 1 {
            let port = u16::from_be_bytes([value[2], value[3]]) ^ 0x2112;
            let ip = u32::from_be_bytes([value[4], value[5], value[6], value[7]]) ^ 0x2112_A442;
            return Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::from(ip)), port));
        }
        at += 4 + len.div_ceil(4) * 4;
    }
    None
}

/// The stream's parameter sets, kept to put before a keyframe that came
/// without them.
#[derive(Default)]
struct Params {
    sps: Option<Vec<u8>>,
    pps: Option<Vec<u8>>,
}

struct Run {
    rtc: Rtc,
    socket: UdpSocket,
    local: SocketAddr,
    doorbot: u64,
    dialog: String,
    pending: Option<SdpPendingOffer>,
    video: Mid,
    audio: Option<Mid>,
    session: Option<String>,
    activated: bool,
    tx: mpsc::Sender<Sample>,
    params: Params,
    first_frame: Duration,
    video_base: Option<u64>,
    audio_base: Option<u64>,
    waiting_keyframe: bool,
    talk_rx: mpsc::Receiver<Talk>,
    speaker: Speaker,
    /// The hub's voice into the call, once a talker sent some.
    uplink: Option<Uplink>,
}

/// Ring's speaker in this call: wanted on while anyone talks; told with
/// `camera_options` once Ring said the camera is connected.
#[derive(Debug, Default)]
struct Speaker {
    talkers: usize,
    /// `camera_connected` came.
    camera_connected: bool,
    /// What Ring was last told (`None`: nothing yet, as the call began).
    told: Option<bool>,
}

impl Speaker {
    fn wanted(&self) -> bool {
        self.talkers > 0
    }
}

type Sink =
    futures::stream::SplitSink<tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>, Message>;
type Stream = futures::stream::SplitStream<tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>>;

impl Run {
    async fn drive(mut self, mut sink: Sink, mut stream: Stream, mut stop: oneshot::Receiver<()>) -> String {
        let started = tokio::time::Instant::now();
        let mut ping = tokio::time::interval(PING_EVERY);
        let mut keyframes = tokio::time::interval(KEYFRAME_EVERY);
        let mut buf = vec![0u8; 2048];
        let mut got_video = false;
        let mut talk_open = true;
        let reason = loop {
            // Everything str0m wants done now, then how long it can wait.
            let wait = match self.flush().await {
                Ok(w) => w,
                Err(why) => break why,
            };
            tokio::select! {
                _ = &mut stop => break "nobody watches".to_string(),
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
                            debug!(device = self.doorbot, "rtc input: {e}");
                        }
                    }
                    Err(e) => break format!("the UDP socket: {e}"),
                },
                m = stream.next() => match m {
                    Some(Ok(Message::Text(text))) => {
                        if let Some(why) = self.signalled(&text, &mut sink).await {
                            break why;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break "Ring closed the signalling socket".into(),
                    Some(Ok(_)) => {}
                    Some(Err(e)) => break format!("the signalling socket: {}", ws_error(&e)),
                },
                t = self.talk_rx.recv(), if talk_open => match t {
                    Some(t) => self.talk(t, &mut sink).await,
                    None => talk_open = false,
                },
                _ = tokio::time::sleep(wait) => {
                    if let Err(e) = self.rtc.handle_input(Input::Timeout(Instant::now())) {
                        break format!("rtc: {e}");
                    }
                }
                _ = ping.tick() => {
                    if let Some(s) = &self.session {
                        let _ = sink.send(Message::Text(signal::session(&self.dialog, self.doorbot, s, "ping", json!({})).into())).await;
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
        if let Some(up) = &self.uplink {
            debug!(
                device = self.doorbot,
                packets = up.packets,
                codec = up.codec.name(),
                "talk sent into Ring's session"
            );
        }
        let _ = sink.send(Message::Text(signal::close().into())).await;
        let _ = sink.close().await;
        self.rtc.disconnect();
        reason
    }

    /// A talker's start, voice or stop.
    async fn talk(&mut self, t: Talk, sink: &mut Sink) {
        match t {
            Talk::Start => {
                self.speaker.talkers += 1;
                if let Some(up) = self.uplink.as_mut() {
                    up.resume();
                }
                self.tell_speaker(sink).await;
            }
            Talk::Pcm(pcm) => {
                if !self.speaker.wanted() {
                    return;
                }
                if self.uplink.is_none() {
                    self.uplink = self.new_uplink();
                }
                let Some(up) = self.uplink.as_mut() else { return };
                let packets = up.push(&pcm);
                self.write_talk(packets);
            }
            Talk::Stop => {
                self.speaker.talkers = self.speaker.talkers.saturating_sub(1);
                if !self.speaker.wanted() {
                    let last = self.uplink.as_mut().and_then(Uplink::flush);
                    self.write_talk(last.into_iter().collect());
                }
                self.tell_speaker(sink).await;
            }
        }
    }

    /// The audio track's codec for talk, from Ring's answer: Opus when it
    /// has it (ring-client-api's choice), else G.711 µ-law. `None` before
    /// the answer, or when it has neither.
    fn new_uplink(&mut self) -> Option<Uplink> {
        let mid = self.audio?;
        let writer = self.rtc.writer(mid)?;
        let opus = writer.payload_params().find(|p| p.spec().codec == Codec::Opus).map(|p| p.pt());
        let pcmu = writer.payload_params().find(|p| p.spec().codec == Codec::PCMU).map(|p| p.pt());
        let up = match (opus, pcmu) {
            (Some(pt), _) => match talk::Codec::opus() {
                Ok(c) => Uplink::new(pt, c),
                Err(e) => {
                    warn!(device = self.doorbot, "{e}");
                    return None;
                }
            },
            (None, Some(pt)) => Uplink::new(pt, talk::Codec::Pcmu),
            (None, None) => return None,
        };
        info!(device = self.doorbot, codec = up.codec.name(), "talking into Ring's session");
        Some(up)
    }

    fn write_talk(&mut self, packets: Vec<(Vec<u8>, str0m::media::MediaTime)>) {
        let (Some(mid), Some(pt)) = (self.audio, self.uplink.as_ref().map(|u| u.pt)) else {
            return;
        };
        for (data, at) in packets {
            let Some(w) = self.rtc.writer(mid) else { return };
            if let Err(e) = w.write(pt, Instant::now(), at, data) {
                debug!(device = self.doorbot, "talk: {e}");
            }
        }
    }

    /// Tells Ring's speaker what the talkers want, once Ring can hear it:
    /// `camera_options` with `stealth_mode` false (on) or true (off), after
    /// `camera_connected` (ring-client-api's `activateCameraSpeaker`).
    async fn tell_speaker(&mut self, sink: &mut Sink) {
        let want = self.speaker.wanted();
        // Never told on: nothing to switch off.
        if self.speaker.told.unwrap_or(false) == want {
            return;
        }
        let Some(session) = self.session.clone() else { return };
        if !self.speaker.camera_connected {
            return;
        }
        let opts = json!({ "stealth_mode": !want });
        let msg = signal::session(&self.dialog, self.doorbot, &session, "camera_options", opts);
        if sink.send(Message::Text(msg.into())).await.is_ok() {
            self.speaker.told = Some(want);
            info!(device = self.doorbot, on = want, "Ring's speaker");
        }
    }

    /// Sends what str0m has to send and handles its events; returns how
    /// long until it needs a timeout.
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
            Event::Connected => debug!(device = self.doorbot, "connected to Ring's media server"),
            Event::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                return Err("the connection to Ring's media server was lost".into());
            }
            Event::MediaAdded(m) if m.kind == MediaKind::Audio => self.audio = Some(m.mid),
            Event::MediaData(d) if d.mid == self.video => {
                if !d.contiguous && !self.waiting_keyframe {
                    self.waiting_keyframe = true;
                    self.ask_keyframe();
                }
                let (data, keyframe) = self.with_params(&d.data);
                if self.waiting_keyframe && !keyframe {
                    return Ok(());
                }
                self.waiting_keyframe = false;
                let t = d.time.numer();
                let base = *self.video_base.get_or_insert(t);
                let sample = Sample::Video {
                    data,
                    keyframe,
                    ts90k: t.wrapping_sub(base),
                };
                let _ = self.tx.try_send(sample);
            }
            Event::MediaData(d) if Some(d.mid) == self.audio => {
                let codec = match d.params.spec().codec {
                    Codec::PCMU => AudioCodec::Pcmu,
                    Codec::Opus => AudioCodec::Opus,
                    _ => return Ok(()),
                };
                // Sound before the first picture has nothing to line up with.
                if self.video_base.is_none() {
                    return Ok(());
                }
                let t = d.time.numer();
                let base = *self.audio_base.get_or_insert(t);
                let _ = self.tx.try_send(Sample::Audio {
                    codec,
                    data: Arc::clone(&d.data),
                    ts: t.wrapping_sub(base),
                });
            }
            _ => {}
        }
        Ok(())
    }

    /// The access unit, with the stream's SPS and PPS before an IDR that
    /// came without them; and whether it's a keyframe.
    fn with_params(&mut self, au: &Arc<[u8]>) -> (Arc<[u8]>, bool) {
        let mut idr = false;
        let mut has_sps = false;
        let mut has_pps = false;
        for nal in nal_units(au) {
            match nal.first().map(|b| b & 0x1f) {
                Some(5) => idr = true,
                Some(7) => {
                    has_sps = true;
                    self.params.sps = Some(nal.to_vec());
                }
                Some(8) => {
                    has_pps = true;
                    self.params.pps = Some(nal.to_vec());
                }
                _ => {}
            }
        }
        if !idr || (has_sps && has_pps) {
            return (Arc::clone(au), idr && has_sps && has_pps);
        }
        let (Some(sps), Some(pps)) = (&self.params.sps, &self.params.pps) else {
            // A keyframe nothing can decode yet.
            return (Arc::clone(au), false);
        };
        let mut out = Vec::with_capacity(au.len() + sps.len() + pps.len() + 8);
        for p in [sps, pps] {
            out.extend_from_slice(&[0, 0, 0, 1]);
            out.extend_from_slice(p);
        }
        out.extend_from_slice(au);
        (out.into(), true)
    }

    fn ask_keyframe(&mut self) {
        if let Some(mut w) = self.rtc.writer(self.video)
            && w.is_request_keyframe_possible(KeyframeRequestKind::Pli)
        {
            let _ = w.request_keyframe(None, KeyframeRequestKind::Pli);
        }
    }

    /// One signalling message; `Some(why)` ends the call.
    async fn signalled(&mut self, text: &str, sink: &mut Sink) -> Option<String> {
        let (session, msg) = signal::parse(text, self.doorbot)?;
        if let (Some(ours), Some(theirs)) = (&self.session, &session)
            && ours != theirs
        {
            return None;
        }
        let send = |m: String| Message::Text(m.into());
        match msg {
            signal::Incoming::Session(id) => {
                if self.session.is_none() {
                    self.session = Some(id);
                }
            }
            signal::Incoming::Answer(sdp) => {
                let pending = self.pending.take()?;
                let answer = match SdpAnswer::from_sdp_string(&sdp) {
                    Ok(a) => a,
                    Err(e) => return Some(format!("Ring's answer didn't read: {e}")),
                };
                if let Err(e) = self.rtc.sdp_api().accept_answer(pending, answer) {
                    return Some(format!("Ring's answer: {e}"));
                }
                debug!(device = self.doorbot, "Ring answered the offer");
            }
            signal::Incoming::Ice { candidate, .. } => {
                let c = candidate.trim().trim_start_matches("a=");
                match Candidate::from_sdp_string(c) {
                    Ok(c) => self.rtc.add_remote_candidate(c),
                    Err(e) => debug!(device = self.doorbot, "a candidate that didn't read: {e}"),
                }
            }
            signal::Incoming::Ping => {
                if let Some(s) = &self.session {
                    let _ = sink
                        .send(send(signal::session(&self.dialog, self.doorbot, s, "pong", json!({}))))
                        .await;
                }
            }
            signal::Incoming::Close { code, text } => {
                return Some(match code {
                    5 => format!("Ring refused the session ({text})"),
                    _ => format!("Ring ended the session ({code})"),
                });
            }
            signal::Incoming::Notification(text) => {
                if text == "camera_connected" && !self.speaker.camera_connected {
                    self.speaker.camera_connected = true;
                    // A talker that started before it: the speaker now.
                    self.tell_speaker(sink).await;
                }
            }
            signal::Incoming::Pong | signal::Incoming::Other(_) => {}
        }
        // Ring keeps the stream past ~70 s only once it's activated.
        if !self.activated
            && self.pending.is_none()
            && let Some(s) = self.session.clone()
        {
            self.activated = true;
            let _ = sink
                .send(send(signal::session(&self.dialog, self.doorbot, &s, "activate_session", json!({}))))
                .await;
            let opts = json!({ "audio_enabled": true, "video_enabled": true });
            let _ = sink
                .send(send(signal::session(&self.dialog, self.doorbot, &s, "stream_options", opts)))
                .await;
        }
        None
    }
}

/// The NAL units of an Annex B access unit (start codes removed).
pub fn nal_units(au: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= au.len() {
        if au[i] == 0 && au[i + 1] == 0 && au[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let ends: Vec<usize> = starts
        .iter()
        .skip(1)
        .map(|&s| {
            // Back over the start code (and a 4-byte one's leading zero).
            let mut e = s - 3;
            while e > 0 && au[e - 1] == 0 {
                e -= 1;
            }
            e
        })
        .chain(std::iter::once(au.len()))
        .collect();
    starts.into_iter().zip(ends).filter(|(s, e)| s < e).map(move |(s, e)| &au[s..e])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nal_units_split_on_both_start_codes() {
        let au = [0, 0, 0, 1, 0x67, 1, 2, 0, 0, 1, 0x68, 3, 0, 0, 0, 1, 0x65, 9, 9];
        let nals: Vec<&[u8]> = nal_units(&au).collect();
        assert_eq!(nals, [&[0x67, 1, 2][..], &[0x68, 3][..], &[0x65, 9, 9][..]]);
    }

    #[test]
    fn a_stun_answer_reads() {
        // A binding success with XOR-MAPPED-ADDRESS 192.0.2.10:40000.
        let mut msg = vec![0x01, 0x01, 0, 12, 0x21, 0x12, 0xA4, 0x42];
        msg.extend_from_slice(&[0; 12]);
        let port = 40000u16 ^ 0x2112;
        let ip = u32::from(Ipv4Addr::new(192, 0, 2, 10)) ^ 0x2112_A442;
        msg.extend_from_slice(&[0x00, 0x20, 0, 8, 0, 1]);
        msg.extend_from_slice(&port.to_be_bytes());
        msg.extend_from_slice(&ip.to_be_bytes());
        assert_eq!(parse_xor_mapped(&msg), Some("192.0.2.10:40000".parse().unwrap()));
    }
}
