//! HTTP Digest (RFC 7616) as Dahua's CGI asks for it, and Basic for the
//! 2014–2015 firmware that answers `Basic realm="Device_CGI"` (rroller/dahua
//! #583). Only used when the camera asks: Basic is never offered unprompted.
//!
//! MD5 and SHA-256, each with its `-sess` variant, `qop=auth` or none. The
//! `algorithm` field is sent back only when the challenge named one (some
//! cameras refuse an unadvertised `algorithm=MD5`, hub/AGENTS.md Traps).

use md5::Md5;
use sha2::{Digest, Sha256};

/// What a `401` asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scheme {
    Digest(Challenge),
    Basic,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Challenge {
    pub realm: String,
    pub nonce: String,
    pub opaque: Option<String>,
    /// As sent (`"auth"`, `"auth,auth-int"`), when sent.
    pub qop: Option<String>,
    /// As sent, when sent (`MD5`, `SHA-256`, `MD5-sess`).
    pub algorithm: Option<String>,
    /// `stale=true`: the nonce expired, the login was fine.
    pub stale: bool,
}

/// The fields of a challenge, splitting on the commas between them, not the
/// ones inside quotes (`qop="auth,auth-int"`, `realm="Login to device, ch 1"`).
fn fields(rest: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut chars = rest.chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| *c == ',' || c.is_whitespace()) {
            chars.next();
        }
        let key: String = chars
            .by_ref()
            .take_while(|c| *c != '=')
            .collect::<String>()
            .trim()
            .to_ascii_lowercase();
        if key.is_empty() {
            break;
        }
        let mut value = String::new();
        if chars.peek() == Some(&'"') {
            chars.next();
            let mut escaped = false;
            for c in chars.by_ref() {
                match (escaped, c) {
                    (true, c) => {
                        value.push(c);
                        escaped = false;
                    }
                    (false, '\\') => escaped = true,
                    (false, '"') => break,
                    (false, c) => value.push(c),
                }
            }
        } else {
            value = chars.by_ref().take_while(|c| *c != ',').collect::<String>().trim().to_string();
        }
        out.push((key, value));
    }
    out
}

/// One `WWW-Authenticate` value.
pub fn parse(header: &str) -> Option<Scheme> {
    let header = header.trim();
    let (scheme, rest) = header.split_once(char::is_whitespace).unwrap_or((header, ""));
    if scheme.eq_ignore_ascii_case("basic") {
        return Some(Scheme::Basic);
    }
    if !scheme.eq_ignore_ascii_case("digest") {
        return None;
    }
    let mut c = Challenge::default();
    for (k, v) in fields(rest) {
        match k.as_str() {
            "realm" => c.realm = v,
            "nonce" => c.nonce = v,
            "opaque" => c.opaque = Some(v),
            "qop" => c.qop = Some(v),
            "algorithm" => c.algorithm = Some(v),
            "stale" => c.stale = v.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }
    (!c.nonce.is_empty()).then_some(Scheme::Digest(c))
}

/// The scheme to answer among a `401`'s `WWW-Authenticate` values: a Digest
/// this module can sign first, Basic only when the camera asks for nothing
/// else.
pub fn choose<'a>(values: impl IntoIterator<Item = &'a str>) -> Option<Scheme> {
    let parsed: Vec<Scheme> = values.into_iter().filter_map(parse).collect();
    parsed
        .iter()
        .find(|s| matches!(s, Scheme::Digest(c) if signable(c)))
        .or_else(|| parsed.iter().find(|s| matches!(s, Scheme::Basic)))
        .or_else(|| parsed.first())
        .cloned()
}

/// The realm a Dahua answers with: `Login to <serial>` on current firmware,
/// `Device_<MAC>` in the HTTP API's own example, `Device_CGI` on 2014–2015
/// Basic firmware. What [`crate::DahuaFactory::probe`] recognises.
pub fn dahua_realm(header: &str) -> bool {
    let header = header.trim();
    let (_, rest) = header.split_once(char::is_whitespace).unwrap_or((header, ""));
    fields(rest)
        .into_iter()
        .any(|(k, v)| k == "realm" && (v.starts_with("Login to ") || v.starts_with("Device_")))
}

