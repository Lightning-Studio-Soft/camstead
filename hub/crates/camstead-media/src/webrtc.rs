//! WebRTC sessions. One worker task owns every `str0m::Rtc`, all sharing one
//! UDP port per LAN address (so a firewall needs one port).
//!
//! Two kinds of session:
//! - **viewers** get one camera stream. New viewers receive the source's
//!   cached GOP immediately, with timestamps squeezed together so the decoder
//!   catches up to live at once. A keyframe request (packet loss) re-sends
//!   a young cached GOP the same way, because an RTSP camera can't be asked
//!   for a fresh keyframe; with an old one it waits for the camera's next.
//!   Viewers' packets leave through a pacer (`pacer.rs`): a keyframe sent
//!   at once loses packets on Wi-Fi.
//! - **remote** sessions carry the hub API over a data channel (`api`) for
//!   phones that are away from home (`contracts/signaling.md`).
//!
//! The worker also asks STUN servers for each socket's public address and
//! offers it as a server-reflexive candidate, so phones outside the LAN can
//! connect peer to peer.
//!
//! For remote sessions it also notes whether the phone reaches the hub
//! through a TURN relay (ADR 0015): the offer's `typ relay` candidates are
//! remembered, and the session counts as relayed while the hub's DTLS
//! packets go to one of them (DTLS always uses the selected pair; STUN
//! checks go everywhere and say nothing).

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use str0m::change::SdpOffer;
use str0m::channel::ChannelId;
use str0m::format::Codec;
use str0m::media::{MediaKind, MediaTime, Mid, Pt};
use str0m::net::{Protocol, Receive, Transmit};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc, RtcConfig};
use tokio::net::UdpSocket;
use tokio::sync::{broadcast, mpsc, oneshot};
use tracing::{debug, info, warn};

use crate::audio::AudioFrame;
use crate::frame::{VideoCodec, VideoFrame};
use crate::pacer::{Datagram, Pacer};
use crate::source::Source;

/// A session whose ICE stays disconnected this long is closed.
const DISCONNECT_GRACE: Duration = Duration::from_secs(10);
/// A session that never connects is dropped after this.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// Spacing (90 kHz ticks) between frames of a fast-start burst: 1 ms.
const BURST_TICKS: u64 = 90;
/// Fallback frame spacing when the camera's timestamps can't be trusted.
const DEFAULT_TICKS: u64 = 9000;
/// Re-send the GOP at most this often per viewer.
const RESYNC_MIN_INTERVAL: Duration = Duration::from_millis(500);
/// A keyframe request re-sends the cached GOP only while it began this
/// recently; an older one means the camera's next keyframe is near.
const RESYNC_MAX_GOP_AGE: Duration = Duration::from_secs(1);
/// How often str0m reports a viewer's egress (NACKs, PLIs, loss, RTT).
const STATS_INTERVAL: Duration = Duration::from_secs(5);
/// The data channel the API tunnel uses.
pub const API_CHANNEL: &str = "api";

const STUN_MAGIC: u32 = 0x2112_A442;

#[derive(Debug, thiserror::Error)]
pub enum WebRtcError {
    #[error("invalid offer: {0}")]
    BadOffer(String),
    /// The phone's offer has no payload type for the stream's codec (an
    /// H.265 camera and a phone that can't decode it, ADR 0049).
    #[error("the viewer can't decode {0}")]
    Codec(VideoCodec),
    #[error("media engine stopped")]
    Stopped,
    #[error("the camera is in privacy mode")]
    Private,
    #[error("webrtc: {0}")]
    Rtc(String),
}

/// Data-channel traffic for the hub's API tunnel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TunnelEvent {
    /// A text frame on a remote session's `api` channel.
    Message {
        session_id: String,
        device_id: String,
        text: String,
    },
    /// The remote session ended.
    Closed { session_id: String },
}

pub(crate) enum Command {
    /// Disconnect every viewer of a source (privacy mode).
    CloseSource {
        source: Source,
        reply: oneshot::Sender<usize>,
    },
    TalkAttach {
        id: String,
        tx: mpsc::Sender<TalkFrame>,
        reply: oneshot::Sender<bool>,
    },
    TalkDetach {
        id: String,
    },
    Open {
        id: String,
        source: Source,
        /// What the stream is expected to send (its last connection's, else
        /// what the camera says).
        codec: VideoCodec,
        offer: String,
        reply: oneshot::Sender<Result<String, WebRtcError>>,
    },
    OpenRemote {
        id: String,
        device_id: String,
        offer: String,
        reply: oneshot::Sender<Result<String, WebRtcError>>,
    },
    ChannelSend {
        id: String,
        text: String,
    },
    Close {
        id: String,
    },
    Count {
        reply: oneshot::Sender<usize>,
    },
    /// New addresses (a VPN that came up, a new DHCP lease): offered to
    /// sessions opened from now on.
    AddSockets {
        sockets: Vec<(SocketAddr, Arc<UdpSocket>)>,
    },
    Stun {
        servers: Vec<SocketAddr>,
    },
}

struct Packet {
    socket: usize,
    source: SocketAddr,
    data: Vec<u8>,
}

pub struct TalkFrame {
    pub data: Vec<u8>,
    pub received: Instant,
}

/// Maps camera timestamps onto one continuous RTP timeline per viewer.
#[derive(Debug, Default)]
struct Timeline {
    last_in: Option<u64>,
    last_out: u64,
}

impl Timeline {
    fn map(&mut self, frame: &VideoFrame) -> u64 {
        let step = match self.last_in {
            Some(prev) if !frame.discontinuity && frame.ts90k > prev && frame.ts90k - prev < 5 * 90_000 => frame.ts90k - prev,
            Some(_) => DEFAULT_TICKS,
            None => 0,
        };
        self.last_in = Some(frame.ts90k);
        self.last_out += step;
        self.last_out
    }

    /// Timestamps for a burst of cached frames, ending where live continues.
    fn burst(&mut self, frames: &[Arc<VideoFrame>]) -> Vec<u64> {
        let base = if self.last_in.is_some() {
            self.last_out + DEFAULT_TICKS
        } else {
            self.last_out
        };
        let out: Vec<u64> = (0..frames.len() as u64).map(|i| base + i * BURST_TICKS).collect();
        if let (Some(last), Some(f)) = (out.last(), frames.last()) {
            self.last_out = *last;
            self.last_in = Some(f.ts90k);
        }
        out
    }
}

