//! A fake DTLS camera: the device's side of [`crate::iotc`] and
//! [`crate::av`]. One UDP socket, a session per client address; the maker's
//! commands and media come from its [`Firmware`].

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU16, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_cloudkeys::VideoCodec;
use camstead_cloudkeys::sound::alaw;
use camstead_cloudkeys::testing::{FPS, pattern, tone};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tracing::debug;

use super::{Power, Stats, g711_to_linear, pitch};
use crate::av::{self, IOCTRL, LOGIN_RES, LOGIN1, LOGIN2};
use crate::codec;
use crate::dtls::conn::{self, Datagrams, DtlsSender};
use crate::dtls::{Config, DtlsError, Role, Suite};
use crate::frame::{FrameInfo, PROTO_VERSION, Packetizer};
use crate::iotc::{self, CC51_AUTH, CC51_DISCO, CC51_DTLS, CC51_HEADER, CC51_KEEPALIVE, CC51_PACKET};
use crate::transcode;

/// Who the fake camera is.
#[derive(Clone)]
pub struct AvConfig {
    pub uid: String,
    pub enr: String,
    pub mac: String,
    /// Speaks CC51 (newer Wyze firmware) instead of the plain form.
    pub cc51: bool,
    /// Its login answer says it takes sound back.
    pub two_way: bool,
    /// Its DTLS server sends a HelloVerifyRequest first.
    pub hello_verify: bool,
}

/// The maker's firmware: runs for a session's life over its [`AvLink`].
#[async_trait]
pub trait Firmware: Send + Sync + 'static {
    async fn run(self: Arc<Self>, link: AvLink);
}

fn u16le(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}

/// One client's session: where its channels' DTLS goes.
struct Peer {
    addr: SocketAddr,
    cc51: bool,
    sid: [u8; 8],
    ticket: u16,
    channels: Mutex<[Option<mpsc::Sender<Vec<u8>>>; 2]>,
    seq: AtomicU16,
    task: Mutex<Option<JoinHandle<()>>>,
}

struct Shared {
    socket: Arc<UdpSocket>,
    cfg: AvConfig,
    auth: String,
    stats: Arc<Stats>,
    power: Arc<Power>,
    firmware: Arc<dyn Firmware>,
    peers: Mutex<HashMap<SocketAddr, Arc<Peer>>>,
}

impl Shared {
    async fn write(&self, peer: &Peer, channel: u8, payload: &[u8]) -> std::io::Result<()> {
        if self.power.is_off() {
            return Ok(());
        }
        let b = if peer.cc51 {
            iotc::cc51_data(channel, peer.ticket, &peer.sid, payload, &self.cfg.uid, &self.auth)
        } else {
            let seq = peer.seq.fetch_add(1, Ordering::Relaxed);
            transcode::encode_blob(&iotc::data(iotc::DATA_RX, seq, &peer.sid, channel, payload))
        };
        self.socket.send_to(&b, peer.addr).await.map(|_| ())
    }
}

/// Channel `channel` of a session, as DTLS sees it.
struct PeerChannel {
    shared: Arc<Shared>,
    peer: Arc<Peer>,
    channel: u8,
}

#[async_trait]
impl Datagrams for PeerChannel {
    async fn send(&self, datagram: &[u8]) -> std::io::Result<()> {
        self.shared.write(&self.peer, self.channel, datagram).await
    }
}

fn register(shared: &Arc<Shared>, peer: &Arc<Peer>, channel: u8) -> (Arc<dyn Datagrams>, mpsc::Receiver<Vec<u8>>) {
    let (tx, rx) = mpsc::channel(512);
    peer.channels.lock().expect("poisoned")[usize::from(channel & 1)] = Some(tx);
    (
        Arc::new(PeerChannel {
            shared: Arc::clone(shared),
            peer: Arc::clone(peer),
            channel,
        }),
        rx,
    )
}

/// A fake DTLS camera on one UDP address.
pub struct FakeAvCamera {
    addr: SocketAddr,
    pub stats: Arc<Stats>,
    pub power: Arc<Power>,
    task: JoinHandle<()>,
    shared: Arc<Shared>,
}

impl Drop for FakeAvCamera {
    fn drop(&mut self) {
        self.task.abort();
        for p in self.shared.peers.lock().expect("poisoned").values() {
            if let Some(t) = p.task.lock().expect("poisoned").take() {
                t.abort();
            }
        }
    }
}

