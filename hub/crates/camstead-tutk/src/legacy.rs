//! The older TUTK, without DTLS, that Xiaomi's miss cameras speak when
//! Xiaomi's cloud names TUTK as their vendor (ported from go2rtc's
//! `pkg/tutk/conn.go`, `session0.go`, `session16.go` and `session25.go`,
//! MIT, at go2rtc c245815). Every datagram is TransCoded whole
//! ([`crate::transcode::encode`]); what keeps it private is miss's own
//! encryption above (the key from Xiaomi's cloud).
//!
//! The connection: a lookup straight to the camera's address (stage 1),
//! its answer with its version, the "direct" stage, then the client start
//! on both channels with a user and password (`Miss`, `client` for miss).
//! Cameras at version 25 and up speak "session 25" (a reorder buffer,
//! counters acknowledged), older ones "session 16". Channel 0 carries
//! commands (IOCtrl: a type and data) and media (a header and a payload);
//! channel 1 is the talk channel, answered but not used here.
//!
//! go2rtc can also ask ThroughTek's servers on port 10001 for a camera's
//! address; that path isn't ported. Only the camera's LAN address.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::net::UdpSocket;
use tokio::sync::{Notify, mpsc};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tracing::debug;

use crate::iotc::IotcError;
use crate::transcode;

/// Includes the version byte 0x19 go2rtc sends.
pub const MAGIC: [u8; 3] = [0x04, 0x02, 0x19];
const SDK_VERSION: [u8; 4] = [0x06, 0x00, 0x03, 0x03];
pub const MSG_HEADER: usize = 28;
pub const CMD_HEADER: usize = 24;
pub const CMD_HEADER_25: usize = 28;

pub const STAGE_BROADCAST: u8 = 1;
pub const STAGE_DIRECT: u8 = 2;

fn u16le(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}

fn u32le(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// The lookup or direct stage, straight to the camera (go2rtc's
/// `ConnectByUID`, its LAN stages only).
pub fn connect_by_uid(stage: u8, uid: &str, sid: &[u8; 8]) -> Vec<u8> {
    let mut b = vec![0u8; 68];
    b[8..11].copy_from_slice(&[0x01, 0x06, 0x21]);
    b[52..56].copy_from_slice(&SDK_VERSION);
    b[56..64].copy_from_slice(sid);
    b[64] = stage;
    b[..3].copy_from_slice(&MAGIC);
    b[3] = 0x02;
    let len = (b.len() - 16) as u16;
    b[4..6].copy_from_slice(&len.to_le_bytes());
    let n = uid.len().min(20);
    b[16..16 + n].copy_from_slice(&uid.as_bytes()[..n]);
    b
}

/// The 16-byte session id of the connected stage, from the 8-byte one.
pub fn sid16(sid: &[u8; 8]) -> [u8; 16] {
    let mut s = [0u8; 16];
    s[8..].copy_from_slice(sid);
    s[..2].copy_from_slice(&sid[..2]);
    s[4] = 0x0c;
    s
}

/// A connected-stage message of `size` bytes (go2rtc's `Msg`).
pub fn msg(sid16: &[u8; 16], size: usize) -> Vec<u8> {
    let mut b = vec![0u8; size];
    b[..3].copy_from_slice(&MAGIC);
    b[3] = 0x0a;
    b[4..6].copy_from_slice(&((size - 16) as u16).to_le_bytes());
    b[8..11].copy_from_slice(&[0x07, 0x04, 0x21]);
    b[12..28].copy_from_slice(sid16);
    b
}

/// The client start on channel `i` (0 or 1) with the user and password.
pub fn client_start(sid16: &[u8; 16], i: u8, username: &str, password: &str) -> Vec<u8> {
    const SIZE: usize = 566 + 32;
    let mut m = msg(sid16, SIZE);
    let cmd = &mut m[MSG_HEADER..];
    cmd[..4].copy_from_slice(&[0x00, 0x00, 0x0b, 0x00]);
    cmd[16..18].copy_from_slice(&((SIZE - 52) as u16).to_le_bytes());
    if i == 0 {
        cmd[18] = 1;
    } else {
        cmd[1] = 0x20;
    }
    cmd[20..24].copy_from_slice(&(now_ms() as u32).to_le_bytes());
    let data = &mut cmd[CMD_HEADER..];
    let n = username.len().min(256);
    data[..n].copy_from_slice(&username.as_bytes()[..n]);
    let n = password.len().min(256);
    data[257..257 + n].copy_from_slice(&password.as_bytes()[..n]);
    let cfg = &mut data[514..];
    cfg[4] = 4;
    cfg[8..12].copy_from_slice(&[0xfb, 0x07, 0x1f, 0x00]);
    cfg[22] = 3;
    m
}

/// What a client start carries: (channel, user, password).
pub fn parse_client_start(m: &[u8]) -> Option<(u8, String, String)> {
    if m.len() < MSG_HEADER + CMD_HEADER + 514 || m[MSG_HEADER] != 0 || !matches!(m[MSG_HEADER + 1], 0x00 | 0x20) {
        return None;
    }
    let data = &m[MSG_HEADER + CMD_HEADER..];
    let text = |s: &[u8]| String::from_utf8_lossy(s.split(|c| *c == 0).next().unwrap_or_default()).into_owned();
    Some((u8::from(m[MSG_HEADER + 1] == 0x20), text(&data[..257]), text(&data[257..514])))
}

/// Which session the camera speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Version {
    S16,
    S25,
}

