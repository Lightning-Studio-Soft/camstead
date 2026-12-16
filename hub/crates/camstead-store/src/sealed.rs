//! Secrets sealed at rest (ADR 0044). The hub inside the app ("Phone only")
//! keeps camera passwords and the hub's other secrets in this database, in
//! the app's private folder. Rule 3 wants them in the phone's Keychain or
//! Keystore, so the app holds a 256-bit key there ([`SecretsKey`]) and opens
//! the store with it:
//!
//! - **Envelope.** The database has its own random data key, kept in
//!   `meta` wrapped by the phone's key (`store_secrets_dek`). A new phone
//!   key only rewraps that one row; a wrong one fails to unwrap it, which is
//!   how a lost key is told from a damaged value.
//! - **Each secret** is `cs1:` + base64url(nonce(12) ‖ AES-256-GCM-SIV(data
//!   key, nonce, value, place)), the place (a camera's password, a `meta`
//!   key, an automation, a clip target) bound in as associated data, so a
//!   sealed value only opens where it was written. GCM-SIV keeps a repeated
//!   random nonce from revealing anything beyond equal values.
//!
//! Home hubs open their store without a key and keep today's plain values.

use std::fmt;

use aws_lc_rs::aead::{AES_256_GCM_SIV, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

/// Every sealed value starts with it.
pub(crate) const PREFIX: &str = "cs1:";
const TAG_LEN: usize = 16;
const AAD_PREFIX: &[u8] = b"camstead-store-v1\0";

/// The phone's key: 256 bits the app keeps in the Keychain (this device
/// only) or behind the Android Keystore, and hands to the hub at each
/// start. Never printed, zeroed when dropped.
pub struct SecretsKey([u8; SecretsKey::LEN]);

impl SecretsKey {
    pub const LEN: usize = 32;

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        Some(Self(bytes.try_into().ok()?))
    }

    /// From base64url, padded or not (the app's form).
    pub fn from_base64(raw: &str) -> Option<Self> {
        let bytes = URL_SAFE_NO_PAD.decode(raw.trim().trim_end_matches('=')).ok()?;
        let key = Self::from_bytes(&bytes);
        zero(&mut bytes.into_boxed_slice());
        key
    }

    /// A fresh random key (tests; the app makes its own).
    pub fn generate() -> Self {
        let mut k = [0u8; Self::LEN];
        SystemRandom::new().fill(&mut k).expect("system randomness");
        Self(k)
    }

    /// A name for this key that tells keys apart without revealing them
    /// (the first 8 bytes of a domain-separated SHA-256, hex).
    pub fn id(&self) -> String {
        let mut ctx = aws_lc_rs::digest::Context::new(&aws_lc_rs::digest::SHA256);
        ctx.update(b"camstead-store-key-id\0");
        ctx.update(&self.0);
        ctx.finish().as_ref()[..8].iter().map(|b| format!("{b:02x}")).collect()
    }
}

impl Clone for SecretsKey {
    fn clone(&self) -> Self {
        Self(self.0)
    }
}

impl PartialEq for SecretsKey {
    fn eq(&self, other: &Self) -> bool {
        aws_lc_rs::constant_time::verify_slices_are_equal(&self.0, &other.0).is_ok()
    }
}

impl fmt::Debug for SecretsKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretsKey(<redacted>)")
    }
}

impl Drop for SecretsKey {
    fn drop(&mut self) {
        zero(&mut self.0);
    }
}

impl<'de> serde::Deserialize<'de> for SecretsKey {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(d)?;
        Self::from_base64(&raw).ok_or_else(|| serde::de::Error::custom("a secrets key is 32 bytes, base64url"))
    }
}

