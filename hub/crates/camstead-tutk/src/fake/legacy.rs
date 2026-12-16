//! A fake camera on the older TUTK (sessions 16 and 25): the device's side
//! of [`crate::legacy`]. Its commands and media come from its [`Firmware`]
//! (Xiaomi's miss in `camstead-xiaomi`).

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use super::{Power, Stats};
use crate::legacy::{CMD_HEADER, CMD_HEADER_25, MSG_HEADER, Version, parse_client_start};
use crate::transcode;

/// Who the fake camera is.
#[derive(Clone)]
pub struct LegacyConfig {
    pub uid: String,
    /// What its client start takes (`Miss`, `client` for miss).
    pub username: String,
    pub password: String,
    pub version: Version,
}

/// The maker's firmware: runs for a session's life over its [`LegacyLink`].
#[async_trait]
pub trait Firmware: Send + Sync + 'static {
    async fn run(self: Arc<Self>, link: LegacyLink);
}

struct Peer {
    addr: SocketAddr,
    sid16: [u8; 16],
    commands: mpsc::Sender<(u32, Vec<u8>)>,
    seq_ch0: AtomicU16,
    seq_cmd: AtomicU16,
    media_seq: AtomicU16,
    frame_seq: AtomicU16,
    task: Mutex<Option<JoinHandle<()>>>,
}

struct Shared {
    socket: Arc<UdpSocket>,
    cfg: LegacyConfig,
    stats: Arc<Stats>,
    power: Arc<Power>,
    firmware: Arc<dyn Firmware>,
    peers: Mutex<HashMap<SocketAddr, Arc<Peer>>>,
}

impl Shared {
    fn version_byte(&self) -> u8 {
        match self.cfg.version {
            Version::S16 => 0x12,
            Version::S25 => 0x19,
        }
    }

    /// A message from the camera on channel `ch` with `cmd` after the
    /// 28-byte header.
    async fn send(&self, peer: &Peer, ch: u8, cmd: &[u8]) {
        if self.power.is_off() {
            return;
        }
        let mut m = vec![0u8; MSG_HEADER + cmd.len()];
        m[..3].copy_from_slice(&[0x04, 0x02, self.version_byte()]);
        m[3] = 0x0a;
        let len = (m.len() - 16) as u16;
        m[4..6].copy_from_slice(&len.to_le_bytes());
        m[6..8].copy_from_slice(&peer.seq_ch0.fetch_add(1, Ordering::Relaxed).to_le_bytes());
        m[8..11].copy_from_slice(&[0x08, 0x04, 0x12]);
        m[12..28].copy_from_slice(&peer.sid16);
        m[14] = ch;
        m[MSG_HEADER..].copy_from_slice(cmd);
        let _ = self.socket.send_to(&transcode::encode(&m), peer.addr).await;
    }
}

/// A fake camera on the older TUTK.
pub struct FakeLegacyCamera {
    addr: SocketAddr,
    pub stats: Arc<Stats>,
    pub power: Arc<Power>,
    task: JoinHandle<()>,
    shared: Arc<Shared>,
}

impl Drop for FakeLegacyCamera {
    fn drop(&mut self) {
        self.task.abort();
        for p in self.shared.peers.lock().expect("poisoned").values() {
            if let Some(t) = p.task.lock().expect("poisoned").take() {
                t.abort();
            }
        }
    }
}

