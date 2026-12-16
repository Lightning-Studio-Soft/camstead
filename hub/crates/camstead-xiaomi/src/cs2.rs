//! CS2 (PPPP), the P2P transport Xiaomi's miss cameras speak on the home
//! network (ported from go2rtc's `pkg/xiaomi/miss/cs2/conn.go`, MIT). Only
//! its LAN path: a search to the camera's own address on UDP 32108, the
//! punch it answers from another port, then data channels over that UDP
//! port (with acknowledgements) or over TCP when the camera says so.
//! Never Xiaomi's or the P2P vendor's servers: there's no lookup and no
//! relay here.
//!
//! Messages start `F1 <type> <length: u16 BE>`. Data ("DRW", `D0`) carry
//! `D1 <channel> <seq: u16 BE>` and a stream of `<size: u32 BE><item>`;
//! channel 0 is commands, channel 2 media.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::{Mutex, Notify, mpsc};
use tokio::task::JoinHandle;

pub(crate) const MAGIC: u8 = 0xF1;
pub(crate) const MAGIC_DRW: u8 = 0xD1;
pub(crate) const MAGIC_TCP: u8 = 0x68;
pub(crate) const LAN_SEARCH: u8 = 0x30;
pub(crate) const PUNCH: u8 = 0x41;
pub(crate) const READY_UDP: u8 = 0x42;
pub(crate) const READY_TCP: u8 = 0x43;
pub(crate) const DRW: u8 = 0xD0;
pub(crate) const DRW_ACK: u8 = 0xD1;
pub(crate) const PING: u8 = 0xE0;
pub(crate) const PONG: u8 = 0xE1;
pub(crate) const CLOSE: u8 = 0xF0;

/// How long the handshake may take.
const HANDSHAKE: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Cs2Error {
    #[error("didn't answer on the home network")]
    NoAnswer,
    #[error("{0}")]
    Io(String),
    #[error("the connection closed")]
    Closed,
    #[error("a command wasn't acknowledged")]
    NoAck,
}

fn io(e: std::io::Error) -> Cs2Error {
    Cs2Error::Io(e.to_string())
}

/// One reassembling data channel: datagrams in sequence order (later
/// ones kept a while), items out.
pub(crate) struct Channel {
    wait_seq: u16,
    held: HashMap<u16, Vec<u8>>,
    max_held: usize,
    data: Vec<u8>,
    size: Option<usize>,
    out: mpsc::Sender<Vec<u8>>,
}

impl Channel {
    pub(crate) fn new(max_held: usize, out: mpsc::Sender<Vec<u8>>) -> Self {
        Self {
            wait_seq: 0,
            held: HashMap::new(),
            max_held,
            data: Vec::new(),
            size: None,
            out,
        }
    }

    /// Bytes in order (TCP, or the next datagram): the items they finish.
    pub(crate) fn push(&mut self, bytes: &[u8]) -> Result<(), Cs2Error> {
        self.data.extend_from_slice(bytes);
        loop {
            let size = match self.size {
                Some(s) => s,
                None if self.data.len() >= 4 => {
                    let s = u32::from_be_bytes([self.data[0], self.data[1], self.data[2], self.data[3]]) as usize;
                    if s > 8 << 20 {
                        return Err(Cs2Error::Io("an item over 8 MB".into()));
                    }
                    self.data.drain(..4);
                    self.size = Some(s);
                    s
                }
                None => return Ok(()),
            };
            if self.data.len() < size {
                return Ok(());
            }
            let item: Vec<u8> = self.data.drain(..size).collect();
            self.size = None;
            // A consumer that can't keep up ends the connection (go2rtc does
            // too): it reconnects at a keyframe.
            self.out.try_send(item).map_err(|_| Cs2Error::Io("the reader fell behind".into()))?;
        }
    }

    /// A datagram with its sequence number. Whether to acknowledge it: a
    /// past one again, the next one (and those held after it), or a later
    /// one kept; not one there's no room to keep.
    pub(crate) fn push_seq(&mut self, seq: u16, bytes: &[u8]) -> Result<bool, Cs2Error> {
        let diff = seq.wrapping_sub(self.wait_seq) as i16;
        if diff < 0 {
            return Ok(true);
        }
        if diff > 0 {
            if self.held.contains_key(&seq) {
                return Ok(true);
            }
            if self.held.len() >= self.max_held {
                return Ok(false);
            }
            self.held.insert(seq, bytes.to_vec());
            return Ok(true);
        }
        self.push(bytes)?;
        self.wait_seq = self.wait_seq.wrapping_add(1);
        while let Some(next) = self.held.remove(&self.wait_seq) {
            self.push(&next)?;
            self.wait_seq = self.wait_seq.wrapping_add(1);
        }
        Ok(true)
    }
}

