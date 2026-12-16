//! An [`Endpoint`] run over a datagram transport: one task owns it, reads
//! the peer's datagrams from a channel, writes through a [`Datagrams`],
//! and keeps the retransmission timer. What the application sends goes in
//! through a [`DtlsSender`], what it receives comes out of a
//! [`DtlsReceiver`].

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use super::{Config, DtlsError, Endpoint};

/// Where an endpoint's datagrams go (an IOTC channel, or a UDP socket).
#[async_trait]
pub trait Datagrams: Send + Sync {
    async fn send(&self, datagram: &[u8]) -> std::io::Result<()>;
}

enum Cmd {
    Send(Vec<u8>, oneshot::Sender<Result<(), DtlsError>>),
    Close,
}

/// Sends application data (clone it for several writers).
#[derive(Clone)]
pub struct DtlsSender {
    tx: mpsc::Sender<Cmd>,
}

impl DtlsSender {
    pub async fn send(&self, data: Vec<u8>) -> Result<(), DtlsError> {
        let (tx, rx) = oneshot::channel();
        self.tx.send(Cmd::Send(data, tx)).await.map_err(|_| DtlsError::Closed)?;
        rx.await.map_err(|_| DtlsError::Closed)?
    }

    /// Ends the connection (close_notify).
    pub async fn close(&self) {
        let _ = self.tx.send(Cmd::Close).await;
    }
}

/// Receives application data; `None` once the connection ended.
pub struct DtlsReceiver {
    rx: mpsc::Receiver<Vec<u8>>,
    task: Option<JoinHandle<()>>,
    error: Arc<std::sync::Mutex<Option<DtlsError>>>,
}

impl DtlsReceiver {
    pub async fn recv(&mut self) -> Option<Vec<u8>> {
        self.rx.recv().await
    }

    /// Why it ended, if it did with an error.
    pub fn error(&self) -> Option<DtlsError> {
        self.error.lock().expect("poisoned").clone()
    }
}

impl Drop for DtlsReceiver {
    fn drop(&mut self) {
        if let Some(t) = self.task.take() {
            t.abort();
        }
    }
}

/// Runs the handshake over `out` with the peer's datagrams from `inbound`,
/// within `timeout`, then keeps the connection: its two halves.
pub async fn connect(
    cfg: Config,
    out: Arc<dyn Datagrams>,
    mut inbound: mpsc::Receiver<Vec<u8>>,
    timeout: Duration,
) -> Result<(DtlsSender, DtlsReceiver), DtlsError> {
    let mut ep = Endpoint::new(cfg)?;
    let deadline = Instant::now() + timeout;
    ep.start(std::time::Instant::now())?;
    flush(&mut ep, &*out).await?;
    while !ep.is_connected() {
        let wake = ep.poll_timeout().map(Instant::from_std).unwrap_or(deadline).min(deadline);
        tokio::select! {
            d = inbound.recv() => {
                let d = d.ok_or(DtlsError::Closed)?;
                let r = ep.handle(std::time::Instant::now(), &d);
                flush(&mut ep, &*out).await?;
                r?;
            }
            _ = tokio::time::sleep_until(wake) => {
                if Instant::now() >= deadline {
                    return Err(DtlsError::Protocol("the handshake timed out".into()));
                }
                ep.handle_timeout(std::time::Instant::now())?;
                flush(&mut ep, &*out).await?;
            }
        }
    }
    let (cmd_tx, mut cmd_rx) = mpsc::channel::<Cmd>(64);
    let (app_tx, app_rx) = mpsc::channel::<Vec<u8>>(256);
    let error = Arc::new(std::sync::Mutex::new(None));
    let err = Arc::clone(&error);
    // Application data that came with the last handshake datagram.
    while let Some(a) = ep.poll_app() {
        let _ = app_tx.try_send(a);
    }
    let task = tokio::spawn(async move {
        let fail = |e: DtlsError| *err.lock().expect("poisoned") = Some(e);
        loop {
            tokio::select! {
                d = inbound.recv() => {
                    let Some(d) = d else { break };
                    let r = ep.handle(std::time::Instant::now(), &d);
                    if flush(&mut ep, &*out).await.is_err() {
                        break;
                    }
                    if let Err(e) = r {
                        if e != DtlsError::Closed {
                            fail(e);
                        }
                        break;
                    }
                    while let Some(a) = ep.poll_app() {
                        // A reader that can't keep up loses the oldest
                        // (media; a camera sends again).
                        if app_tx.try_send(a).is_err() && app_tx.is_closed() {
                            return;
                        }
                    }
                }
                c = cmd_rx.recv() => match c {
                    Some(Cmd::Send(data, reply)) => {
                        let r = ep.send(&data);
                        let f = flush(&mut ep, &*out).await;
                        let _ = reply.send(r.and(f));
                    }
                    Some(Cmd::Close) | None => {
                        ep.close();
                        let _ = flush(&mut ep, &*out).await;
                        break;
                    }
                },
            }
        }
    });
    Ok((
        DtlsSender { tx: cmd_tx },
        DtlsReceiver {
            rx: app_rx,
            task: Some(task),
            error,
        },
    ))
}

