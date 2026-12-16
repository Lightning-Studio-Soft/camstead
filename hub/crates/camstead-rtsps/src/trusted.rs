//! RTSPS to a server an authority vouches for (a maker's cloud), unlike a
//! camera's self-signed certificate ([`crate::Pin`]). Either the caller's
//! TLS configuration checks it (Arlo's and Blink's media servers, ADR 0065
//! and 0066: the web's roots and the maker's domains,
//! `camstead_cloudkeys::tls`), or web PKI against `roots` and the host name
//! the link names (Google Nest's live streams, ADR 0064). Never pinned, and
//! never turned off.
//!
//! The same loopback bridge as [`crate::open`] then gives retina a plain
//! `rtsp://127.0.0.1:<port>/<token>/…` URL. Such links carry their own
//! authorization (a token in the query) and no RTSP login, or a login of
//! their own besides (Tuya's, ADR 0067: [`open_trusted_with_login`]).

use std::net::Ipv4Addr;
use std::sync::Arc;

use rustls::RootCertStore;
use rustls::pki_types::ServerName;
use tokio::net::{TcpListener, TcpStream};

use crate::rewrite::{Login, Mapping};
use crate::{Bridge, CONNECT_WAIT, DEFAULT_PORT, Error, HANDSHAKE_WAIT, run, token};

/// Connects to `url` (`rtsps://host[:port]/path?query`, port 322 unless
/// named) over TLS checked by `config`, and starts a bridge for one RTSP
/// connection with no login (the link carries its own token): give retina
/// [`Bridge::url`]. The link's query goes only to the server, through the
/// bridge.
pub async fn open_trusted(url: &url::Url, config: Arc<rustls::ClientConfig>) -> Result<Bridge, Error> {
    open_trusted_with_login(url, config, "", "").await
}

/// [`open_trusted`] for a link whose server also wants an RTSP login (Tuya's
/// stream links, ADR 0067, name one in the link: the caller takes it out of
/// `url` and gives it here). Give retina [`Bridge::url`] with the same
/// login: `username`/`password` sign retina's Digest answers again for the
/// server's URI, and go nowhere else.
pub async fn open_trusted_with_login(
    url: &url::Url,
    config: Arc<rustls::ClientConfig>,
    username: &str,
    password: &str,
) -> Result<Bridge, Error> {
    let tls = connect(url, config).await?;
    let fingerprint = tls
        .get_ref()
        .1
        .peer_certificates()
        .and_then(|c| c.first())
        .map(|c| crate::pin::fingerprint(c.as_ref()));
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(|e| Error::Tls(format!("no loopback port: {e}")))?;
    let local_port = listener.local_addr().map_err(|e| Error::Tls(e.to_string()))?.port();
    let mapping = Mapping::new(format!("rtsp://127.0.0.1:{local_port}/{}", token()?), url);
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
    tokio::spawn(run(listener, tls, mapping, login));
    Ok(Bridge {
        url: local_url,
        fingerprint,
    })
}

/// [`open_trusted`] with web PKI: the certificate's chain to one of
/// `roots`, the host name the link names, its dates and the handshake's
/// signature.
pub async fn open_verified(url: &url::Url, roots: Arc<RootCertStore>) -> Result<Bridge, Error> {
    let provider = rustls::crypto::aws_lc_rs::default_provider();
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .map_err(|e| Error::Tls(e.to_string()))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    open_trusted(url, Arc::new(config)).await
}

/// The server of `url` over TLS checked by `config`. Nothing has been sent
/// yet.
async fn connect(url: &url::Url, config: Arc<rustls::ClientConfig>) -> Result<tokio_rustls::client::TlsStream<TcpStream>, Error> {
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
    let bare = host.trim_start_matches('[').trim_end_matches(']').to_string();
    let port = url.port().unwrap_or(DEFAULT_PORT);
    let tcp = tokio::time::timeout(CONNECT_WAIT, TcpStream::connect((bare.as_str(), port)))
        .await
        .map_err(|_| Error::Unreachable("the stream's server didn't answer".into()))?
        .map_err(|_| Error::Unreachable("the stream's server didn't take the connection".into()))?;
    tcp.set_nodelay(true).ok();
    let name = ServerName::try_from(bare).map_err(|_| Error::BadUrl("not a host name".into()))?;
    let connector = tokio_rustls::TlsConnector::from(config);
    match tokio::time::timeout(HANDSHAKE_WAIT, connector.connect(name, tcp)).await {
        Err(_) => Err(Error::Tls("no answer in time".into())),
        Ok(Err(e)) => Err(Error::Tls(e.to_string())),
        Ok(Ok(tls)) => Ok(tls),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_rtsps_links_without_a_login() {
        let roots = Arc::new(RootCertStore::empty());
        for bad in ["rtsp://h/x", "rtsps://u:p@h/x"] {
            let url = url::Url::parse(bad).unwrap();
            assert!(
                matches!(open_verified(&url, Arc::clone(&roots)).await, Err(Error::BadUrl(_))),
                "{bad}"
            );
        }
        let url = url::Url::parse("rtsps://127.0.0.1:9/x").unwrap();
        assert!(matches!(open_verified(&url, roots).await, Err(Error::Unreachable(_))));
    }
}
