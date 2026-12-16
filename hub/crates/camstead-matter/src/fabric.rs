//! The hub's own Matter fabric, and what a camera on it keeps.
//!
//! A hub makes one fabric the first time it commissions a camera: a root
//! certificate (RCAC, self-signed P-256, no intermediate) whose key signs
//! every NOC on it, the hub's own operational key and NOC, and the fabric's
//! IPK (identity protection key). Every camera on the fabric gets a random
//! 64-bit node ID and a NOC signed by the root.
//!
//! There is no separate store for it: each camera keeps the fabric with its
//! own node ID and fabric index as its kept login ([`Login`]), which the hub
//! stores as the camera's password (`KEEP_AS_PASSWORD`, sealed with the
//! phone's key in Phone only, like every camera password, and carried by
//! backups). The factory learns the fabric back from the first camera it
//! restores, and commissions new cameras onto it. A camera moved from Phone
//! only brings the phone's fabric with it; the hub runs both.

use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::Rng as _;
use rs_matter::cert::MAX_CERT_TLV_AND_ASN1_LEN;
use rs_matter::cert::r#gen::VALID_FOREVER;
use rs_matter::crypto::{CanonPkcSecretKey, Crypto, SecretKey, SigningSecretKey};
use rs_matter::onboard::cac::RcacGenerator;
use rs_matter::onboard::noc::NocGenerator;
use serde::{Deserialize, Serialize};

/// The vendor ID the hub gives as the fabric's admin. Camstead has no CSA
/// vendor ID of its own, so it uses the first test vendor (0xFFF1); the
/// camera's other app may show the hub as a test or unknown service.
pub const ADMIN_VENDOR_ID: u16 = 0xFFF1;

/// The label the hub gives its fabric on each camera (the camera's other
/// app may show it in its list of connected services).
pub const FABRIC_LABEL: &str = "Camstead";

/// The hub's fabric.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fabric {
    pub fabric_id: u64,
    /// The hub's own node ID on it.
    pub hub_node: u64,
    pub vendor_id: u16,
    /// The root's private key (32 bytes): it signs every NOC on the fabric.
    #[serde(with = "hexbytes")]
    pub root_key: Vec<u8>,
    /// The root certificate, Matter TLV.
    #[serde(with = "hexbytes")]
    pub root_cert: Vec<u8>,
    /// The hub's operational private key (32 bytes).
    #[serde(with = "hexbytes")]
    pub hub_key: Vec<u8>,
    /// The hub's NOC, Matter TLV.
    #[serde(with = "hexbytes")]
    pub hub_cert: Vec<u8>,
    /// The fabric's IPK epoch key (16 bytes).
    #[serde(with = "hexbytes")]
    pub ipk: Vec<u8>,
}

impl fmt::Debug for Fabric {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Fabric")
            .field("fabric_id", &format_args!("{:016X}", self.fabric_id))
            .field("hub_node", &format_args!("{:016X}", self.hub_node))
            .finish_non_exhaustive()
    }
}

#[derive(Debug, thiserror::Error)]
#[error("making the hub's fabric: {0}")]
pub struct FabricError(String);

/// A random operational node ID (Matter's range: 1 to 0xFFFF_FFEF_FFFF_FFFF).
pub fn random_node_id(mut next: impl FnMut() -> u64) -> u64 {
    loop {
        let n = next();
        if (1..=0xFFFF_FFEF_FFFF_FFFF).contains(&n) {
            return n;
        }
    }
}

impl Fabric {
    /// A new fabric: its root, the hub's key and NOC, an IPK.
    pub fn create<C: Crypto>(crypto: C) -> Result<Self, FabricError> {
        let err = |what: &str, e: rs_matter::error::Error| FabricError(format!("{what}: {e}"));
        let mut rng = crypto.rand().map_err(|e| err("random", e))?;
        let mut fabric_id = 0;
        while fabric_id == 0 {
            fabric_id = rng.next_u64();
        }
        let hub_node = random_node_id(|| rng.next_u64());
        let mut ipk = vec![0u8; 16];
        rng.fill_bytes(&mut ipk);

        let mut root_buf = vec![0u8; MAX_CERT_TLV_AND_ASN1_LEN];
        let mut rcac = RcacGenerator::new(&mut root_buf);
        let (root_key, root_cert) = rcac.generate(&crypto, fabric_id, VALID_FOREVER).map_err(|e| err("the root", e))?;
        let root_cert = root_cert.to_vec();

        let hub = crypto.generate_secret_key().map_err(|e| err("the hub's key", e))?;
        let mut csr_buf = [0u8; 256];
        let csr = hub.csr(&mut csr_buf).map_err(|e| err("the hub's request", e))?.to_vec();
        let mut hub_key = CanonPkcSecretKey::new();
        hub.write_canon(&mut hub_key).map_err(|e| err("the hub's key", e))?;

        let mut noc_buf = vec![0u8; MAX_CERT_TLV_AND_ASN1_LEN];
        let mut nocs = NocGenerator::create(root_key.reference(), &root_cert, &[], &mut noc_buf).map_err(|e| err("the signer", e))?;
        let hub_cert = nocs
            .generate(&crypto, &csr, hub_node, &[], VALID_FOREVER)
            .map_err(|e| err("the hub's NOC", e))?
            .to_vec();
        Ok(Self {
            fabric_id,
            hub_node,
            vendor_id: ADMIN_VENDOR_ID,
            root_key: root_key.access().to_vec(),
            root_cert,
            hub_key: hub_key.access().to_vec(),
            hub_cert,
            ipk,
        })
    }

