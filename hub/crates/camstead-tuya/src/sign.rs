//! Tuya's request signature (the IoT Development Platform's "signature
//! algorithm", from Tuya's documentation; the same as tuya-connector-python,
//! MIT): every request carries the project's Access ID (`client_id`), a
//! millisecond timestamp (`t`), a `nonce`, `sign_method: HMAC-SHA256`, and
//! `sign`, an HMAC-SHA256 under the project's **Access Secret** of
//!
//! ```text
//! client_id [+ access_token] + t + nonce + stringToSign
//! stringToSign = METHOD "\n" SHA256(body) "\n" signed headers "\n" URL
//! ```
//!
//! in upper-case hex; the access token takes part in every call but the
//! token's own. `URL` is the path with the query's parameters sorted by
//! name. The secret itself is never sent: only signatures made with it,
//! which is why the hub must keep it (ADR 0067).

use aws_lc_rs::hmac;
use sha2::{Digest, Sha256};

/// The SHA-256 of an empty body, as `stringToSign` has it for a GET.
pub const EMPTY_BODY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// The headers that carry a signature, ready to send.
#[derive(Clone, PartialEq, Eq)]
pub struct Signed {
    pub t: String,
    pub nonce: String,
    pub sign: String,
}

impl std::fmt::Debug for Signed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Signed").field("t", &self.t).finish_non_exhaustive()
    }
}

/// The lower-case hex SHA-256 of a request's body (empty for none).
pub fn content_sha256(body: &[u8]) -> String {
    hex::encode(Sha256::digest(body))
}

/// The path and the query's `(name, value)` pairs sorted by name, joined
/// as `name=value` with `&` (no `?` without a query).
pub fn url_to_sign(path: &str, query: &[(String, String)]) -> String {
    if query.is_empty() {
        return path.to_string();
    }
    let mut q: Vec<&(String, String)> = query.iter().collect();
    q.sort_by(|a, b| a.0.cmp(&b.0));
    let joined: Vec<String> = q.iter().map(|(k, v)| format!("{k}={v}")).collect();
    format!("{path}?{}", joined.join("&"))
}

/// `stringToSign` for a request: its method, its body's hash, the signed
/// headers (`name:value` lines, as `Signature-Headers` names them; the hub
/// signs none) and its URL ([`url_to_sign`]).
pub fn string_to_sign(method: &str, body: &[u8], headers: &[(&str, &str)], url: &str) -> String {
    let mut s = String::with_capacity(128 + url.len());
    s.push_str(&method.to_ascii_uppercase());
    s.push('\n');
    s.push_str(&content_sha256(body));
    s.push('\n');
    for (k, v) in headers {
        s.push_str(k);
        s.push(':');
        s.push_str(v);
        s.push('\n');
    }
    s.push('\n');
    s.push_str(url);
    s
}

/// The signature: HMAC-SHA256 under `secret` of `client_id`, the access
/// token (business calls; none for the token's own), `t`, `nonce` and
/// `string_to_sign`, in upper-case hex.
pub fn sign(client_id: &str, access_token: Option<&str>, t_ms: u64, nonce: &str, string_to_sign: &str, secret: &str) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    let mut ctx = hmac::Context::with_key(&key);
    ctx.update(client_id.as_bytes());
    if let Some(token) = access_token {
        ctx.update(token.as_bytes());
    }
    ctx.update(t_ms.to_string().as_bytes());
    ctx.update(nonce.as_bytes());
    ctx.update(string_to_sign.as_bytes());
    hex::encode_upper(ctx.sign().as_ref())
}

/// Signs one request: `t_ms` from the hub's clock, a fresh nonce.
pub fn signed(client_id: &str, access_token: Option<&str>, secret: &str, t_ms: u64, method: &str, body: &[u8], url: &str) -> Signed {
    let nonce = uuid::Uuid::new_v4().simple().to_string();
    let sts = string_to_sign(method, body, &[], url);
    Signed {
        sign: sign(client_id, access_token, t_ms, &nonce, &sts, secret),
        t: t_ms.to_string(),
        nonce,
    }
}

