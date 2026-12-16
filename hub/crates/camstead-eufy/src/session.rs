//! One P2P session with a station, on the home network only (ADR 0060
//! §2), ported from eufy-sdk's `transport/p2p/p2p-session.ts` (Apache-2.0;
//! see `NOTICE`):
//!
//! 1. A local lookup, unicast to the station's LAN address on UDP 32108
//!    (its own port answers), then `CHECK_CAM` with its P2P id until
//!    `CAM_ID` names the station's session address. Never eufy's lookup
//!    servers, never a relay: a station that doesn't answer on the LAN
//!    isn't reached.
//! 2. `GATEWAYINFO`, whose level-1 answer carries the station's cipher id
//!    and, ECIES-wrapped for that cipher's key, the level-2 session key.
//! 3. A live start: a camera on its own session takes `1700`/`1000` (level
//!    2 when there's a key, else level 1) and the `1139` keepalive; a
//!    HomeBase camera takes `1350`/`1003` at level 2, repeated until its
//!    first frame. Both carry our RSA modulus.
//! 4. Every DATA packet is acked; each data type's packets are put back in
//!    order (a hole waits 700 ms for video, 250 ms otherwise), and frames
//!    rejoined across packets. Video and sound go to the caller.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use camstead_cloudkeys::FeedError;
use futures::future::BoxFuture;
use p256::SecretKey;
use serde_json::json;
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tracing::{debug, warn};

use crate::crypto;
use crate::p2p::{self, FrameHeader, cmd, data_type, msg};

/// How long each step takes at most.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub lookup_every: Duration,
    /// The lookup and handshake.
    pub connect: Duration,
    pub heartbeat: Duration,
    /// How long a live start waits for the level-2 key before going on at
    /// level 1 (a camera on its own session) or giving up (a HomeBase's).
    pub level2_grace: Duration,
    pub start_retransmit: Duration,
    pub start_deadline: Duration,
    pub keepalive: Duration,
    /// Nothing from the station for this long ends the session.
    pub silence: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            lookup_every: Duration::from_millis(500),
            connect: Duration::from_secs(5),
            heartbeat: Duration::from_secs(5),
            level2_grace: Duration::from_secs(3),
            start_retransmit: Duration::from_millis(150),
            start_deadline: Duration::from_secs(3),
            keepalive: Duration::from_secs(3),
            silence: Duration::from_secs(15),
        }
    }
}

/// Resolves a station's cipher id to that cipher's ECC private key
/// (eufy's `get_ciphers`, cached by the account).
pub type CipherResolver = Arc<dyn Fn(u16) -> BoxFuture<'static, Option<SecretKey>> + Send + Sync>;

/// The station to reach.
#[derive(Clone)]
pub struct Station {
    pub sn: String,
    pub did: String,
    /// Its LAN address and lookup port.
    pub addr: SocketAddr,
}

/// What a live stream's packets carry, still encrypted as they came.
#[derive(Debug)]
pub enum Media {
    Video { sign_code: u8, body: Bytes },
    Audio { body: Bytes },
}

/// How to start live on one camera.
#[derive(Clone)]
pub struct LiveStart {
    pub channel: u8,
    /// The station admin's user id (or the account's).
    pub account_id: String,
    /// The camera rides a HomeBase's session.
    pub home_base: bool,
    pub modulus_hex: String,
}

enum Cmd {
    Start(LiveStart),
    Level2(Option<([u8; 32], SecretKey)>),
}

/// A connected session. Dropping it ends it (`END` to the station).
pub struct Session {
    socket: Arc<UdpSocket>,
    peer: SocketAddr,
    commands: mpsc::UnboundedSender<Cmd>,
    pub media: mpsc::Receiver<Result<Media, FeedError>>,
    task: tokio::task::JoinHandle<()>,
    ecc: Arc<Mutex<Option<SecretKey>>>,
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.socket.try_send_to(&p2p::packet(msg::END, &[]), self.peer);
        self.task.abort();
    }
}

