//! Web Push (RFC 8030) with message encryption (RFC 8291, `aes128gcm`), for
//! UnifiedPush: the hub sends alerts straight to the phone's distributor
//! (ntfy or another, often self-hosted), with no relay and no Camstead
//! server in the way. Only the phone can read them.

use std::net::IpAddr;

use aws_lc_rs::aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::agreement::{self, ECDH_P256, PrivateKey, UnparsedPublicKey};
use aws_lc_rs::hkdf::{HKDF_SHA256, KeyType, Salt};
use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

/// One record holds the whole message (RFC 8188 record size).
const RECORD_SIZE: u32 = 4096;

struct Len(usize);
impl KeyType for Len {
    fn len(&self) -> usize {
        self.0
    }
}

fn hkdf(salt: &[u8], ikm: &[u8], info: &[u8], len: usize) -> anyhow::Result<Vec<u8>> {
    let mut out = vec![0u8; len];
    Salt::new(HKDF_SHA256, salt)
        .extract(ikm)
        .expand(&[info], Len(len))
        .and_then(|okm| okm.fill(&mut out))
        .map_err(|_| anyhow::anyhow!("hkdf"))?;
    Ok(out)
}

fn b64(s: &str) -> anyhow::Result<Vec<u8>> {
    Ok(URL_SAFE_NO_PAD.decode(s.trim().trim_end_matches('='))?)
}

/// Checks a phone's keys: a 65-byte uncompressed P-256 point and a 16-byte
/// secret.
pub fn valid_keys(p256dh: &str, auth: &str) -> bool {
    matches!((b64(p256dh), b64(auth)), (Ok(p), Ok(a)) if p.len() == 65 && p[0] == 4 && a.len() == 16)
}

/// The encrypted body for `content`, to the phone's `p256dh`/`auth`
/// (base64url), with a fresh key and salt.
pub fn encrypt(p256dh: &str, auth: &str, content: &[u8]) -> anyhow::Result<Vec<u8>> {
    let as_private = PrivateKey::generate(&ECDH_P256).map_err(|_| anyhow::anyhow!("keygen"))?;
    let mut salt = [0u8; 16];
    SystemRandom::new().fill(&mut salt).map_err(|_| anyhow::anyhow!("rng"))?;
    encrypt_with(&as_private, salt, &b64(p256dh)?, &b64(auth)?, content)
}

fn encrypt_with(as_private: &PrivateKey, salt: [u8; 16], ua_public: &[u8], auth: &[u8], content: &[u8]) -> anyhow::Result<Vec<u8>> {
    if ua_public.len() != 65 || auth.len() != 16 {
        anyhow::bail!("bad Web Push keys");
    }
    let as_public = as_private.compute_public_key().map_err(|_| anyhow::anyhow!("public key"))?;
    let as_public = as_public.as_ref();
    let ecdh = agreement::agree(
        as_private,
        UnparsedPublicKey::new(&ECDH_P256, ua_public),
        anyhow::anyhow!("bad phone key"),
        |secret| Ok(secret.to_vec()),
    )?;
    let mut key_info = b"WebPush: info\0".to_vec();
    key_info.extend_from_slice(ua_public);
    key_info.extend_from_slice(as_public);
    let ikm = hkdf(auth, &ecdh, &key_info, 32)?;
    let cek = hkdf(&salt, &ikm, b"Content-Encoding: aes128gcm\0", 16)?;
    let nonce = hkdf(&salt, &ikm, b"Content-Encoding: nonce\0", 12)?;

    // One record: the content and the last-record delimiter, then the tag.
    let mut record = content.to_vec();
    record.push(0x02);
    if record.len() + 16 > RECORD_SIZE as usize {
        anyhow::bail!("push message too large");
    }
    let key = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &cek).map_err(|_| anyhow::anyhow!("cek"))?);
    let nonce = Nonce::try_assume_unique_for_key(&nonce).map_err(|_| anyhow::anyhow!("nonce"))?;
    key.seal_in_place_append_tag(nonce, Aad::empty(), &mut record)
        .map_err(|_| anyhow::anyhow!("seal"))?;

    let mut body = Vec::with_capacity(16 + 4 + 1 + as_public.len() + record.len());
    body.extend_from_slice(&salt);
    body.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    body.push(as_public.len() as u8);
    body.extend_from_slice(as_public);
    body.extend_from_slice(&record);
    Ok(body)
}