/// A frame: its header (miss's 32 bytes) and payload.
pub type Media = (Vec<u8>, Vec<u8>);

/// The reorder buffer of session 25 (go2rtc's `ReorderBuffer`).
struct Reorder {
    buf: HashMap<u16, Vec<u8>>,
    seq: u16,
    size: usize,
}

impl Reorder {
    fn pop(&mut self) -> Option<Vec<u8>> {
        loop {
            if let Some(d) = self.buf.remove(&self.seq) {
                self.seq = self.seq.wrapping_add(1);
                return Some(d);
            }
            if self.buf.len() < self.size {
                return None;
            }
            // Full: the one waited for is given up.
            self.seq = self.seq.wrapping_add(1);
        }
    }
}

/// The session's counters and reassembly.
struct State {
    version: Version,
    sid16: [u8; 16],
    seq_ch0: u16,
    seq_ch1: u16,
    seq_cmd1: u16,
    seq_cmd2: u16,
    seq_cnt: u16,
    recv_pkt0: u16,
    recv_pkt1: u16,
    recv_cmd2: u16,
    wait_fseq: u16,
    wait_cseq: u16,
    wait_size: usize,
    wait: Vec<u8>,
    rb: Reorder,
}

/// What a message from the camera asks of the connection.
enum Event {
    Write(Vec<u8>),
    Command(Vec<u8>),
    Media(Media),
    CommandAck,
}

impl State {
    fn new(version: Version, sid: &[u8; 8]) -> Self {
        Self {
            version,
            sid16: sid16(sid),
            seq_ch0: 0,
            seq_ch1: 0,
            seq_cmd1: 0,
            seq_cmd2: 0,
            seq_cnt: 0,
            recv_pkt0: 0,
            recv_pkt1: 0,
            recv_cmd2: 0,
            wait_fseq: 0,
            wait_cseq: 0,
            wait_size: 0,
            wait: Vec::new(),
            rb: Reorder {
                buf: HashMap::new(),
                seq: 0,
                size: 5,
            },
        }
    }

    fn msg(&self, size: usize) -> Vec<u8> {
        msg(&self.sid16, size)
    }

    /// Numbers a message for its channel (go2rtc's `SessionWrite`).
    fn stamp(&mut self, ch: u8, mut buf: Vec<u8>) -> Vec<u8> {
        if ch == 0 {
            buf[6..8].copy_from_slice(&self.seq_ch0.to_le_bytes());
            self.seq_ch0 = self.seq_ch0.wrapping_add(1);
        } else {
            buf[6..8].copy_from_slice(&self.seq_ch1.to_le_bytes());
            self.seq_ch1 = self.seq_ch1.wrapping_add(1);
            buf[14] = 1;
        }
        buf
    }