/// Overwrites key material (volatile, so the compiler keeps the writes).
fn zero(bytes: &mut [u8]) {
    for b in bytes.iter_mut() {
        // SAFETY: a valid, aligned, exclusive reference to one byte.
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// Where a secret lives: bound into its seal.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Place<'a> {
    /// `cameras.password` and `cameras.pending_password` of a camera (the
    /// pending one moves into `password` as it is).
    CameraPassword(&'a str),
    /// `cameras.cloud_password` of a camera: the owner's password with its
    /// maker, which the camera checks (Tapo's TP-Link password, ADR 0059).
    CameraCloudPassword(&'a str),
    /// A `meta` value ([`crate::SECRET_META`]).
    Meta(&'a str),
    /// `automations.rule` of an automation.
    Automation(&'a str),
    /// `clip_targets.config` of a place.
    ClipTarget(&'a str),
    /// The data key, wrapped by the phone's key.
    DataKey,
}

impl Place<'_> {
    fn aad(&self) -> Vec<u8> {
        let (kind, id) = match self {
            Place::CameraPassword(id) => ("camera-password", *id),
            Place::CameraCloudPassword(id) => ("camera-cloud-password", *id),
            Place::Meta(key) => ("meta", *key),
            Place::Automation(id) => ("automation", *id),
            Place::ClipTarget(place) => ("clip-target", *place),
            Place::DataKey => ("data-key", ""),
        };
        let mut aad = AAD_PREFIX.to_vec();
        aad.extend_from_slice(kind.as_bytes());
        aad.push(0);
        aad.extend_from_slice(id.as_bytes());
        aad
    }
}

/// Seals and opens values with one key.
pub(crate) struct Sealer {
    key: LessSafeKey,
    rng: SystemRandom,
}

impl Sealer {
    fn with_key(key: &[u8; SecretsKey::LEN]) -> Self {
        Self {
            key: LessSafeKey::new(UnboundKey::new(&AES_256_GCM_SIV, key).expect("a 32-byte AES-256 key")),
            rng: SystemRandom::new(),
        }
    }

    pub(crate) fn seal(&self, place: Place<'_>, plain: &str) -> String {
        self.seal_bytes(place, plain.as_bytes())
    }

    fn seal_bytes(&self, place: Place<'_>, plain: &[u8]) -> String {
        let mut nonce = [0u8; NONCE_LEN];
        self.rng.fill(&mut nonce).expect("system randomness");
        let mut buf = plain.to_vec();
        self.key
            .seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(place.aad()), &mut buf)
            .expect("AES-GCM-SIV seals any value this size");
        let mut out = nonce.to_vec();
        out.extend_from_slice(&buf);
        zero(&mut buf);
        format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(out))
    }

    /// `None` when it isn't sealed, was sealed with another key or in
    /// another place, or was changed.
    pub(crate) fn open(&self, place: Place<'_>, sealed: &str) -> Option<String> {
        String::from_utf8(self.open_bytes(place, sealed)?).ok()
    }

    fn open_bytes(&self, place: Place<'_>, sealed: &str) -> Option<Vec<u8>> {
        let raw = URL_SAFE_NO_PAD.decode(sealed.strip_prefix(PREFIX)?).ok()?;
        if raw.len() < NONCE_LEN + TAG_LEN {
            return None;
        }
        let (nonce, ct) = raw.split_at(NONCE_LEN);
        let mut buf = ct.to_vec();
        let plain = self
            .key
            .open_in_place(Nonce::try_assume_unique_for_key(nonce).ok()?, Aad::from(place.aad()), &mut buf)
            .ok()?
            .to_vec();
        zero(&mut buf);
        Some(plain)
    }
}

/// The database's own key, and its copy wrapped by the phone's key.
pub(crate) struct DataKey([u8; SecretsKey::LEN]);

impl DataKey {
    pub(crate) fn generate() -> Self {
        Self(SecretsKey::generate().0)
    }

    pub(crate) fn sealer(&self) -> Sealer {
        Sealer::with_key(&self.0)
    }

    pub(crate) fn wrap(&self, phone: &SecretsKey) -> String {
        Sealer::with_key(&phone.0).seal_bytes(Place::DataKey, &self.0)
    }

    /// `None` when `phone` isn't the key it was wrapped with.
    pub(crate) fn unwrap(phone: &SecretsKey, wrapped: &str) -> Option<Self> {
        let mut bytes = Sealer::with_key(&phone.0).open_bytes(Place::DataKey, wrapped)?;
        let key = bytes.as_slice().try_into().ok().map(Self);
        zero(&mut bytes);
        key
    }
}

impl Drop for DataKey {
    fn drop(&mut self) {
        zero(&mut self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_opens_in_its_own_place_with_its_own_key() {
        let dk = DataKey::generate();
        let s = dk.sealer();
        let sealed = s.seal(Place::CameraPassword("c1"), "hunter2-garden");
        assert!(sealed.starts_with(PREFIX));
        assert!(!sealed.contains("hunter2"));
        assert_eq!(s.open(Place::CameraPassword("c1"), &sealed).as_deref(), Some("hunter2-garden"));
        // Another camera, another kind of place, another key: nothing.
        assert_eq!(s.open(Place::CameraPassword("c2"), &sealed), None);
        assert_eq!(s.open(Place::Meta("c1"), &sealed), None);
        assert_eq!(DataKey::generate().sealer().open(Place::CameraPassword("c1"), &sealed), None);
        // A changed byte, a plain value, garbage: nothing.
        let mut bytes = sealed.clone().into_bytes();
        let last = bytes.len() - 1;
        bytes[last] = if bytes[last] == b'A' { b'B' } else { b'A' };
        assert_eq!(s.open(Place::CameraPassword("c1"), &String::from_utf8(bytes).unwrap()), None);
        assert_eq!(s.open(Place::CameraPassword("c1"), "hunter2-garden"), None);
        assert_eq!(s.open(Place::CameraPassword("c1"), "cs1:!!"), None);
        assert_eq!(s.open(Place::CameraPassword("c1"), "cs1:"), None);
        // Each seal is new (a fresh nonce), and the empty value seals too.
        assert_ne!(s.seal(Place::Meta("k"), "v"), s.seal(Place::Meta("k"), "v"));
        assert_eq!(s.open(Place::Meta("k"), &s.seal(Place::Meta("k"), "")).as_deref(), Some(""));
    }

    #[test]
    fn the_data_key_unwraps_only_with_the_phones_key() {
        let phone = SecretsKey::generate();
        let dk = DataKey::generate();
        let wrapped = dk.wrap(&phone);
        let back = DataKey::unwrap(&phone, &wrapped).expect("the same key");
        let sealed = dk.sealer().seal(Place::Automation("a"), "{}");
        assert_eq!(back.sealer().open(Place::Automation("a"), &sealed).as_deref(), Some("{}"));
        assert!(DataKey::unwrap(&SecretsKey::generate(), &wrapped).is_none());
    }

    #[test]
    fn keys_read_from_base64url_and_never_print() {
        let k = SecretsKey::from_bytes(&[7u8; 32]).unwrap();
        let b64 = URL_SAFE_NO_PAD.encode([7u8; 32]);
        assert_eq!(SecretsKey::from_base64(&b64), Some(k.clone()));
        assert_eq!(
            SecretsKey::from_base64(&format!("{b64}=")),
            Some(k.clone()),
            "padded, as Dart writes it"
        );
        assert!(SecretsKey::from_base64("c2hvcnQ").is_none(), "too short");
        assert!(SecretsKey::from_bytes(&[1u8; 31]).is_none());
        assert_eq!(format!("{k:?}"), "SecretsKey(<redacted>)");
        assert_eq!(k.id().len(), 16);
        assert_ne!(k.id(), SecretsKey::generate().id());
        let parsed: SecretsKey = serde_json::from_str(&format!("\"{b64}\"")).unwrap();
        assert_eq!(parsed, k);
        assert!(serde_json::from_str::<SecretsKey>("\"nope\"").is_err());
    }
}