enum Hash {
    Md5,
    Sha256,
}

impl Hash {
    fn hex(&self, s: &str) -> String {
        match self {
            Hash::Md5 => hex::encode(Md5::digest(s.as_bytes())),
            Hash::Sha256 => hex::encode(Sha256::digest(s.as_bytes())),
        }
    }
}

/// `(hash, session variant)` for a challenge's algorithm; `None` for one
/// this module can't sign.
fn algorithm(c: &Challenge) -> Option<(Hash, bool)> {
    let a = c.algorithm.as_deref().unwrap_or("MD5").to_ascii_uppercase();
    let (base, sess) = match a.strip_suffix("-SESS") {
        Some(b) => (b.to_string(), true),
        None => (a, false),
    };
    let hash = match base.as_str() {
        "MD5" => Hash::Md5,
        "SHA-256" => Hash::Sha256,
        _ => return None,
    };
    Some((hash, sess))
}

fn qop_auth(c: &Challenge) -> Option<bool> {
    match c.qop.as_deref() {
        None => Some(false),
        Some(q) if q.split(',').any(|q| q.trim().eq_ignore_ascii_case("auth")) => Some(true),
        // auth-int alone: the body would be signed too.
        Some(_) => None,
    }
}

/// Whether [`authorization`] can answer `c`.
pub fn signable(c: &Challenge) -> bool {
    algorithm(c).is_some() && qop_auth(c).is_some()
}

