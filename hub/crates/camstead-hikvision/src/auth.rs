//! Logging in to ISAPI: HTTP Digest (RFC 7616: MD5 or SHA-256, `qop=auth`)
//! answering the device's challenge, or Basic where that's all it offers.
//! Nothing is sent before the device asks: go2rtc notes Hikvision won't
//! answer a Basic header it didn't ask for on `/ISAPI/` paths.
//!
//! A refused login is read from the device's own reply (`userCheck`:
//! `lockStatus`, `unlockTime`, `retryLoginTime`): five wrong passwords
//! lock the client's address out for 30 minutes ("Illegal Login Lock"),
//! RTSP and ONVIF included, so the client never tries a refused login
//! again (`client.rs`).

use base64::Engine;
use md5::Md5;
use sha2::{Digest, Sha256};

use crate::xml;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Algorithm {
    Md5,
    Md5Sess,
    Sha256,
    Sha256Sess,
}

impl Algorithm {
    fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_uppercase().as_str() {
            "MD5" => Some(Self::Md5),
            "MD5-SESS" => Some(Self::Md5Sess),
            "SHA-256" => Some(Self::Sha256),
            "SHA-256-SESS" => Some(Self::Sha256Sess),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Md5 => "MD5",
            Self::Md5Sess => "MD5-sess",
            Self::Sha256 => "SHA-256",
            Self::Sha256Sess => "SHA-256-sess",
        }
    }

    fn hash(self, s: &str) -> String {
        match self {
            Self::Md5 | Self::Md5Sess => hex::encode(Md5::digest(s.as_bytes())),
            Self::Sha256 | Self::Sha256Sess => hex::encode(Sha256::digest(s.as_bytes())),
        }
    }

    fn sess(self) -> bool {
        matches!(self, Self::Md5Sess | Self::Sha256Sess)
    }
}

/// A `WWW-Authenticate: Digest …` challenge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Challenge {
    pub realm: String,
    pub nonce: String,
    pub opaque: Option<String>,
    /// `qop=auth` offered (the only one used: the body isn't signed).
    pub qop_auth: bool,
    pub algorithm: Algorithm,
    /// The device named the algorithm; one it didn't name isn't sent back
    /// (the E1 Pro trap: some devices refuse an unadvertised `algorithm`).
    pub named_algorithm: bool,
    /// The nonce ran out, the password wasn't wrong.
    pub stale: bool,
}

/// How the device asks to be logged in to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scheme {
    Digest(Challenge),
    Basic,
}

/// `(scheme, [(param, value)])` from one header value, which may carry
/// several challenges (`Digest realm=…, Basic realm=…`).
fn split_challenges(header: &str) -> Vec<(String, Vec<(String, String)>)> {
    let mut out: Vec<(String, Vec<(String, String)>)> = Vec::new();
    let b = header.as_bytes();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && (b[i] == b',' || b[i].is_ascii_whitespace()) {
            i += 1;
        }
        let start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' && b[i] != b',' {
            i += 1;
        }
        let token = &header[start..i];
        if token.is_empty() {
            break;
        }
        let mut j = i;
        while j < b.len() && b[j].is_ascii_whitespace() {
            j += 1;
        }
        if j < b.len() && b[j] == b'=' {
            // A parameter of the current challenge.
            i = j + 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            let value = if i < b.len() && b[i] == b'"' {
                i += 1;
                let mut v = String::new();
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' && i + 1 < b.len() {
                        i += 1;
                    }
                    v.push(b[i] as char);
                    i += 1;
                }
                i += 1;
                v
            } else {
                let s = i;
                while i < b.len() && b[i] != b',' {
                    i += 1;
                }
                header[s..i].trim().to_string()
            };
            if let Some((_, params)) = out.last_mut() {
                params.push((token.to_ascii_lowercase(), value));
            }
        } else {
            out.push((token.to_ascii_lowercase(), Vec::new()));
        }
    }
    out
}