impl Session {
    /// The lookup and handshake; then the session runs in a task.
    pub async fn connect(station: &Station, resolve: CipherResolver, timing: Timing) -> Result<Self, FeedError> {
        let did = p2p::did_bytes(&station.did)
            .ok_or_else(|| FeedError::Unsupported("this station's P2P id isn't one eufy's P2P takes".into()))?;
        let level1 = p2p::level1_key(&station.sn, &station.did)
            .ok_or_else(|| FeedError::Unsupported("this station's serial and P2P id give no key".into()))?;
        let bind: SocketAddr = if station.addr.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }
            .parse()
            .expect("an address");
        let socket = Arc::new(
            camstead_udp::bind(bind)
                .await
                .map_err(|e| FeedError::Camera(format!("a UDP socket: {e}")))?,
        );
        let peer = handshake(&socket, station, &did, timing).await?;
        debug!(station = %station.addr.ip(), "eufy p2p connected");
        let (commands, cmd_rx) = mpsc::unbounded_channel();
        let (media_tx, media) = mpsc::channel(4096);
        let ecc = Arc::new(Mutex::new(None));
        let mut run = Run {
            socket: Arc::clone(&socket),
            peer,
            level1,
            seq: 0,
            level2: None,
            level2_seq: 0,
            level2_settled: false,
            negotiating: false,
            connected_at: Instant::now(),
            last_pong: None,
            last_heard: Instant::now(),
            last_ping: Instant::now(),
            inbound: HashMap::new(),
            media: media_tx,
            commands: commands.clone(),
            resolve,
            ecc: Arc::clone(&ecc),
            live: None,
            timing,
            dropped: 0,
        };
        let task = tokio::spawn(async move {
            let why = run.run(cmd_rx).await;
            debug!("eufy p2p session ended: {why}");
            let _ = run.media.try_send(Err(FeedError::Camera(why)));
        });
        Ok(Self {
            socket,
            peer,
            commands,
            media,
            task,
            ecc,
        })
    }

    pub fn start_live(&self, start: LiveStart) {
        let _ = self.commands.send(Cmd::Start(start));
    }

    /// The station cipher's ECC key, once negotiated (E2E video).
    pub fn ecc_key(&self) -> Option<SecretKey> {
        self.ecc.lock().expect("poisoned").clone()
    }
}

async fn handshake(socket: &UdpSocket, station: &Station, did: &[u8; 20], timing: Timing) -> Result<SocketAddr, FeedError> {
    let deadline = Instant::now() + timing.connect;
    let lookup = p2p::packet(msg::LOCAL_LOOKUP, &[0, 0]);
    let check = p2p::packet(msg::CHECK_CAM, &p2p::check_cam_payload(did));
    let mut buf = vec![0u8; 2048];
    let mut next_lookup = Instant::now();
    loop {
        let now = Instant::now();
        if now >= deadline {
            return Err(FeedError::Camera(format!(
                "the eufy station at {} didn't answer on the home network",
                station.addr.ip()
            )));
        }
        if now >= next_lookup {
            let _ = socket.send_to(&lookup, station.addr).await;
            next_lookup = now + timing.lookup_every;
        }
        let wait = next_lookup.min(deadline);
        let Ok(Ok((n, from))) = tokio::time::timeout_at(wait, socket.recv_from(&mut buf)).await else {
            continue;
        };
        if from.ip() != station.addr.ip() {
            continue;
        }
        match p2p::kind(&buf[..n]) {
            Some(msg::LOOKUP_RESP) => {
                // Its session port, and a few either side (NAT remapping in the reference).
                for p in from.port().saturating_sub(3)..=from.port().saturating_add(3) {
                    if p > 0 {
                        let _ = socket.send_to(&check, SocketAddr::new(from.ip(), p)).await;
                    }
                }
            }
            Some(msg::CAM_ID) => return Ok(from),
            _ => {}
        }
    }
}

