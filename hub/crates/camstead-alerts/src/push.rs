//! Push v1 (`contracts/push.md`): the plaintext a phone receives about an
//! event, sealed to that phone's X25519 key so a relay or distributor sees
//! nothing.

use aws_lc_rs::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::agreement::{self, EphemeralPrivateKey, PrivateKey, UnparsedPublicKey, X25519};
use aws_lc_rs::hkdf::{HKDF_SHA256, KeyType, Salt};
use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use camstead_core::api::{Detection, Event};
use camstead_core::notify::Ring;
use serde_json::json;

use crate::picture::Picture;

#[derive(Debug, thiserror::Error)]
pub enum PushError {
    #[error("bad device key")]
    DeviceKey,
    #[error("bad ciphertext")]
    Ciphertext,
    #[error("crypto: {0}")]
    Crypto(&'static str),
}

struct Len32;
impl KeyType for Len32 {
    fn len(&self) -> usize {
        32
    }
}

const SALT: &[u8] = b"camstead-push-v1";

/// The push v1 plaintext for an event on `camera_name`, before [`encrypt`]
/// seals it to each phone. `picture`: where its picture will be (ADR 0019).
pub fn plaintext(hub_id: &str, camera_name: &str, ev: &Event, picture: Option<&Picture>) -> String {
    alert(hub_id, camera_name, ev, picture, None)
}

/// [`plaintext`], or a doorbell ring when `ring` says how it reaches this
/// phone (ADR 0023): `"ring": {"quiet": …}`. Apps that predate rings show
/// it as an ordinary alert. `title` is [`event_sentence`] ("Front Door saw
/// someone", "Someone rang Front Door"); phones write their own.
pub fn alert(hub_id: &str, camera_name: &str, ev: &Event, picture: Option<&Picture>, ring: Option<Ring>) -> String {
    let title = if ring.is_some() {
        sentence(camera_name, Detection::Visitor, None)
    } else {
        event_sentence(camera_name, ev)
    };
    let mut p = json!({
        "v": 1, "hubId": hub_id, "kind": "event", "event": ev,
        "cameraName": camera_name, "title": title, "body": camera_name,
    });
    if let Some(picture) = picture {
        p["picture"] = json!(picture);
    }
    if let Some(ring) = ring {
        p["ring"] = json!({ "quiet": ring == Ring::Quiet });
    }
    p.to_string()
}

/// What a notice says happened (`push.md` → Notices).
pub const REJOINED: &str = "rejoined";
/// Someone other than the owner came back on a new phone (ADR 0126).
pub const MEMBER_REJOINED: &str = "memberRejoined";
/// An automation's `push` step with no event to alert about (a mode
/// change, a test; ADR 0038): `deviceName` is the rule's name.
pub const AUTOMATION: &str = "automation";
/// A phone scanned the hub's code and waits for an owner or admin (ADR
/// 0107): `deviceName` is the asking phone's name.
pub const PAIR_REQUEST: &str = "pairRequest";
/// The setup guide's "Send test": a notice to the device that asked,
/// to show alerts reach it.
pub const TEST: &str = "test";

/// A notice to a hub's owners and admins (`push.md` → Notices), not about a
/// camera: someone `rejoined` as owner or came back (`memberRejoined`), asks
/// to join (`pairRequest`), or an `automation` ran. `body` is the device's (or the rule's) name; the
/// phone writes its own words.
pub fn notice(hub_id: &str, notice: &str, device_name: &str, at: &chrono::DateTime<chrono::Utc>) -> String {
    let title = match notice {
        REJOINED => "Owner rejoined",
        MEMBER_REJOINED => "Back on a new phone",
        PAIR_REQUEST => "Wants to join",
        TEST => "Test alert",
        AUTOMATION => device_name,
        _ => "Camstead",
    };
    json!({
        "v": 1, "hubId": hub_id, "kind": "notice", "notice": notice,
        "title": title, "body": device_name, "deviceName": device_name,
        "at": camstead_core::time::format(at),
    })
    .to_string()
}

/// The English word for a kind (the phone shows its own).
/// An event's alert title: what the hub's AI saw when it raised the event
/// ("Dog", "Truck"; ADR 0113), else its kind.
pub fn event_title(ev: &Event) -> String {
    match ev.ai.as_ref().and_then(|a| a.labels.first()) {
        Some(label) if !label.is_empty() => {
            let mut c = label.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
        }
        _ => title(ev.kind).to_string(),
    }
}

/// An event as a sentence with the camera as its subject (2026-12-05: any
/// camera name reads right): "Front Door saw someone", "Backyard saw a dog"
/// (the hub's AI word, ADR 0113), "Nursery heard crying", "Someone rang Front
/// Door".
pub fn event_sentence(camera_name: &str, ev: &Event) -> String {
    let word = ev.ai.as_ref().and_then(|a| a.labels.first()).map(String::as_str);
    sentence(camera_name, ev.kind, word)
}

/// [`event_sentence`] for a kind, and the AI's `word` when there is one.
pub fn sentence(camera_name: &str, kind: Detection, word: Option<&str>) -> String {
    let word = word.map(str::trim).filter(|w| !w.is_empty()).map(str::to_lowercase);
    match (kind, word.as_deref()) {
        (Detection::Visitor, _) => format!("Someone rang {camera_name}"),
        (Detection::Cry, _) => format!("{camera_name} heard crying"),
        (Detection::Sound, _) => format!("{camera_name} heard a loud sound"),
        (_, Some("person")) => format!("{camera_name} saw someone"),
        (_, Some(w)) => {
            let a = if w.starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" };
            format!("{camera_name} saw {a} {w}")
        }
        (Detection::Person, None) => format!("{camera_name} saw someone"),
        (Detection::Pet, None) => format!("{camera_name} saw a pet"),
        (Detection::Vehicle, None) => format!("{camera_name} saw a car"),
        (Detection::Motion, None) => format!("{camera_name} saw movement"),
    }
}

pub fn title(kind: Detection) -> &'static str {
    match kind {
        Detection::Person => "Person",
        Detection::Pet => "Pet",
        Detection::Vehicle => "Vehicle",
        Detection::Visitor => "Visitor",
        Detection::Cry => "Crying",
        Detection::Sound => "Loud sound",
        Detection::Motion => "Motion",
    }
}