#[derive(Default)]
struct AudioTimeline {
    last_in: Option<u64>,
    last_out: u64,
}

impl AudioTimeline {
    fn map(&mut self, timestamp: u64) -> u64 {
        self.last_out += match self.last_in {
            None => 0,
            Some(previous) if timestamp > previous && timestamp - previous < 5 * 48000 => timestamp - previous,
            Some(_) => 960,
        };
        self.last_in = Some(timestamp);
        self.last_out
    }
}

enum Kind {
    Viewer {
        source: Source,
        /// The codec this session was answered for: frames of another
        /// (the camera switched) end it, and the app connects again.
        codec: VideoCodec,
        mid: Option<Mid>,
        pt: Option<Pt>,
        timeline: Timeline,
        /// Forwarding task for the source's frames, started once DTLS is up.
        forwarder: Option<tokio::task::JoinHandle<()>>,
        audio_mid: Option<Mid>,
        audio_pt: Option<Pt>,
        audio_forwarder: Option<tokio::task::JoinHandle<()>>,
        audio_timeline: AudioTimeline,
        talk_tx: Option<mpsc::Sender<TalkFrame>>,
        /// Waiting for a keyframe after a gap (lag or loss) before sending more.
        need_keyframe: bool,
        last_resync: Option<Instant>,
        frames_sent: u64,
        /// Sequence number of the last frame written (frames at or before it are skipped).
        last_seq: Option<u64>,
        /// GOP re-sends for keyframe requests.
        resyncs: u64,
        /// The video's egress so far, from str0m's stats.
        egress: Egress,
    },
    Remote {
        device_id: String,
        channel: Option<ChannelId>,
        /// Frames waiting for room in the SCTP send buffer.
        outbox: std::collections::VecDeque<String>,
        /// The phone's TURN relay addresses (its offer's `typ relay` candidates).
        relay_addrs: Vec<SocketAddr>,
        /// The selected pair goes through one of them.
        relayed: bool,
    },
}

/// A viewer's video egress: str0m's running totals, plus the worst loss
/// and the last round trip it reported.
#[derive(Debug, Default)]
struct Egress {
    bytes: u64,
    packets: u64,
    nacks: u64,
    plis: u64,
    firs: u64,
    max_loss: f32,
    rtt: Option<Duration>,
}

struct Session {
    rtc: Rtc,
    kind: Kind,
    created: Instant,
    connected: bool,
    disconnected_since: Option<Instant>,
    next_timeout: Instant,
    send_errors: u64,
    /// Viewers' packets leave through this (`pacer.rs`).
    pacer: Option<Pacer<Transmit>>,
    /// When the pacer lets the next queued packet go.
    pace_at: Option<Instant>,
}

impl Session {
    fn wake_at(&self) -> Instant {
        self.pace_at.map_or(self.next_timeout, |p| p.min(self.next_timeout))
    }
}

impl Datagram for Transmit {
    fn len(&self) -> usize {
        self.contents.len()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Kind::Viewer {
            source,
            forwarder,
            audio_forwarder,
            ..
        } = &mut self.kind
        {
            if let Some(f) = forwarder.take() {
                f.abort();
            }
            if let Some(f) = audio_forwarder.take() {
                f.abort();
            }
            source.release();
        }
    }
}

pub(crate) struct Worker {
    sockets: Vec<(SocketAddr, Arc<UdpSocket>)>,
    /// Public address of each socket, learned from STUN.
    reflexive: Vec<Option<SocketAddr>>,
    stun_pending: HashMap<[u8; 12], usize>,
    sessions: HashMap<String, Session>,
    frame_tx: mpsc::Sender<(String, FrameMsg)>,
    pkt_tx: mpsc::Sender<Packet>,
    tunnel: Option<mpsc::Sender<TunnelEvent>>,
    /// Remote sessions running over a TURN relay (read by the engine).
    relayed: Arc<Mutex<HashSet<String>>>,
}

enum FrameMsg {
    Frame(Arc<VideoFrame>),
    Audio(Arc<AudioFrame>),
    Lagged,
}

/// Bind one UDP socket per address on `port` (falling back to a random port).
/// An address that can't be bound at all (gone since it was read) is skipped.
pub(crate) async fn bind_sockets(ips: &[IpAddr], port: u16) -> std::io::Result<Vec<(SocketAddr, Arc<UdpSocket>)>> {
    let mut out = Vec::new();
    for ip in ips {
        let sock = match camstead_udp::bind(SocketAddr::new(*ip, port)).await {
            Ok(s) => s,
            Err(e) => {
                warn!(%ip, port, "can't bind UDP port ({e}); using a random port");
                match camstead_udp::bind(SocketAddr::new(*ip, 0)).await {
                    Ok(s) => s,
                    Err(e) => {
                        warn!(%ip, "no video on this address: {e}");
                        continue;
                    }
                }
            }
        };
        let addr = sock.local_addr()?;
        info!(%addr, "webrtc listening");
        out.push((addr, Arc::new(sock)));
    }
    Ok(out)
}

pub(crate) fn spawn(
    sockets: Vec<(SocketAddr, Arc<UdpSocket>)>,
    tunnel: Option<mpsc::Sender<TunnelEvent>>,
    relayed: Arc<Mutex<HashSet<String>>>,
) -> mpsc::Sender<Command> {
    let (cmd_tx, cmd_rx) = mpsc::channel(64);
    let (pkt_tx, pkt_rx) = mpsc::channel::<Packet>(1024);
    let (frame_tx, frame_rx) = mpsc::channel(1024);

    for (i, (_, sock)) in sockets.iter().enumerate() {
        spawn_reader(i, Arc::clone(sock), pkt_tx.clone());
    }

    let reflexive = vec![None; sockets.len()];
    let worker = Worker {
        sockets,
        reflexive,
        stun_pending: HashMap::new(),
        sessions: HashMap::new(),
        frame_tx,
        pkt_tx,
        tunnel,
        relayed,
    };
    tokio::spawn(worker.run(cmd_rx, pkt_rx, frame_rx));
    cmd_tx
}

