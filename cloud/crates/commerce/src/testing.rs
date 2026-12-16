//! A certificate chain shaped like Apple's (a root, an intermediate with
//! Apple's WWDR OID, a leaf with the receipt-signing OID) and an ES256
//! signer with the `x5c` header, so tests can make StoreKit-style signed
//! data the real verifier accepts when it trusts this root. Never built
//! outside tests (feature `test-util`).

use base64::Engine as _;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use rcgen::{
    BasicConstraints, CertificateParams, CustomExtension, DnType, IsCa, Issuer, KeyPair,
    KeyUsagePurpose, PKCS_ECDSA_P256_SHA256,
};
use serde::Serialize;

use crate::apple::AppleVerifier;

/// Apple's WWDR intermediate OID and receipt-signing leaf OID.
const WWDR_OID: &[u64] = &[1, 2, 840, 113_635, 100, 6, 2, 1];
const RECEIPT_SIGNER_OID: &[u64] = &[1, 2, 840, 113_635, 100, 6, 11, 1];
/// ASN.1 NULL, the extensions' content in Apple's certificates.
const NULL: [u8; 2] = [0x05, 0x00];

pub struct TestCa {
    pub root_der: Vec<u8>,
    chain: Vec<String>,
    key: EncodingKey,
}

fn params(cn: &str) -> CertificateParams {
    let mut p = CertificateParams::default();
    p.distinguished_name.push(DnType::CommonName, cn);
    p
}

impl TestCa {
    /// A fresh chain; `leaf_oid: false` leaves the receipt-signing OID out
    /// (a chain Apple would never sign with).
    pub fn new(leaf_oid: bool) -> Self {
        let root_key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).expect("root key");
        let mut root_p = params("Test Root CA");
        root_p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        root_p.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        let root = root_p.self_signed(&root_key).expect("root");
        let root_issuer = Issuer::new(root_p, root_key);

        let int_key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).expect("intermediate key");
        let mut int_p = params("Test WWDR");
        int_p.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        int_p.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        int_p.custom_extensions = vec![CustomExtension::from_oid_content(WWDR_OID, NULL.to_vec())];
        int_p.use_authority_key_identifier_extension = true;
        let int = int_p
            .signed_by(&int_key, &root_issuer)
            .expect("intermediate");
        let int_issuer = Issuer::new(int_p, int_key);

        let leaf_key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).expect("leaf key");
        let mut leaf_p = params("Test StoreKit Signing");
        leaf_p.is_ca = IsCa::ExplicitNoCa;
        leaf_p.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        if leaf_oid {
            leaf_p.custom_extensions = vec![CustomExtension::from_oid_content(
                RECEIPT_SIGNER_OID,
                NULL.to_vec(),
            )];
        }
        leaf_p.use_authority_key_identifier_extension = true;
        let leaf = leaf_p.signed_by(&leaf_key, &int_issuer).expect("leaf");

        let b64 = |d: &[u8]| base64::engine::general_purpose::STANDARD.encode(d);
        Self {
            root_der: root.der().to_vec(),
            chain: vec![b64(leaf.der()), b64(int.der()), b64(root.der())],
            key: EncodingKey::from_ec_pem(leaf_key.serialize_pem().as_bytes()).expect("leaf pem"),
        }
    }

    /// Signs `payload` as the App Store does (ES256, `x5c`).
    pub fn sign(&self, payload: &impl Serialize) -> String {
        let mut header = Header::new(Algorithm::ES256);
        header.x5c = Some(self.chain.clone());
        jsonwebtoken::encode(&header, payload, &self.key).expect("sign")
    }

    /// A verifier trusting only this root (production needs `app_apple_id`).
    pub fn verifier(&self, bundle_id: &str, app_apple_id: Option<i64>) -> AppleVerifier {
        AppleVerifier::new(vec![self.root_der.clone()], bundle_id, app_apple_id, false)
    }
}

/// Milliseconds, as Apple's signed data carries dates.
pub fn ms(secs: i64) -> i64 {
    secs * 1000
}