fn key(shared: &[u8], hub_id: &str) -> Result<[u8; 32], aws_lc_rs::error::Unspecified> {
    let mut key = [0u8; 32];
    Salt::new(HKDF_SHA256, SALT)
        .extract(shared)
        .expand(&[hub_id.as_bytes()], Len32)?
        .fill(&mut key)?;
    Ok(key)
}

/// `base64url(ephemeralPublic(32) || nonce(12) || ChaCha20-Poly1305(plaintext))`,
/// with `key = HKDF-SHA256(X25519(ephemeral, device), "camstead-push-v1", hubId)`.
pub fn encrypt(device_public_key_b64: &str, hub_id: &str, plaintext: &[u8]) -> Result<String, PushError> {
    let rng = SystemRandom::new();
    let peer = URL_SAFE_NO_PAD
        .decode(device_public_key_b64.trim_end_matches('='))
        .map_err(|_| PushError::DeviceKey)?;
    let ephemeral = EphemeralPrivateKey::generate(&X25519, &rng).map_err(|_| PushError::Crypto("keygen"))?;
    let ephemeral_pub = ephemeral.compute_public_key().map_err(|_| PushError::Crypto("public key"))?;
    let key = agreement::agree_ephemeral(ephemeral, UnparsedPublicKey::new(&X25519, &peer), PushError::DeviceKey, |shared| {
        key(shared, hub_id).map_err(|_| PushError::Crypto("hkdf"))
    })?;
    let mut nonce = [0u8; 12];
    rng.fill(&mut nonce).map_err(|_| PushError::Crypto("rng"))?;
    let sealing = LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &key).map_err(|_| PushError::Crypto("key"))?);
    let mut buf = plaintext.to_vec();
    sealing
        .seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut buf)
        .map_err(|_| PushError::Crypto("seal"))?;
    let mut out = Vec::with_capacity(32 + 12 + buf.len());
    out.extend_from_slice(ephemeral_pub.as_ref());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&buf);
    Ok(URL_SAFE_NO_PAD.encode(out))
}