/// Forwards what socket `i` receives to the worker.
fn spawn_reader(i: usize, sock: Arc<UdpSocket>, pkt_tx: mpsc::Sender<Packet>) {
    tokio::spawn(async move {
        let mut buf = vec![0u8; 2048];
        loop {
            match sock.recv_from(&mut buf).await {
                Ok((n, source)) => {
                    if pkt_tx
                        .send(Packet {
                            socket: i,
                            source,
                            data: buf[..n].to_vec(),
                        })
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                Err(e) => debug!("udp recv: {e}"), // e.g. ICMP port unreachable; keep going
            }
        }
    });
}

impl Worker {
    async fn run(
        mut self,
        mut cmd_rx: mpsc::Receiver<Command>,
        mut pkt_rx: mpsc::Receiver<Packet>,
        mut frame_rx: mpsc::Receiver<(String, FrameMsg)>,
    ) {
        loop {
            let next = self
                .sessions
                .values()
                .map(Session::wake_at)
                .min()
                .unwrap_or_else(|| Instant::now() + Duration::from_secs(1));
            let sleep = tokio::time::sleep_until(tokio::time::Instant::from_std(next));
            tokio::select! {
                cmd = cmd_rx.recv() => match cmd {
                    Some(cmd) => self.command(cmd),
                    None => break,
                },
                Some(pkt) = pkt_rx.recv() => self.packet(pkt),
                Some((id, msg)) = frame_rx.recv() => self.frame(&id, msg),
                _ = sleep => {}
            }
            self.tick();
        }
    }

    fn command(&mut self, cmd: Command) {
        match cmd {
            Command::CloseSource { source, reply } => {
                let ids: Vec<String> = self
                    .sessions
                    .iter()
                    .filter(|(_, s)| matches!(&s.kind, Kind::Viewer { source: viewed, .. } if viewed.same_source(&source)))
                    .map(|(id, _)| id.clone())
                    .collect();
                for id in &ids {
                    if let Some(mut s) = self.sessions.remove(id) {
                        s.rtc.disconnect();
                        self.ended(id, &s);
                    }
                }
                let _ = reply.send(ids.len());
            }
            Command::TalkAttach { id, tx, reply } => {
                let attached = if let Some(Session {
                    connected: true,
                    kind:
                        Kind::Viewer {
                            audio_mid: Some(_),
                            talk_tx,
                            ..
                        },
                    ..
                }) = self.sessions.get_mut(&id)
                {
                    *talk_tx = Some(tx);
                    true
                } else {
                    false
                };
                let _ = reply.send(attached);
            }
            Command::TalkDetach { id } => {
                if let Some(Session {
                    kind: Kind::Viewer { talk_tx, .. },
                    ..
                }) = self.sessions.get_mut(&id)
                {
                    *talk_tx = None;
                }
            }
            Command::Open {
                id,
                source,
                codec,
                offer,
                reply,
            } => {
                let res = self.open(id, Some((source, codec)), None, &offer);
                let _ = reply.send(res);
            }
            Command::OpenRemote {
                id,
                device_id,
                offer,
                reply,
            } => {
                let res = self.open(id, None, Some(device_id), &offer);
                let _ = reply.send(res);
            }
            Command::ChannelSend { id, text } => {
                if let Some(s) = self.sessions.get_mut(&id)
                    && let Kind::Remote { outbox, .. } = &mut s.kind
                {
                    if outbox.len() >= 4096 {
                        warn!(session = %id, "data channel outbox full; dropping a frame");
                    } else {
                        outbox.push_back(text);
                    }
                    flush_channel(&id, s);
                    s.next_timeout = Instant::now();
                }
            }
            Command::Close { id } => {
                if let Some(mut s) = self.sessions.remove(&id) {
                    s.rtc.disconnect();
                    self.ended(&id, &s);
                }
            }
            Command::Count { reply } => {
                let _ = reply.send(self.sessions.len());
            }
            Command::Stun { servers } => self.stun(&servers),
            Command::AddSockets { sockets } => {
                for (addr, sock) in sockets {
                    spawn_reader(self.sockets.len(), Arc::clone(&sock), self.pkt_tx.clone());
                    self.sockets.push((addr, sock));
                    self.reflexive.push(None);
                }
            }
        }
    }

    fn open(
        &mut self,
        id: String,
        source: Option<(Source, VideoCodec)>,
        device_id: Option<String>,
        offer: &str,
    ) -> Result<String, WebRtcError> {
        let relay_addrs = relay_candidates(offer);
        // A viewer is answered with the stream's codec only, when the
        // phone offered it (ADR 0049: the hub picks another stream or says
        // why before it gets here).
        let codec = source.as_ref().map_or(VideoCodec::H264, |(_, c)| *c);
        let offered = offer_codecs(offer);
        let offer = SdpOffer::from_sdp_string(offer).map_err(|e| WebRtcError::BadOffer(e.to_string()))?;
        if source.is_some() && !offered.contains(&codec) {
            return Err(WebRtcError::Codec(codec));
        }
        let now = Instant::now();
        // Opus too: an offer with an audio m-line must get a well-formed answer
        // (Android rejects `m=audio 0` without a payload type). Camera AAC is
        // transcoded once per source; microphone audio uses the same m-line.
        let mut rtc = RtcConfig::new()
            .clear_codecs()
            .enable_h264(codec == VideoCodec::H264)
            .enable_h265(codec == VideoCodec::H265)
            .enable_opus(true, false)
            .set_sctp_max_buffered_amount(1 << 20)
            .set_stats_interval(Some(STATS_INTERVAL))
            .build(now);
        for (i, (addr, _)) in self.sockets.iter().enumerate() {
            if let Ok(c) = Candidate::host(*addr, "udp") {
                rtc.add_local_candidate(c);
            }
            if let Some(public) = self.reflexive[i].filter(|p| p != addr)
                && let Ok(c) = Candidate::server_reflexive(public, *addr, "udp")
            {
                rtc.add_local_candidate(c);
            }
        }
        let answer = rtc
            .sdp_api()
            .accept_offer(offer)
            .map_err(|e| WebRtcError::BadOffer(e.to_string()))?;
        let answer_sdp = answer.to_sdp_string();
        let kind = match (source, device_id) {
            (Some((source, codec)), _) => {
                let name = match codec {
                    VideoCodec::H264 => "H264",
                    VideoCodec::H265 => "H265",
                };
                if !answer_sdp.contains(name) {
                    return Err(WebRtcError::Codec(codec));
                }
                if source.is_private() {
                    return Err(WebRtcError::Private);
                }
                source.acquire();
                source.start();
                Kind::Viewer {
                    source,
                    codec,
                    mid: None,
                    pt: None,
                    timeline: Timeline::default(),
                    forwarder: None,
                    audio_mid: None,
                    audio_pt: None,
                    audio_forwarder: None,
                    audio_timeline: AudioTimeline::default(),
                    talk_tx: None,
                    need_keyframe: false,
                    last_resync: None,
                    frames_sent: 0,
                    last_seq: None,
                    resyncs: 0,
                    egress: Egress::default(),
                }
            }
            (None, Some(device_id)) => {
                if !answer_sdp.contains("webrtc-datachannel") {
                    return Err(WebRtcError::BadOffer("remote sessions need a data channel".into()));
                }
                Kind::Remote {
                    device_id,
                    channel: None,
                    outbox: std::collections::VecDeque::new(),
                    relay_addrs,
                    relayed: false,
                }
            }
            (None, None) => return Err(WebRtcError::Rtc("session needs a source or a device".into())),
        };
        let remote = matches!(kind, Kind::Remote { .. });
        self.sessions.insert(
            id.clone(),
            Session {
                rtc,
                kind,
                created: now,
                connected: false,
                disconnected_since: None,
                next_timeout: now,
                send_errors: 0,
                // Video is paced; the API tunnel has SCTP's own congestion control.
                pacer: (!remote).then(|| Pacer::new(now)),
                pace_at: None,
            },
        );
        info!(session = %id, remote, "session opened");
        Ok(answer_sdp)
    }

    fn ended(&self, id: &str, s: &Session) {
        match &s.kind {
            Kind::Viewer {
                frames_sent,
                resyncs,
                egress,
                ..
            } => info!(
                session = %id,
                secs = s.created.elapsed().as_secs(),
                frames = frames_sent,
                mbytes = egress.bytes / 1_000_000,
                packets = egress.packets,
                nacks = egress.nacks,
                plis = egress.plis + egress.firs,
                resyncs,
                max_loss = egress.max_loss,
                rtt_ms = ?egress.rtt.map(|r| r.as_millis()),
                send_errors = s.send_errors,
                "viewer gone"
            ),
            Kind::Remote { .. } => {
                info!(session = %id, "remote session gone");
                self.relayed.lock().expect("poisoned").remove(id);
                if let Some(t) = &self.tunnel {
                    let _ = t.try_send(TunnelEvent::Closed {
                        session_id: id.to_string(),
                    });
                }
            }
        }
    }

    /// Send a STUN binding request from every IPv4 socket to every server.
    fn stun(&mut self, servers: &[SocketAddr]) {
        static SEQ: AtomicU64 = AtomicU64::new(1);
        self.stun_pending.clear();
        for (i, (local, sock)) in self.sockets.iter().enumerate() {
            for server in servers.iter().filter(|s| s.is_ipv4() == local.is_ipv4()) {
                let seq = SEQ.fetch_add(1, Ordering::Relaxed);
                let mut txid = [0u8; 12];
                txid[..8].copy_from_slice(&seq.to_be_bytes());
                txid[8..].copy_from_slice(&(i as u32).to_be_bytes());
                if sock.try_send_to(&stun_request(&txid), *server).is_ok() {
                    self.stun_pending.insert(txid, i);
                }
            }
        }
    }

    fn packet(&mut self, pkt: Packet) {
        if let Some((txid, public)) = parse_stun_response(&pkt.data)
            && let Some(i) = self.stun_pending.remove(&txid)
        {
            if self.reflexive[i] != Some(public) {
                info!(local = %self.sockets[i].0, %public, "public address (STUN)");
            }
            self.reflexive[i] = Some(public);
            return;
        }
        let Some((local, _)) = self.sockets.get(pkt.socket) else { return };
        let Ok(contents) = pkt.data.as_slice().try_into() else { return };
        let input = Input::Receive(
            Instant::now(),
            Receive {
                proto: Protocol::Udp,
                source: pkt.source,
                destination: *local,
                contents,
            },
        );
        let Some((id, session)) = self.sessions.iter_mut().find(|(_, s)| s.rtc.accepts(&input)) else {
            return;
        };
        if let Err(e) = session.rtc.handle_input(input) {
            debug!(session = %id, "rtc input: {e}");
        }
        session.next_timeout = Instant::now();
    }

    fn frame(&mut self, id: &str, msg: FrameMsg) {
        let Some(s) = self.sessions.get_mut(id) else { return };
        let connected = s.connected;
        let Kind::Viewer {
            codec,
            need_keyframe,
            last_seq,
            timeline,
            ..
        } = &mut s.kind
        else {
            return;
        };
        match msg {
            FrameMsg::Lagged => *need_keyframe = true,
            FrameMsg::Frame(frame) => {
                if frame.codec != *codec {
                    // The camera sends another codec than this session was
                    // answered for (it changed, or said otherwise): the
                    // phone's decoder can't take it. Ending the session
                    // makes the app connect again, for the codec it sends.
                    warn!(session = %id, answered = codec.as_str(), sent = frame.codec.as_str(), "the stream's codec changed; closing the viewer");
                    s.rtc.disconnect();
                    return;
                }
                if last_seq.is_some_and(|last| frame.seq <= last) {
                    return; // already sent in a resync burst
                }
                if *need_keyframe {
                    if !frame.keyframe {
                        return;
                    }
                    *need_keyframe = false;
                }
                let ts = timeline.map(&frame);
                write(&mut s.rtc, &mut s.kind, connected, &frame, ts);
            }
            FrameMsg::Audio(frame) => {
                if let Kind::Viewer {
                    audio_mid: Some(mid),
                    audio_pt: Some(pt),
                    audio_timeline,
                    ..
                } = &mut s.kind
                    && connected
                    && frame.received.elapsed() < Duration::from_secs(1)
                    && let Some(writer) = s.rtc.writer(*mid)
                {
                    let ts = audio_timeline.map(frame.ts48k);
                    let _ = writer.write(
                        *pt,
                        Instant::now(),
                        MediaTime::from_micros(ts * 1_000_000 / 48_000),
                        Arc::clone(&frame.data),
                    );
                }
            }
        }
        s.next_timeout = Instant::now();
    }

    /// Drive every session's state machine until it's waiting.
    fn tick(&mut self) {
        let now = Instant::now();
        let mut dead = Vec::new();
        for (id, s) in self.sessions.iter_mut() {
            if s.next_timeout <= now
                && let Err(e) = s.rtc.handle_input(Input::Timeout(now))
            {
                debug!(session = %id, "rtc timeout: {e}");
            }
            loop {
                match s.rtc.poll_output() {
                    Ok(Output::Timeout(t)) => {
                        s.next_timeout = t;
                        break;
                    }
                    Ok(Output::Transmit(t)) => {
                        if let Kind::Remote { relay_addrs, relayed, .. } = &mut s.kind
                            && let Some(now_relayed) = path_relayed(relay_addrs, t.destination, &t.contents)
                            && now_relayed != *relayed
                        {
                            *relayed = now_relayed;
                            let mut set = self.relayed.lock().expect("poisoned");
                            if now_relayed {
                                set.insert(id.clone());
                            } else {
                                set.remove(id);
                            }
                            info!(session = %id, relayed = now_relayed, "remote session path");
                        }
                        match &mut s.pacer {
                            Some(pacer) => pacer.push(now, t),
                            None => send(&self.sockets, id, &mut s.send_errors, &t),
                        }
                    }
                    Ok(Output::Event(ev)) => handle_event(id, s, ev, &self.frame_tx, self.tunnel.as_ref()),
                    Err(e) => {
                        warn!(session = %id, "rtc: {e}");
                        dead.push(id.clone());
                        break;
                    }
                }
            }
            if let Some(pacer) = &mut s.pacer {
                while let Some(t) = pacer.pop(now) {
                    send(&self.sockets, id, &mut s.send_errors, &t);
                }
                s.pace_at = pacer.next_at(now);
            }
            let stale_connect = !s.connected && now.duration_since(s.created) > CONNECT_TIMEOUT;
            let gone = s.disconnected_since.is_some_and(|t| now.duration_since(t) > DISCONNECT_GRACE);
            if !s.rtc.is_alive() || stale_connect || gone {
                dead.push(id.clone());
            }
        }
        for id in dead {
            if let Some(s) = self.sessions.remove(&id) {
                self.ended(&id, &s);
            }
        }
    }
}

/// One datagram out of the socket it was meant for.
fn send(sockets: &[(SocketAddr, Arc<UdpSocket>)], id: &str, send_errors: &mut u64, t: &Transmit) {
    if let Some((_, sock)) = sockets.iter().find(|(a, _)| *a == t.source) {
        if let Err(e) = sock.try_send_to(&t.contents, t.destination) {
            *send_errors += 1;
            if send_errors.is_power_of_two() {
                // Packets lost before they left the hub (a full socket buffer).
                warn!(session = %id, errors = *send_errors, "udp send failed: {e}");
            }
        }
    } else {
        debug!(session = %id, src = %t.source, "no socket for transmit source");
    }
}

fn handle_event(
    id: &str,
    s: &mut Session,
    ev: Event,
    frame_tx: &mpsc::Sender<(String, FrameMsg)>,
    tunnel: Option<&mpsc::Sender<TunnelEvent>>,
) {
    match ev {
        Event::MediaData(data) => {
            if let Kind::Viewer {
                audio_mid: Some(mid),
                talk_tx: Some(tx),
                ..
            } = &s.kind
                && data.mid == *mid
                && data.data.len() <= 4096
            {
                let _ = tx.try_send(TalkFrame {
                    data: data.data.to_vec(),
                    received: Instant::now(),
                });
            }
        }
        Event::MediaAdded(m) if m.kind == MediaKind::Audio => {
            if let Kind::Viewer { audio_mid, audio_pt, .. } = &mut s.kind {
                *audio_mid = Some(m.mid);
                *audio_pt = s
                    .rtc
                    .writer(m.mid)
                    .and_then(|writer| writer.payload_params().find(|p| p.spec().codec == Codec::Opus).map(|p| p.pt()));
            }
            maybe_start_audio(id, s, frame_tx);
        }
        Event::MediaAdded(m) if m.kind == MediaKind::Video => {
            if let Kind::Viewer {
                source, codec, mid, pt, ..
            } = &mut s.kind
            {
                *mid = Some(m.mid);
                *pt = pick_pt(&mut s.rtc, m.mid, source, *codec);
                debug!(session = %id, mid = ?m.mid, pt = ?pt, codec = codec.as_str(), "media added");
                if pt.is_none() {
                    warn!(session = %id, codec = codec.as_str(), "no usable payload type for the stream's codec");
                }
            }
            maybe_start(id, s, frame_tx);
        }
        Event::Connected => {
            s.connected = true;
            maybe_start(id, s, frame_tx);
            maybe_start_audio(id, s, frame_tx);
        }
        Event::IceConnectionStateChange(state) => match state {
            IceConnectionState::Disconnected => {
                s.disconnected_since.get_or_insert_with(Instant::now);
            }
            IceConnectionState::Connected | IceConnectionState::Completed | IceConnectionState::Checking => {
                s.disconnected_since = None;
            }
            _ => {}
        },
        Event::MediaEgressStats(st) => {
            if let Kind::Viewer { mid, egress, .. } = &mut s.kind
                && *mid == Some(st.mid)
            {
                let secs = STATS_INTERVAL.as_secs_f64();
                debug!(
                    session = %id,
                    kbps = (st.bytes.saturating_sub(egress.bytes) as f64 * 8.0 / secs / 1000.0) as u64,
                    packets = st.packets.saturating_sub(egress.packets),
                    nacks = st.nacks.saturating_sub(egress.nacks),
                    plis = st.plis.saturating_sub(egress.plis) + st.firs.saturating_sub(egress.firs),
                    loss = ?st.loss,
                    rtt_ms = ?st.rtt.map(|r| r.as_millis()),
                    "viewer egress"
                );
                egress.bytes = st.bytes;
                egress.packets = st.packets;
                egress.nacks = st.nacks;
                egress.plis = st.plis;
                egress.firs = st.firs;
                egress.max_loss = egress.max_loss.max(st.loss.unwrap_or(0.0));
                egress.rtt = st.rtt.or(egress.rtt);
            }
        }
        Event::KeyframeRequest(_) => {
            let connected = s.connected;
            if let Kind::Viewer {
                source,
                last_resync,
                resyncs,
                need_keyframe,
                ..
            } = &mut s.kind
            {
                let ready = last_resync.is_none_or(|t| t.elapsed() > RESYNC_MIN_INTERVAL);
                if connected && ready {
                    *last_resync = Some(Instant::now());
                    *resyncs += 1;
                    let gop = source.gop();
                    let age = gop.first().map(|f| f.received.elapsed());
                    if age.is_some_and(|a| a <= RESYNC_MAX_GOP_AGE) {
                        debug!(session = %id, frames = gop.len(), "keyframe request: re-sending cached GOP");
                        send_burst(&mut s.rtc, &mut s.kind, connected, &gop);
                    } else {
                        // An old GOP is a big burst of old pictures, and the
                        // camera's next keyframe is close: wait for it, and
                        // skip the frames the decoder can't use meanwhile.
                        debug!(session = %id, ?age, "keyframe request: waiting for the next keyframe");
                        *need_keyframe = true;
                    }
                }
            }
        }
        Event::ChannelOpen(cid, label) => {
            if let Kind::Remote { channel, .. } = &mut s.kind
                && label == API_CHANNEL
            {
                *channel = Some(cid);
                if let Some(mut c) = s.rtc.channel(cid) {
                    c.set_buffered_amount_low_threshold(256 * 1024);
                }
                info!(session = %id, "api channel open");
                flush_channel(id, s);
            }
        }
        Event::ChannelBufferedAmountLow(_) => flush_channel(id, s),
        Event::ChannelData(data) => {
            if let Kind::Remote {
                channel: Some(cid),
                device_id,
                ..
            } = &s.kind
                && data.id == *cid
                && !data.binary
                && let Some(t) = tunnel
            {
                let text = String::from_utf8_lossy(&data.data).into_owned();
                if t.try_send(TunnelEvent::Message {
                    session_id: id.to_string(),
                    device_id: device_id.clone(),
                    text,
                })
                .is_err()
                {
                    warn!(session = %id, "api tunnel busy; dropping a request");
                }
            }
        }
        _ => {}
    }
}

/// Write queued frames while the SCTP buffer has room; the rest waits for
/// `ChannelBufferedAmountLow`.
fn flush_channel(id: &str, s: &mut Session) {
    let Kind::Remote {
        channel: Some(cid),
        outbox,
        ..
    } = &mut s.kind
    else {
        return;
    };
    let cid = *cid;
    while let Some(front) = outbox.front() {
        let Some(mut c) = s.rtc.channel(cid) else { return };
        match c.write(false, front.as_bytes()) {
            Ok(true) => {
                outbox.pop_front();
            }
            Ok(false) => return, // full: wait for BufferedAmountLow
            Err(e) => {
                warn!(session = %id, "data channel write failed: {e}");
                outbox.pop_front();
            }
        }
    }
}

/// Fast start, once DTLS is up and the video m-line is known: the cached GOP
/// right away, then live frames.
fn maybe_start(id: &str, s: &mut Session, frame_tx: &mpsc::Sender<(String, FrameMsg)>) {
    let connected = s.connected;
    let Kind::Viewer {
        source,
        mid,
        pt,
        forwarder,
        ..
    } = &mut s.kind
    else {
        return;
    };
    if !connected || mid.is_none() || pt.is_none() || forwarder.is_some() {
        return;
    }
    let (gop, rx) = source.subscribe();
    *forwarder = Some(spawn_forwarder(id.to_string(), rx, frame_tx.clone()));
    send_burst(&mut s.rtc, &mut s.kind, connected, &gop);
    info!(session = %id, cached = gop.len(), "viewer streaming");
}

fn maybe_start_audio(id: &str, s: &mut Session, frame_tx: &mpsc::Sender<(String, FrameMsg)>) {
    let Kind::Viewer {
        source,
        audio_mid: Some(_),
        audio_pt: Some(_),
        audio_forwarder,
        ..
    } = &mut s.kind
    else {
        return;
    };
    if !s.connected || audio_forwarder.is_some() {
        return;
    }
    let mut rx = source.subscribe_audio();
    let tx = frame_tx.clone();
    let id = id.to_string();
    *audio_forwarder = Some(tokio::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(frame) => {
                    if tx.send((id.clone(), FrameMsg::Audio(frame))).await.is_err() {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    }));
}

fn send_burst(rtc: &mut Rtc, kind: &mut Kind, connected: bool, gop: &[Arc<VideoFrame>]) {
    let Kind::Viewer {
        need_keyframe, timeline, ..
    } = kind
    else {
        return;
    };
    if gop.is_empty() {
        *need_keyframe = true; // nothing cached yet: start at the next keyframe
        return;
    }
    let stamps = timeline.burst(gop);
    *need_keyframe = false;
    for (frame, ts) in gop.iter().zip(stamps) {
        write(rtc, kind, connected, frame, ts);
    }
}

fn write(rtc: &mut Rtc, kind: &mut Kind, connected: bool, frame: &VideoFrame, ts90k: u64) {
    let Kind::Viewer {
        codec,
        mid: Some(mid),
        pt: Some(pt),
        frames_sent,
        last_seq,
        ..
    } = kind
    else {
        return;
    };
    // A cached picture of another codec (from before the camera changed)
    // never reaches this session's decoder.
    if !connected || frame.codec != *codec {
        return;
    }
    let Some(writer) = rtc.writer(*mid) else { return };
    if writer
        .write(*pt, Instant::now(), MediaTime::from_90khz(ts90k), Arc::clone(&frame.data))
        .is_ok()
    {
        if *frames_sent == 0 {
            debug!(keyframe = frame.keyframe, bytes = frame.data.len(), "first frame written");
        }
        *frames_sent += 1;
        *last_seq = Some(frame.seq);
    }
}

/// The payload type for the stream's codec. H.264: packetization-mode 1
/// with the camera's profile first, else any H.264. H.265: the camera's
/// profile (Main, Main 10) first, else any H.265.
fn pick_pt(rtc: &mut Rtc, mid: Mid, source: &Source, codec: VideoCodec) -> Option<Pt> {
    let params = source.params().filter(|p| p.codec == codec);
    let writer = rtc.writer(mid)?;
    let mut best: Option<(u8, Pt)> = None;
    for p in writer.payload_params() {
        let spec = p.spec();
        let score = match (codec, spec.codec) {
            (VideoCodec::H264, Codec::H264) => {
                let want = params.as_ref().map(|p| p.profile_level_id >> 16);
                let pm1 = spec.format.packetization_mode == Some(1);
                let profile_match = matches!((want, spec.format.profile_level_id), (Some(w), Some(id)) if id >> 16 == w);
                u8::from(pm1) * 2 + u8::from(profile_match)
            }
            (VideoCodec::H265, Codec::H265) => {
                let want = params.as_ref().map(|p| p.h265_profile);
                let offered = spec.format.h265_profile_tier_level.map(|t| t.profile_id());
                u8::from(want.is_some() && want == offered)
            }
            _ => continue,
        };
        if best.is_none_or(|(b, _)| score > b) {
            best = Some((score, p.pt()));
        }
    }
    best.map(|(_, pt)| pt)
}

/// The video codecs an SDP offer can receive that the hub can send
/// (`a=rtpmap:<pt> H264/90000`, `… H265/90000`), in the offer's order.
pub fn offer_codecs(sdp: &str) -> Vec<VideoCodec> {
    let mut out = Vec::new();
    for line in sdp.lines() {
        let Some(map) = line.trim().strip_prefix("a=rtpmap:") else {
            continue;
        };
        let Some(name) = map.split_whitespace().nth(1).and_then(|e| e.split('/').next()) else {
            continue;
        };
        if let Some(c) = VideoCodec::from_name(name)
            && !out.contains(&c)
        {
            out.push(c);
        }
    }
    out
}

fn spawn_forwarder(
    id: String,
    mut rx: broadcast::Receiver<Arc<VideoFrame>>,
    tx: mpsc::Sender<(String, FrameMsg)>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            let msg = match rx.recv().await {
                Ok(f) => FrameMsg::Frame(f),
                Err(broadcast::error::RecvError::Lagged(_)) => FrameMsg::Lagged,
                Err(broadcast::error::RecvError::Closed) => break,
            };
            if tx.send((id.clone(), msg)).await.is_err() {
                break;
            }
        }
    })
}

