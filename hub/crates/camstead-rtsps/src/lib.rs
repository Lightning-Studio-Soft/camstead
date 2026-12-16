//! RTSP over TLS (RTSPS) for the hub's RTSP client (ADR 0055).
//!
//! retina, the hub's RTSP client, speaks `rtsp://` over plain TCP only. For
//! an `rtsps://` stream the hub opens the TLS connection to the camera
//! itself ([`open`]), checks the camera's certificate against its [`Pin`],
//! and gives retina a plain `rtsp://127.0.0.1:<port>/<token>/…` URL: a
//! listener on loopback that takes one connection and carries it over the
//! TLS one. RTSP messages are renamed on the way (retina's URL ↔ the
//! camera's, Digest answers signed again for the camera's URI);
//! interleaved RTP and RTCP pass as they came. Only interleaved TCP: RTSPS
//! with UDP would be SRTP, which neither side here speaks.
//!
//! Interleaved data, keepalives (`GET_PARAMETER`, `OPTIONS`) and the
//! `TEARDOWN` retina sends after a session pass through the bridge like any
//! other message; the bridge ends when either side closes.

mod digest;
mod framing;
pub mod pin;
mod rewrite;
// A maker's cloud streams, checked by an authority (Nest, Arlo, Blink).
mod trusted;

#[cfg(feature = "fake")]
pub mod fake;

use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use rustls::pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tracing::{debug, warn};

pub use pin::{Pin, fingerprint, is_fingerprint};
pub use rewrite::DEFAULT_PORT;
pub use trusted::{open_trusted, open_trusted_with_login, open_verified};

use framing::{Framer, Unit};
use rewrite::{Login, Mapping};

/// The TCP connection to the camera.
const CONNECT_WAIT: Duration = Duration::from_secs(8);
/// Its TLS handshake: small camera CPUs take seconds over an RSA signature
/// (the E1 Pro's HTTPS took up to 10 s busy).
const HANDSHAKE_WAIT: Duration = Duration::from_secs(12);
/// How long the bridge waits for retina to connect.
const ACCEPT_WAIT: Duration = Duration::from_secs(15);

/// Whether `url` is RTSPS (`rtsps://`, any case).
pub fn is_rtsps(url: &str) -> bool {
    url.trim().get(..8).is_some_and(|s| s.eq_ignore_ascii_case("rtsps://"))
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    BadUrl(String),
    /// Nothing answered at the camera's address and port.
    #[error("{0}")]
    Unreachable(String),
    /// The TLS handshake failed for another reason than the certificate.
    #[error("the camera's TLS failed: {0}")]
    Tls(String),
    /// The camera showed another certificate than the one pinned
    /// (`offered`, kept in the [`Pin`] for the owner to accept).
    #[error("the camera's certificate changed")]
    CertificateChanged { pinned: String, offered: String },
}

/// One TLS connection to a camera, offered to retina on loopback.
#[derive(Debug)]
pub struct Bridge {
    url: url::Url,
    fingerprint: Option<String>,
}

impl Bridge {
    /// The plain `rtsp://127.0.0.1:<port>/<token>/…` URL to give retina for
    /// the camera's stream (the camera's path and query after the token).
    pub fn url(&self) -> &url::Url {
        &self.url
    }

    /// The certificate the camera showed (its SHA-256).
    pub fn fingerprint(&self) -> Option<&str> {
        self.fingerprint.as_deref()
    }
}

/// Connects to the camera of `url` (`rtsps://host[:port]/path`, port 322 by
/// default) over TLS, checks its certificate with `pin`, and starts a
/// bridge for one RTSP connection: give retina [`Bridge::url`] with the
/// same login. `username`/`password` sign retina's Digest answers again
/// for the camera's URI; they never go anywhere else.
pub async fn open(url: &url::Url, username: &str, password: &str, pin: &Arc<Pin>) -> Result<Bridge, Error> {
    let tls = connect(url, pin).await?;
    let fingerprint = tls
        .get_ref()
        .1
        .peer_certificates()
        .and_then(|c| c.first())
        .map(|c| pin::fingerprint(c.as_ref()));
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(|e| Error::Tls(format!("no loopback port: {e}")))?;
    let local_port = listener.local_addr().map_err(|e| Error::Tls(e.to_string()))?.port();
    let local = format!("rtsp://127.0.0.1:{local_port}/{}", token()?);
    let mapping = Mapping::new(local, url);
    // The camera's path and query after the token (no fragment: it isn't
    // sent).
    let mut tail = url.path().to_string();
    if let Some(q) = url.query() {
        tail.push('?');
        tail.push_str(q);
    }
    if !tail.is_empty() && !tail.starts_with('/') {
        tail.insert(0, '/');
    }
    let local_url = url::Url::parse(&format!("{}{tail}", mapping.local_base())).map_err(|e| Error::BadUrl(e.to_string()))?;
    let login = Login {
        username: username.to_string(),
        password: password.to_string(),
    };
    // Not tied to the caller: retina sends its TEARDOWN on this connection
    // after the session is dropped. It ends when either side closes.
    tokio::spawn(run(listener, tls, mapping, login));
    Ok(Bridge {
        url: local_url,
        fingerprint,
    })
}