/// A data message: `F1 D0 <len> D1 <channel> <seq> <data>`.
pub(crate) fn drw(channel: u8, seq: u16, data: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(data.len() + 8);
    m.extend_from_slice(&[MAGIC, DRW]);
    m.extend_from_slice(&((data.len() + 4) as u16).to_be_bytes());
    m.extend_from_slice(&[MAGIC_DRW, channel]);
    m.extend_from_slice(&seq.to_be_bytes());
    m.extend_from_slice(data);
    m
}

/// The acknowledgement of one data message.
pub(crate) fn ack(channel: u8, seq: u16) -> Vec<u8> {
    let s = seq.to_be_bytes();
    vec![MAGIC, DRW_ACK, 0, 6, MAGIC_DRW, channel, 0, 1, s[0], s[1]]
}

/// A command item: `<size: u32 BE><cmd: u32 BE><payload>`.
pub(crate) fn command_item(cmd: u32, payload: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(payload.len() + 8);
    m.extend_from_slice(&((payload.len() + 4) as u32).to_be_bytes());
    m.extend_from_slice(&cmd.to_be_bytes());
    m.extend_from_slice(payload);
    m
}

/// A message framed for CS2 over TCP: `<len: u16 BE> 68 <5 bytes> <message>`.
pub(crate) fn tcp_frame(msg: &[u8]) -> Vec<u8> {
    let mut f = Vec::with_capacity(msg.len() + 8);
    f.extend_from_slice(&(msg.len() as u16).to_be_bytes());
    f.push(MAGIC_TCP);
    f.extend_from_slice(&[0; 5]);
    f.extend_from_slice(msg);
    f
}

/// Reads one CS2-over-TCP frame's message.
pub(crate) async fn read_tcp_frame(r: &mut (impl AsyncReadExt + Unpin)) -> std::io::Result<Vec<u8>> {
    let mut head = [0u8; 8];
    r.read_exact(&mut head).await?;
    let len = usize::from(u16::from_be_bytes([head[0], head[1]]));
    let mut msg = vec![0u8; len];
    r.read_exact(&mut msg).await?;
    Ok(msg)
}

enum Link {
    Udp(Arc<UdpSocket>, SocketAddr),
    Tcp(Mutex<tokio::net::tcp::OwnedWriteHalf>),
}

impl Link {
    async fn send(&self, msg: &[u8]) -> Result<(), Cs2Error> {
        match self {
            Link::Udp(sock, to) => sock.send_to(msg, to).await.map(|_| ()).map_err(io),
            Link::Tcp(w) => w.lock().await.write_all(&tcp_frame(msg)).await.map_err(io),
        }
    }
}

/// A CS2 connection to one camera: commands out on channel 0, its answers
/// and media in.
pub struct Conn {
    link: Arc<Link>,
    seq0: Mutex<u16>,
    acked: Arc<Notify>,
    commands: Mutex<mpsc::Receiver<Vec<u8>>>,
    media: Mutex<mpsc::Receiver<Vec<u8>>>,
    worker: JoinHandle<()>,
    pinger: Option<JoinHandle<()>>,
    /// `cs2+udp` or `cs2+tcp`.
    pub protocol: &'static str,
}

impl Drop for Conn {
    fn drop(&mut self) {
        // Best effort: tell the camera, then stop reading.
        if let Link::Udp(sock, to) = &*self.link {
            let _ = sock.try_send_to(&[MAGIC, CLOSE, 0, 0], *to);
        }
        self.worker.abort();
        if let Some(p) = &self.pinger {
            p.abort();
        }
    }
}

