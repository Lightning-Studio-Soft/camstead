//! For the bridges' fakes (the `testing` feature): an RTSP server that
//! answers DESCRIBE for the paths it's told (with a Digest login when it's
//! given one), as a server's restream would, so a driver's check of a
//! stream runs in tests without mediamtx. It plays nothing: the QA scripts
//! put mediamtx test patterns behind the same paths.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// ffmpeg's testsrc2 at 896×512 through mediamtx, as it describes itself.
pub const H264_SDP: &str = "v=0\r\no=- 0 0 IN IP4 127.0.0.1\r\ns=No Name\r\nc=IN IP4 0.0.0.0\r\nt=0 0\r\nm=video 0 RTP/AVP 96\r\na=control:trackID=0\r\na=rtpmap:96 H264/90000\r\na=fmtp:96 packetization-mode=1; profile-level-id=42C01F; sprop-parameter-sets=Z0LAH9oDgEGwEQAAAwABAAADABSPGDKg,aM4PyA==\r\n";
/// An H.265 stream (no parameter sets in the SDP, as many cameras send).
pub const H265_SDP: &str = "v=0\r\no=- 0 0 IN IP4 127.0.0.1\r\ns=No Name\r\nc=IN IP4 0.0.0.0\r\nt=0 0\r\nm=video 0 RTP/AVP 96\r\na=control:trackID=0\r\na=rtpmap:96 H265/90000\r\n";

#[derive(Default)]
struct Inner {
    /// Path (without the leading `/`) → its SDP.
    paths: HashMap<String, String>,
    /// The login every path asks for, if any.
    login: Option<(String, String)>,
    describes: Vec<String>,
    refused: usize,
}

/// A DESCRIBE-only RTSP server on the loopback.
#[derive(Clone)]
pub struct DescribeServer {
    inner: Arc<Mutex<Inner>>,
    pub port: u16,
}

impl DescribeServer {
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let port = listener.local_addr().expect("bound").port();
        let inner = Arc::new(Mutex::new(Inner::default()));
        let shared = Arc::clone(&inner);
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let inner = Arc::clone(&shared);
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    loop {
                        let Ok(n) = sock.read(&mut chunk).await else { return };
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        while let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&buf[..end]).into_owned();
                            buf.drain(..end + 4);
                            let reply = answer(&inner, &head);
                            if sock.write_all(reply.as_bytes()).await.is_err() {
                                return;
                            }
                        }
                    }
                });
            }
        });
        Self { inner, port }
    }

    /// Serves `path` (no leading `/`) with `sdp`.
    pub fn serve(&self, path: &str, sdp: &str) {
        self.inner
            .lock()
            .expect("poisoned")
            .paths
            .insert(path.trim_start_matches('/').to_string(), sdp.to_string());
    }

    /// Every path asks for this login (Basic or Digest's user name and a
    /// response: the fake checks the user name and that a response came).
    pub fn require(&self, user: &str, password: &str) {
        self.inner.lock().expect("poisoned").login = Some((user.to_string(), password.to_string()));
    }

    /// The paths DESCRIBEd so far.
    pub fn describes(&self) -> Vec<String> {
        self.inner.lock().expect("poisoned").describes.clone()
    }

    /// DESCRIBEs refused for their login.
    pub fn refused(&self) -> usize {
        self.inner.lock().expect("poisoned").refused
    }
}

/// A server's own self-signed certificate for `names` (as a NAS or a
/// Frigate makes one): the acceptor and its SHA-256.
pub fn self_signed(names: &[&str]) -> (tokio_rustls::TlsAcceptor, String) {
    use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
    let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
    let ck = rcgen::generate_simple_self_signed(names).expect("a certificate");
    let der = ck.cert.der().clone();
    let fingerprint = crate::tls::fingerprint(der.as_ref());
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(ck.signing_key.serialize_der()));
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .expect("TLS versions")
        .with_no_client_auth()
        .with_single_cert(vec![der], key)
        .expect("the certificate");
    (tokio_rustls::TlsAcceptor::from(Arc::new(config)), fingerprint)
}

/// Accepts TCP, then TLS on its own task, so a slow handshake holds no
/// one up: an `axum::serve` listener for a fake's HTTPS.
pub struct TlsListener {
    rx: tokio::sync::mpsc::Receiver<(tokio_rustls::server::TlsStream<tokio::net::TcpStream>, std::net::SocketAddr)>,
    addr: std::net::SocketAddr,
}

impl TlsListener {
    pub fn start(tcp: TcpListener, acceptor: tokio_rustls::TlsAcceptor) -> Self {
        let addr = tcp.local_addr().expect("bound");
        let (tx, rx) = tokio::sync::mpsc::channel(16);
        tokio::spawn(async move {
            loop {
                let Ok((stream, peer)) = tcp.accept().await else {
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                    continue;
                };
                let acceptor = acceptor.clone();
                let tx = tx.clone();
                tokio::spawn(async move {
                    if let Ok(Ok(tls)) = tokio::time::timeout(std::time::Duration::from_secs(5), acceptor.accept(stream)).await {
                        let _ = tx.send((tls, peer)).await;
                    }
                });
            }
        });
        Self { rx, addr }
    }
}

impl axum::serve::Listener for TlsListener {
    type Io = tokio_rustls::server::TlsStream<tokio::net::TcpStream>;
    type Addr = std::net::SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        match self.rx.recv().await {
            Some(c) => c,
            None => std::future::pending().await,
        }
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        Ok(self.addr)
    }
}