async fn flush(ep: &mut Endpoint, out: &dyn Datagrams) -> Result<(), DtlsError> {
    while let Some(d) = ep.poll_transmit() {
        out.send(&d).await.map_err(|e| DtlsError::Protocol(format!("couldn't send: {e}")))?;
    }
    Ok(())
}

/// Datagrams over a UDP socket to one peer (the QA's interop checks with
/// pion, and the tests).
pub struct Udp {
    pub socket: Arc<tokio::net::UdpSocket>,
    pub peer: std::net::SocketAddr,
}

#[async_trait]
impl Datagrams for Udp {
    async fn send(&self, datagram: &[u8]) -> std::io::Result<()> {
        self.socket.send_to(datagram, self.peer).await.map(|_| ())
    }
}

/// The peer's datagrams from `socket` into a channel (only from `peer`, or
/// from the first sender when `None`): the inbound side for [`connect`].
pub fn udp_inbound(
    socket: Arc<tokio::net::UdpSocket>,
    peer: Option<std::net::SocketAddr>,
) -> (mpsc::Receiver<Vec<u8>>, oneshot::Receiver<std::net::SocketAddr>, JoinHandle<()>) {
    let (tx, rx) = mpsc::channel(256);
    let (first_tx, first_rx) = oneshot::channel();
    let task = tokio::spawn(async move {
        let mut buf = vec![0u8; 2048];
        let mut first = Some(first_tx);
        let mut from = peer;
        loop {
            let Ok((n, addr)) = socket.recv_from(&mut buf).await else { break };
            match from {
                Some(p) if p != addr => continue,
                None => from = Some(addr),
                _ => {}
            }
            if let Some(f) = first.take() {
                let _ = f.send(addr);
            }
            if tx.send(buf[..n].to_vec()).await.is_err() {
                break;
            }
        }
    });
    (rx, first_rx, task)
}

#[cfg(test)]
mod tests {
    use super::super::{Role, Suite};
    use super::*;

    #[tokio::test]
    async fn over_udp_both_ways() {
        let psk = b"0123456789abcdef0123456789abcdef".to_vec();
        for suite in [Suite::EcdhePskChacha20, Suite::PskAes128CbcSha256] {
            let a = Arc::new(camstead_udp::bind("127.0.0.1:0").await.unwrap());
            let b = Arc::new(camstead_udp::bind("127.0.0.1:0").await.unwrap());
            let (aa, ba) = (a.local_addr().unwrap(), b.local_addr().unwrap());
            let (a_in, _, _ta) = udp_inbound(Arc::clone(&a), Some(ba));
            let (b_in, _, _tb) = udp_inbound(Arc::clone(&b), Some(aa));
            let mut sc = Config::new(Role::Server, suite, psk.clone());
            sc.hello_verify = true;
            let server = tokio::spawn(connect(
                sc,
                Arc::new(Udp {
                    socket: Arc::clone(&b),
                    peer: aa,
                }),
                b_in,
                Duration::from_secs(5),
            ));
            let (ctx, mut crx) = connect(
                Config::new(Role::Client, suite, psk.clone()),
                Arc::new(Udp { socket: a, peer: ba }),
                a_in,
                Duration::from_secs(5),
            )
            .await
            .unwrap();
            let (stx, mut srx) = server.await.unwrap().unwrap();
            ctx.send(b"ping".to_vec()).await.unwrap();
            assert_eq!(srx.recv().await.as_deref(), Some(&b"ping"[..]));
            stx.send(b"pong".to_vec()).await.unwrap();
            assert_eq!(crx.recv().await.as_deref(), Some(&b"pong"[..]));
            ctx.close().await;
            assert_eq!(srx.recv().await, None, "close_notify ends the server's side");
            assert_eq!(srx.error(), None);
        }
    }

    #[tokio::test]
    async fn a_silent_peer_times_out() {
        let a = Arc::new(camstead_udp::bind("127.0.0.1:0").await.unwrap());
        let quiet = camstead_udp::bind("127.0.0.1:0").await.unwrap();
        let (_tx, rx) = mpsc::channel(1);
        let r = connect(
            Config::new(Role::Client, Suite::EcdhePskChacha20, vec![0; 32]),
            Arc::new(Udp {
                socket: a,
                peer: quiet.local_addr().unwrap(),
            }),
            rx,
            Duration::from_millis(700),
        )
        .await;
        assert!(matches!(r, Err(DtlsError::Protocol(_))));
    }
}