/// The relay (TURN) addresses among an SDP's candidates
/// (`a=candidate:<foundation> <component> <transport> <priority> <address> <port> typ relay …`).
pub fn relay_candidates(sdp: &str) -> Vec<SocketAddr> {
    let mut out = Vec::new();
    for line in sdp.lines() {
        let Some(c) = line.trim().strip_prefix("a=candidate:") else {
            continue;
        };
        let fields: Vec<&str> = c.split_whitespace().collect();
        if fields.len() < 8 || fields[6] != "typ" || fields[7] != "relay" {
            continue;
        }
        let (Ok(ip), Ok(port)) = (fields[4].parse::<IpAddr>(), fields[5].parse::<u16>()) else {
            continue;
        };
        let addr = SocketAddr::new(ip, port);
        if !out.contains(&addr) {
            out.push(addr);
        }
    }
    out
}

/// Whether a packet the hub sends shows the session going through a relay:
/// DTLS (first byte 20–63, RFC 7983) always uses the selected pair, so its
/// destination tells; STUN checks and anything else say nothing (None).
fn path_relayed(relay_addrs: &[SocketAddr], destination: SocketAddr, packet: &[u8]) -> Option<bool> {
    match packet.first() {
        Some(20..=63) => Some(relay_addrs.contains(&destination)),
        _ => None,
    }
}