/// The phone's side, for tests and tools: opens a body made by [`encrypt`]
/// with the phone's P-256 private key and authentication secret.
pub fn decrypt(ua_private: &PrivateKey, auth: &[u8], body: &[u8]) -> anyhow::Result<Vec<u8>> {
    anyhow::ensure!(body.len() > 21 + 65 + 16, "too short");
    let salt = &body[..16];
    let idlen = body[20] as usize;
    let as_public = &body[21..21 + idlen];
    let ua_public = ua_private.compute_public_key().map_err(|_| anyhow::anyhow!("public key"))?;
    let ecdh = agreement::agree(
        ua_private,
        UnparsedPublicKey::new(&ECDH_P256, as_public),
        anyhow::anyhow!("bad server key"),
        |secret| Ok(secret.to_vec()),
    )?;
    let mut key_info = b"WebPush: info\0".to_vec();
    key_info.extend_from_slice(ua_public.as_ref());
    key_info.extend_from_slice(as_public);
    let ikm = hkdf(auth, &ecdh, &key_info, 32)?;
    let cek = hkdf(salt, &ikm, b"Content-Encoding: aes128gcm\0", 16)?;
    let nonce = hkdf(salt, &ikm, b"Content-Encoding: nonce\0", 12)?;
    let key = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &cek).map_err(|_| anyhow::anyhow!("cek"))?);
    let mut record = body[21 + idlen..].to_vec();
    let plain = key
        .open_in_place(
            Nonce::try_assume_unique_for_key(&nonce).map_err(|_| anyhow::anyhow!("nonce"))?,
            Aad::empty(),
            &mut record,
        )
        .map_err(|_| anyhow::anyhow!("open"))?;
    let end = plain.iter().rposition(|b| *b != 0).ok_or_else(|| anyhow::anyhow!("no delimiter"))?;
    anyhow::ensure!(plain[end] == 0x02, "not the last record");
    Ok(plain[..end].to_vec())
}

/// Where a phone may ask the hub to send its alerts: a public `https`
/// endpoint, or `http` to a private LAN/VPN address (a distributor's server
/// on the home network or the owner's VPN). Loopback, link-local, metadata
/// and unspecified addresses are refused (`loopback_lan` is true only in the
/// test harness where loopback stands in for the LAN).
pub fn endpoint_allowed(url: &str) -> bool {
    endpoint_allowed_on(url, false)
}

pub fn endpoint_allowed_on(url: &str, loopback_lan: bool) -> bool {
    let Ok(u) = url::Url::parse(url) else { return false };
    if !u.username().is_empty() || u.password().is_some() || u.fragment().is_some() {
        return false;
    }
    match (u.scheme(), u.host()) {
        ("https", Some(url::Host::Domain(d))) => {
            let d = d.trim_end_matches('.').to_ascii_lowercase();
            !d.is_empty() && d != "localhost" && !d.ends_with(".localhost") && d != "metadata.google.internal"
        }
        ("https", Some(url::Host::Ipv4(ip))) => !forbidden_ip(IpAddr::V4(ip), loopback_lan),
        ("https", Some(url::Host::Ipv6(ip))) => !forbidden_ip(IpAddr::V6(ip), loopback_lan),
        ("http", Some(url::Host::Ipv4(ip))) => private(IpAddr::V4(ip), loopback_lan),
        ("http", Some(url::Host::Ipv6(ip))) => private(IpAddr::V6(ip), loopback_lan),
        _ => false,
    }
}

fn forbidden_ip(ip: IpAddr, loopback_lan: bool) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_unspecified() || v4.is_link_local() || v4.is_broadcast() || v4.is_multicast() || (!loopback_lan && v4.is_loopback())
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return forbidden_ip(IpAddr::V4(v4), loopback_lan);
            }
            v6.is_unspecified() || v6.is_unicast_link_local() || v6.is_multicast() || (!loopback_lan && v6.is_loopback())
        }
    }
}

fn private(ip: IpAddr, loopback_lan: bool) -> bool {
    if forbidden_ip(ip, loopback_lan) {
        return false;
    }
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_private() || (loopback_lan && v4.is_loopback()) || (a == 100 && (64..128).contains(&b))
        }
        IpAddr::V6(v6) => (loopback_lan && v6.is_loopback()) || (v6.segments()[0] & 0xfe00) == 0xfc00,
    }
}

/// Outcome of one delivery.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    Sent,
    /// The endpoint is gone (404/410): drop the registration.
    Gone,
    Failed,
}