/// Sends `msg` every second until `ok` takes an answer from `ip` (16 bytes
/// or more), until the deadline.
async fn send_until(
    sock: &UdpSocket,
    to: SocketAddr,
    msg: &[u8],
    ip: IpAddr,
    deadline: tokio::time::Instant,
    ok: impl Fn(&[u8]) -> bool,
) -> Result<(Vec<u8>, SocketAddr), Cs2Error> {
    let mut buf = vec![0u8; 1500];
    let mut resend = tokio::time::interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            _ = resend.tick() => {
                sock.send_to(msg, to).await.map_err(io)?;
            }
            r = tokio::time::timeout_at(deadline, sock.recv_from(&mut buf)) => {
                let (n, from) = r.map_err(|_| Cs2Error::NoAnswer)?.map_err(io)?;
                if from.ip() == ip && n >= 16 && ok(&buf[..n]) {
                    return Ok((buf[..n].to_vec(), from));
                }
            }
        }
    }
}

impl Conn {
    /// Reaches the camera at `ip` (its CS2 port `port`) on the home network.
    pub async fn dial(ip: IpAddr, port: u16) -> Result<Self, Cs2Error> {
        let bind: SocketAddr = if ip.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }.parse().expect("an address");
        let sock = camstead_udp::bind(bind).await.map_err(io)?;
        let deadline = tokio::time::Instant::now() + HANDSHAKE;
        let (punch, from) = send_until(&sock, SocketAddr::new(ip, port), &[MAGIC, LAN_SEARCH, 0, 0], ip, deadline, |m| {
            m[1] == PUNCH
        })
        .await?;
        // The camera answers from another port: everything goes there now.
        let (ready, _) = send_until(&sock, from, &punch, ip, deadline, |m| m[1] == READY_UDP || m[1] == READY_TCP).await?;
        let (cmd_tx, commands) = mpsc::channel(16);
        let (media_tx, media) = mpsc::channel(512);
        let acked = Arc::new(Notify::new());
        if ready[1] == READY_TCP {
            drop(sock);
            let tcp = tokio::time::timeout(Duration::from_secs(3), TcpStream::connect(from))
                .await
                .map_err(|_| Cs2Error::NoAnswer)?
                .map_err(io)?;
            let _ = tcp.set_nodelay(true);
            let (mut r, w) = tcp.into_split();
            let link = Arc::new(Link::Tcp(Mutex::new(w)));
            let worker = tokio::spawn(async move {
                let mut channels = [Channel::new(0, cmd_tx), Channel::new(0, media_tx)];
                while let Ok(msg) = read_tcp_frame(&mut r).await {
                    if msg.len() >= 8 && msg[1] == DRW {
                        let ch = match msg[5] {
                            0 => &mut channels[0],
                            2 => &mut channels[1],
                            _ => continue,
                        };
                        if ch.push(&msg[8..]).is_err() {
                            return;
                        }
                    }
                }
            });
            // The Mi Home app pings every second over TCP (go2rtc's PCAP).
            let pinger = {
                let link = Arc::clone(&link);
                tokio::spawn(async move {
                    let mut every = tokio::time::interval(Duration::from_secs(1));
                    loop {
                        every.tick().await;
                        if link.send(&[MAGIC, PING, 0, 0]).await.is_err() {
                            return;
                        }
                    }
                })
            };
            return Ok(Self {
                link,
                seq0: Mutex::new(0),
                acked,
                commands: Mutex::new(commands),
                media: Mutex::new(media),
                worker,
                pinger: Some(pinger),
                protocol: "cs2+tcp",
            });
        }
        let sock = Arc::new(sock);
        let link = Arc::new(Link::Udp(Arc::clone(&sock), from));
        let worker = {
            let (link, acked) = (Arc::clone(&link), Arc::clone(&acked));
            tokio::spawn(async move {
                let mut channels = [Channel::new(10, cmd_tx), Channel::new(250, media_tx)];
                let mut buf = vec![0u8; 2048];
                loop {
                    let Ok((n, peer)) = sock.recv_from(&mut buf).await else { return };
                    if peer.ip() != ip || n < 4 || buf[0] != MAGIC {
                        continue;
                    }
                    match buf[1] {
                        DRW if n >= 8 => {
                            let (chn, seq) = (buf[5], u16::from_be_bytes([buf[6], buf[7]]));
                            let ch = match chn {
                                0 => &mut channels[0],
                                2 => &mut channels[1],
                                _ => continue,
                            };
                            match ch.push_seq(seq, &buf[8..n]) {
                                Ok(true) => {
                                    let _ = link.send(&ack(chn, seq)).await;
                                }
                                Ok(false) => {}
                                Err(_) => return,
                            }
                        }
                        PING => {
                            let _ = link.send(&[MAGIC, PONG, 0, 0]).await;
                        }
                        DRW_ACK => acked.notify_waiters(),
                        CLOSE => return,
                        _ => {}
                    }
                }
            })
        };
        Ok(Self {
            link,
            seq0: Mutex::new(0),
            acked,
            commands: Mutex::new(commands),
            media: Mutex::new(media),
            worker,
            pinger: None,
            protocol: "cs2+udp",
        })
    }

    /// Sends a command on channel 0. Over UDP it waits for the camera's
    /// acknowledgement, sending it again each second, four times at most.
    pub async fn command(&self, cmd: u32, payload: &[u8]) -> Result<(), Cs2Error> {
        let mut seq = self.seq0.lock().await;
        let msg = drw(0, *seq, &command_item(cmd, payload));
        *seq = seq.wrapping_add(1);
        if let Link::Tcp(_) = &*self.link {
            return self.link.send(&msg).await;
        }
        for _ in 0..4 {
            let acked = self.acked.notified();
            tokio::pin!(acked);
            acked.as_mut().enable();
            self.link.send(&msg).await?;
            if tokio::time::timeout(Duration::from_secs(1), acked).await.is_ok() {
                return Ok(());
            }
        }
        Err(Cs2Error::NoAck)
    }

    /// The camera's next command: (cmd, data). Its cmd word is little-endian.
    pub async fn read_command(&self) -> Result<(u32, Vec<u8>), Cs2Error> {
        let item = self.commands.lock().await.recv().await.ok_or(Cs2Error::Closed)?;
        if item.len() < 4 {
            return Err(Cs2Error::Io("a short command".into()));
        }
        Ok((u32::from_le_bytes([item[0], item[1], item[2], item[3]]), item[4..].to_vec()))
    }

    /// The next media item (a 32-byte header and its payload).
    pub async fn read_media(&self) -> Result<Vec<u8>, Cs2Error> {
        self.media.lock().await.recv().await.ok_or(Cs2Error::Closed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn items_reassemble_in_order_from_datagrams_out_of_order() {
        let (tx, mut rx) = mpsc::channel(8);
        let mut ch = Channel::new(4, tx);
        let mut stream = command_item(0x101, b"{\"result\":\"success\"}");
        stream.extend(command_item(0x102, b"xy"));
        let parts: Vec<&[u8]> = stream.chunks(7).collect();
        // 1 before 0: kept; 0 then lets 1 through.
        assert!(ch.push_seq(1, parts[1]).unwrap());
        assert!(rx.try_recv().is_err());
        assert!(ch.push_seq(0, parts[0]).unwrap());
        for (i, p) in parts.iter().enumerate().skip(2) {
            assert!(ch.push_seq(i as u16, p).unwrap());
        }
        // A repeat of a past one is acknowledged again and ignored.
        assert!(ch.push_seq(0, parts[0]).unwrap());
        let a = rx.try_recv().unwrap();
        assert_eq!(&a[..4], &0x101u32.to_be_bytes());
        assert_eq!(&a[4..], b"{\"result\":\"success\"}");
        assert_eq!(rx.try_recv().unwrap(), [&0x102u32.to_be_bytes()[..], b"xy"].concat());
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn no_room_means_no_ack() {
        let (tx, _rx) = mpsc::channel(8);
        let mut ch = Channel::new(1, tx);
        assert!(ch.push_seq(5, b"a").unwrap());
        assert!(!ch.push_seq(6, b"b").unwrap());
        let (tx, _rx) = mpsc::channel(8);
        let mut none = Channel::new(0, tx);
        assert!(!none.push_seq(1, b"a").unwrap());
    }

    #[test]
    fn framing() {
        assert_eq!(drw(2, 0x0102, &[9]), vec![0xF1, 0xD0, 0, 5, 0xD1, 2, 1, 2, 9]);
        assert_eq!(ack(0, 0x0a0b), vec![0xF1, 0xD1, 0, 6, 0xD1, 0, 0, 1, 0x0a, 0x0b]);
        assert_eq!(tcp_frame(&[1, 2]), vec![0, 2, 0x68, 0, 0, 0, 0, 0, 1, 2]);
    }
}