/// One data type's inbound order and reassembly.
#[derive(Default)]
struct Inbound {
    last: Option<u16>,
    held: HashMap<u16, Vec<u8>>,
    hole_since: Option<Instant>,
    /// A frame still arriving: its header (when read) and what came.
    pending: Option<(Option<FrameHeader>, Vec<u8>)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Level {
    One,
    Two,
}

struct Live {
    start: LiveStart,
    sent: Option<Level>,
    /// An own-session start not acked yet: its sequence, packet, first and last send.
    unacked: Option<(u16, Vec<u8>, Instant, Instant)>,
    got_media: bool,
    last_keepalive: Instant,
}

struct Run {
    socket: Arc<UdpSocket>,
    peer: SocketAddr,
    level1: [u8; 16],
    seq: u16,
    level2: Option<[u8; 32]>,
    level2_seq: u32,
    level2_settled: bool,
    negotiating: bool,
    connected_at: Instant,
    last_pong: Option<Vec<u8>>,
    last_heard: Instant,
    last_ping: Instant,
    inbound: HashMap<u8, Inbound>,
    media: mpsc::Sender<Result<Media, FeedError>>,
    commands: mpsc::UnboundedSender<Cmd>,
    resolve: CipherResolver,
    ecc: Arc<Mutex<Option<SecretKey>>>,
    live: Option<Live>,
    timing: Timing,
    dropped: u64,
}

const REORDER_MAX: usize = 128;

impl Run {
    async fn run(&mut self, mut commands: mpsc::UnboundedReceiver<Cmd>) -> String {
        self.send_command(cmd::GATEWAYINFO, &p2p::void_body(p2p::STATION_CHANNEL)).await;
        self.ping().await;
        let mut buf = vec![0u8; 65536];
        let mut tick = tokio::time::interval(Duration::from_millis(50));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                r = self.socket.recv_from(&mut buf) => {
                    let Ok((n, from)) = r else { return "the socket closed".into() };
                    if from != self.peer {
                        continue;
                    }
                    self.last_heard = Instant::now();
                    if let Some(end) = self.packet(&buf[..n]).await {
                        return end;
                    }
                }
                c = commands.recv() => match c {
                    None => return "closed".into(),
                    Some(Cmd::Start(s)) => {
                        self.live = Some(Live {
                            start: s,
                            sent: None,
                            unacked: None,
                            got_media: false,
                            last_keepalive: Instant::now(),
                        });
                        if let Some(end) = self.drive_live().await {
                            return end;
                        }
                    }
                    Some(Cmd::Level2(k)) => {
                        self.negotiating = false;
                        self.level2_settled = true;
                        if let Some((key, ecc)) = k {
                            self.level2 = Some(key);
                            *self.ecc.lock().expect("poisoned") = Some(ecc);
                            debug!("eufy p2p level 2 ready");
                        }
                        if let Some(end) = self.drive_live().await {
                            return end;
                        }
                    }
                },
                _ = tick.tick() => {
                    if self.last_heard.elapsed() > self.timing.silence {
                        return format!("nothing from the station for {} s", self.timing.silence.as_secs());
                    }
                    if self.last_ping.elapsed() >= self.timing.heartbeat {
                        self.ping().await;
                    }
                    self.reorder_timeouts();
                    if let Some(end) = self.drive_live().await {
                        return end;
                    }
                }
            }
        }
    }

    async fn send(&self, kind: u8, payload: &[u8]) {
        let _ = self.socket.send_to(&p2p::packet(kind, payload), self.peer).await;
    }

    async fn ping(&mut self) {
        self.last_ping = Instant::now();
        let data = self.last_pong.clone().unwrap_or_default();
        self.send(msg::PING, &data).await;
    }

    /// A DATA packet of ours: the sequence it took and the packet.
    fn command_packet(&mut self, command: u16, body: &[u8]) -> (u16, Vec<u8>) {
        let seq = self.seq;
        self.seq = self.seq.wrapping_add(1);
        (seq, p2p::packet(msg::DATA, &p2p::command(seq, command, data_type::DATA, body)))
    }

    async fn send_command(&mut self, command: u16, body: &[u8]) {
        let (_, pkt) = self.command_packet(command, body);
        let _ = self.socket.send_to(&pkt, self.peer).await;
    }

    /// One packet from the station; `Some(why)` ends the session.
    async fn packet(&mut self, p: &[u8]) -> Option<String> {
        match p2p::kind(p) {
            Some(msg::PING) => self.send(msg::PONG, &[]).await,
            Some(msg::PONG) => self.last_pong = (p.len() > 4).then(|| p[4..].to_vec()),
            Some(msg::END) => return Some("the station ended the session".into()),
            Some(msg::ACK) => {
                if let Some((data_type::DATA, seqs)) = p2p::parse_ack(p)
                    && let Some(live) = &mut self.live
                    && live.unacked.as_ref().is_some_and(|(s, ..)| seqs.contains(s))
                {
                    live.unacked = None;
                }
            }
            Some(msg::DATA) if p.len() >= 8 => {
                let dt = p[5];
                let seq = u16::from_be_bytes([p[6], p[7]]);
                self.send(msg::ACK, &p2p::ack_payload(dt, seq)).await;
                self.inbound_packet(dt, seq, p[8..].to_vec()).await;
            }
            _ => {}
        }
        None
    }

    async fn inbound_packet(&mut self, dt: u8, seq: u16, body: Vec<u8>) {
        let st = self.inbound.entry(dt).or_default();
        let advance = st.last.map_or(1, |last| seq.wrapping_sub(last));
        if advance == 0 {
            return;
        }
        if advance > 0x8000 {
            if 0x1_0000 - u32::from(advance) <= 1024 {
                return; // a repeat of something delivered
            }
            // The station restarted its numbering.
            *st = Inbound {
                last: Some(seq),
                ..Inbound::default()
            };
            let frames = reassemble(st, body);
            self.frames(dt, frames).await;
            return;
        }
        if advance == 1 {
            st.last = Some(seq);
            let mut frames = reassemble(st, body);
            frames.extend(drain(st));
            self.frames(dt, frames).await;
            return;
        }
        st.held.entry(seq).or_insert(body);
        st.hole_since.get_or_insert_with(Instant::now);
        if st.held.len() > REORDER_MAX {
            let frames = abandon_hole(st);
            self.dropped += 1;
            self.frames(dt, frames).await;
        }
    }

    fn reorder_timeouts(&mut self) {
        let mut out = Vec::new();
        for (dt, st) in &mut self.inbound {
            let wait = if *dt == data_type::VIDEO {
                Duration::from_millis(700)
            } else {
                Duration::from_millis(250)
            };
            if st.hole_since.is_some_and(|t| t.elapsed() >= wait) {
                out.push((*dt, abandon_hole(st)));
            }
        }
        for (dt, frames) in out {
            self.dropped += 1;
            for (h, body) in frames {
                self.frame(dt, h, body);
            }
        }
    }

    async fn frames(&mut self, dt: u8, frames: Vec<(FrameHeader, Vec<u8>)>) {
        for (h, body) in frames {
            self.frame(dt, h, body);
        }
    }

    fn frame(&mut self, _dt: u8, h: FrameHeader, body: Vec<u8>) {
        if h.command == cmd::VIDEO_FRAME || h.command == cmd::AUDIO_FRAME {
            let Some(live) = &mut self.live else { return };
            // A HomeBase serving several cameras tags each frame with its own.
            if live.start.home_base && h.channel != live.start.channel {
                return;
            }
            live.got_media = true;
            let m = if h.command == cmd::VIDEO_FRAME {
                Media::Video {
                    sign_code: h.sign_code,
                    body: body.into(),
                }
            } else {
                Media::Audio { body: body.into() }
            };
            if self.media.try_send(Ok(m)).is_err() {
                self.dropped += 1;
                if self.dropped.is_power_of_two() {
                    warn!(dropped = self.dropped, "eufy p2p: frames dropped (the stream reads too slowly)");
                }
            }
            return;
        }
        let data = if let (2 | 8, Some(key)) = (h.sign_code, self.level2.as_ref()) {
            p2p::level2_open(key, h.sign_code, &body).unwrap_or(body)
        } else if h.sign_code > 0 {
            p2p::level1_open(&self.level1, &body).unwrap_or(body)
        } else {
            body
        };
        if h.command == cmd::GATEWAYINFO && h.sign_code == 1 && self.level2.is_none() && !self.negotiating && !self.level2_settled {
            self.negotiate(data);
        }
    }

    /// The level-2 key from GATEWAYINFO's answer: `cipher id (2 LE) ‖ 00 00
    /// ‖ ECIES envelope`, opened with the cipher's key from eufy's cloud.
    fn negotiate(&mut self, gw: Vec<u8>) {
        if gw.len() < 4 + 97 {
            self.level2_settled = true;
            return;
        }
        self.negotiating = true;
        let cipher = u16::from_le_bytes([gw[0], gw[1]]);
        let resolve = Arc::clone(&self.resolve);
        let commands = self.commands.clone();
        tokio::spawn(async move {
            let key = resolve(cipher).await.and_then(|ecc| {
                let plain = crypto::ecies_unwrap(&gw[4..4 + 97], &ecc, false, false)?;
                let key: [u8; 32] = plain.get(..32)?.try_into().ok()?;
                Some((key, ecc))
            });
            let _ = commands.send(Cmd::Level2(key));
        });
    }

    /// Sends, repeats or keeps alive the live start; `Some(why)` ends.
    async fn drive_live(&mut self) -> Option<String> {
        let now = Instant::now();
        let grace_over = self.connected_at.elapsed() >= self.timing.level2_grace;
        let (level2, settled) = (self.level2.is_some(), self.level2_settled || grace_over);
        let live = self.live.as_mut()?;
        if live.start.home_base {
            if !level2 {
                if settled {
                    return Some("the HomeBase gave no level-2 key".into());
                }
                return None;
            }
            // Started, and repeated until the camera's own frames come.
            let due = live.sent.is_none() || (!live.got_media && live.last_keepalive.elapsed() >= self.timing.keepalive);
            if due {
                live.sent = Some(Level::Two);
                live.last_keepalive = now;
                let start = live.start.clone();
                self.send_home_base_start(&start).await;
            }
            return None;
        }
        // A camera on its own session.
        if let Some((seq, pkt, first, last)) = &mut live.unacked {
            if first.elapsed() >= self.timing.start_deadline {
                debug!(seq = *seq, "eufy p2p: live start not acked; starting afresh");
                live.unacked = None;
                live.sent = None;
            } else if last.elapsed() >= self.timing.start_retransmit {
                *last = now;
                let pkt = pkt.clone();
                let _ = self.socket.send_to(&pkt, self.peer).await;
                return None;
            } else {
                return None;
            }
        }
        let want = if level2 { Level::Two } else { Level::One };
        let live = self.live.as_mut()?;
        if live.sent.is_none() && !level2 && !settled {
            return None; // waiting a moment for the level-2 key
        }
        if live.sent != Some(want) {
            live.sent = Some(want);
            live.last_keepalive = now;
            let start = live.start.clone();
            self.send_own_start(&start, want).await;
        } else if live.last_keepalive.elapsed() >= self.timing.keepalive {
            live.last_keepalive = now;
            let channel = live.start.channel;
            self.send_command(cmd::STREAM_KEEPALIVE, &p2p::void_body(channel)).await;
        }
        None
    }

    async fn send_own_start(&mut self, s: &LiveStart, level: Level) {
        let now = unix_millis();
        let plain = json!({
            "commandType": cmd::START_LIVE,
            "data": {
                "cmd": cmd::START_LIVE,
                "account_id": s.account_id,
                "accountId": s.account_id,
                "mValueStrSub": s.account_id,
                "mChannel": s.channel,
                "mValue3": 0,
                "mValue5": 0,
                "msg_id": 1,
                "camera_type": 0,
                "entrytype": 0,
                "extValue": cmd::START_LIVE,
                "ivalue": 1,
                "restore": 0,
                "streamtype": 2,
                "video_type": 12,
                "timestamp": now,
                "transaction": now.to_string(),
                "encryptkey": s.modulus_hex,
            }
        })
        .to_string();
        let (payload, sign, magic, frame_type) = match (level, self.level2) {
            (Level::Two, Some(key)) => {
                let seq = self.level2_seq;
                self.level2_seq += 1;
                (p2p::level2_seal(&key, seq, plain.as_bytes()), 8, [8, 0], 10)
            }
            _ => (p2p::level1_seal(&self.level1, plain.as_bytes()), 1, [1, 0], 11),
        };
        let body = p2p::body(&payload, s.channel, sign, magic, frame_type);
        let (seq, pkt) = self.command_packet(cmd::CONTROL_PAYLOAD, &body);
        let _ = self.socket.send_to(&pkt, self.peer).await;
        if let Some(live) = &mut self.live {
            let now = Instant::now();
            live.unacked = Some((seq, pkt, now, now));
        }
    }

    async fn send_home_base_start(&mut self, s: &LiveStart) {
        let Some(key) = self.level2 else { return };
        let plain = json!({
            "account_id": s.account_id,
            "cmd": cmd::START_REALTIME_MEDIA,
            "mChannel": s.channel,
            "mValue3": cmd::START_REALTIME_MEDIA,
            "payload": {
                "ClientOS": "Android",
                "accountId": s.account_id,
                "camera_type": 0,
                "entrytype": 0,
                "key": s.modulus_hex,
                "streamtype": 1,
            }
        })
        .to_string();
        let seq = self.level2_seq;
        self.level2_seq += 1;
        let payload = p2p::level2_seal(&key, seq, plain.as_bytes());
        let stream_id = if s.channel == p2p::STATION_CHANNEL || s.channel == 0 {
            0
        } else {
            0x0a + (self.level2_seq & 0x7f) as u8
        };
        let body = p2p::body(&payload, s.channel, 8, [8, 0], stream_id);
        self.send_command(cmd::SET_PAYLOAD, &body).await;
    }
}