    /// The root key as rs-matter takes it.
    pub fn root_secret(&self) -> CanonPkcSecretKey {
        secret(&self.root_key)
    }

    /// The hub's key as rs-matter takes it.
    pub fn hub_secret(&self) -> CanonPkcSecretKey {
        secret(&self.hub_key)
    }

    /// Whether the pieces have the sizes rs-matter needs.
    pub fn is_whole(&self) -> bool {
        self.fabric_id != 0
            && self.root_key.len() == 32
            && self.hub_key.len() == 32
            && self.ipk.len() == 16
            && !self.root_cert.is_empty()
            && !self.hub_cert.is_empty()
    }
}

fn secret(bytes: &[u8]) -> CanonPkcSecretKey {
    let mut key = CanonPkcSecretKey::new();
    if bytes.len() == 32 {
        key.access_mut().copy_from_slice(bytes);
    }
    key
}

/// What a camera keeps as its password: the fabric, its node ID on it, and
/// the index the camera gave the hub's fabric (for `RemoveFabric`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Login {
    pub fabric: Fabric,
    pub node: u64,
    pub index: u8,
}

impl fmt::Debug for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Login")
            .field("fabric", &self.fabric)
            .field("node", &format_args!("{:016X}", self.node))
            .field("index", &self.index)
            .finish()
    }
}

const PREFIX: &str = "matter1:";

impl Login {
    /// As the hub stores it.
    pub fn encode(&self) -> String {
        let json = serde_json::to_vec(self).expect("a login serializes");
        format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(json))
    }

    /// A stored login, or `None` for anything else (a password typed by
    /// hand).
    pub fn decode(text: &str) -> Option<Self> {
        let body = text.strip_prefix(PREFIX)?;
        let json = URL_SAFE_NO_PAD.decode(body).ok()?;
        let login: Self = serde_json::from_slice(&json).ok()?;
        (login.fabric.is_whole() && login.node != 0 && login.index != 0).then_some(login)
    }
}

mod hexbytes {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&hex::encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(d)?;
        hex::decode(text).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rs_matter::cert::CertRef;
    use rs_matter::crypto::test_only_crypto;
    use rs_matter::tlv::TLVElement;

    #[test]
    fn a_fabric_is_made_and_kept_by_its_cameras() {
        let crypto = test_only_crypto();
        let fabric = Fabric::create(&crypto).unwrap();
        assert!(fabric.is_whole());
        assert_eq!(fabric.vendor_id, ADMIN_VENDOR_ID);
        let noc = CertRef::new(TLVElement::new(&fabric.hub_cert));
        assert_eq!(noc.get_node_id().unwrap(), fabric.hub_node);
        assert_eq!(noc.get_fabric_id().unwrap(), fabric.fabric_id);
        let root = CertRef::new(TLVElement::new(&fabric.root_cert));
        assert_eq!(root.get_fabric_id().unwrap(), fabric.fabric_id);

        let login = Login {
            fabric: fabric.clone(),
            node: 42,
            index: 3,
        };
        let kept = login.encode();
        assert!(kept.starts_with("matter1:"));
        assert_eq!(Login::decode(&kept), Some(login.clone()));
        assert_eq!(Login::decode("a password"), None);
        assert_eq!(Login::decode("matter1:not base64!"), None);
        let debug = format!("{login:?}");
        assert!(!debug.contains(&hex::encode(&fabric.root_key)), "{debug}");
        assert!(!debug.contains("rootKey"), "{debug}");
    }

    #[test]
    fn node_ids_stay_in_matters_operational_range() {
        let mut values = [0u64, 0xFFFF_FFF0_0000_0000, 7].into_iter();
        assert_eq!(random_node_id(|| values.next().unwrap()), 7);
    }
}