impl FakeLegacyCamera {
    pub async fn start(bind: SocketAddr, cfg: LegacyConfig, firmware: Arc<dyn Firmware>) -> std::io::Result<Self> {
        let socket = Arc::new(camstead_udp::bind(bind).await?);
        let addr = socket.local_addr()?;
        let shared = Arc::new(Shared {
            socket,
            cfg,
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
}

async fn serve(shared: Arc<Shared>) {
    let mut buf = vec![0u8; 2048];
    loop {
        let Ok((n, from)) = shared.socket.recv_from(&mut buf).await else {
            break;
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
        if n < 16 {
            continue;
        }
        let m = transcode::decode(&buf[..n]);
        // The lookup straight to the camera: its answer and version.
        if m.len() >= 68 && m[8..11] == [0x01, 0x06, 0x21] {
            let uid = String::from_utf8_lossy(m[16..36].split(|c| *c == 0).next().unwrap_or_default()).into_owned();
            if uid != shared.cfg.uid {
                Stats::add(&shared.stats.refused_discoveries);
                continue;
            }
            if m[64] == crate::legacy::STAGE_BROADCAST {
                Stats::add(&shared.stats.discoveries);
                let mut r = vec![0u8; 200];
                r[..3].copy_from_slice(&[0x04, 0x02, shared.version_byte()]);
                r[3] = 0x02;
                r[4..6].copy_from_slice(&((200 - 16) as u16).to_le_bytes());
                r[8..12].copy_from_slice(&[0x02, 0x06, 0x12, 0x00]);
                r[16..16 + uid.len().min(20)].copy_from_slice(&uid.as_bytes()[..uid.len().min(20)]);
                // The SDK's version, read from the answer's tail: 3.3.0.6.
                r[184..188].copy_from_slice(&[0x06, 0x00, 0x03, 0x03]);
                let _ = shared.socket.send_to(&transcode::encode(&r), from).await;
            }
            continue;
        }
        if m.len() < MSG_HEADER + 2 || m[8..11] != [0x07, 0x04, 0x21] {
            continue;
        }
        let ch = if m[14] == 1 { 1 } else { 0 };
        let cmd = &m[MSG_HEADER..];
        if let Some((start_ch, user, password)) = parse_client_start(&m) {
            if user != shared.cfg.username || password != shared.cfg.password {
                Stats::add(&shared.stats.refused_logins);
                continue;
            }
            let sid16: [u8; 16] = m[12..28].try_into().expect("16 bytes");
            let p = peer_for(&shared, from, sid16);
            if start_ch == 0 {
                Stats::add(&shared.stats.logins);
            }
            // The answer the client start waits for: 0x14 (16), 0x21 (25).
            let mut a = vec![0u8; 56 + 4];
            a[1] = match shared.cfg.version {
                Version::S16 => 0x14,
                Version::S25 => 0x21,
            };
            a[2] = 0x0b;
            shared.send(&p, start_ch, &a).await;
            continue;
        }
        let Some(p) = shared.peers.lock().expect("poisoned").get(&from).cloned() else {
            continue;
        };
        if ch != 0 {
            continue;
        }
        match (shared.cfg.version, cmd[0], cmd[1]) {
            (Version::S16, 0x00, 0x70) if cmd.len() >= CMD_HEADER + 4 => {
                let mut ack = vec![0u8; CMD_HEADER];
                ack[..2].copy_from_slice(&[0x00, 0x71]);
                ack[2..6].copy_from_slice(&cmd[2..6]);
                shared.send(&p, 0, &ack).await;
                let t = u32::from_le_bytes(cmd[CMD_HEADER..CMD_HEADER + 4].try_into().expect("4 bytes"));
                Stats::add(&shared.stats.commands);
                let _ = p.commands.try_send((t, cmd[CMD_HEADER + 4..].to_vec()));
            }
            (Version::S25, 0x00, 0x70) if cmd.len() >= CMD_HEADER_25 + 4 => {
                // Counters: the command's number is acknowledged.
                let mut c = vec![0u8; CMD_HEADER];
                c[..4].copy_from_slice(&[0x09, 0x00, 0x0b, 0x00]);
                c[12..14].copy_from_slice(&cmd[4..6]);
                shared.send(&p, 0, &c).await;
                let t = u32::from_le_bytes(cmd[CMD_HEADER_25..CMD_HEADER_25 + 4].try_into().expect("4 bytes"));
                Stats::add(&shared.stats.commands);
                let _ = p.commands.try_send((t, cmd[CMD_HEADER_25 + 4..].to_vec()));
            }
            _ => {}
        }
    }
}

fn peer_for(shared: &Arc<Shared>, from: SocketAddr, sid16: [u8; 16]) -> Arc<Peer> {
    let mut peers = shared.peers.lock().expect("poisoned");
    if let Some(p) = peers.get(&from) {
        return Arc::clone(p);
    }
    let (tx, rx) = mpsc::channel(64);
    let p = Arc::new(Peer {
        addr: from,
        sid16,
        commands: tx,
        seq_ch0: AtomicU16::new(0),
        seq_cmd: AtomicU16::new(0),
        media_seq: AtomicU16::new(0),
        frame_seq: AtomicU16::new(0),
        task: Mutex::new(None),
    });
    peers.insert(from, Arc::clone(&p));
    Stats::add(&shared.stats.sessions);
    let link = LegacyLink {
        commands: rx,
        shared: Arc::clone(shared),
        peer: Arc::clone(&p),
    };
    let fw = Arc::clone(&shared.firmware);
    let s = Arc::clone(shared);
    let task = tokio::spawn(async move {
        Stats::add(&s.stats.open);
        fw.run(link).await;
        s.stats.open.fetch_sub(1, Ordering::SeqCst);
    });
    *p.task.lock().expect("poisoned") = Some(task);
    p
}

/// A session's link to its firmware.
pub struct LegacyLink {
    commands: mpsc::Receiver<(u32, Vec<u8>)>,
    shared: Arc<Shared>,
    peer: Arc<Peer>,
}

impl LegacyLink {
    /// The hub's next command: its type and data.
    pub async fn next_command(&mut self) -> Option<(u32, Vec<u8>)> {
        self.commands.recv().await
    }

    /// A command from the camera.
    pub async fn answer(&self, ctrl_type: u32, data: &[u8]) {
        let seq = self.peer.seq_cmd.fetch_add(1, Ordering::Relaxed);
        let header = match self.shared.cfg.version {
            Version::S16 => CMD_HEADER,
            Version::S25 => CMD_HEADER_25,
        };
        let mut c = vec![0u8; header + 4 + data.len()];
        c[..4].copy_from_slice(&[0x00, 0x70, 0x0b, 0x00]);
        match self.shared.cfg.version {
            Version::S16 => c[4..6].copy_from_slice(&seq.to_le_bytes()),
            Version::S25 => c[2..4].copy_from_slice(&seq.to_le_bytes()),
        }
        c[16..18].copy_from_slice(&((4 + data.len()) as u16).to_le_bytes());
        c[header..header + 4].copy_from_slice(&ctrl_type.to_le_bytes());
        c[header + 4..].copy_from_slice(data);
        self.shared.send(&self.peer, 0, &c).await;
    }

    /// One frame: its header (32 bytes for miss) and payload, chunked as
    /// the camera's session does.
    pub async fn media(&self, header: &[u8], payload: &[u8]) {
        const CHUNK: usize = 1000;
        let frame_seq = self.peer.frame_seq.fetch_add(1, Ordering::Relaxed);
        match self.shared.cfg.version {
            Version::S16 if header.len() + payload.len() <= CHUNK => {
                let mut c = vec![0u8; CMD_HEADER];
                c[..4].copy_from_slice(&[0x01, 0x04, 0x0b, 0x00]);
                c[4..6].copy_from_slice(&frame_seq.to_le_bytes());
                c[14..16].copy_from_slice(&(header.len() as u16).to_le_bytes());
                c.extend_from_slice(header);
                c.extend_from_slice(payload);
                self.shared.send(&self.peer, 0, &c).await;
            }
            Version::S16 => {
                let mut stream = payload.to_vec();
                stream.extend_from_slice(header);
                for (i, part) in stream.chunks(CHUNK).enumerate() {
                    let mut c = vec![0u8; CMD_HEADER];
                    c[..4].copy_from_slice(&[0x01, 0x03, 0x0b, 0x00]);
                    c[4..6].copy_from_slice(&frame_seq.to_le_bytes());
                    c[8..12].copy_from_slice(&(payload.len() as u32).to_le_bytes());
                    c[12..14].copy_from_slice(&(i as u16).to_le_bytes());
                    c[14..16].copy_from_slice(&(header.len() as u16).to_le_bytes());
                    c[16..18].copy_from_slice(&(part.len() as u16).to_le_bytes());
                    c.extend_from_slice(part);
                    self.shared.send(&self.peer, 0, &c).await;
                }
            }
            Version::S25 => {
                let mut stream = payload.to_vec();
                stream.extend_from_slice(header);
                let parts: Vec<&[u8]> = stream.chunks(CHUNK).collect();
                for (i, part) in parts.iter().enumerate() {
                    let seq = self.peer.media_seq.fetch_add(1, Ordering::Relaxed);
                    let last = i + 1 == parts.len();
                    let mut c = vec![0u8; 8 + 20];
                    c[0] = 0x07;
                    c[1] = u8::from(last);
                    c[2] = 0x0b;
                    c[4..6].copy_from_slice(&seq.to_le_bytes());
                    c[8..10].copy_from_slice(&[0x07, 0x00]);
                    c[10..12].copy_from_slice(&seq.to_le_bytes());
                    c[12..14].copy_from_slice(&(parts.len() as u16).to_le_bytes());
                    c[14..16].copy_from_slice(&(i as u16).to_le_bytes());
                    c[16..18].copy_from_slice(&(part.len() as u16).to_le_bytes());
                    c[20..24].copy_from_slice(&u32::from(frame_seq.wrapping_sub(1)).to_le_bytes());
                    c[24..28].copy_from_slice(&u32::from(frame_seq).to_le_bytes());
                    c.extend_from_slice(part);
                    self.shared.send(&self.peer, 0, &c).await;
                }
            }
        }
        Stats::add(&self.shared.stats.frames);
    }

    pub fn stats(&self) -> &Stats {
        &self.shared.stats
    }

    pub fn is_off(&self) -> bool {
        self.shared.power.is_off()
    }

    /// How long until the next media frame for `fps`.
    pub fn interval(fps: u32) -> Duration {
        Duration::from_millis(1000 / u64::from(fps.max(1)))
    }
}