/// Frames in one in-order packet body, with what an earlier one left.
fn reassemble(st: &mut Inbound, body: Vec<u8>) -> Vec<(FrameHeader, Vec<u8>)> {
    let mut out = Vec::new();
    let mut buf = match st.pending.take() {
        Some((None, mut start)) => {
            start.extend_from_slice(&body);
            start
        }
        Some((Some(h), mut got)) => {
            got.extend_from_slice(&body);
            let need = h.length as usize;
            if got.len() < need {
                st.pending = Some((Some(h), got));
                return out;
            }
            let rest = got.split_off(need);
            out.push((h, got));
            rest
        }
        None => body,
    };
    loop {
        if buf.len() < p2p::FRAME_HEADER {
            if !buf.is_empty() && p2p::MAGIC.starts_with(&buf[..buf.len().min(4)]) {
                st.pending = Some((None, buf));
            }
            return out;
        }
        let Some(h) = FrameHeader::parse(&buf) else { return out };
        let need = h.length as usize;
        let payload = buf.split_off(p2p::FRAME_HEADER);
        if payload.len() < need {
            st.pending = Some((Some(h), payload));
            return out;
        }
        let mut payload = payload;
        let rest = payload.split_off(need);
        out.push((h, payload));
        buf = rest;
    }
}