/// The camera of `url` (`rtsps://host[:port]/…`, port 322 by default) over
/// TLS, its certificate checked with `pin`: for a client that speaks RTSP
/// itself (the talk back-channel). Nothing has been sent yet.
pub async fn connect(url: &url::Url, pin: &Arc<Pin>) -> Result<tokio_rustls::client::TlsStream<TcpStream>, Error> {
    if !url.scheme().eq_ignore_ascii_case("rtsps") {
        return Err(Error::BadUrl("not an rtsps:// link".into()));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Error::BadUrl("the link must not carry a login".into()));
    }
    let host = url
        .host_str()
        .filter(|h| !h.is_empty())
        .ok_or_else(|| Error::BadUrl("the link has no host".into()))?;
    // `[::1]` in a URL, `::1` for a socket and a server name.
    let bare = host.trim_start_matches('[').trim_end_matches(']').to_string();
    let port = url.port().unwrap_or(DEFAULT_PORT);
    let tcp = tokio::time::timeout(CONNECT_WAIT, TcpStream::connect((bare.as_str(), port)))
        .await
        .map_err(|_| Error::Unreachable("the camera's RTSPS port didn't answer".into()))?
        .map_err(|_| Error::Unreachable("the camera's RTSPS port didn't take the connection".into()))?;
    tcp.set_nodelay(true).ok();
    let (config, shown) = pin::client_config(Arc::clone(pin)).map_err(Error::Tls)?;
    let name = ServerName::try_from(bare).map_err(|_| Error::BadUrl("not a host name".into()))?;
    let connector = tokio_rustls::TlsConnector::from(Arc::new(config));
    let tls = match tokio::time::timeout(HANDSHAKE_WAIT, connector.connect(name, tcp)).await {
        Err(_) => return Err(Error::Tls("no answer in time".into())),
        Ok(Ok(tls)) => tls,
        Ok(Err(e)) => {
            let shown = shown.lock().expect("poisoned").clone();
            return Err(match (shown, pin.pinned()) {
                (Some(offered), Some(pinned)) if offered != pinned => Error::CertificateChanged { pinned, offered },
                _ => Error::Tls(e.to_string()),
            });
        }
    };
    Ok(tls)
}

/// A random path segment for the loopback URL: nothing that doesn't know it
/// can use the bridge.
fn token() -> Result<String, Error> {
    let mut bytes = [0u8; 16];
    rustls::crypto::aws_lc_rs::default_provider()
        .secure_random
        .fill(&mut bytes)
        .map_err(|_| Error::Tls("no randomness".into()))?;
    Ok(hex::encode(bytes))
}

async fn run<T>(listener: TcpListener, tls: T, mapping: Mapping, login: Login)
where
    T: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let accepted = tokio::time::timeout(ACCEPT_WAIT, listener.accept()).await;
    drop(listener);
    let local = match accepted {
        Ok(Ok((s, peer))) if peer.ip().is_loopback() => s,
        Ok(Ok(_)) => return,
        Ok(Err(e)) => {
            debug!("rtsps bridge: no connection: {e}");
            return;
        }
        Err(_) => {
            debug!("rtsps bridge: nothing connected");
            return;
        }
    };
    local.set_nodelay(true).ok();
    let (local_read, local_write) = local.into_split();
    let (tls_read, tls_write) = tokio::io::split(tls);
    let up = pump(local_read, tls_write, Direction::Out, &mapping, &login);
    let down = pump(tls_read, local_write, Direction::In, &mapping, &login);
    let reason = tokio::select! {
        r = up => r.map(|()| "the client closed"),
        r = down => r.map(|()| "the camera closed"),
    };
    match reason {
        Ok(why) => debug!("rtsps bridge: {why}"),
        Err(e) => debug!("rtsps bridge ended: {e}"),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    /// retina → the camera.
    Out,
    /// The camera → retina.
    In,
}

async fn pump<R, W>(mut from: R, mut to: W, direction: Direction, mapping: &Mapping, login: &Login) -> std::io::Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut framer = Framer::default();
    let mut buf = vec![0u8; 64 * 1024];
    let mut first = true;
    loop {
        let n = from.read(&mut buf).await?;
        if n == 0 {
            let _ = to.shutdown().await;
            return Ok(());
        }
        framer.push(&buf[..n]);
        let mut out = Vec::with_capacity(n + 256);
        loop {
            let unit = framer.next().map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
            let Some(unit) = unit else { break };
            match unit {
                Unit::Data(d) => out.extend_from_slice(&d),
                Unit::Message(m) => match direction {
                    Direction::Out if m.method().is_some() => match mapping.request_out(&m, login, first) {
                        Some(req) => out.extend_from_slice(&req.encode()),
                        None => {
                            warn!("rtsps bridge: a connection that isn't the hub's RTSP client; closed");
                            return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "not the hub's client"));
                        }
                    },
                    // retina's answer to a request of the camera's.
                    Direction::Out => out.extend_from_slice(&m.encode()),
                    Direction::In => out.extend_from_slice(&mapping.message_in(&m).encode()),
                },
            }
            first = false;
        }
        if !out.is_empty() {
            to.write_all(&out).await?;
            to.flush().await?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rtsps_links_are_told_apart() {
        assert!(is_rtsps("rtsps://h:322/x"));
        assert!(is_rtsps(" RTSPS://h/x"));
        assert!(!is_rtsps("rtsp://h/x"));
        assert!(!is_rtsps("rtsp"));
    }

    #[test]
    fn tokens_are_random_hex() {
        let (a, b) = (token().unwrap(), token().unwrap());
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
    }

    #[tokio::test]
    async fn a_link_with_a_login_or_another_scheme_is_refused() {
        let pin = Arc::new(Pin::new(None));
        for bad in ["rtsp://h/x", "rtsps://u:p@h/x"] {
            let url = url::Url::parse(bad).unwrap();
            assert!(matches!(open(&url, "u", "p", &pin).await, Err(Error::BadUrl(_))), "{bad}");
        }
        // Nothing listens on port 9.
        let url = url::Url::parse("rtsps://127.0.0.1:9/x").unwrap();
        assert!(matches!(open(&url, "u", "p", &pin).await, Err(Error::Unreachable(_))));
    }
}