/// RFC 5389 Binding Request with no attributes.
fn stun_request(txid: &[u8; 12]) -> [u8; 20] {
    let mut m = [0u8; 20];
    m[0..2].copy_from_slice(&0x0001u16.to_be_bytes());
    m[4..8].copy_from_slice(&STUN_MAGIC.to_be_bytes());
    m[8..20].copy_from_slice(txid);
    m
}

/// A Binding Success Response: transaction id and the mapped address.
fn parse_stun_response(data: &[u8]) -> Option<([u8; 12], SocketAddr)> {
    if data.len() < 20 || u16::from_be_bytes([data[0], data[1]]) != 0x0101 || u32::from_be_bytes(data[4..8].try_into().ok()?) != STUN_MAGIC
    {
        return None;
    }
    let txid: [u8; 12] = data[8..20].try_into().ok()?;
    let len = usize::from(u16::from_be_bytes([data[2], data[3]]));
    let attrs = data.get(20..20 + len)?;
    let mut i = 0;
    let mut mapped = None;
    while i + 4 <= attrs.len() {
        let ty = u16::from_be_bytes([attrs[i], attrs[i + 1]]);
        let alen = usize::from(u16::from_be_bytes([attrs[i + 2], attrs[i + 3]]));
        let v = attrs.get(i + 4..i + 4 + alen)?;
        if v.len() >= 8 && v[1] == 0x01 {
            let port = u16::from_be_bytes([v[2], v[3]]);
            let ip = u32::from_be_bytes([v[4], v[5], v[6], v[7]]);
            match ty {
                0x0020 => {
                    let addr = SocketAddr::new(IpAddr::V4((ip ^ STUN_MAGIC).into()), port ^ (STUN_MAGIC >> 16) as u16);
                    return Some((txid, addr));
                }
                0x0001 => mapped = Some(SocketAddr::new(IpAddr::V4(ip.into()), port)),
                _ => {}
            }
        }
        i += 4 + alen.div_ceil(4) * 4;
    }
    mapped.map(|a| (txid, a))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(ts: u64, disc: bool) -> Arc<VideoFrame> {
        Arc::new(VideoFrame {
            seq: 0,
            data: Arc::from(&[0u8][..]),
            keyframe: false,
            ts90k: ts,
            received: Instant::now(),
            discontinuity: disc,
            session: 0,
            codec: crate::frame::VideoCodec::H264,
        })
    }

    #[test]
    fn burst_then_live_is_monotonic() {
        let mut tl = Timeline::default();
        let gop = vec![f(1000, false), f(10000, false), f(19000, false)];
        let burst = tl.burst(&gop);
        assert_eq!(burst, vec![0, 90, 180], "cached frames 1 ms apart");
        // The next live frame follows with the camera's real spacing.
        assert_eq!(tl.map(&f(28000, false)), 180 + 9000);
    }

    #[test]
    fn reconnect_keeps_timeline_moving_forward() {
        let mut tl = Timeline::default();
        tl.map(&f(500_000, false));
        let a = tl.map(&f(509_000, false));
        // Camera restarted: timestamps jump back to ~0.
        let b = tl.map(&f(3000, true));
        assert!(b > a);
        let c = tl.map(&f(12000, false));
        assert_eq!(c - b, 9000);
    }

    #[test]
    fn second_burst_after_live_does_not_go_back() {
        let mut tl = Timeline::default();
        tl.burst(&[f(0, false)]);
        let live = tl.map(&f(9000, false));
        let again = tl.burst(&[f(9000, false), f(18000, false)]);
        assert!(again[0] > live);
    }

    #[test]
    fn stun_round_trip() {
        let txid = [7u8; 12];
        let req = stun_request(&txid);
        assert_eq!(&req[0..2], &[0, 1]);
        // A success response with XOR-MAPPED-ADDRESS 203.0.113.9:54321.
        let (ip, port) = (u32::from_be_bytes([203, 0, 113, 9]), 54321u16);
        let mut resp = vec![0x01, 0x01, 0, 12];
        resp.extend_from_slice(&STUN_MAGIC.to_be_bytes());
        resp.extend_from_slice(&txid);
        resp.extend_from_slice(&[0x00, 0x20, 0, 8, 0, 0x01]);
        resp.extend_from_slice(&(port ^ 0x2112).to_be_bytes());
        resp.extend_from_slice(&(ip ^ STUN_MAGIC).to_be_bytes());
        assert_eq!(parse_stun_response(&resp), Some((txid, "203.0.113.9:54321".parse().unwrap())));
        assert_eq!(parse_stun_response(&req), None, "a request isn't a response");
    }

    #[test]
    fn relay_candidates_come_from_typ_relay_lines() {
        // As libwebrtc writes them (with its extensions).
        let sdp = [
            "v=0",
            "m=application 9 UDP/DTLS/SCTP webrtc-datachannel",
            "a=candidate:1 1 udp 2122260223 192.168.1.20 50000 typ host generation 0 network-id 1",
            "a=candidate:2 1 udp 1686052607 203.0.113.9 41000 typ srflx raddr 192.168.1.20 rport 50000 generation 0",
            "a=candidate:3 1 udp 41885439 104.30.1.2 30123 typ relay raddr 203.0.113.9 rport 41000 generation 0 ufrag abcd",
            "a=candidate:4 1 tcp 25108223 104.30.1.2 30124 typ relay raddr 0.0.0.0 rport 0 tcptype passive",
            "a=candidate:5 1 udp 41885439 2606:4700::1 30125 typ relay raddr :: rport 0",
            "a=candidate:6 1 udp 41885439 104.30.1.2 30123 typ relay raddr 203.0.113.9 rport 41000",
            "a=candidate:7 1 udp 2122260223 abc.local 50001 typ host",
            "a=candidate:8 1 udp 41885439 not-an-ip 1 typ relay",
            "a=candidate:9 1 udp 41885439",
        ]
        .join("\r\n");
        assert_eq!(
            relay_candidates(&sdp),
            vec![
                "104.30.1.2:30123".parse::<SocketAddr>().unwrap(),
                "104.30.1.2:30124".parse().unwrap(),
                "[2606:4700::1]:30125".parse().unwrap(),
            ],
            "relay lines only, once each"
        );
        assert!(relay_candidates("v=0\r\na=candidate:1 1 udp 1 10.0.0.2 5000 typ host\r\n").is_empty());
    }

    #[test]
    fn dtls_to_a_relay_address_marks_the_path() {
        let relay: SocketAddr = "104.30.1.2:30123".parse().unwrap();
        let direct: SocketAddr = "203.0.113.9:41000".parse().unwrap();
        let relays = [relay];
        let dtls = [22u8, 0xfe, 0xfd, 0, 0];
        let stun = [0u8, 1, 0, 0];
        assert_eq!(path_relayed(&relays, relay, &dtls), Some(true));
        assert_eq!(path_relayed(&relays, direct, &dtls), Some(false));
        // Connectivity checks go to every candidate: they don't tell.
        assert_eq!(path_relayed(&relays, relay, &stun), None);
        assert_eq!(path_relayed(&relays, relay, &[]), None);
        assert_eq!(path_relayed(&[], direct, &[23u8, 0xfe, 0xfd]), Some(false));
    }

    /// A phone offering audio + video must get an answer with a usable audio
    /// line (Android's parser rejects `m=audio 0` without a payload type).
    #[test]
    fn answers_audio_offers_with_a_payload_type() {
        use str0m::media::{Direction, MediaKind};
        let mut client = RtcConfig::new().build(Instant::now());
        let mut change = client.sdp_api();
        change.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None);
        change.add_media(MediaKind::Audio, Direction::RecvOnly, None, None, None);
        let (offer, _) = change.apply().unwrap();

        let mut hub = RtcConfig::new()
            .clear_codecs()
            .enable_h264(true)
            .enable_opus(true, false)
            .build(Instant::now());
        let answer = hub.sdp_api().accept_offer(offer).unwrap().to_sdp_string();
        let audio = answer.lines().find(|l| l.starts_with("m=audio")).expect("an audio m-line");
        let fields: Vec<&str> = audio.split_whitespace().collect();
        assert!(fields.len() >= 4, "audio m-line needs a payload type: {audio}");
        assert!(answer.contains("H264"));
    }
}