/// Held packets that now follow on.
fn drain(st: &mut Inbound) -> Vec<(FrameHeader, Vec<u8>)> {
    let mut out = Vec::new();
    while let Some(last) = st.last {
        let next = last.wrapping_add(1);
        let Some(body) = st.held.remove(&next) else { break };
        st.last = Some(next);
        out.extend(reassemble(st, body));
    }
    st.hole_since = if st.held.is_empty() { None } else { Some(Instant::now()) };
    out
}

/// The missing packet didn't come: drop the frame it belonged to, go on
/// from the earliest held packet.
fn abandon_hole(st: &mut Inbound) -> Vec<(FrameHeader, Vec<u8>)> {
    st.pending = None;
    let last = st.last.unwrap_or(0);
    if let Some(earliest) = st.held.keys().min_by_key(|s| s.wrapping_sub(last)).copied() {
        st.last = Some(earliest.wrapping_sub(1));
    }
    drain(st)
}

fn unix_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(command: u16, body: &[u8]) -> Vec<u8> {
        let mut f = p2p::MAGIC.to_vec();
        f.extend_from_slice(&command.to_le_bytes());
        f.extend_from_slice(&(body.len() as u32).to_le_bytes());
        f.extend_from_slice(&[1, 0, 0, 0, 0, 0]);
        f.extend_from_slice(body);
        f
    }

    #[test]
    fn frames_rejoin_across_packets_and_header_cuts() {
        let mut st = Inbound::default();
        let mut stream = frame(1300, &[7u8; 3000]);
        stream.extend(frame(1301, &[8u8; 10]));
        // Cut so the second frame's header straddles two packets.
        let cut = stream.len() - 20;
        let a = stream[..1200].to_vec();
        let b = stream[1200..cut].to_vec();
        let c = stream[cut..].to_vec();
        assert!(reassemble(&mut st, a).is_empty());
        let out = reassemble(&mut st, b);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].1.len(), 3000);
        let out = reassemble(&mut st, c);
        assert_eq!(out.len(), 1);
        assert_eq!((out[0].0.command, out[0].1.len()), (1301, 10));
    }

    #[test]
    fn holes_are_waited_for_then_skipped() {
        let mut st = Inbound {
            last: Some(9),
            ..Inbound::default()
        };
        st.held.insert(11, frame(1300, &[1]));
        st.held.insert(12, frame(1300, &[2]));
        // 10 came late: 10, 11 and 12 in order.
        st.last = Some(9);
        let mut st2 = Inbound {
            last: Some(10),
            held: st.held.clone(),
            ..Inbound::default()
        };
        assert_eq!(drain(&mut st2).len(), 2);
        // 10 never came: from 11 on.
        let out = abandon_hole(&mut st);
        assert_eq!(out.len(), 2);
        assert_eq!(st.last, Some(12));
        assert!(st.hole_since.is_none());
    }
}
