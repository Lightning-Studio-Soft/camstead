//! The roots every TLS client of the hub trusts, and the clients built on
//! them (HTTPS, WebSockets, MQTT, SMTP, S3).
//!
//! The system's certificates when they load and there is at least one;
//! otherwise Mozilla's, bundled in the binary (`webpki-roots` for rustls,
//! `webpki-root-certs` where a library wants the certificates themselves).
//! A minimal Linux server, container or NAS without the `ca-certificates`
//! package has none, and reqwest's own verifier then refused to build a
//! client: the hub panicked at start (2026-11-18). The hub inside the
//! Android app always uses Mozilla's (it has no Java context for the
//! platform's verifier). Loaded once per process.
//!
//! Places that trust only Mozilla's roots on purpose (a maker's cloud,
//! `camstead_cloudkeys::tls::MakerTrust::web`) and those that check a
//! camera's own certificate (pinned, or accepted on the LAN) keep their own
//! configuration.

use std::sync::{Arc, OnceLock};

use rustls::pki_types::CertificateDer;
use rustls::{ClientConfig, RootCertStore};

/// Where the roots came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The system's certificates (`/etc/ssl/certs`, the keychain, the
    /// Windows store; `SSL_CERT_FILE` and `SSL_CERT_DIR` when set).
    System,
    /// Mozilla's, bundled in the binary.
    Bundled,
}

/// The trusted roots: a rustls store and the same certificates as DER (for
/// reqwest, lettre and object_store, which take certificates).
#[derive(Debug, Clone)]
pub struct Roots {
    store: Arc<RootCertStore>,
    der: Arc<[CertificateDer<'static>]>,
    source: Source,
}

impl Roots {
    /// The system's certificates `certs`, keeping those that parse; Mozilla's
    /// when none does.
    pub fn from_system(certs: Vec<CertificateDer<'static>>) -> Self {
        let mut store = RootCertStore::empty();
        let mut der = Vec::with_capacity(certs.len());
        for cert in certs {
            if store.add(cert.clone()).is_ok() {
                der.push(cert);
            }
        }
        if store.is_empty() {
            return Self::bundled();
        }
        Self {
            store: Arc::new(store),
            der: der.into(),
            source: Source::System,
        }
    }

    /// Mozilla's roots, bundled in the binary.
    pub fn bundled() -> Self {
        Self {
            store: Arc::new(mozilla_roots()),
            der: webpki_root_certs::TLS_SERVER_ROOT_CERTS.into(),
            source: Source::Bundled,
        }
    }

    pub fn store(&self) -> Arc<RootCertStore> {
        Arc::clone(&self.store)
    }

    /// The same roots as DER certificates, each one known to parse.
    pub fn der(&self) -> &[CertificateDer<'static>] {
        &self.der
    }

    pub fn source(&self) -> Source {
        self.source
    }
}

/// Mozilla's roots (`webpki-roots`), the same on every platform.
pub fn mozilla_roots() -> RootCertStore {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    roots
}

/// This process's roots: loaded on first use, then kept. Says once (info)
/// when they are Mozilla's.
pub fn roots() -> &'static Roots {
    static ROOTS: OnceLock<Roots> = OnceLock::new();
    ROOTS.get_or_init(|| {
        #[cfg(target_os = "android")]
        let roots = Roots::bundled();
        #[cfg(not(target_os = "android"))]
        let roots = Roots::from_system(rustls_native_certs::load_native_certs().certs);
        if roots.source() == Source::Bundled {
            #[cfg(target_os = "android")]
            tracing::info!(roots = roots.der().len(), "TLS: Mozilla's bundled root certificates");
            #[cfg(not(target_os = "android"))]
            tracing::info!(
                roots = roots.der().len(),
                "TLS: no CA certificates on this system (the ca-certificates package); using Mozilla's bundled roots"
            );
        }
        roots
    })
}

/// A rustls client configuration on `roots` (aws-lc-rs, TLS 1.2 and 1.3).
pub fn config_with(roots: Arc<RootCertStore>) -> Result<ClientConfig, rustls::Error> {
    Ok(
        ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()?
            .with_root_certificates(roots)
            .with_no_client_auth(),
    )
}

/// The rustls client configuration on [`roots`], for WebSockets
/// (`tokio_tungstenite::Connector::Rustls`), MQTT and the like. No ALPN.
pub fn client_config() -> Result<Arc<ClientConfig>, rustls::Error> {
    static CONFIG: OnceLock<Result<Arc<ClientConfig>, rustls::Error>> = OnceLock::new();
    CONFIG.get_or_init(|| config_with(roots().store()).map(Arc::new)).clone()
}