    fn ioctl(&mut self, ctrl_type: u32, data: &[u8]) -> Vec<u8> {
        match self.version {
            Version::S16 => {
                let size = 4 + data.len();
                let mut m = self.msg(MSG_HEADER + CMD_HEADER + size);
                let cmd = &mut m[MSG_HEADER..];
                cmd[..4].copy_from_slice(&[0x00, 0x70, 0x0b, 0x00]);
                self.seq_cmd1 = self.seq_cmd1.wrapping_add(1);
                cmd[4..6].copy_from_slice(&self.seq_cmd1.to_le_bytes());
                cmd[16..18].copy_from_slice(&(size as u16).to_le_bytes());
                cmd[20..24].copy_from_slice(&(now_ms() as u32).to_le_bytes());
                cmd[CMD_HEADER..CMD_HEADER + 4].copy_from_slice(&ctrl_type.to_le_bytes());
                cmd[CMD_HEADER + 4..].copy_from_slice(data);
                m
            }
            Version::S25 => {
                let size = MSG_HEADER + CMD_HEADER_25 + 4 + data.len();
                let mut m = self.msg(size);
                let cmd = &mut m[MSG_HEADER..];
                cmd[..4].copy_from_slice(&[0x00, 0x70, 0x0b, 0x00]);
                cmd[4..6].copy_from_slice(&self.seq_cmd1.to_le_bytes());
                self.seq_cmd1 = self.seq_cmd1.wrapping_add(1);
                cmd[9] = 0x70;
                cmd[12] = 1;
                cmd[16..18].copy_from_slice(&((size - 52) as u16).to_le_bytes());
                cmd[10..12].copy_from_slice(&self.seq_cmd2.to_le_bytes());
                cmd[20..22].copy_from_slice(&self.seq_cmd2.to_le_bytes());
                self.seq_cmd2 = self.seq_cmd2.wrapping_add(1);
                cmd[CMD_HEADER_25..CMD_HEADER_25 + 4].copy_from_slice(&ctrl_type.to_le_bytes());
                cmd[CMD_HEADER_25 + 4..].copy_from_slice(data);
                m
            }
        }
    }

    fn ack_counters(&mut self) -> Vec<u8> {
        let mut m = self.msg(MSG_HEADER + CMD_HEADER);
        let cmd = &mut m[MSG_HEADER..];
        cmd[..4].copy_from_slice(&[0x09, 0x00, 0x0b, 0x00]);
        cmd[4..6].copy_from_slice(&self.seq_cmd1.to_le_bytes());
        self.seq_cmd1 = self.seq_cmd1.wrapping_add(1);
        cmd[8..10].copy_from_slice(&self.recv_pkt0.to_le_bytes());
        self.recv_pkt0 = self.recv_pkt1;
        cmd[10..12].copy_from_slice(&self.recv_pkt1.to_le_bytes());
        cmd[12..14].copy_from_slice(&self.recv_cmd2.to_le_bytes());
        cmd[18..20].copy_from_slice(&self.seq_cnt.to_le_bytes());
        self.seq_cnt = self.seq_cnt.wrapping_add(1);
        cmd[20..22].copy_from_slice(&(now_ms() as u16).to_le_bytes());
        m
    }

    /// A message on channel `ch` (its part after the 28-byte header).
    fn read(&mut self, ch: u8, cmd: &[u8], out: &mut Vec<Event>) {
        if cmd.len() < 2 {
            return;
        }
        if ch != 0 {
            self.read_ch1(cmd, out);
            return;
        }
        match self.version {
            Version::S16 => self.read16(cmd, out),
            Version::S25 => self.read25(cmd, out),
        }
    }