/// The strongest login the device offers across its `WWW-Authenticate`
/// headers: Digest with SHA-256, Digest with MD5, then Basic.
pub fn choose<'a>(headers: impl IntoIterator<Item = &'a str>) -> Option<Scheme> {
    let mut best: Option<Scheme> = None;
    let rank = |s: &Scheme| match s {
        Scheme::Digest(c) if matches!(c.algorithm, Algorithm::Sha256 | Algorithm::Sha256Sess) => 3,
        Scheme::Digest(_) => 2,
        Scheme::Basic => 1,
    };
    for header in headers {
        for (scheme, params) in split_challenges(header) {
            let candidate = match scheme.as_str() {
                "basic" => Scheme::Basic,
                "digest" => {
                    let get = |k: &str| params.iter().find(|(p, _)| p == k).map(|(_, v)| v.clone());
                    let Some(nonce) = get("nonce").filter(|n| !n.is_empty()) else {
                        continue;
                    };
                    let named = get("algorithm");
                    let Some(algorithm) = named.as_deref().map_or(Some(Algorithm::Md5), Algorithm::parse) else {
                        continue;
                    };
                    Scheme::Digest(Challenge {
                        realm: get("realm").unwrap_or_default(),
                        nonce,
                        opaque: get("opaque"),
                        qop_auth: get("qop").is_some_and(|q| q.split(',').any(|q| q.trim().eq_ignore_ascii_case("auth"))),
                        algorithm,
                        named_algorithm: named.is_some(),
                        stale: get("stale").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                    })
                }
                _ => continue,
            };
            if best.as_ref().is_none_or(|b| rank(&candidate) > rank(b)) {
                best = Some(candidate);
            }
        }
    }
    best
}

fn quote(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// The `Authorization` value for `method uri`. `cnonce` is random per
/// request; each challenge is answered once (`nc` 1), so a nonce is never
/// reused.
pub fn authorization(scheme: &Scheme, user: &str, password: &str, method: &str, uri: &str, cnonce: &str) -> String {
    match scheme {
        Scheme::Basic => format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(format!("{user}:{password}"))
        ),
        Scheme::Digest(c) => {
            let alg = c.algorithm;
            let nc = "00000001";
            let mut ha1 = alg.hash(&format!("{user}:{}:{password}", c.realm));
            if alg.sess() {
                ha1 = alg.hash(&format!("{ha1}:{}:{cnonce}", c.nonce));
            }
            let ha2 = alg.hash(&format!("{method}:{uri}"));
            let mut out = format!(
                "Digest username=\"{}\", realm=\"{}\", nonce=\"{}\", uri=\"{}\"",
                quote(user),
                quote(&c.realm),
                quote(&c.nonce),
                quote(uri)
            );
            if c.named_algorithm {
                out.push_str(&format!(", algorithm={}", alg.name()));
            }
            if c.qop_auth || alg.sess() {
                let response = alg.hash(&format!("{ha1}:{}:{nc}:{cnonce}:auth:{ha2}", c.nonce));
                out.push_str(&format!(", qop=auth, nc={nc}, cnonce=\"{cnonce}\", response=\"{response}\""));
            } else {
                let response = alg.hash(&format!("{ha1}:{}:{ha2}", c.nonce));
                out.push_str(&format!(", response=\"{response}\""));
            }
            if let Some(o) = &c.opaque {
                out.push_str(&format!(", opaque=\"{}\"", quote(o)));
            }
            out
        }
    }
}

pub fn cnonce() -> String {
    hex::encode(rand::random::<[u8; 12]>())
}

/// What a refused request's body says about the login.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UserCheck {
    /// The device locked this address out.
    pub locked: bool,
    /// Seconds until it lets this address log in again.
    pub unlock_secs: Option<u32>,
    /// Wrong passwords left before the lock.
    pub tries_left: Option<u32>,
    /// A new device whose password was never set (activation).
    pub not_activated: bool,
}

