//! A server's HTTPS certificate. Two kinds are met: one the web's roots
//! vouch for (Nabu Casa's, a Let's Encrypt certificate the owner put on
//! the server), checked as a browser would and never pinned (they renew
//! every few months); and the server's own self-signed one (a Synology's,
//! Frigate's on 8971), learnt when a camera is added and accepted alone
//! after that, as the UniFi and Hikvision drivers do. What was learnt is
//! kept with each camera ([`Trust::kept`]), so after a restart a server
//! that had a real certificate must still show one, and one that was
//! pinned must show the same one.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, RootCertStore, SignatureScheme};
use sha2::{Digest, Sha256};

/// A certificate's SHA-256, as hex.
pub fn fingerprint(der: &[u8]) -> String {
    hex::encode(Sha256::digest(der))
}

/// What a server's certificate was found to be.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Pin {
    /// Nothing learnt yet: the first certificate decides.
    #[default]
    Unknown,
    /// The web's roots vouch for it: only such a certificate from now on.
    Web,
    /// Its own: this SHA-256 only.
    Cert(String),
}

impl Pin {
    /// As a camera keeps it (`extra`): `"web"`, the fingerprint, or nothing.
    pub fn to_kept(&self) -> Option<String> {
        match self {
            Self::Unknown => None,
            Self::Web => Some("web".into()),
            Self::Cert(f) => Some(f.clone()),
        }
    }

    pub fn from_kept(v: Option<&str>) -> Self {
        match v.map(str::trim).filter(|s| !s.is_empty()) {
            None => Self::Unknown,
            Some("web") => Self::Web,
            Some(f) => Self::Cert(f.to_ascii_lowercase()),
        }
    }
}

struct State {
    pin: Mutex<Pin>,
    /// A connection was refused for another certificate.
    refused: AtomicBool,
    /// Extra roots (tests, QA: a fake's own authority), beside the web's.
    web: Arc<WebPkiServerVerifier>,
    algorithms: WebPkiSupportedAlgorithms,
}

/// What one server's connections accept. Cheap to clone; clones share
/// what was learnt.
#[derive(Clone)]
pub struct Trust {
    state: Arc<State>,
}

impl std::fmt::Debug for Trust {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Trust").field("pin", &self.pin()).finish()
    }
}

fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

impl Trust {
    /// For a server being added: the web's roots, else the first
    /// certificate seen.
    pub fn first_use() -> Self {
        Self::kept(Pin::Unknown)
    }

    /// For a server whose certificate was learnt when its camera was added.
    pub fn kept(pin: Pin) -> Self {
        Self::with_roots(pin, &[])
    }

    /// With more roots than the web's (a fake's own authority, in tests).
    pub fn with_roots(pin: Pin, extra: &[CertificateDer<'static>]) -> Self {
        let mut roots = RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        for c in extra {
            let _ = roots.add(c.clone());
        }
        let provider = provider();
        let algorithms = provider.signature_verification_algorithms;
        let web = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider)
            .build()
            .expect("the web's roots make a verifier");
        Self {
            state: Arc::new(State {
                pin: Mutex::new(pin),
                refused: AtomicBool::new(false),
                web,
                algorithms,
            }),
        }
    }

    pub fn pin(&self) -> Pin {
        self.state.pin.lock().expect("poisoned").clone()
    }

    /// A connection was refused because the certificate changed.
    pub fn refused(&self) -> bool {
        self.state.refused.load(Ordering::Relaxed)
    }

    /// A rustls client configuration with this trust.
    pub fn client_config(&self) -> Result<rustls::ClientConfig, String> {
        let config = rustls::ClientConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Verifier {
                state: Arc::clone(&self.state),
            }))
            .with_no_client_auth();
        Ok(config)
    }
}