    fn read_ch1(&mut self, cmd: &[u8], out: &mut Vec<Event>) {
        let w = |s: &mut Self, m: Vec<u8>, out: &mut Vec<Event>| {
            let m = s.stamp(1, m);
            out.push(Event::Write(m));
        };
        match (self.version, cmd[0], cmd[1]) {
            (Version::S16, 0x00, 0x00) if cmd.len() >= 32 => {
                let mut m = self.msg(MSG_HEADER + CMD_HEADER + 32);
                let c = &mut m[MSG_HEADER..];
                c[..4].copy_from_slice(&[0x00, 0x14, 0x0b, 0x00]);
                c[16] = 32;
                c[20..24].copy_from_slice(&cmd[20..24]);
                c[CMD_HEADER..].copy_from_slice(&cmd[cmd.len() - 32..]);
                w(self, m, out);
                let mut m = self.msg(MSG_HEADER + CMD_HEADER + 12);
                let c = &mut m[MSG_HEADER..];
                c[..4].copy_from_slice(&[0x00, 0x12, 0x0b, 0x00]);
                c[16] = 12;
                c[CMD_HEADER] = 2;
                c[CMD_HEADER + 4] = 1;
                c[CMD_HEADER + 9] = 1;
                w(self, m, out);
            }
            (_, 0x00, 0x07) => {
                let mut m = self.msg(MSG_HEADER + 28);
                let c = &mut m[MSG_HEADER..];
                c[..4].copy_from_slice(&[0x01, 0x0a, 0x0b, 0x00]);
                c[20] = 1;
                w(self, m, out);
            }
            (Version::S16, 0x00, 0x08) if cmd.len() >= 28 => {
                let mut m = self.msg(MSG_HEADER + 28);
                let c = &mut m[MSG_HEADER..];
                c[..4].copy_from_slice(&[0x01, 0x09, 0x0b, 0x00]);
                c[20..28].copy_from_slice(&cmd[20..28]);
                w(self, m, out);
            }
            (Version::S25, 0x00, 0x20) if cmd.len() >= 24 => {
                let mut m = self.msg(MSG_HEADER + CMD_HEADER_25 + 36);
                let c = &mut m[MSG_HEADER..];
                c[..4].copy_from_slice(&[0x00, 0x21, 0x0b, 0x00]);
                c[16] = 36;
                c[20..24].copy_from_slice(&cmd[20..24]);
                let d = &mut c[CMD_HEADER_25..];
                d[5] = 1;
                d[7] = 1;
                d[8] = 1;
                d[12] = 4;
                d[16..20].copy_from_slice(&[0xfb, 0x07, 0x1f, 0x00]);
                d[30] = 3;
                d[32] = 1;
                w(self, m, out);
            }
            _ => {}
        }
    }

    fn read16(&mut self, cmd: &[u8], out: &mut Vec<Event>) {
        match (cmd[0], cmd[1]) {
            (0x01, 0x03) if cmd.len() >= CMD_HEADER => {
                let frame_seq = u16le(cmd, 4);
                let chunk_seq = u16le(cmd, 12);
                let payload = u32le(cmd, 8) as usize;
                if chunk_seq == 0 {
                    self.wait_fseq = frame_seq;
                    self.wait_cseq = 0;
                    self.wait.clear();
                    self.wait_size = usize::from(u16le(cmd, 14)) + payload;
                } else if frame_seq != self.wait_fseq || chunk_seq != self.wait_cseq {
                    self.wait_cseq = 0;
                    return;
                }
                self.wait.extend_from_slice(&cmd[CMD_HEADER..]);
                if self.wait.len() < self.wait_size {
                    self.wait_cseq = self.wait_cseq.wrapping_add(1);
                    return;
                }
                self.wait_cseq = 0;
                if payload > self.wait.len() {
                    return;
                }
                let data = std::mem::take(&mut self.wait);
                out.push(Event::Media((data[payload..].to_vec(), data[..payload].to_vec())));
            }
            (0x01, 0x04) if cmd.len() >= CMD_HEADER => {
                let data = &cmd[CMD_HEADER..];
                let h = usize::from(u16le(cmd, 14)).min(data.len());
                out.push(Event::Media((data[..h].to_vec(), data[h..].to_vec())));
            }
            (0x00, 0x70) if cmd.len() >= CMD_HEADER => {
                let mut m = self.msg(MSG_HEADER + CMD_HEADER);
                let c = &mut m[MSG_HEADER..];
                c[..2].copy_from_slice(&[0x00, 0x71]);
                c[2..6].copy_from_slice(&cmd[2..6]);
                c[20..24].copy_from_slice(&cmd[20..24]);
                let m = self.stamp(0, m);
                out.push(Event::Write(m));
                out.push(Event::Command(cmd[CMD_HEADER..].to_vec()));
            }
            (0x00, 0x12) if cmd.len() >= CMD_HEADER => {
                let mut m = self.msg(MSG_HEADER + CMD_HEADER + 20);
                let c = &mut m[MSG_HEADER..];
                c[..4].copy_from_slice(&[0x00, 0x13, 0x0b, 0x00]);
                c[16] = 20;
                let n = (cmd.len() - CMD_HEADER).min(20);
                c[CMD_HEADER..CMD_HEADER + n].copy_from_slice(&cmd[CMD_HEADER..CMD_HEADER + n]);
                let m = self.stamp(0, m);
                out.push(Event::Write(m));
            }
            (0x00, 0x71) => out.push(Event::CommandAck),
            _ => {}
        }
    }