/// A reqwest client builder that trusts [`roots`]. macOS, iOS and Windows
/// keep reqwest's platform verifier (the system's store, which always has
/// roots there); Linux and the BSDs get [`roots`] (what that verifier reads
/// there, or Mozilla's when the system has none); Android Mozilla's, as a
/// preconfigured rustls configuration as before. Settings that touch the
/// certificate check (`tls_danger_accept_invalid_certs`, a configuration of
/// one's own) stay the caller's.
#[cfg(feature = "http")]
pub fn http_client_builder() -> reqwest::ClientBuilder {
    let builder = reqwest::Client::builder();
    #[cfg(target_os = "android")]
    let builder = match config_with(roots().store()) {
        Ok(config) => builder.tls_backend_preconfigured(config),
        Err(e) => {
            tracing::warn!("TLS configuration: {e}");
            builder
        }
    };
    #[cfg(not(any(target_os = "android", target_vendor = "apple", windows)))]
    let builder = builder.tls_certs_only(roots().der().iter().filter_map(|c| reqwest::Certificate::from_der(c).ok()));
    builder
}

/// Builds a client from [`http_client_builder`] with `settings` (timeouts,
/// user agent, redirects). Never panics for want of roots: if the build
/// fails, it says why and builds the same settings on Mozilla's roots,
/// handed to reqwest as a ready configuration that has nothing left to
/// load. For clients made when a driver is created (at the hub's start).
#[cfg(feature = "http")]
pub fn http_client(settings: impl Fn(reqwest::ClientBuilder) -> reqwest::ClientBuilder) -> reqwest::Client {
    match settings(http_client_builder()).build() {
        Ok(client) => client,
        Err(e) => {
            tracing::warn!("HTTP client: {e}; using Mozilla's bundled roots");
            let builder = reqwest::Client::builder();
            let builder = match config_with(Arc::new(mozilla_roots())) {
                Ok(config) => builder.tls_backend_preconfigured(config),
                Err(_) => builder,
            };
            // Only a bad setting (a header that isn't one) fails here, and
            // the drivers' tests build every client.
            settings(builder).build().expect("an HTTP client on Mozilla's roots")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_system_certificates_gives_the_bundled_roots() {
        let roots = Roots::from_system(Vec::new());
        assert_eq!(roots.source(), Source::Bundled);
        assert_eq!(roots.store().len(), webpki_roots::TLS_SERVER_ROOTS.len());
        assert_eq!(roots.der().len(), webpki_root_certs::TLS_SERVER_ROOT_CERTS.len());
        assert!(roots.store().len() > 100);
    }

    #[test]
    fn unreadable_system_certificates_give_the_bundled_roots() {
        let roots = Roots::from_system(vec![CertificateDer::from(vec![0x30, 0x03, 0x02, 0x01, 0x00])]);
        assert_eq!(roots.source(), Source::Bundled);
        assert_eq!(roots.store().len(), webpki_roots::TLS_SERVER_ROOTS.len());
    }

    #[test]
    fn system_certificates_are_used_alone() {
        let one = webpki_root_certs::TLS_SERVER_ROOT_CERTS[0].clone();
        let bad = CertificateDer::from(vec![0x30, 0x00]);
        let roots = Roots::from_system(vec![bad, one.clone()]);
        assert_eq!(roots.source(), Source::System);
        assert_eq!(roots.store().len(), 1);
        assert_eq!(roots.der(), &[one]);
    }

    #[test]
    fn the_process_roots_are_never_empty() {
        assert!(!roots().store().is_empty());
        assert_eq!(roots().store().len(), roots().der().len());
        assert!(client_config().is_ok());
    }

    #[cfg(feature = "http")]
    #[test]
    fn builds_http_clients() {
        assert!(http_client_builder().build().is_ok());
        let _ = http_client(|b| b.timeout(std::time::Duration::from_secs(5)).user_agent("camstead-test"));
    }

    #[cfg(feature = "http")]
    #[test]
    fn bundled_roots_make_a_client_as_reqwest_takes_them() {
        let certs = Roots::bundled()
            .der()
            .iter()
            .map(|c| reqwest::Certificate::from_der(c).unwrap())
            .collect::<Vec<_>>();
        assert!(reqwest::Client::builder().tls_certs_only(certs).build().is_ok());
    }
}
