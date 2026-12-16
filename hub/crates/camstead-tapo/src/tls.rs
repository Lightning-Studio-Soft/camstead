//! The local API's HTTPS certificate, pinned (the same as
//! `camstead-hikvision`'s): Tapo cameras and hubs make their own
//! self-signed certificate, so no authority can vouch for it. The first
//! connection (while the owner adds the camera) learns its SHA-256, and
//! every later one accepts that certificate only (kept with the camera, so
//! after a restart too). The handshake's signature is still checked.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use sha2::{Digest, Sha256};

/// A certificate's SHA-256, as hex.
pub fn fingerprint(der: &[u8]) -> String {
    hex::encode(Sha256::digest(der))
}

/// What one device's connections accept.
#[derive(Debug)]
pub struct Pin {
    /// The certificate pinned: the one learnt when the camera was added, or
    /// the first one this client saw.
    pinned: Mutex<Option<String>>,
    /// A connection was refused for another certificate.
    refused: AtomicBool,
}

impl Pin {
    pub fn new(pinned: Option<String>) -> Self {
        Self {
            pinned: Mutex::new(pinned.map(|e| e.to_ascii_lowercase())),
            refused: AtomicBool::new(false),
        }
    }

    pub fn current(&self) -> Option<String> {
        self.pinned.lock().expect("poisoned").clone()
    }

    /// A connection was refused because the certificate changed.
    pub fn refused(&self) -> bool {
        self.refused.load(Ordering::Relaxed)
    }

    /// Whether `der` may be the device: the pinned certificate, or the
    /// first one seen (which is then pinned).
    pub fn accepts(&self, der: &[u8]) -> bool {
        let got = fingerprint(der);
        let mut pinned = self.pinned.lock().expect("poisoned");
        match pinned.as_deref() {
            Some(p) if p != got => {
                self.refused.store(true, Ordering::Relaxed);
                false
            }
            Some(_) => true,
            None => {
                *pinned = Some(got);
                true
            }
        }
    }
}

#[derive(Debug)]
struct Verifier {
    pin: Arc<Pin>,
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
        if self.pin.accepts(end_entity.as_ref()) {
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

/// A client configuration that accepts the pinned certificate only (or, with
/// no pin yet, pins the first it sees).
pub fn client_config(pin: Arc<Pin>) -> Result<rustls::ClientConfig, String> {
    let provider: CryptoProvider = rustls::crypto::aws_lc_rs::default_provider();
    let algorithms = provider.signature_verification_algorithms;
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Verifier { pin, algorithms }))
        .with_no_client_auth();
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_certificate_is_pinned_and_another_refused() {
        let pin = Pin::new(None);
        assert_eq!(pin.current(), None);
        assert!(pin.accepts(b"first"));
        assert_eq!(pin.current(), Some(fingerprint(b"first")));
        assert!(pin.accepts(b"first"));
        assert!(!pin.refused());
        assert!(!pin.accepts(b"second"));
        assert!(pin.refused());
        let kept = Pin::new(Some(fingerprint(b"first").to_ascii_uppercase()));
        assert!(kept.accepts(b"first"), "pins are compared lowercase");
        assert!(!kept.accepts(b"other"));
        assert_eq!(
            fingerprint(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