    fn read25(&mut self, cmd: &[u8], out: &mut Vec<Event>) {
        match cmd[0] {
            0x03 | 0x05 | 0x07 => {
                let mut next = Some(cmd.to_vec());
                let mut first = true;
                while let Some(c) = next {
                    self.chunk(&c, first, out);
                    first = false;
                    next = self.rb.pop();
                }
            }
            0x00 if cmd.len() >= 4 => {
                let a = self.ack_counters();
                let a = self.stamp(0, a);
                out.push(Event::Write(a));
                self.recv_cmd2 = u16le(cmd, 2);
                match cmd[1] {
                    0x70 if cmd.len() >= CMD_HEADER_25 => out.push(Event::Command(cmd[CMD_HEADER_25..].to_vec())),
                    0x71 => out.push(Event::CommandAck),
                    _ => {}
                }
            }
            0x09 if cmd.len() >= 14 => {
                if self.seq_cmd1 > u16le(cmd, 12) {
                    out.push(Event::CommandAck);
                }
            }
            0x0a if cmd.len() >= 10 => {
                let mut m = self.msg(MSG_HEADER + 20);
                let c = &mut m[MSG_HEADER..];
                c[..4].copy_from_slice(&[0x0b, 0x00, 0x0b, 0x00]);
                c[8..10].copy_from_slice(&cmd[8..10]);
                let m = self.stamp(0, m);
                out.push(Event::Write(m));
            }
            _ => {}
        }
    }

    fn chunk(&mut self, cmd: &[u8], check: bool, out: &mut Vec<Event>) {
        let flags = cmd[1];
        let at = if flags & 0b1000 == 0 { 8 } else { 16 };
        if cmd.len() < at + 20 {
            return;
        }
        let c2 = &cmd[at..];
        let seq = u16le(c2, 2);
        if check {
            if seq == self.rb.seq {
                self.rb.seq = self.rb.seq.wrapping_add(1);
            } else {
                self.rb.buf.insert(seq, cmd.to_vec());
                return;
            }
        }
        if u16le(c2, 6) == 0 || u16le(c2, 4) == 1 {
            self.wait.clear();
            self.wait_cseq = seq;
        } else if seq != self.wait_cseq {
            return;
        }
        self.wait.extend_from_slice(&c2[20..]);
        if flags & 1 == 0 {
            self.wait_cseq = self.wait_cseq.wrapping_add(1);
            return;
        }
        self.recv_pkt1 = seq;
        let a = self.ack_counters();
        let a = self.stamp(0, a);
        out.push(Event::Write(a));
        if self.wait.len() < 32 {
            return;
        }
        let data = std::mem::take(&mut self.wait);
        let n = data.len() - 32;
        out.push(Event::Media((data[n..].to_vec(), data[..n].to_vec())));
    }
}