/// Serves `app` on `bind` (port 0: any), over TLS with a self-signed
/// certificate when `tls`: its address and the certificate's SHA-256.
pub async fn serve(app: axum::Router, bind: std::net::SocketAddr, tls: bool) -> (std::net::SocketAddr, Option<String>) {
    let tcp = TcpListener::bind(bind).await.expect("bind the fake");
    let addr = tcp.local_addr().expect("bound");
    if tls {
        let ip = addr.ip().to_string();
        let (acceptor, fingerprint) = self_signed(&["localhost", &ip]);
        let listener = TlsListener::start(tcp, acceptor);
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (addr, Some(fingerprint))
    } else {
        tokio::spawn(async move {
            let _ = axum::serve(tcp, app).await;
        });
        (addr, None)
    }
}

fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().skip(1).find_map(|l| {
        l.split_once(':')
            .filter(|(k, _)| k.trim().eq_ignore_ascii_case(name))
            .map(|(_, v)| v.trim())
    })
}

fn answer(inner: &Mutex<Inner>, head: &str) -> String {
    let first = head.lines().next().unwrap_or_default().to_string();
    let cseq = header(head, "cseq").unwrap_or("1").to_string();
    let url = first.split(' ').nth(1).unwrap_or_default().to_string();
    if !first.starts_with("DESCRIBE") {
        return format!("RTSP/1.0 200 OK\r\nCSeq: {cseq}\r\nPublic: OPTIONS, DESCRIBE\r\n\r\n");
    }
    let path = url.splitn(4, '/').nth(3).unwrap_or_default();
    let path = path.split('?').next().unwrap_or_default().to_string();
    let mut inner = inner.lock().expect("poisoned");
    inner.describes.push(path.clone());
    if let Some((user, password)) = inner.login.clone() {
        let auth = header(head, "authorization").unwrap_or_default();
        let ok = if let Some(b64) = auth.strip_prefix("Basic ") {
            let want = base64_encode(format!("{user}:{password}").as_bytes());
            b64.trim() == want
        } else if let Some(digest) = auth.strip_prefix("Digest ") {
            digest.contains(&format!("username=\"{user}\""))
                && digest.contains("response=\"")
                && digest_ok(digest, &user, &password, "DESCRIBE")
        } else {
            false
        };
        if !ok {
            if !auth.is_empty() {
                inner.refused += 1;
            }
            return format!(
                "RTSP/1.0 401 Unauthorized\r\nCSeq: {cseq}\r\nWWW-Authenticate: Digest realm=\"fake\", nonce=\"0123456789abcdef\"\r\n\r\n"
            );
        }
    }
    match inner.paths.get(&path) {
        Some(sdp) => format!(
            "RTSP/1.0 200 OK\r\nCSeq: {cseq}\r\nContent-Base: {url}/\r\nContent-Type: application/sdp\r\nContent-Length: {}\r\n\r\n{sdp}",
            sdp.len()
        ),
        None => format!("RTSP/1.0 404 Not Found\r\nCSeq: {cseq}\r\n\r\n"),
    }
}

/// The Digest response checked (RFC 2617, MD5, no qop) against the fake's nonce.
fn digest_ok(params: &str, user: &str, password: &str, method: &str) -> bool {
    let get = |k: &str| {
        params.split(',').find_map(|p| {
            let (key, v) = p.trim().split_once('=')?;
            (key.trim() == k).then(|| v.trim().trim_matches('"').to_string())
        })
    };
    let (Some(uri), Some(response)) = (get("uri"), get("response")) else {
        return false;
    };
    let ha1 = md5_hex(format!("{user}:fake:{password}").as_bytes());
    let ha2 = md5_hex(format!("{method}:{uri}").as_bytes());
    md5_hex(format!("{ha1}:0123456789abcdef:{ha2}").as_bytes()) == response
}

fn md5_hex(data: &[u8]) -> String {
    use md5::{Digest, Md5};
    hex::encode(Md5::digest(data))
}

fn base64_encode(data: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn describes_what_it_serves_behind_its_login() {
        let s = DescribeServer::start().await;
        s.serve("cam1", H264_SDP);
        s.require("viewer", "pw");
        let url = format!("rtsp://127.0.0.1:{}/cam1", s.port);
        let mut sock = tokio::net::TcpStream::connect(("127.0.0.1", s.port)).await.unwrap();
        sock.write_all(format!("DESCRIBE {url} RTSP/1.0\r\nCSeq: 1\r\n\r\n").as_bytes())
            .await
            .unwrap();
        let mut buf = [0u8; 512];
        let n = sock.read(&mut buf).await.unwrap();
        assert!(String::from_utf8_lossy(&buf[..n]).starts_with("RTSP/1.0 401"));
        let basic = base64_encode(b"viewer:pw");
        sock.write_all(format!("DESCRIBE {url} RTSP/1.0\r\nCSeq: 2\r\nAuthorization: Basic {basic}\r\n\r\n").as_bytes())
            .await
            .unwrap();
        let n = sock.read(&mut buf).await.unwrap();
        assert!(String::from_utf8_lossy(&buf[..n]).starts_with("RTSP/1.0 200"));
        assert_eq!(s.describes(), ["cam1", "cam1"]);
    }
}
