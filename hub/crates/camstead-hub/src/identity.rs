//! The hub's identity: id and name, an Ed25519 key (signs rendezvous and push
//! messages; its public half is pinned by paired phones) and a self-signed TLS
//! certificate (its SHA-256 fingerprint is pinned at pairing).

use std::path::Path;

use anyhow::{Context, Result};
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use camstead_store::Store;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject;
use sha2::{Digest, Sha256};

pub struct Identity {
    pub hub_id: String,
    key: Ed25519KeyPair,
    pub public_key: String,
    pub cert_pem: Vec<u8>,
    pub key_pem: Vec<u8>,
    /// base64url(SHA-256(certificate DER)) — what the app pins.
    pub cert_fingerprint: String,
}

impl Identity {
    pub fn load_or_create(data_dir: &Path, store: &Store) -> Result<Self> {
        let hub_id = match store.meta("hub_id")? {
            Some(id) => id,
            None => {
                let id = camstead_core::ids::new_id();
                store.set_meta("hub_id", &id)?;
                id
            }
        };

        let key_path = data_dir.join("identity.pk8");
        let key = if key_path.exists() {
            let bytes = std::fs::read(&key_path).with_context(|| format!("reading {}", key_path.display()))?;
            Ed25519KeyPair::from_pkcs8(&bytes).map_err(|e| anyhow::anyhow!("bad identity key: {e}"))?
        } else {
            let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).map_err(|e| anyhow::anyhow!("keygen: {e}"))?;
            write_private(&key_path, pkcs8.as_ref())?;
            Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).map_err(|e| anyhow::anyhow!("bad new key: {e}"))?
        };
        let public_key = URL_SAFE_NO_PAD.encode(key.public_key().as_ref());

        let tls_dir = data_dir.join("tls");
        std::fs::create_dir_all(&tls_dir)?;
        let (cert_path, tls_key_path) = (tls_dir.join("cert.pem"), tls_dir.join("key.pem"));
        if !cert_path.exists() || !tls_key_path.exists() {
            let ck = rcgen::generate_simple_self_signed(vec!["camstead-hub.local".to_string(), "localhost".to_string()])
                .context("generating TLS certificate")?;
            std::fs::write(&cert_path, ck.cert.pem())?;
            write_private(&tls_key_path, ck.signing_key.serialize_pem().as_bytes())?;
        }
        let cert_pem = std::fs::read(&cert_path)?;
        let key_pem = std::fs::read(&tls_key_path)?;
        let der = CertificateDer::from_pem_slice(&cert_pem).map_err(|e| anyhow::anyhow!("bad certificate PEM: {e}"))?;
        let cert_fingerprint = URL_SAFE_NO_PAD.encode(Sha256::digest(der.as_ref()));

        Ok(Identity {
            hub_id,
            key,
            public_key,
            cert_pem,
            key_pem,
            cert_fingerprint,
        })
    }

    /// Ed25519 signature, base64url.
    pub fn sign(&self, message: &[u8]) -> String {
        URL_SAFE_NO_PAD.encode(self.key.sign(message).as_ref())
    }
}

/// Writes a file only the hub's user may open (0600 from creation on Unix; on
/// Windows an access list with that user alone).
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    camstead_store::private::write(path, bytes).with_context(|| format!("writing private {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};

    #[test]
    fn identity_is_stable_and_signs() {
        let dir = std::env::temp_dir().join(format!("camstead-id-{}", camstead_core::ids::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open_in_memory().unwrap();
        let a = Identity::load_or_create(&dir, &store).unwrap();
        let b = Identity::load_or_create(&dir, &store).unwrap();
        assert_eq!(a.hub_id, b.hub_id);
        assert_eq!(a.public_key, b.public_key);
        assert_eq!(a.cert_fingerprint, b.cert_fingerprint);
        assert_eq!(URL_SAFE_NO_PAD.decode(&a.cert_fingerprint).unwrap().len(), 32);

        let sig = URL_SAFE_NO_PAD.decode(a.sign(b"hello")).unwrap();
        let pk = URL_SAFE_NO_PAD.decode(&a.public_key).unwrap();
        UnparsedPublicKey::new(&ED25519, pk).verify(b"hello", &sig).unwrap();
        std::fs::remove_dir_all(dir).ok();
    }
}