/// A camera's older TUTK connection.
pub struct Conn {
    socket: Arc<UdpSocket>,
    peer: Arc<Mutex<SocketAddr>>,
    state: Arc<Mutex<State>>,
    version: Vec<u8>,
    cmds: tokio::sync::Mutex<mpsc::Receiver<Vec<u8>>>,
    media: tokio::sync::Mutex<mpsc::Receiver<Media>>,
    acked: Arc<Notify>,
    cmd_turn: tokio::sync::Mutex<()>,
    worker: JoinHandle<()>,
}

impl Drop for Conn {
    fn drop(&mut self) {
        self.worker.abort();
    }
}

async fn send(socket: &UdpSocket, peer: &Mutex<SocketAddr>, m: &[u8]) -> Result<(), IotcError> {
    let to = *peer.lock().expect("poisoned");
    socket
        .send_to(&transcode::encode(m), to)
        .await
        .map(|_| ())
        .map_err(|e| IotcError::Io(e.to_string()))
}

impl Conn {
    /// Reaches the camera at `ip:port` (its LAN address only) and starts
    /// the session with `username` and `password`.
    pub async fn connect(ip: IpAddr, port: u16, uid: &str, username: &str, password: &str, timeout: Duration) -> Result<Self, IotcError> {
        let bind: SocketAddr = if ip.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }.parse().expect("an address");
        let socket = Arc::new(camstead_udp::bind(bind).await.map_err(|e| IotcError::Io(e.to_string()))?);
        let peer = Arc::new(Mutex::new(SocketAddr::new(ip, port)));
        let sid = crate::iotc::session_id();
        let deadline = Instant::now() + timeout;
        let res = write_and_wait(&socket, &peer, deadline, &[connect_by_uid(STAGE_BROADCAST, uid, &sid)], |r| {
            r.len() >= 16 && r[8..12] == [0x02, 0x06, 0x12, 0x00]
        })
        .await?;
        let n = res.len();
        let version = if n >= 16 {
            vec![res[2], res[n - 13], res[n - 14], res[n - 15], res[n - 16]]
        } else {
            vec![res[2]]
        };
        send(&socket, &peer, &connect_by_uid(STAGE_DIRECT, uid, &sid)).await?;
        let v = if version[0] >= 25 { Version::S25 } else { Version::S16 };
        let s16 = sid16(&sid);
        write_and_wait(
            &socket,
            &peer,
            deadline,
            &[client_start(&s16, 0, username, password), client_start(&s16, 1, username, password)],
            |r| r.len() >= 84 && r[28] == 0 && (r[29] == 0x14 || r[29] == 0x21),
        )
        .await?;
        debug!(version = version[0], "tutk: a TransCode session at home");
        let state = Arc::new(Mutex::new(State::new(v, &sid)));
        let (cmd_tx, cmd_rx) = mpsc::channel(32);
        let (media_tx, media_rx) = mpsc::channel(256);
        let acked = Arc::new(Notify::new());
        let worker = tokio::spawn(worker(
            Arc::clone(&socket),
            Arc::clone(&peer),
            Arc::clone(&state),
            cmd_tx,
            media_tx,
            Arc::clone(&acked),
        ));
        Ok(Self {
            socket,
            peer,
            state,
            version,
            cmds: tokio::sync::Mutex::new(cmd_rx),
            media: tokio::sync::Mutex::new(media_rx),
            acked,
            cmd_turn: tokio::sync::Mutex::new(()),
            worker,
        })
    }

    /// `TUTK/25` (and its SDK's version when the camera said).
    pub fn version(&self) -> String {
        match self.version.as_slice() {
            [v, a, b, c, d] => format!("TUTK/{v} SDK {a}.{b}.{c}.{d}"),
            [v, ..] => format!("TUTK/{v}"),
            [] => "TUTK".into(),
        }
    }

    pub fn session(&self) -> Version {
        self.state.lock().expect("poisoned").version
    }

    /// Sends a command, again every second until the camera acknowledges
    /// it (five tries).
    pub async fn write_command(&self, ctrl_type: u32, data: &[u8]) -> Result<(), IotcError> {
        let _turn = self.cmd_turn.lock().await;
        // An acknowledgement left from before isn't this command's.
        let _ = tokio::time::timeout(Duration::ZERO, self.acked.notified()).await;
        let mut buf = self.state.lock().expect("poisoned").ioctl(ctrl_type, data);
        for _ in 0..5 {
            buf = self.state.lock().expect("poisoned").stamp(0, buf);
            send(&self.socket, &self.peer, &buf).await?;
            if tokio::time::timeout(Duration::from_secs(1), self.acked.notified()).await.is_ok() {
                return Ok(());
            }
        }
        Err(IotcError::Io(format!("the camera didn't take command {ctrl_type:#x}")))
    }

    /// The camera's next command: its type and data.
    pub async fn read_command(&self) -> Result<(u32, Vec<u8>), IotcError> {
        let d = self.cmds.lock().await.recv().await.ok_or(IotcError::Closed)?;
        if d.len() < 4 {
            return Err(IotcError::Io("a short command".into()));
        }
        Ok((u32le(&d, 0), d[4..].to_vec()))
    }

    /// The next frame: its header and payload.
    pub async fn read_media(&self) -> Result<Media, IotcError> {
        self.media.lock().await.recv().await.ok_or(IotcError::Closed)
    }
}