/// Opens a ciphertext as the phone does (tests, and tools that play the
/// phone): `device_seed` is the phone's X25519 private key.
pub fn decrypt(device_seed: &[u8], hub_id: &str, ciphertext_b64: &str) -> Result<Vec<u8>, PushError> {
    let device = PrivateKey::from_private_key(&X25519, device_seed).map_err(|_| PushError::DeviceKey)?;
    let raw = URL_SAFE_NO_PAD.decode(ciphertext_b64).map_err(|_| PushError::Ciphertext)?;
    if raw.len() < 32 + 12 + 16 {
        return Err(PushError::Ciphertext);
    }
    let (epk, rest) = raw.split_at(32);
    let (nonce, ct) = rest.split_at(12);
    let key = agreement::agree(&device, UnparsedPublicKey::new(&X25519, epk), PushError::Ciphertext, |shared| {
        key(shared, hub_id).map_err(|_| PushError::Crypto("hkdf"))
    })?;
    let opening = LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &key).map_err(|_| PushError::Crypto("key"))?);
    let mut buf = ct.to_vec();
    let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| PushError::Ciphertext)?;
    let plain = opening
        .open_in_place(nonce, Aad::empty(), &mut buf)
        .map_err(|_| PushError::Ciphertext)?;
    Ok(plain.to_vec())
}