/// Reads a `userCheck` (or `ResponseStatus`) body; anything else says
/// nothing.
pub fn user_check(body: &str) -> UserCheck {
    let mut out = UserCheck {
        // Inactive devices name it in a `statusString` or `isActivated`.
        not_activated: body.contains("notActivated") || body.contains("<isActivated>false"),
        ..UserCheck::default()
    };
    let Ok(doc) = xml::parse(body.trim_start_matches('\u{feff}').trim()) else {
        return out;
    };
    let root = doc.root_element();
    let lock = xml::text(root, "lockStatus").map(str::to_ascii_lowercase);
    let sub = xml::text(root, "subStatusCode").map(str::to_ascii_lowercase);
    out.locked = lock.as_deref() == Some("lock") || sub.as_deref().is_some_and(|s| s.contains("lock"));
    out.unlock_secs = xml::text(root, "unlockTime").and_then(|t| t.parse().ok()).filter(|s| *s > 0);
    out.tries_left = xml::text(root, "retryLoginTime").and_then(|t| t.parse().ok());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_strongest_challenge() {
        let md5 = r#"Digest qop="auth", realm="IP Camera(C1234)", nonce="4e5749334d6a633a6236", stale="FALSE""#;
        let Some(Scheme::Digest(c)) = choose([md5]) else { panic!("digest") };
        assert_eq!(
            (c.realm.as_str(), c.algorithm, c.qop_auth, c.stale, c.named_algorithm),
            ("IP Camera(C1234)", Algorithm::Md5, true, false, false)
        );
        let both =
            r#"Digest realm="hik", nonce="n1", algorithm=MD5, qop="auth", Digest realm="hik", nonce="n2", algorithm=SHA-256, qop="auth""#;
        let Some(Scheme::Digest(c)) = choose([both]) else {
            panic!("digest")
        };
        assert_eq!((c.nonce.as_str(), c.algorithm), ("n2", Algorithm::Sha256));
        assert_eq!(choose([r#"Basic realm="hik""#]), Some(Scheme::Basic));
        // Digest wins over Basic in separate headers too, in either order.
        assert!(matches!(choose([r#"Basic realm="x""#, md5]), Some(Scheme::Digest(_))));
        assert_eq!(choose(["Bearer realm=\"x\""]), None);
        assert_eq!(choose(["Digest realm=\"x\""]), None, "no nonce");
    }

    /// RFC 7616 §3.9.1's example, MD5 and SHA-256.
    #[test]
    fn answers_like_rfc_7616() {
        let header = r#"Digest realm="http-auth@example.org", qop="auth, auth-int", algorithm=MD5, nonce="7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v", opaque="FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS""#;
        let scheme = choose([header]).unwrap();
        let a = authorization(
            &scheme,
            "Mufasa",
            "Circle of Life",
            "GET",
            "/dir/index.html",
            "f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ",
        );
        assert!(a.contains("response=\"8ca523f5e9506fed4657c9700eebdbec\""), "{a}");
        assert!(a.contains("algorithm=MD5") && a.contains("qop=auth, nc=00000001"));
        let sha = header.replace("algorithm=MD5", "algorithm=SHA-256");
        let scheme = choose([sha.as_str()]).unwrap();
        let a = authorization(
            &scheme,
            "Mufasa",
            "Circle of Life",
            "GET",
            "/dir/index.html",
            "f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ",
        );
        assert!(
            a.contains("response=\"753927fa0e85d155564e2e272a28d1802ca10daf4496794697cf8db5856cb6c1\""),
            "{a}"
        );
    }

    #[test]
    fn leaves_out_an_algorithm_the_device_didnt_name() {
        let scheme = choose([r#"Digest realm="r", nonce="n""#]).unwrap();
        let a = authorization(&scheme, "admin", "pw", "PUT", "/ISAPI/PTZCtrl/channels/1/continuous", "c");
        assert!(!a.contains("algorithm") && !a.contains("qop"), "{a}");
        assert!(a.starts_with("Digest username=\"admin\", realm=\"r\", nonce=\"n\", uri=\"/ISAPI/PTZCtrl/channels/1/continuous\""));
        assert_eq!(authorization(&Scheme::Basic, "admin", "pw", "GET", "/", "c"), "Basic YWRtaW46cHc=");
    }

    #[test]
    fn reads_the_lock_from_the_reply() {
        let locked = r#"<?xml version="1.0" encoding="UTF-8"?>
<userCheck version="2.0" xmlns="http://www.isapi.org/ver20/XMLSchema">
<statusValue>401</statusValue><statusString>Unauthorized</statusString>
<lockStatus>lock</lockStatus><unlockTime>1795</unlockTime><retryLoginTime>0</retryLoginTime>
</userCheck>"#;
        assert_eq!(
            user_check(locked),
            UserCheck {
                locked: true,
                unlock_secs: Some(1795),
                tries_left: Some(0),
                not_activated: false
            }
        );
        let wrong = locked
            .replace(">lock<", ">unlock<")
            .replace(">1795<", ">0<")
            .replace(">0</retry", ">3</retry");
        assert_eq!(
            user_check(&wrong),
            UserCheck {
                tries_left: Some(3),
                ..UserCheck::default()
            }
        );
        assert_eq!(user_check("<html>401</html>"), UserCheck::default());
        assert!(user_check("<userCheck><isActivated>false</isActivated></userCheck>").not_activated);
    }
}