async fn write_and_wait(
    socket: &UdpSocket,
    peer: &Mutex<SocketAddr>,
    deadline: Instant,
    reqs: &[Vec<u8>],
    ok: impl Fn(&[u8]) -> bool,
) -> Result<Vec<u8>, IotcError> {
    let ip = peer.lock().expect("poisoned").ip();
    let mut buf = vec![0u8; 2048];
    loop {
        if Instant::now() >= deadline {
            return Err(IotcError::NoAnswer);
        }
        for r in reqs {
            send(socket, peer, r).await?;
        }
        let until = (Instant::now() + Duration::from_secs(1)).min(deadline);
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match tokio::time::timeout(left, socket.recv_from(&mut buf)).await {
                Ok(Ok((n, from))) if from.ip() == ip && n >= 16 => {
                    let d = transcode::decode(&buf[..n]);
                    *peer.lock().expect("poisoned") = from;
                    if ok(&d) {
                        return Ok(d);
                    }
                }
                Ok(Ok(_)) => {}
                _ => break,
            }
        }
    }
}

async fn worker(
    socket: Arc<UdpSocket>,
    peer: Arc<Mutex<SocketAddr>>,
    state: Arc<Mutex<State>>,
    cmds: mpsc::Sender<Vec<u8>>,
    media: mpsc::Sender<Media>,
    acked: Arc<Notify>,
) {
    let ip = peer.lock().expect("poisoned").ip();
    let mut buf = vec![0u8; 2048];
    loop {
        let Ok((n, from)) = socket.recv_from(&mut buf).await else { break };
        if from.ip() != ip || n < 16 {
            continue;
        }
        {
            let mut p = peer.lock().expect("poisoned");
            if p.port() != from.port() {
                *p = from;
            }
        }
        let mut m = transcode::decode(&buf[..n]);
        let mut events = Vec::new();
        match m[8] {
            0x08 if m.len() > MSG_HEADER => match m[14] {
                ch @ (0 | 1) => state.lock().expect("poisoned").read(ch, &m[MSG_HEADER..], &mut events),
                5 if m.len() == 48 => {
                    m[8] = 0x07;
                    m[10] = 0x21;
                    m[32] = 0x41;
                    events.push(Event::Write(m));
                }
                _ => {}
            },
            0x28 if m.len() == 24 => {
                m[8] = 0x27;
                m[10] = 0x21;
                events.push(Event::Write(m));
            }
            _ => {}
        }
        for e in events {
            match e {
                Event::Write(w) => {
                    if send(&socket, &peer, &w).await.is_err() {
                        return;
                    }
                }
                Event::Command(c) => {
                    let _ = cmds.try_send(c);
                }
                Event::Media(f) => {
                    if media.try_send(f).is_err() && media.is_closed() {
                        return;
                    }
                }
                Event::CommandAck => acked.notify_one(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stages_and_starts() {
        let sid = [9, 8, 7, 6, 5, 4, 3, 2];
        let b = connect_by_uid(STAGE_BROADCAST, "FAKEUID0000000000001", &sid);
        assert_eq!((b.len(), &b[..4], b[64]), (68, &[0x04, 0x02, 0x19, 0x02][..], 1));
        assert_eq!(&b[16..36], b"FAKEUID0000000000001");
        let s = sid16(&sid);
        assert_eq!((s[0], s[1], s[4], &s[8..]), (9, 8, 0x0c, &sid[..]));
        let c = client_start(&s, 1, "Miss", "client");
        assert_eq!(c.len(), 598);
        assert_eq!(parse_client_start(&c), Some((1, "Miss".into(), "client".into())));
    }

    #[test]
    fn session16_commands_and_frames() {
        let sid = [1; 8];
        let mut st = State::new(Version::S16, &sid);
        let io = st.ioctl(0x100, b"{}");
        assert_eq!(u16le(&io[MSG_HEADER..], 4), 1, "the first command is 1");
        // A command from the camera: acknowledged, handed on.
        let mut cmd = vec![0u8; CMD_HEADER];
        cmd[..2].copy_from_slice(&[0x00, 0x70]);
        cmd.extend_from_slice(&0x101u32.to_le_bytes());
        cmd.extend_from_slice(b"ok");
        let mut out = Vec::new();
        st.read(0, &cmd, &mut out);
        assert!(matches!(&out[0], Event::Write(m) if m[MSG_HEADER + 1] == 0x71));
        assert!(matches!(&out[1], Event::Command(c) if c[4..] == *b"ok"));
        // A frame in two chunks: the header comes after the payload.
        let payload = vec![7u8; 100];
        let hdr = vec![1u8; 32];
        let mut stream = payload.clone();
        stream.extend_from_slice(&hdr);
        let mut out = Vec::new();
        for (i, part) in stream.chunks(80).enumerate() {
            let mut c = vec![0u8; CMD_HEADER];
            c[..2].copy_from_slice(&[0x01, 0x03]);
            c[4..6].copy_from_slice(&5u16.to_le_bytes());
            c[8..12].copy_from_slice(&100u32.to_le_bytes());
            c[12..14].copy_from_slice(&(i as u16).to_le_bytes());
            c[14..16].copy_from_slice(&32u16.to_le_bytes());
            c.extend_from_slice(part);
            st.read(0, &c, &mut out);
        }
        assert!(matches!(&out[..], [Event::Media((h, p))] if *h == hdr && *p == payload));
    }

    #[test]
    fn session25_reorders_chunks() {
        let sid = [2; 8];
        let mut st = State::new(Version::S25, &sid);
        let chunk = |seq: u16, total: u16, idx: u16, last: bool, data: &[u8]| {
            let mut c = vec![0u8; 8 + 20];
            c[0] = 0x07;
            c[1] = u8::from(last);
            c[8..10].copy_from_slice(&[0x07, 0x00]);
            c[10..12].copy_from_slice(&seq.to_le_bytes());
            c[12..14].copy_from_slice(&total.to_le_bytes());
            c[14..16].copy_from_slice(&idx.to_le_bytes());
            c.extend_from_slice(data);
            c
        };
        let mut frame = vec![3u8; 50];
        frame.extend_from_slice(&[4u8; 32]);
        let (a, b) = frame.split_at(40);
        let mut out = Vec::new();
        st.read(0, &chunk(1, 2, 1, true, b), &mut out);
        assert!(out.is_empty(), "held until the first comes");
        st.read(0, &chunk(0, 2, 0, false, a), &mut out);
        let media: Vec<_> = out
            .iter()
            .filter_map(|e| if let Event::Media(m) = e { Some(m.clone()) } else { None })
            .collect();
        assert_eq!(media, vec![(vec![4u8; 32], vec![3u8; 50])]);
        assert!(
            out.iter().any(|e| matches!(e, Event::Write(m) if m[MSG_HEADER] == 0x09)),
            "counters acknowledged"
        );
    }
}