/// POSTs one encrypted message (RFC 8030): high urgency, kept 10 minutes.
pub async fn send(http: &reqwest::Client, endpoint: &str, body: Vec<u8>) -> Delivery {
    let resp = http
        .post(endpoint)
        .header("content-type", "application/octet-stream")
        .header("content-encoding", "aes128gcm")
        .header("ttl", "600")
        .header("urgency", "high")
        .body(body)
        .send()
        .await;
    match resp {
        Ok(r) if r.status().is_success() => Delivery::Sent,
        Ok(r) if r.status() == 404 || r.status() == 410 => Delivery::Gone,
        Ok(r) => {
            tracing::warn!(status = %r.status(), "web push refused");
            Delivery::Failed
        }
        // reqwest errors can carry the URL (a capability): never log them.
        Err(_) => Delivery::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Vec<u8> {
        b64(&s.replace([' ', '\n'], "")).unwrap()
    }

    /// RFC 8291, section 5 and appendix A.
    #[test]
    fn matches_the_rfc_example() {
        let as_private = PrivateKey::from_private_key(&ECDH_P256, &d("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw")).unwrap();
        let salt: [u8; 16] = d("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap();
        let ua_public = d("BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4");
        let auth = d("BTBZMqHH6r4Tts7J_aSIgg");
        let body = encrypt_with(&as_private, salt, &ua_public, &auth, b"When I grow up, I want to be a watermelon").unwrap();
        // Section 5, the whole body: 86-byte header, 41 + 1 + 16 bytes of
        // record (the RFC's "Content-Length: 145" is one too many).
        let expected = d("DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27ml
             mlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPT
             pK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN");
        assert_eq!(expected.len(), 144);
        assert_eq!(URL_SAFE_NO_PAD.encode(&body), URL_SAFE_NO_PAD.encode(&expected));
        let ua_private = PrivateKey::from_private_key(&ECDH_P256, &d("q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94")).unwrap();
        assert_eq!(
            decrypt(&ua_private, &auth, &body).unwrap(),
            b"When I grow up, I want to be a watermelon"
        );
        let ua_private = PrivateKey::from_private_key(&ECDH_P256, &d("q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94")).unwrap();
        assert_eq!(
            decrypt(&ua_private, &auth, &body).unwrap(),
            b"When I grow up, I want to be a watermelon"
        );
    }

    #[test]
    fn fresh_keys_each_time_and_size_limits() {
        let ua = "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
        let auth = "BTBZMqHH6r4Tts7J_aSIgg";
        assert!(valid_keys(ua, auth));
        assert!(!valid_keys(auth, ua));
        let a = encrypt(ua, auth, b"hello").unwrap();
        let b = encrypt(ua, auth, b"hello").unwrap();
        assert_ne!(a, b);
        assert_eq!(a.len(), 86 + 5 + 1 + 16);
        assert!(encrypt(ua, auth, &[0u8; 4080]).is_err());
        assert!(encrypt(ua, "AAAA", b"x").is_err());
    }

    #[test]
    fn endpoints_are_https_or_private_http() {
        for ok in [
            "https://ntfy.sh/upAbC?up=1",
            "https://push.example.net:8443/x",
            "http://192.168.1.76:2586/upX?up=1",
            "http://100.101.102.103/up",
            "http://10.0.0.2/up",
            "http://[fd7a::1]:80/up",
        ] {
            assert!(endpoint_allowed(ok), "{ok}");
        }
        for bad in [
            "http://ntfy.sh/up",
            "http://8.8.8.8/up",
            "http://127.0.0.1:8181/dev/hub",
            "http://[::1]:8181/up",
            "https://127.0.0.1/up",
            "https://localhost/up",
            "https://sub.localhost/up",
            "http://169.254.169.254/latest/meta-data/",
            "https://169.254.169.254/latest/meta-data/",
            "https://[fe80::1]/up",
            "https://0.0.0.0/up",
            "ftp://10.0.0.2/up",
            "https://user:pw@ntfy.sh/up",
            "https://ntfy.sh/up#frag",
            "not a url",
            "file:///etc/passwd",
        ] {
            assert!(!endpoint_allowed(bad), "{bad}");
        }
        assert!(endpoint_allowed_on("http://127.0.0.1:2586/up", true));
        assert!(!endpoint_allowed_on("http://169.254.169.254/up", true));
    }
}