fn quoted(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// The `Authorization` value for `method uri` (`uri`: the path and query as
/// sent on the wire), the `nc`-th use of this nonce. `None` when the
/// challenge can't be signed.
pub fn authorization(c: &Challenge, method: &str, uri: &str, user: &str, password: &str, nc: u32, cnonce: &str) -> Option<String> {
    let (hash, sess) = algorithm(c)?;
    let auth = qop_auth(c)?;
    let mut ha1 = hash.hex(&format!("{user}:{}:{password}", c.realm));
    if sess {
        ha1 = hash.hex(&format!("{ha1}:{}:{cnonce}", c.nonce));
    }
    let ha2 = hash.hex(&format!("{method}:{uri}"));
    let nc = format!("{nc:08x}");
    let response = if auth {
        hash.hex(&format!("{ha1}:{}:{nc}:{cnonce}:auth:{ha2}", c.nonce))
    } else {
        hash.hex(&format!("{ha1}:{}:{ha2}", c.nonce))
    };
    let mut out = format!(
        "Digest username=\"{}\", realm=\"{}\", nonce=\"{}\", uri=\"{}\", response=\"{response}\"",
        quoted(user),
        quoted(&c.realm),
        quoted(&c.nonce),
        quoted(uri)
    );
    if let Some(a) = &c.algorithm {
        out.push_str(&format!(", algorithm={a}"));
    }
    if let Some(o) = &c.opaque {
        out.push_str(&format!(", opaque=\"{}\"", quoted(o)));
    }
    if auth {
        out.push_str(&format!(", qop=auth, nc={nc}, cnonce=\"{cnonce}\""));
    }
    Some(out)
}

/// RFC 7617.
pub fn basic(user: &str, password: &str) -> String {
    use base64::Engine;
    format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{user}:{password}"))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn digest(header: &str) -> Challenge {
        match parse(header) {
            Some(Scheme::Digest(c)) => c,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn answers_the_dahua_http_apis_own_example() {
        // Dahua HTTP API V3.26 §3.4: admin / abcd1234.
        let c = digest(
            r#"Digest realm="Device_00408CA5EA04", nonce="000562fd20ef95ad", qop="auth", opaque="5ccc069c403ebaf9f0171e9517f40e41""#,
        );
        let a = authorization(
            &c,
            "GET",
            "/cgi-bin/magicBox.cgi?action=getLanguageCaps",
            "admin",
            "abcd1234",
            1,
            "0a4f113b",
        )
        .unwrap();
        assert!(a.contains(r#"response="dfd0f24bed4c336d20c8f0729dd5dbc8""#), "{a}");
        assert!(a.contains("nc=00000001"));
        assert!(!a.contains("algorithm"), "not named by the challenge: {a}");
    }

    #[test]
    fn answers_rfc_7616s_examples_in_md5_and_sha_256() {
        let base = r#"Digest realm="http-auth@example.org", qop="auth, auth-int", nonce="7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v", opaque="FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS""#;
        let cnonce = "f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ";
        for (alg, want) in [
            ("MD5", "8ca523f5e9506fed4657c9700eebdbec"),
            ("SHA-256", "753927fa0e85d155564e2e272a28d1802ca10daf4496794697cf8db5856cb6c1"),
        ] {
            let c = digest(&format!("{base}, algorithm={alg}"));
            let a = authorization(&c, "GET", "/dir/index.html", "Mufasa", "Circle of Life", 1, cnonce).unwrap();
            assert!(a.contains(&format!(r#"response="{want}""#)), "{alg}: {a}");
            assert!(a.contains(&format!("algorithm={alg}")));
        }
    }

    #[test]
    fn sess_and_no_qop_variants_sign_too() {
        let c = digest(r#"Digest realm="Login to FAKE", nonce="abc""#);
        let a = authorization(&c, "GET", "/x", "admin", "pw", 1, "c").unwrap();
        assert!(a.contains(r#"response="334c58993316047301a40f4c1a03cfaf""#), "{a}");
        assert!(!a.contains("qop"));
        let s = digest(r#"Digest realm="Login to FAKE", nonce="n1", qop="auth", algorithm=MD5-sess"#);
        let a = authorization(&s, "GET", "/x", "admin", "pw", 2, "c1").unwrap();
        assert!(a.contains(r#"response="3b57ec5187ffcd1ad6311a6c31d01497""#), "{a}");
    }

    #[test]
    fn quoted_commas_stay_in_their_field() {
        let c = digest(r#"Digest realm="Login to device, channel 1", qop="auth,auth-int", nonce="a", stale=TRUE"#);
        assert_eq!(c.realm, "Login to device, channel 1");
        assert_eq!(c.qop.as_deref(), Some("auth,auth-int"));
        assert!(c.stale);
        assert!(dahua_realm(r#"Digest realm="Login to 4KS2", nonce="a""#));
        assert!(dahua_realm(r#"Basic realm="Device_CGI""#));
        assert!(!dahua_realm(r#"Digest realm="IP Camera(C1234)", nonce="a""#));
    }

    #[test]
    fn what_cant_be_signed_is_left_for_another_scheme() {
        let int_only = digest(r#"Digest realm="r", nonce="n", qop="auth-int""#);
        assert!(!signable(&int_only));
        let sha512 = digest(r#"Digest realm="r", nonce="n", algorithm=SHA-512-256"#);
        assert!(authorization(&sha512, "GET", "/", "u", "p", 1, "c").is_none());
        let chosen = choose([
            r#"Digest realm="r", nonce="n", algorithm=SHA-512-256"#,
            r#"Digest realm="r", nonce="m""#,
        ]);
        assert!(matches!(chosen, Some(Scheme::Digest(c)) if c.nonce == "m"));
        assert_eq!(choose([r#"Basic realm="Device_CGI""#]), Some(Scheme::Basic));
        assert_eq!(parse("Negotiate abc"), None);
    }

    #[test]
    fn basic_is_rfc_7617() {
        assert_eq!(basic("Aladdin", "open sesame"), "Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ==");
        assert_eq!(basic("a", "b"), "Basic YTpi");
        assert_eq!(basic("ab", "c"), "Basic YWI6Yw==");
    }
}