/// The public key (base64url) for a phone's X25519 seed.
pub fn public_key(device_seed: &[u8]) -> Result<String, PushError> {
    let device = PrivateKey::from_private_key(&X25519, device_seed).map_err(|_| PushError::DeviceKey)?;
    let public = device.compute_public_key().map_err(|_| PushError::DeviceKey)?;
    Ok(URL_SAFE_NO_PAD.encode(public.as_ref()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_event_the_hub_saw_is_titled_by_its_label() {
        let mut ev: Event = serde_json::from_str(include_str!("../../../../contracts/fixtures/hub/event_ai.json")).unwrap();
        assert_eq!(event_title(&ev), "Dog");
        ev.ai = None;
        assert_eq!(event_title(&ev), "Pet");
    }

    #[test]
    fn events_read_as_sentences_whatever_the_camera_is_called() {
        let s = |kind, word| sentence("Backyard", kind, word);
        assert_eq!(s(Detection::Person, None), "Backyard saw someone");
        assert_eq!(s(Detection::Pet, None), "Backyard saw a pet");
        assert_eq!(s(Detection::Vehicle, None), "Backyard saw a car");
        assert_eq!(s(Detection::Motion, None), "Backyard saw movement");
        assert_eq!(s(Detection::Cry, None), "Backyard heard crying");
        assert_eq!(s(Detection::Sound, None), "Backyard heard a loud sound");
        assert_eq!(s(Detection::Visitor, None), "Someone rang Backyard");
        // The hub's AI word, with its article.
        assert_eq!(s(Detection::Pet, Some("Dog")), "Backyard saw a dog");
        assert_eq!(s(Detection::Motion, Some("elephant")), "Backyard saw an elephant");
        assert_eq!(s(Detection::Person, Some("person")), "Backyard saw someone");
        assert_eq!(s(Detection::Pet, Some(" ")), "Backyard saw a pet");
        let ev: Event = serde_json::from_str(include_str!("../../../../contracts/fixtures/hub/event_ai.json")).unwrap();
        assert_eq!(event_sentence("Front Door", &ev), "Front Door saw a dog");
    }
    use serde_json::Value;

    #[test]
    fn push_ciphertext_opens_with_the_device_key() {
        let seed = [7u8; 32];
        let pk = public_key(&seed).unwrap();
        let ct = encrypt(&pk, "hub-1", b"{\"v\":1}").unwrap();
        assert_eq!(decrypt(&seed, "hub-1", &ct).unwrap(), b"{\"v\":1}");
        assert!(decrypt(&seed, "hub-2", &ct).is_err(), "the hub id is part of the key");
        assert!(decrypt(&[8u8; 32], "hub-1", &ct).is_err(), "another phone can't read it");
        let ct2 = encrypt(&pk, "hub-1", b"{\"v\":1}").unwrap();
        assert_ne!(ct, ct2, "fresh ephemeral key and nonce each time");
        assert!(encrypt("!", "hub-1", b"x").is_err());
    }

    /// The vector Dart and Swift check too.
    #[test]
    fn push_fixture_decrypts() {
        let fixture: Value = serde_json::from_str(include_str!("../../../../contracts/fixtures/push/event.json")).unwrap();
        let seed = URL_SAFE_NO_PAD.decode(fixture["deviceSeed"].as_str().unwrap()).unwrap();
        assert_eq!(public_key(&seed).unwrap(), fixture["devicePublicKey"]);
        let plain = decrypt(&seed, fixture["hubId"].as_str().unwrap(), fixture["ciphertext"].as_str().unwrap()).unwrap();
        let plain: Value = serde_json::from_slice(&plain).unwrap();
        assert_eq!(plain, fixture["plaintext"]);
        // The plaintext builder makes exactly that.
        let event: Event = serde_json::from_value(fixture["plaintext"]["event"].clone()).unwrap();
        let built: Value = serde_json::from_str(&plaintext(fixture["hubId"].as_str().unwrap(), "Test camera", &event, None)).unwrap();
        assert_eq!(built, fixture["plaintext"]);
    }

    /// A rejoin notice (`push.md` → Notices): the vector Dart checks too.
    #[test]
    fn notice_fixture_decrypts() {
        let fixture: Value = serde_json::from_str(include_str!("../../../../contracts/fixtures/push/notice.json")).unwrap();
        let seed = URL_SAFE_NO_PAD.decode(fixture["deviceSeed"].as_str().unwrap()).unwrap();
        let hub = fixture["hubId"].as_str().unwrap();
        let plain = decrypt(&seed, hub, fixture["ciphertext"].as_str().unwrap()).unwrap();
        let plain: Value = serde_json::from_slice(&plain).unwrap();
        assert_eq!(plain, fixture["plaintext"]);
        let at = chrono::DateTime::parse_from_rfc3339(plain["at"].as_str().unwrap())
            .unwrap()
            .with_timezone(&chrono::Utc);
        let built: Value = serde_json::from_str(&notice(hub, REJOINED, "Pixel 9", &at)).unwrap();
        assert_eq!(built, fixture["plaintext"]);
    }

    /// An access request's notice (ADR 0107): the vector Dart checks too.
    #[test]
    fn pair_request_notice_fixture_decrypts() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../contracts/fixtures/push/notice_pair_request.json"
        );
        let fixture: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let seed = URL_SAFE_NO_PAD.decode(fixture["deviceSeed"].as_str().unwrap()).unwrap();
        let hub = fixture["hubId"].as_str().unwrap();
        let plain: Value = serde_json::from_slice(&decrypt(&seed, hub, fixture["ciphertext"].as_str().unwrap()).unwrap()).unwrap();
        assert_eq!(plain, fixture["plaintext"]);
        let at = chrono::DateTime::parse_from_rfc3339(plain["at"].as_str().unwrap())
            .unwrap()
            .with_timezone(&chrono::Utc);
        let built: Value = serde_json::from_str(&notice(hub, PAIR_REQUEST, "Pixel 9", &at)).unwrap();
        assert_eq!(built, fixture["plaintext"]);
        assert_eq!(
            (plain["notice"].as_str(), plain["title"].as_str()),
            (Some("pairRequest"), Some("Wants to join"))
        );
    }

    /// Doorbell rings (ADR 0023): the vector Dart and Swift check too.
    #[test]
    fn ring_fixture_decrypts() {
        let fixture: Value = serde_json::from_str(include_str!("../../../../contracts/fixtures/push/ring.json")).unwrap();
        let seed = URL_SAFE_NO_PAD.decode(fixture["deviceSeed"].as_str().unwrap()).unwrap();
        let hub = fixture["hubId"].as_str().unwrap();
        for (case, ring) in [(&fixture, Ring::Loud), (&fixture["quiet"], Ring::Quiet)] {
            let plain = decrypt(&seed, hub, case["ciphertext"].as_str().unwrap()).unwrap();
            let plain: Value = serde_json::from_slice(&plain).unwrap();
            assert_eq!(plain, case["plaintext"]);
            let event: Event = serde_json::from_value(case["plaintext"]["event"].clone()).unwrap();
            let built: Value = serde_json::from_str(&alert(hub, "Front Door", &event, None, Some(ring))).unwrap();
            assert_eq!(built, case["plaintext"], "{ring:?}");
        }
        // Without a ring, the same event is an ordinary alert.
        let event: Event = serde_json::from_value(fixture["plaintext"]["event"].clone()).unwrap();
        let plain: Value = serde_json::from_str(&alert(hub, "Front Door", &event, None, None)).unwrap();
        assert_eq!(
            (plain["title"].as_str(), plain.get("ring")),
            (Some("Someone rang Front Door"), None)
        );
    }
}