impl FakeAvCamera {
    pub async fn start(bind: SocketAddr, cfg: AvConfig, firmware: Arc<dyn Firmware>) -> std::io::Result<Self> {
        let socket = Arc::new(camstead_udp::bind(bind).await?);
        let addr = socket.local_addr()?;
        let auth = iotc::auth_key(&cfg.enr, &cfg.mac);
        let shared = Arc::new(Shared {
            socket,
            cfg,
            auth,
            stats: Arc::new(Stats::default()),
            power: Arc::new(Power::default()),
            firmware,
            peers: Mutex::new(HashMap::new()),
        });
        let task = tokio::spawn(serve(Arc::clone(&shared)));
        Ok(Self {
            addr,
            stats: Arc::clone(&shared.stats),
            power: Arc::clone(&shared.power),
            task,
            shared,
        })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Ends every session (the camera rebooted, or was unplugged with
    /// [`Power`]).
    pub fn drop_sessions(&self) {
        let mut peers = self.shared.peers.lock().expect("poisoned");
        for p in peers.values() {
            if let Some(t) = p.task.lock().expect("poisoned").take() {
                t.abort();
            }
        }
        peers.clear();
    }
}

async fn serve(shared: Arc<Shared>) {
    let mut buf = vec![0u8; 2048];
    let mut keepalive = tokio::time::interval(Duration::from_secs(1));
    let mut counter = 0u32;
    loop {
        let (n, from) = tokio::select! {
            r = shared.socket.recv_from(&mut buf) => match r {
                Ok(x) => x,
                Err(_) => break,
            },
            _ = keepalive.tick() => {
                counter = counter.wrapping_add(2);
                let peers: Vec<Arc<Peer>> = shared.peers.lock().expect("poisoned").values().cloned().collect();
                if shared.power.is_off() {
                    continue;
                }
                for p in peers {
                    let b = if p.cc51 {
                        iotc::cc51_keepalive(counter, &p.sid, &shared.cfg.uid, &shared.auth)
                    } else {
                        let mut echo = [0u8; 8];
                        echo[..4].copy_from_slice(&counter.to_le_bytes());
                        transcode::encode_blob(&iotc::keepalive(iotc::KEEPALIVE_RES, &echo))
                    };
                    let _ = shared.socket.send_to(&b, p.addr).await;
                }
                continue;
            }
        };
        if shared.power.is_off() {
            let mut peers = shared.peers.lock().expect("poisoned");
            for p in peers.values() {
                if let Some(t) = p.task.lock().expect("poisoned").take() {
                    t.abort();
                }
            }
            peers.clear();
            continue;
        }
        let b = buf[..n].to_vec();
        if let Some(cmd) = iotc::cc51_cmd(&b) {
            if shared.cfg.cc51 {
                cc51(&shared, from, cmd, &b).await;
            }
            continue;
        }
        if n < 16 || shared.cfg.cc51 {
            continue;
        }
        plain(&shared, from, &transcode::decode_blob(&b)).await;
    }
}

fn peer(shared: &Shared, from: SocketAddr) -> Option<Arc<Peer>> {
    shared.peers.lock().expect("poisoned").get(&from).cloned()
}

fn route(shared: &Shared, from: SocketAddr, channel: u8, payload: &[u8]) {
    if let Some(p) = peer(shared, from) {
        let tx = p.channels.lock().expect("poisoned")[usize::from(channel & 1)].clone();
        if let Some(tx) = tx {
            let _ = tx.try_send(payload.to_vec());
        }
    }
}

async fn plain(shared: &Arc<Shared>, from: SocketAddr, d: &[u8]) {
    match u16le(d, 8) {
        iotc::DISCO_REQ => {
            let Some((uid, sid, stage, auth)) = iotc::parse_disco(d) else {
                return;
            };
            if stage != 1 {
                return;
            }
            if uid != shared.cfg.uid || auth != shared.auth {
                Stats::add(&shared.stats.refused_discoveries);
                return;
            }
            Stats::add(&shared.stats.discoveries);
            let mut res = iotc::disco(&uid, &sid, 1, "");
            res[8..10].copy_from_slice(&iotc::DISCO_RES.to_le_bytes());
            let _ = shared.socket.send_to(&transcode::encode_blob(&res), from).await;
        }
        iotc::SESSION_REQ if d.len() >= 52 => {
            let sid: [u8; 8] = d[36..44].try_into().expect("8 bytes");
            let mut res = d.to_vec();
            res[8..10].copy_from_slice(&iotc::SESSION_RES.to_le_bytes());
            let _ = shared.socket.send_to(&transcode::encode_blob(&res), from).await;
            if peer(shared, from).is_none() {
                start_session(shared, from, false, sid, 0);
            }
        }
        iotc::DATA_TX if d.len() > 28 => route(shared, from, d[14], &d[28..]),
        _ => {}
    }
}

async fn cc51(shared: &Arc<Shared>, from: SocketAddr, cmd: u16, b: &[u8]) {
    let (uid, auth) = (&shared.cfg.uid, &shared.auth);
    match cmd {
        CC51_DISCO if b.len() >= CC51_PACKET => {
            if b[32..52] != iotc::cc51_hmac(uid, auth, &b[..32]) {
                Stats::add(&shared.stats.refused_discoveries);
                return;
            }
            let sid: [u8; 8] = b[16..24].try_into().expect("8 bytes");
            match u16le(b, 12) {
                0 => {
                    Stats::add(&shared.stats.discoveries);
                    let ticket = 0x4000 | (rand::random::<u16>() & 0x0fff);
                    let _ = shared
                        .socket
                        .send_to(&iotc::cc51_disco(1, ticket, &sid, false, uid, auth), from)
                        .await;
                }
                2 => {
                    let ticket = u16le(b, 14);
                    let _ = shared
                        .socket
                        .send_to(&iotc::cc51_disco(3, ticket, &sid, true, uid, auth), from)
                        .await;
                    if peer(shared, from).is_none() {
                        start_session(shared, from, true, sid, ticket);
                    }
                }
                _ => {}
            }
        }
        CC51_DTLS if b.len() >= CC51_HEADER + CC51_AUTH => {
            if b[b.len() - CC51_AUTH..] != iotc::cc51_hmac(uid, auth, &b[..CC51_HEADER]) {
                return;
            }
            let channel = (u16le(b, 12) >> 8) as u8;
            route(shared, from, channel, &b[CC51_HEADER..b.len() - CC51_AUTH]);
        }
        CC51_KEEPALIVE => {}
        _ => {}
    }
}

fn start_session(shared: &Arc<Shared>, from: SocketAddr, cc51: bool, sid: [u8; 8], ticket: u16) {
    let p = Arc::new(Peer {
        addr: from,
        cc51,
        sid,
        ticket,
        channels: Mutex::new([None, None]),
        seq: AtomicU16::new(0),
        task: Mutex::new(None),
    });
    let (out, inbound) = register(shared, &p, 0);
    shared.peers.lock().expect("poisoned").insert(from, Arc::clone(&p));
    let s = Arc::clone(shared);
    let p2 = Arc::clone(&p);
    let task = tokio::spawn(async move {
        Stats::add(&s.stats.open);
        session(Arc::clone(&s), Arc::clone(&p2), out, inbound).await;
        s.stats.open.fetch_sub(1, Ordering::SeqCst);
        s.peers.lock().expect("poisoned").remove(&p2.addr);
    });
    *p.task.lock().expect("poisoned") = Some(task);
}

async fn session(shared: Arc<Shared>, peer: Arc<Peer>, out: Arc<dyn Datagrams>, inbound: mpsc::Receiver<Vec<u8>>) {
    let psk = iotc::psk(&shared.cfg.enr).to_vec();
    let mut cfg = Config::new(Role::Server, Suite::EcdhePskChacha20, psk);
    cfg.hello_verify = shared.cfg.hello_verify;
    let (tx, mut rx) = match conn::connect(cfg, out, inbound, Duration::from_secs(10)).await {
        Ok(c) => c,
        Err(e) => {
            debug!("fake tutk camera: DTLS failed: {e}");
            Stats::add(&shared.stats.dtls_failed);
            return;
        }
    };
    Stats::add(&shared.stats.sessions);
    // The login, then commands to the firmware.
    let (cmd_tx, cmd_rx) = mpsc::channel(64);
    let logged = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (s, t, l) = (Arc::clone(&shared), tx.clone(), Arc::clone(&logged));
    let reader = tokio::spawn(async move {
        while let Some(d) = rx.recv().await {
            if d.len() < 2 {
                continue;
            }
            match u16le(&d, 0) {
                LOGIN1 | LOGIN2 => {
                    let Some((_, id, user, password)) = av::parse_login(&d) else {
                        continue;
                    };
                    if user != "admin" || password != s.cfg.enr {
                        Stats::add(&s.stats.refused_logins);
                        continue;
                    }
                    if !l.swap(true, Ordering::SeqCst) {
                        Stats::add(&s.stats.logins);
                    }
                    let _ = t.send(av::login_response(u32::from_le_bytes(id), s.cfg.two_way)).await;
                }
                av::ACK => Stats::add(&s.stats.acks),
                PROTO_VERSION if d.len() >= 18 && u16le(&d, 16) == IOCTRL => {
                    if let Some(hl) = av::command_hl(&d) {
                        Stats::add(&s.stats.commands);
                        let _ = cmd_tx.try_send(hl.to_vec());
                    }
                }
                _ => {}
            }
        }
    });
    while !logged.load(Ordering::SeqCst) {
        if reader.is_finished() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let link = AvLink {
        commands: cmd_rx,
        tx: tx.clone(),
        seq: AtomicU32::new(0),
        packetizer: tokio::sync::Mutex::new(Packetizer::default()),
        shared: Arc::clone(&shared),
        peer: Arc::clone(&peer),
        speaker: Mutex::new(None),
    };
    let fw = Arc::clone(&shared.firmware);
    tokio::select! {
        _ = fw.run(link) => {}
        _ = reader => {}
    }
    tx.close().await;
}

/// A session's link to its firmware.
pub struct AvLink {
    commands: mpsc::Receiver<Vec<u8>>,
    tx: DtlsSender,
    seq: AtomicU32,
    packetizer: tokio::sync::Mutex<Packetizer>,
    shared: Arc<Shared>,
    peer: Arc<Peer>,
    speaker: Mutex<Option<JoinHandle<()>>>,
}

impl Drop for AvLink {
    fn drop(&mut self) {
        if let Some(t) = self.speaker.lock().expect("poisoned").take() {
            t.abort();
        }
    }
}

impl AvLink {
    /// The hub's next command (an HL message); `None` once it's gone.
    pub async fn next_command(&mut self) -> Option<Vec<u8>> {
        self.commands.recv().await
    }

    /// An answer (an HL message), as the camera's IOCtrl.
    pub async fn answer(&self, hl: &[u8]) -> Result<(), DtlsError> {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed);
        self.tx.send(av::ioctl(seq, (seq & 0xffff) as u16, hl)).await
    }

    /// One frame on `channel`, cut into packets.
    pub async fn frame(&self, channel: u8, data: &[u8], info: &FrameInfo) -> Result<(), DtlsError> {
        let packets = self
            .packetizer
            .lock()
            .await
            .frame(channel, data, info, self.shared.cfg.mac.as_bytes());
        for p in packets {
            self.tx.send(p).await?;
        }
        if channel == crate::frame::CHANNEL_AUDIO {
            Stats::add(&self.shared.stats.audio_frames);
        } else {
            Stats::add(&self.shared.stats.frames);
            if info.keyframe() {
                Stats::add(&self.shared.stats.keyframes);
            }
        }
        Ok(())
    }

    pub fn config(&self) -> &AvConfig {
        &self.shared.cfg
    }

    pub fn stats(&self) -> &Stats {
        &self.shared.stats
    }

    /// Opens the speaker channel as the camera does once told to: DTLS as
    /// the client on channel 1, a login to the hub, then the hub's sound
    /// is read (counted, its pitch measured) until the session ends.
    pub async fn open_speaker(&self) -> Result<(), String> {
        let (out, inbound) = register(&self.shared, &self.peer, 1);
        let psk = iotc::psk(&self.shared.cfg.enr).to_vec();
        let (tx, mut rx) = conn::connect(
            Config::new(Role::Client, Suite::PskAes128CbcSha256, psk),
            out,
            inbound,
            Duration::from_secs(5),
        )
        .await
        .map_err(|e| e.to_string())?;
        let id: [u8; 4] = rand::random();
        let req = av::login(LOGIN1, 570, 1, id, &self.shared.cfg.enr);
        let mut ok = false;
        for _ in 0..5 {
            tx.send(req.clone()).await.map_err(|e| e.to_string())?;
            if let Ok(Some(d)) = tokio::time::timeout(Duration::from_secs(1), rx.recv()).await
                && d.len() >= 24
                && u16le(&d, 0) == LOGIN_RES
                && d[20..24] == id
            {
                ok = true;
                break;
            }
        }
        if !ok {
            return Err("the hub didn't answer the speaker's login".into());
        }
        Stats::add(&self.shared.stats.speakers);
        let stats = Arc::clone(&self.shared.stats);
        let task = tokio::spawn(async move {
            let _keep = tx;
            let mut heard: Vec<i16> = Vec::new();
            let mut rate = 8000;
            while let Some(d) = rx.recv().await {
                let Some((codec_id, payload)) = crate::frame::parse_audio_out(&d) else {
                    continue;
                };
                Stats::add(&stats.talk_frames);
                let samples: Vec<i16> = match codec_id {
                    codec::PCMA | codec::PCMU => payload.iter().map(|b| g711_to_linear(codec_id == codec::PCMA, *b)).collect(),
                    codec::PCML => payload.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect(),
                    _ => continue,
                };
                let fi = &d[d.len() - 16..];
                rate = codec::audio_params(fi[2]).0.max(1);
                stats.talk_samples.fetch_add(samples.len() as u64, Ordering::SeqCst);
                heard.extend_from_slice(&samples);
                let keep = rate as usize;
                if heard.len() > keep {
                    heard.drain(..heard.len() - keep);
                }
                stats.talk_hz.store(pitch(&heard, rate), Ordering::SeqCst);
            }
            let _ = rate;
        });
        *self.speaker.lock().expect("poisoned") = Some(task);
        Ok(())
    }
}

/// A test pattern for a firmware to send: ffmpeg's `testsrc2` at its 10
/// frames a second, keyframes as the pattern has them, and a 1 kHz tone as
/// 20 ms sound frames.
pub struct Pattern {
    units: Vec<Bytes>,
    next: usize,
    codec: VideoCodec,
    sample: u64,
    started: tokio::time::Instant,
    frame_no: u32,
}

impl Pattern {
    pub fn new(codec: VideoCodec) -> Self {
        Self {
            units: pattern(codec),
            next: 0,
            codec,
            sample: 0,
            started: tokio::time::Instant::now(),
            frame_no: 0,
        }
    }

    /// The time between pictures.
    pub fn frame_interval() -> Duration {
        Duration::from_millis(1000 / u64::from(FPS))
    }

    /// The frame info's clock: microseconds, wrapping each second.
    fn clock(&self) -> u32 {
        (self.started.elapsed().as_micros() % 1_000_000) as u32
    }

    /// The next picture, its channel and frame info.
    pub fn video(&mut self, res_tier: u8, bitrate: u8) -> (u8, Bytes, FrameInfo) {
        let au = self.units[self.next % self.units.len()].clone();
        self.next += 1;
        self.frame_no = self.frame_no.wrapping_add(1);
        let key = camstead_cloudkeys::feed::is_keyframe(self.codec, &au);
        let info = FrameInfo {
            codec: if self.codec == VideoCodec::H264 { codec::H264 } else { codec::H265 },
            flags: u8::from(key),
            online: 1,
            fps: FPS as u8,
            res_tier,
            bitrate,
            timestamp: self.clock(),
            session: 0x0000_7a1e,
            payload_size: au.len() as u32,
            frame_no: self.frame_no,
            ..FrameInfo::default()
        };
        let ch = if key {
            crate::frame::CHANNEL_IVIDEO
        } else {
            crate::frame::CHANNEL_PVIDEO
        };
        (ch, au, info)
    }

    /// 20 ms of the tone in `codec_id` (G.711 or 16-bit PCM) at `rate`.
    pub fn audio(&mut self, codec_id: u8, rate: u32) -> (Vec<u8>, FrameInfo) {
        let pcm = tone(rate, 20, self.sample);
        self.sample += pcm.len() as u64;
        self.frame_no = self.frame_no.wrapping_add(1);
        let data: Vec<u8> = match codec_id {
            codec::PCML => pcm.iter().flat_map(|s| s.to_le_bytes()).collect(),
            codec::PCMU => pcm.iter().map(|s| codec::ulaw(*s)).collect(),
            _ => pcm.iter().map(|s| alaw(*s)).collect(),
        };
        let info = FrameInfo {
            codec: codec_id,
            flags: codec::audio_flags(rate, false),
            online: 1,
            timestamp: self.clock(),
            payload_size: data.len() as u32,
            frame_no: self.frame_no,
            ..FrameInfo::default()
        };
        (data, info)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ulaw_round_trips_roughly() {
        for s in [-20000i16, -500, 0, 500, 20000] {
            let back = g711_to_linear(false, codec::ulaw(s));
            assert!(
                (i32::from(back) - i32::from(s)).abs() <= i32::from(s).abs() / 16 + 8,
                "{s} → {back}"
            );
        }
    }
}
