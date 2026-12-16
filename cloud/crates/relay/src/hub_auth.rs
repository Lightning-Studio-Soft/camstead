//! Hub-signed requests (`contracts/push.md`, `contracts/relay.md`): the
//! check every hub → cloud HTTP call shares.
//!
//! - `X-Camstead-Hub`: a hub id (UUID) with a key registered through the
//!   rendezvous ([`HubKeys`]).
//! - `X-Camstead-Timestamp`: unix seconds within ±`window_secs` of the
//!   server clock.
//! - `X-Camstead-Signature`: base64url Ed25519 over
//!   `camstead-push:<timestamp>:<hex SHA-256 of the raw body>`
//!   ([`push_signing_input`]), so a captured request dies with its window.
//!
//! Every failure is `401 bad_signature`; the message says which check
//! failed, never anything secret.

use camstead_domain::push::{HUB_HEADER, SIGNATURE_HEADER, TIMESTAMP_HEADER, push_signing_input};
use camstead_platform::ed25519;
use camstead_platform::error::{ApiError, ErrorCode};
use camstead_rendezvous::HubKeys;
use http::HeaderMap;

/// The allowed clock difference unless a route says otherwise.
pub const DEFAULT_WINDOW_SECS: i64 = 300;

pub fn bad_signature(message: &str) -> ApiError {
    ApiError::with_message(ErrorCode::BadSignature, message)
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

/// Checks a hub's signed request and returns its hub id.
pub async fn verify(
    hub_keys: &dyn HubKeys,
    headers: &HeaderMap,
    body: &[u8],
    now_secs: i64,
    window_secs: i64,
) -> Result<String, ApiError> {
    verify_with(hub_keys, headers, now_secs, window_secs, |ts| {
        push_signing_input(ts, body)
    })
    .await
}

/// [`verify`] for a route that signs something else than a push
/// (`signed` builds it from the timestamp as sent).
pub async fn verify_with(
    hub_keys: &dyn HubKeys,
    headers: &HeaderMap,
    now_secs: i64,
    window_secs: i64,
    signed: impl FnOnce(&str) -> String,
) -> Result<String, ApiError> {
    let hub_id = header(headers, HUB_HEADER)
        .map(str::trim)
        .filter(|h| uuid::Uuid::parse_str(h).is_ok())
        .ok_or_else(|| bad_signature("Missing or invalid X-Camstead-Hub"))?
        .to_string();
    // Signed as sent (trimmed), so the hub and the cloud hash the same text.
    let ts_raw = header(headers, TIMESTAMP_HEADER)
        .map(str::trim)
        .unwrap_or_default();
    let ts: i64 = ts_raw
        .parse()
        .map_err(|_| bad_signature("Missing X-Camstead-Timestamp"))?;
    if (now_secs - ts).abs() > window_secs {
        return Err(bad_signature("Clock out of sync"));
    }
    let signature = header(headers, SIGNATURE_HEADER)
        .ok_or_else(|| bad_signature("Missing X-Camstead-Signature"))?;
    let key = hub_keys
        .get(&hub_id)
        .await?
        .ok_or_else(|| bad_signature("Unknown hub"))?;
    if !ed25519::verify(&key, signed(ts_raw).as_bytes(), signature) {
        tracing::info!(hub = %hub_id, "hub request: bad signature");
        return Err(bad_signature("Signature check failed"));
    }
    Ok(hub_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use camstead_platform::ed25519::Keypair;
    use camstead_rendezvous::MemoryHubKeys;

    const NOW: i64 = 1_791_590_400;

    struct Setup {
        keys: MemoryHubKeys,
        hub_id: String,
        key: Keypair,
    }

    async fn setup() -> Setup {
        let keys = MemoryHubKeys::default();
        let hub_id = uuid::Uuid::now_v7().to_string();
        let key = Keypair::generate();
        keys.register_or_check(&hub_id, &key.public_key_b64(), NOW)
            .await
            .unwrap();
        Setup { keys, hub_id, key }
    }

    fn headers(hub: &str, ts: &str, sig: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(HUB_HEADER, hub.parse().unwrap());
        h.insert(TIMESTAMP_HEADER, ts.parse().unwrap());
        h.insert(SIGNATURE_HEADER, sig.parse().unwrap());
        h
    }

    fn signed(key: &Keypair, hub: &str, ts: i64, body: &[u8]) -> HeaderMap {
        let ts = ts.to_string();
        let sig = key.sign_b64(push_signing_input(&ts, body).as_bytes());
        headers(hub, &ts, &sig)
    }

    async fn check(s: &Setup, h: &HeaderMap, body: &[u8]) -> Result<String, String> {
        verify(&s.keys, h, body, NOW, DEFAULT_WINDOW_SECS)
            .await
            .map_err(|e| {
                assert_eq!(e.code, ErrorCode::BadSignature);
                e.message
            })
    }

    #[tokio::test]
    async fn a_good_signature_names_the_hub() {
        let s = setup().await;
        let body = br#"{"deviceId":"d1"}"#;
        assert_eq!(
            check(&s, &signed(&s.key, &s.hub_id, NOW - 299, body), body).await,
            Ok(s.hub_id.clone())
        );
        // Whitespace around the timestamp is trimmed before hashing.
        let ts = NOW.to_string();
        let sig = s.key.sign_b64(push_signing_input(&ts, body).as_bytes());
        let h = headers(&s.hub_id, &format!(" {ts} "), &sig);
        assert!(check(&s, &h, body).await.is_ok());
    }

    #[tokio::test]
    async fn unknown_hubs_are_refused() {
        let s = setup().await;
        let stranger = uuid::Uuid::now_v7().to_string();
        let body = b"{}";
        assert_eq!(
            check(&s, &signed(&s.key, &stranger, NOW, body), body).await,
            Err("Unknown hub".into())
        );
        let h = signed(&s.key, "not-a-uuid", NOW, body);
        assert!(check(&s, &h, body).await.is_err());
    }

    #[tokio::test]
    async fn stale_timestamps_are_refused() {
        let s = setup().await;
        let body = b"{}";
        for ts in [NOW - 301, NOW + 301] {
            assert_eq!(
                check(&s, &signed(&s.key, &s.hub_id, ts, body), body).await,
                Err("Clock out of sync".into())
            );
        }
        let h = headers(&s.hub_id, "soon", "x");
        assert!(check(&s, &h, body).await.is_err());
    }

    #[tokio::test]
    async fn bad_signatures_are_refused() {
        let s = setup().await;
        let body = b"{}";
        // Someone else's key.
        let h = signed(&Keypair::generate(), &s.hub_id, NOW, body);
        assert_eq!(
            check(&s, &h, body).await,
            Err("Signature check failed".into())
        );
        // Another body.
        let h = signed(&s.key, &s.hub_id, NOW, b"{\"other\":1}");
        assert!(check(&s, &h, body).await.is_err());
        // The timestamp moved after signing.
        let sig = s
            .key
            .sign_b64(push_signing_input(&NOW.to_string(), body).as_bytes());
        let h = headers(&s.hub_id, &(NOW + 1).to_string(), &sig);
        assert!(check(&s, &h, body).await.is_err());
        // No signature at all.
        let mut h = signed(&s.key, &s.hub_id, NOW, body);
        h.remove(SIGNATURE_HEADER);
        assert!(check(&s, &h, body).await.is_err());
    }
}
