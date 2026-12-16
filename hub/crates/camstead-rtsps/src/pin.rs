//! The camera's TLS certificate, pinned (ADR 0055). Cameras make their own
//! self-signed certificates, so no authority can vouch for one: the hub
//! trusts the first it sees (when the owner adds the camera) and then only
//! that one, by its SHA-256. The handshake's signature is still checked
//! against it. Another certificate is refused and kept as `offered` until
//! the owner accepts it (`Pin::accept`) or the camera shows the pinned one
//! again.

use std::sync::{Arc, Mutex};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use sha2::{Digest, Sha256};

/// A certificate's SHA-256 (of its DER), as lowercase hex.
pub fn fingerprint(der: &[u8]) -> String {
    hex::encode(Sha256::digest(der))
}

/// Whether `s` reads as a fingerprint: 64 hex digits.
pub fn is_fingerprint(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

#[derive(Debug, Default)]
struct State {
    pinned: Option<String>,
    offered: Option<String>,
}

/// What a camera's TLS connections accept. Shared by its streams (and every
/// connection they make), so one refusal shows on the camera.
#[derive(Debug, Default)]
pub struct Pin {
    state: Mutex<State>,
}

impl Pin {
    /// `pinned` from the store; `None` trusts the first certificate seen
    /// (which is then pinned).
    pub fn new(pinned: Option<&str>) -> Self {
        Self {
            state: Mutex::new(State {
                pinned: pinned.map(str::to_ascii_lowercase),
                offered: None,
            }),
        }
    }

    /// The certificate accepted: pinned from the store, or the first seen.
    pub fn pinned(&self) -> Option<String> {
        self.state.lock().expect("poisoned").pinned.clone()
    }

    /// Another certificate the camera showed and the hub refused, until a
    /// connection with the pinned one or [`Self::accept`].
    pub fn offered(&self) -> Option<String> {
        self.state.lock().expect("poisoned").offered.clone()
    }

    /// The owner accepts the certificate the camera offers now: pinned from
    /// here on. False (and nothing changes) when it isn't the one offered.
    pub fn accept(&self, fingerprint: &str) -> bool {
        let fingerprint = fingerprint.to_ascii_lowercase();
        let mut s = self.state.lock().expect("poisoned");
        if s.offered.as_deref() != Some(fingerprint.as_str()) {
            return false;
        }
        s.pinned = Some(fingerprint);
        s.offered = None;
        true
    }

    /// Whether a connection may go on with `fingerprint`: the pinned one, or
    /// the first ever seen. A refusal is remembered as `offered`.
    pub fn check(&self, fingerprint: &str) -> bool {
        let mut s = self.state.lock().expect("poisoned");
        match s.pinned.as_deref() {
            Some(p) if p != fingerprint => {
                s.offered = Some(fingerprint.to_string());
                false
            }
            Some(_) => {
                s.offered = None;
                true
            }
            None => {
                s.pinned = Some(fingerprint.to_string());
                s.offered = None;
                true
            }
        }
    }
}

/// The fingerprint a handshake was shown, once it was.
pub(crate) type Shown = Arc<Mutex<Option<String>>>;

/// One connection's verifier: the camera's [`Pin`], and what this
/// handshake was shown (to tell a changed certificate from another failure).
#[derive(Debug)]
struct Verifier {
    pin: Arc<Pin>,
    shown: Shown,
    algorithms: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let got = fingerprint(end_entity.as_ref());
        *self.shown.lock().expect("poisoned") = Some(got.clone());
        if self.pin.check(&got) {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General("the camera's certificate changed".into()))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

/// A client configuration for one connection that accepts `pin`'s
/// certificate only, and the cell its verifier writes the certificate it
/// was shown to.
pub(crate) fn client_config(pin: Arc<Pin>) -> Result<(rustls::ClientConfig, Shown), String> {
    let provider: CryptoProvider = rustls::crypto::aws_lc_rs::default_provider();
    let algorithms = provider.signature_verification_algorithms;
    let shown = Arc::new(Mutex::new(None));
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Verifier {
            pin,
            shown: Arc::clone(&shown),
            algorithms,
        }))
        .with_no_client_auth();
    Ok((config, shown))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_certificate_is_pinned_and_another_offered() {
        let pin = Pin::new(None);
        assert_eq!(pin.pinned(), None);
        let (a, b) = (fingerprint(b"first"), fingerprint(b"second"));
        assert!(pin.check(&a));
        assert_eq!(pin.pinned().as_deref(), Some(a.as_str()));
        assert!(pin.check(&a));
        assert!(!pin.check(&b));
        assert_eq!(pin.offered().as_deref(), Some(b.as_str()), "kept for the owner to accept");
        assert_eq!(pin.pinned().as_deref(), Some(a.as_str()), "a refusal pins nothing");
        // The pinned one again: nothing is waiting any more.
        assert!(pin.check(&a));
        assert_eq!(pin.offered(), None);
    }

    #[test]
    fn only_the_certificate_offered_can_be_accepted() {
        let (a, b, c) = (fingerprint(b"a"), fingerprint(b"b"), fingerprint(b"c"));
        let pin = Pin::new(Some(&a.to_ascii_uppercase()));
        assert_eq!(pin.pinned().as_deref(), Some(a.as_str()), "kept lowercase");
        assert!(!pin.accept(&b), "nothing offered yet");
        assert!(!pin.check(&b));
        assert!(!pin.accept(&c), "not what the camera offers");
        assert!(pin.accept(&b.to_ascii_uppercase()));
        assert_eq!((pin.pinned(), pin.offered()), (Some(b.clone()), None));
        assert!(pin.check(&b));
        assert!(!pin.check(&a), "the old one is refused now");
    }

    #[test]
    fn fingerprints_are_sha256_hex() {
        assert_eq!(
            fingerprint(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(is_fingerprint(&fingerprint(b"x")));
        assert!(!is_fingerprint("ab"));
        assert!(!is_fingerprint(&"g".repeat(64)));
    }
}
