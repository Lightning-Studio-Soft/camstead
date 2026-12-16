//! HTTP Digest (RFC 7616, RFC 2617) as RTSP uses it, for signing a request
//! again: retina signs the URI it sends to the bridge, the camera must see
//! (and check) the camera's own. The bridge re-signs only an answer that
//! checks out with the camera's login, so nothing else on this machine can
//! have a request signed by connecting to the bridge first.

use md5::Md5;
use sha2::{Digest as _, Sha256};

/// One `Authorization: Digest …` header, its parameters in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Authorization {
    /// (name, value, quoted).
    params: Vec<(String, String, bool)>,
}

impl Authorization {
    pub fn parse(header: &str) -> Option<Self> {
        let rest = header.trim();
        let rest = rest.get(..6).filter(|s| s.eq_ignore_ascii_case("digest")).map(|_| &rest[6..])?;
        let mut params = Vec::new();
        let mut s = rest.trim_start();
        while !s.is_empty() {
            let eq = s.find('=')?;
            let name = s[..eq].trim().trim_start_matches(',').trim().to_string();
            s = s[eq + 1..].trim_start();
            let (value, quoted, after) = if let Some(q) = s.strip_prefix('"') {
                let mut value = String::new();
                let mut chars = q.char_indices();
                let mut end = None;
                while let Some((i, c)) = chars.next() {
                    match c {
                        '\\' => {
                            if let Some((_, n)) = chars.next() {
                                value.push(n);
                            }
                        }
                        '"' => {
                            end = Some(i);
                            break;
                        }
                        c => value.push(c),
                    }
                }
                (value, true, &q[end? + 1..])
            } else {
                let end = s.find(',').unwrap_or(s.len());
                (s[..end].trim().to_string(), false, &s[end..])
            };
            params.push((name, value, quoted));
            s = after.trim_start().trim_start_matches(',').trim_start();
        }
        Some(Self { params })
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(n, _, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v, _)| v.as_str())
    }

    fn set(&mut self, name: &str, value: String) {
        if let Some(p) = self.params.iter_mut().find(|(n, _, _)| n.eq_ignore_ascii_case(name)) {
            p.1 = value;
        }
    }

    pub fn encode(&self) -> String {
        let params: Vec<String> = self
            .params
            .iter()
            .map(|(n, v, quoted)| {
                if *quoted {
                    format!("{n}=\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\""))
                } else {
                    format!("{n}={v}")
                }
            })
            .collect();
        format!("Digest {}", params.join(", "))
    }

    /// The `response` for `method` and `uri` with `password`, or `None` for
    /// an algorithm or quality of protection this doesn't do.
    pub fn response_for(&self, method: &str, uri: &str, password: &str) -> Option<String> {
        let algorithm = self.get("algorithm").unwrap_or("MD5").to_ascii_uppercase();
        let (sha256, sess) = match algorithm.as_str() {
            "MD5" => (false, false),
            "MD5-SESS" => (false, true),
            "SHA-256" => (true, false),
            "SHA-256-SESS" => (true, true),
            _ => return None,
        };
        let h = |s: &str| {
            if sha256 {
                hex::encode(Sha256::digest(s.as_bytes()))
            } else {
                hex::encode(Md5::digest(s.as_bytes()))
            }
        };
        let (user, realm, nonce) = (self.get("username")?, self.get("realm")?, self.get("nonce")?);
        let mut ha1 = h(&format!("{user}:{realm}:{password}"));
        if sess {
            ha1 = h(&format!("{ha1}:{nonce}:{}", self.get("cnonce")?));
        }
        let ha2 = h(&format!("{method}:{uri}"));
        match self.get("qop") {
            None => Some(h(&format!("{ha1}:{nonce}:{ha2}"))),
            Some(q) if q.eq_ignore_ascii_case("auth") => {
                let (nc, cnonce) = (self.get("nc")?, self.get("cnonce")?);
                Some(h(&format!("{ha1}:{nonce}:{nc}:{cnonce}:{q}:{ha2}")))
            }
            Some(_) => None,
        }
    }

    /// Signed again for `new_uri`, when it was signed for its own `uri` with
    /// `username` and `password`; else `None` (left as it was).
    pub fn resigned(&self, method: &str, username: &str, password: &str, new_uri: &str) -> Option<Self> {
        if self.get("username")? != username {
            return None;
        }
        let uri = self.get("uri")?;
        let expected = self.response_for(method, uri, password)?;
        if !self.get("response")?.eq_ignore_ascii_case(&expected) {
            return None;
        }
        let mut out = self.clone();
        out.set("uri", new_uri.to_string());
        out.set("response", out.response_for(method, new_uri, password)?);
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 2617 §3.5's example.
    const RFC2617: &str = r#"Digest username="Mufasa", realm="testrealm@host.com", nonce="dcd98b7102dd2f0e8b11d0f600bfb0c093", uri="/dir/index.html", qop=auth, nc=00000001, cnonce="0a4f113b", response="6629fae49393a05397450978507c4ef1", opaque="5ccc069c403ebaf9f0171e9517f40e41""#;

    #[test]
    fn computes_rfc_2617s_example() {
        let a = Authorization::parse(RFC2617).unwrap();
        assert_eq!(a.get("realm"), Some("testrealm@host.com"));
        assert_eq!(a.get("NC"), Some("00000001"));
        assert_eq!(
            a.response_for("GET", "/dir/index.html", "Circle Of Life").as_deref(),
            Some("6629fae49393a05397450978507c4ef1")
        );
        assert_eq!(a.encode(), RFC2617, "parses and encodes back the same");
    }

    /// RFC 7616 §3.9.1's SHA-256 example.
    #[test]
    fn computes_rfc_7616s_sha256_example() {
        let h = r#"Digest username="Mufasa", realm="http-auth@example.org", uri="/dir/index.html", algorithm=SHA-256, nonce="7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v", nc=00000001, cnonce="f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ", qop=auth, response="753927fa0e85d155564e2e272a28d1802ca10daf4496794697cf8db5856cb6c1", opaque="FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS""#;
        let a = Authorization::parse(h).unwrap();
        assert_eq!(
            a.response_for("GET", "/dir/index.html", "Circle of Life").as_deref(),
            Some("753927fa0e85d155564e2e272a28d1802ca10daf4496794697cf8db5856cb6c1")
        );
    }

    #[test]
    fn re_signs_only_what_the_login_signed() {
        let a = Authorization::parse(RFC2617).unwrap();
        let b = a.resigned("GET", "Mufasa", "Circle Of Life", "/other").unwrap();
        assert_eq!(b.get("uri"), Some("/other"));
        assert_eq!(b.get("response"), b.response_for("GET", "/other", "Circle Of Life").as_deref());
        assert_eq!(b.get("opaque"), a.get("opaque"), "the rest is kept");
        assert!(a.resigned("GET", "Mufasa", "wrong", "/other").is_none(), "a wrong password");
        assert!(a.resigned("GET", "Simba", "Circle Of Life", "/other").is_none(), "another user");
        assert!(a.resigned("PLAY", "Mufasa", "Circle Of Life", "/other").is_none(), "signed for GET");
        assert!(Authorization::parse("Basic YTpi").is_none());
    }

    #[test]
    fn no_qop_and_quotes_in_values() {
        let a = Authorization::parse(r#"Digest username="a\"b", realm="r", nonce="n", uri="rtsp://h/x", response="00""#).unwrap();
        assert_eq!(a.get("username"), Some("a\"b"));
        let r = a.response_for("DESCRIBE", "rtsp://h/x", "p").unwrap();
        let md5 = |s: &str| hex::encode(Md5::digest(s.as_bytes()));
        assert_eq!(r, md5(&format!("{}:n:{}", md5("a\"b:r:p"), md5("DESCRIBE:rtsp://h/x"))));
        assert!(a.encode().contains(r#"username="a\"b""#));
    }
}