#[derive(Debug)]
struct Verifier {
    state: Arc<State>,
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State").finish_non_exhaustive()
    }
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let web = self
            .state
            .web
            .verify_server_cert(end_entity, intermediates, server_name, ocsp, now)
            .is_ok();
        let got = fingerprint(end_entity.as_ref());
        let mut pin = self.state.pin.lock().expect("poisoned");
        let ok = match (&*pin, web) {
            (Pin::Unknown, true) => {
                *pin = Pin::Web;
                true
            }
            (Pin::Unknown, false) => {
                *pin = Pin::Cert(got);
                true
            }
            (Pin::Web, web) => web,
            // A real certificate the owner put on a server that had its own
            // is fine too.
            (Pin::Cert(p), web) => web || *p == got,
        };
        if ok {
            Ok(ServerCertVerified::assertion())
        } else {
            self.state.refused.store(true, Ordering::Relaxed);
            Err(rustls::Error::General("the server's certificate changed".into()))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.state.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.state.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.state.algorithms.supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::SocketAddr;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A TLS server with `cert`, answering one HTTP request per connection.
    async fn server(cert: rcgen::CertifiedKey<rcgen::KeyPair>) -> SocketAddr {
        let der = cert.cert.der().clone();
        let key = rustls::pki_types::PrivateKeyDer::try_from(cert.signing_key.serialize_der()).unwrap();
        let config = rustls::ServerConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![der], key)
            .unwrap();
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let acceptor = acceptor.clone();
                tokio::spawn(async move {
                    if let Ok(mut tls) = acceptor.accept(tcp).await {
                        let mut buf = [0u8; 1024];
                        let _ = tls.read(&mut buf).await;
                        let _ = tls
                            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok")
                            .await;
                        let _ = tls.shutdown().await;
                    }
                });
            }
        });
        addr
    }

    async fn get(trust: &Trust, addr: SocketAddr) -> bool {
        let client = crate::http_client(trust, std::time::Duration::from_secs(5)).unwrap();
        client.get(format!("https://{addr}/")).send().await.is_ok()
    }

    #[tokio::test]
    async fn a_self_signed_certificate_is_pinned_then_held_to() {
        let a = server(rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap()).await;
        let b = server(rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap()).await;
        let trust = Trust::first_use();
        assert!(get(&trust, a).await);
        let Pin::Cert(pinned) = trust.pin() else {
            panic!("pinned: {:?}", trust.pin())
        };
        assert!(get(&trust, a).await);
        assert!(!get(&trust, b).await, "another certificate is refused");
        assert!(trust.refused());
        let kept = Trust::kept(Pin::from_kept(Some(&pinned.to_ascii_uppercase())));
        assert!(get(&kept, a).await && !get(&kept, b).await);
    }

    #[tokio::test]
    async fn a_certificate_from_an_authority_is_never_pinned() {
        let ca_key = rcgen::KeyPair::generate().unwrap();
        let mut ca_params = rcgen::CertificateParams::new(Vec::<String>::new()).unwrap();
        ca_params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        ca_params.key_usages = vec![rcgen::KeyUsagePurpose::KeyCertSign, rcgen::KeyUsagePurpose::CrlSign];
        let ca = rcgen::CertifiedIssuer::self_signed(ca_params, ca_key).unwrap();
        let leaf_key = rcgen::KeyPair::generate().unwrap();
        let leaf = rcgen::CertificateParams::new(vec!["127.0.0.1".into()])
            .unwrap()
            .signed_by(&leaf_key, &ca)
            .unwrap();
        let signed = server(rcgen::CertifiedKey {
            cert: leaf,
            signing_key: leaf_key,
        })
        .await;
        let own = server(rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap()).await;
        let trust = Trust::with_roots(Pin::Unknown, &[ca.der().clone()]);
        assert!(get(&trust, signed).await);
        assert_eq!(trust.pin(), Pin::Web);
        assert_eq!(Pin::from_kept(trust.pin().to_kept().as_deref()), Pin::Web);
        assert!(!get(&trust, own).await, "a server that had a real certificate must keep one");
    }
}