/// Whether `sign` is what `secret` gives for these (the fake cloud's check;
/// compared in constant time).
pub fn verify(client_id: &str, access_token: Option<&str>, t: &str, nonce: &str, string_to_sign: &str, secret: &str, given: &str) -> bool {
    let Ok(t_ms) = t.parse::<u64>() else { return false };
    let want = sign(client_id, access_token, t_ms, nonce, string_to_sign, secret);
    want.len() == given.len() && aws_lc_rs::constant_time::verify_slices_are_equal(want.as_bytes(), given.as_bytes()).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Tuya's own example (its documentation's "Signature algorithm" page):
    // made-up keys, published for checking an implementation.
    const CLIENT_ID: &str = "1KAD46OrT9HafiKdsXeg";
    const SECRET: &str = "4OHBOnWOqaEC1mWXOpVL3yV50s0qGSRC";
    const T: u64 = 1_588_925_778_000;
    const NONCE: &str = "5138cc3a9033d69856923fd07b491173";
    const HEADERS: [(&str, &str); 2] = [("area_id", "29a33e8796834b1efa6"), ("call_id", "8afdb70ab2ed11eb85290242ac130003")];

    #[test]
    fn tuyas_token_example() {
        let sts = string_to_sign("GET", b"", &HEADERS, "/v1.0/token?grant_type=1");
        assert_eq!(
            sts,
            "GET\ne3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\narea_id:29a33e8796834b1efa6\ncall_id:8afdb70ab2ed11eb85290242ac130003\n\n/v1.0/token?grant_type=1"
        );
        assert_eq!(
            sign(CLIENT_ID, None, T, NONCE, &sts, SECRET),
            "9E48A3E93B302EEECC803C7241985D0A34EB944F40FB573C7B5C2A82158AF13E"
        );
    }

    #[test]
    fn tuyas_business_example() {
        let url = url_to_sign(
            "/v2.0/apps/schema/users",
            &[("page_size".into(), "50".into()), ("page_no".into(), "1".into())],
        );
        assert_eq!(url, "/v2.0/apps/schema/users?page_no=1&page_size=50");
        let sts = string_to_sign("GET", b"", &HEADERS, &url);
        assert_eq!(
            sign(CLIENT_ID, Some("3f4eda2bdec17232f67c0b188af3eec1"), T, NONCE, &sts, SECRET),
            "AE4481C692AA80B25F3A7E12C3A5FD9BBF6251539DD78E565A1A72A508A88784"
        );
    }

    #[test]
    fn a_body_is_hashed_and_a_signature_checks_out() {
        assert_eq!(content_sha256(b""), EMPTY_BODY_SHA256);
        assert_eq!(url_to_sign("/v1.0/x", &[]), "/v1.0/x");
        let s = signed(
            CLIENT_ID,
            Some("tok"),
            SECRET,
            T,
            "post",
            br#"{"type":"rtsp"}"#,
            "/v1.0/devices/d/stream/actions/allocate",
        );
        assert_eq!(s.nonce.len(), 32);
        let sts = string_to_sign("POST", br#"{"type":"rtsp"}"#, &[], "/v1.0/devices/d/stream/actions/allocate");
        assert!(verify(CLIENT_ID, Some("tok"), &s.t, &s.nonce, &sts, SECRET, &s.sign));
        assert!(!verify(CLIENT_ID, Some("tok"), &s.t, &s.nonce, &sts, "another-secret", &s.sign));
        assert!(
            !verify(CLIENT_ID, None, &s.t, &s.nonce, &sts, SECRET, &s.sign),
            "the token is part of it"
        );
        assert!(!format!("{s:?}").contains(&s.sign));
    }
}
