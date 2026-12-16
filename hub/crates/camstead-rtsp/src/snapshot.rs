//! A JPEG from the camera's snapshot address, logging in as it asks (HTTP
//! Digest or Basic): an ONVIF camera's (`GetSnapshotUri`), and an RTSP
//! camera's from its brand preset (ADR 0052).
//!
//! Some cameras give an `http://` address while their HTTP port is off and
//! HTTPS is on (the E1 Pro with port 80 off): when the connection is
//! refused, the same path is tried over HTTPS. With port 80 on, the E1 Pro
//! redirects to its bare HTTPS host instead; that redirect is followed by
//! hand, keeping the path and logging in again (followed as sent, it gets
//! the web page, and an automatic redirect drops the login: a 403).

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use camstead_core::driver::DriverError;
use md5::{Digest, Md5};

/// `WWW-Authenticate: Digest …` parameters.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Challenge {
    pub realm: String,
    pub nonce: String,
    pub opaque: Option<String>,
    pub qop: Option<String>,
    /// As the camera named it (`MD5`, `SHA-256`); none: MD5, and the answer
    /// names none either (the E1 Pro refuses one it didn't ask for).
    pub algorithm: Option<String>,
    /// The nonce ran out: the same login works with a new one.
    pub stale: bool,
}

pub fn parse_challenge(header: &str) -> Option<Challenge> {
    let rest = header.trim().strip_prefix("Digest")?.trim();
    let mut c = Challenge::default();
    // key="value" pairs, commas inside quotes kept.
    let mut chars = rest.chars().peekable();
    while chars.peek().is_some() {
        let key: String = chars
            .by_ref()
            .take_while(|ch| *ch != '=')
            .collect::<String>()
            .trim()
            .trim_start_matches(',')
            .trim()
            .to_ascii_lowercase();
        let value: String = if chars.peek() == Some(&'"') {
            chars.next();
            let v: String = chars.by_ref().take_while(|ch| *ch != '"').collect();
            // Past the comma.
            while chars.peek().is_some_and(|ch| *ch == ',' || ch.is_whitespace()) {
                chars.next();
            }
            v
        } else {
            chars.by_ref().take_while(|ch| *ch != ',').collect::<String>().trim().to_string()
        };
        match key.as_str() {
            "realm" => c.realm = value,
            "nonce" => c.nonce = value,
            "opaque" => c.opaque = Some(value),
            "qop" => c.qop = Some(value),
            "algorithm" => c.algorithm = Some(value),
            "stale" => c.stale = value.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }
    (!c.nonce.is_empty()).then_some(c)
}

fn md5_hex(s: &str) -> String {
    hex::encode(Md5::digest(s.as_bytes()))
}

fn sha256_hex(s: &str) -> String {
    hex::encode(aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, s.as_bytes()))
}

/// The `Authorization` value for a GET of `uri` (RFC 7616, `auth`), the
/// first request on this nonce. Empty for an algorithm it doesn't know.
/// MD5 is never named here, as when this was checked on the E1 Pro.
pub fn digest_authorization(c: &Challenge, user: &str, password: &str, uri: &str, cnonce: &str) -> String {
    let mut c = c.clone();
    if c.algorithm.as_deref().is_some_and(|a| a.eq_ignore_ascii_case("MD5")) {
        c.algorithm = None;
    }
    digest_authorization_for(&c, "GET", user, password, uri, cnonce, 1).unwrap_or_default()
}

/// The `Authorization` value for `method` on `uri`, the `nc`th request on
/// this nonce (RFC 7616: MD5, MD5-sess, SHA-256, SHA-256-sess; `auth`).
/// None for an algorithm it doesn't know.
pub fn digest_authorization_for(
    c: &Challenge,
    method: &str,
    user: &str,
    password: &str,
    uri: &str,
    cnonce: &str,
    nc: u32,
) -> Option<String> {
    let algorithm = c.algorithm.as_deref().unwrap_or("MD5");
    let (hash, sess): (fn(&str) -> String, bool) = match algorithm.to_ascii_uppercase().as_str() {
        "MD5" => (md5_hex, false),
        "MD5-SESS" => (md5_hex, true),
        "SHA-256" => (sha256_hex, false),
        "SHA-256-SESS" => (sha256_hex, true),
        _ => return None,
    };
    let mut ha1 = hash(&format!("{user}:{}:{password}", c.realm));
    if sess {
        ha1 = hash(&format!("{ha1}:{}:{cnonce}", c.nonce));
    }
    let ha2 = hash(&format!("{method}:{uri}"));
    let qop_auth = c.qop.as_deref().is_some_and(|q| q.split(',').any(|q| q.trim() == "auth"));
    let mut out = format!(
        "Digest username=\"{user}\", realm=\"{}\", nonce=\"{}\", uri=\"{uri}\"",
        c.realm, c.nonce
    );
    // Only when the camera named one (see `Challenge::algorithm`).
    if c.algorithm.is_some() {
        out.push_str(&format!(", algorithm={algorithm}"));
    }
    if qop_auth {
        let nc = format!("{nc:08x}");
        let response = hash(&format!("{ha1}:{}:{nc}:{cnonce}:auth:{ha2}", c.nonce));
        out.push_str(&format!(", qop=auth, nc={nc}, cnonce=\"{cnonce}\", response=\"{response}\""));
    } else {
        let response = hash(&format!("{ha1}:{}:{ha2}", c.nonce));
        out.push_str(&format!(", response=\"{response}\""));
    }
    if let Some(o) = &c.opaque {
        out.push_str(&format!(", opaque=\"{o}\""));
    }
    Some(out)
}

/// The path and query of `url` (what Digest signs).
pub fn request_uri(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.find('/').map_or_else(|| "/".to_string(), |i| rest[i..].to_string())
}

fn over_https(url: &str) -> Option<String> {
    let rest = url.strip_prefix("http://")?;
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let host = authority.rsplit_once(':').map_or(authority, |(h, _)| h);
    Some(format!("https://{host}{path}"))
}

/// A JPEG, and the address it came from (worth keeping: no redirect next
/// time).
#[derive(Debug)]
pub struct Snapshot {
    pub jpeg: Bytes,
    pub from: String,
}

/// A client for pictures from cameras on the home network: a self-signed
/// HTTPS certificate is taken, and no redirect is followed ([`fetch`]
/// follows one by hand, logging in again).
pub fn http_client(timeout: Duration) -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(timeout)
        .tls_danger_accept_invalid_certs(true)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap_or_default()
}

/// How long the picture at a brand preset's address may take when the
/// camera is added.
pub const PRESET_CHECK: Duration = Duration::from_secs(8);

/// A brand preset's picture address (`http` or `https`, `{user}`/`{pass}`
/// kept as they are) if one JPEG comes back with this login within
/// [`PRESET_CHECK`]: the address to keep, past a redirect unless the
/// login is in it. Called with a login the camera's RTSP just took, so a
/// refusal here is one try on a web server with other rules, never
/// repeated (nothing is kept).
pub async fn checked_preset(url: &str, username: &str, password: &str) -> Option<String> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return None;
    }
    let http = http_client(PRESET_CHECK);
    let filled = crate::link::fill_login(url, username, password);
    match tokio::time::timeout(PRESET_CHECK, fetch(&http, &filled, username, password)).await {
        Ok(Ok(shot)) if shot.from != filled && !crate::link::login_in_path(url) => Some(shot.from),
        Ok(Ok(_)) => Some(url.to_string()),
        Ok(Err(_)) | Err(_) => None,
    }
}

pub async fn fetch(http: &reqwest::Client, url: &str, user: &str, password: &str) -> Result<Snapshot, DriverError> {
    let gone = || DriverError::Offline("the snapshot address doesn't answer".into());
    let (answer, at) = match fetch_once(http, url, user, password).await {
        Err(Refused) => match over_https(url) {
            Some(https) => (fetch_once(http, &https, user, password).await.map_err(|_| gone())?, https),
            None => return Err(gone()),
        },
        Ok(r) => (r, url.to_string()),
    };
    // One redirect (port 80 sending to HTTPS), logging in again there: an
    // automatic redirect would drop the login.
    let (answer, at) = match answer {
        Fetched::Moved(to) => (fetch_once(http, &to, user, password).await.map_err(|_| gone())?, to),
        done => (done, at),
    };
    match answer {
        Fetched::Done(jpeg) => jpeg.map(|jpeg| Snapshot { jpeg, from: at }),
        Fetched::Moved(_) => Err(DriverError::Other("the snapshot address redirects too often".into())),
    }
}

/// Couldn't connect at all.
struct Refused;

enum Fetched {
    Done(Result<Bytes, DriverError>),
    /// A redirect to this address.
    Moved(String),
}

async fn fetch_once(http: &reqwest::Client, url: &str, user: &str, password: &str) -> Result<Fetched, Refused> {
    let r = fetch_answer(http, url, user, password).await?;
    Ok(match r {
        Ok(resp) if resp.status().is_redirection() => match resp.headers().get(reqwest::header::LOCATION).and_then(|l| l.to_str().ok()) {
            Some(to) => Fetched::Moved(absolute(url, to)),
            None => Fetched::Done(Err(DriverError::Other("a redirect without an address".into()))),
        },
        Ok(resp) => Fetched::Done(read_jpeg(resp).await),
        Err(e) => Fetched::Done(Err(e)),
    })
}

/// `to` (a `Location`) made absolute against `from`. A redirect to a bare
/// host keeps `from`'s path: the E1 Pro sends `http://…/cgi-bin/…?cmd=…` to
/// `https://<host>` alone, which is its web page.
fn absolute(from: &str, to: &str) -> String {
    let Some((scheme, rest)) = from.split_once("://") else {
        return to.to_string();
    };
    let split = rest.find('/').unwrap_or(rest.len());
    let (authority, path) = (&rest[..split], &rest[split..]);
    match to.split_once("://") {
        Some((to_scheme, to_rest)) => match to_rest.find('/') {
            Some(i) if &to_rest[i..] != "/" => to.to_string(),
            Some(i) => format!("{to_scheme}://{}{path}", &to_rest[..i]),
            None => format!("{to_scheme}://{to_rest}{path}"),
        },
        None => format!("{scheme}://{authority}/{}", to.trim_start_matches('/')),
    }
}

async fn read_jpeg(resp: reqwest::Response) -> Result<Bytes, DriverError> {
    if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Err(DriverError::AuthFailed);
    }
    if !resp.status().is_success() {
        return Err(DriverError::Other(format!("snapshot answered {}", resp.status())));
    }
    let bytes = resp.bytes().await.map_err(|_| DriverError::Offline("snapshot cut short".into()))?;
    if !bytes.starts_with(&[0xff, 0xd8]) {
        return Err(DriverError::Other("the snapshot isn't a JPEG".into()));
    }
    Ok(bytes)
}

/// The answer to a GET, logged in as the camera asks.
async fn fetch_answer(
    http: &reqwest::Client,
    url: &str,
    user: &str,
    password: &str,
) -> Result<Result<reqwest::Response, DriverError>, Refused> {
    let first = match http.get(url).send().await {
        Ok(r) => r,
        Err(e) if e.is_connect() => return Err(Refused),
        Err(_) => return Ok(Err(DriverError::Offline("snapshot timed out".into()))),
    };
    let resp = if first.status() == reqwest::StatusCode::UNAUTHORIZED {
        let challenge = first
            .headers()
            .get_all(reqwest::header::WWW_AUTHENTICATE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find_map(parse_challenge);
        let auth = match challenge {
            Some(c) => {
                let mut cnonce = [0u8; 8];
                let _ = aws_lc_rs::rand::fill(&mut cnonce);
                digest_authorization(&c, user, password, &request_uri(url), &hex::encode(cnonce))
            }
            None => format!("Basic {}", STANDARD.encode(format!("{user}:{password}"))),
        };
        match http.get(url).header(reqwest::header::AUTHORIZATION, auth).send().await {
            Ok(r) => r,
            Err(_) => return Ok(Err(DriverError::Offline("snapshot failed".into()))),
        }
    } else {
        first
    };
    Ok(Ok(resp))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_answers_as_rfc_2617s_example() {
        // RFC 2617 §3.5: Mufasa, "Circle Of Life", GET /dir/index.html.
        let c = parse_challenge(
            r#"Digest realm="testrealm@host.com", qop="auth,auth-int", nonce="dcd98b7102dd2f0e8b11d0f600bfb0c093", opaque="5ccc069c403ebaf9f0171e9517f40e41""#,
        )
        .unwrap();
        assert_eq!(c.realm, "testrealm@host.com");
        assert_eq!(c.qop.as_deref(), Some("auth,auth-int"));
        let auth = digest_authorization(&c, "Mufasa", "Circle Of Life", "/dir/index.html", "0a4f113b");
        assert!(auth.contains(r#"response="6629fae49393a05397450978507c4ef1""#), "{auth}");
        assert!(auth.contains(r#"opaque="5ccc069c403ebaf9f0171e9517f40e41""#));
        assert!(parse_challenge("Basic realm=\"x\"").is_none());
        assert!(!auth.contains("algorithm"), "not named by the camera: {auth}");
    }

    #[test]
    fn digest_answers_as_rfc_7616s_examples() {
        // RFC 7616 §3.9.1, SHA-256 then MD5, with the camera naming each.
        let mut c = parse_challenge(
            r#"Digest realm="http-auth@example.org", qop="auth, auth-int", algorithm=SHA-256, nonce="7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v", opaque="FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS""#,
        )
        .unwrap();
        assert_eq!(c.algorithm.as_deref(), Some("SHA-256"));
        let cnonce = "f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ";
        let auth = digest_authorization_for(&c, "GET", "Mufasa", "Circle of Life", "/dir/index.html", cnonce, 1).unwrap();
        assert!(
            auth.contains(r#"response="753927fa0e85d155564e2e272a28d1802ca10daf4496794697cf8db5856cb6c1""#),
            "{auth}"
        );
        assert!(auth.contains("algorithm=SHA-256") && auth.contains("nc=00000001"));
        c.algorithm = Some("MD5".into());
        let auth = digest_authorization_for(&c, "GET", "Mufasa", "Circle of Life", "/dir/index.html", cnonce, 1).unwrap();
        assert!(auth.contains(r#"response="8ca523f5e9506fed4657c9700eebdbec""#), "{auth}");
        assert!(
            digest_authorization_for(&c, "POST", "u", "p", "/", "x", 2)
                .unwrap()
                .contains("nc=00000002")
        );
        c.algorithm = Some("SHA-512-256".into());
        assert_eq!(digest_authorization_for(&c, "GET", "u", "p", "/", "x", 1), None);
        let stale = parse_challenge(r#"Digest realm="r", nonce="n2", stale=TRUE"#).unwrap();
        assert!(stale.stale);
    }

    #[test]
    fn a_refused_http_address_is_tried_over_https() {
        assert_eq!(
            over_https("http://192.0.2.157:80/cgi-bin/api.cgi?cmd=onvifSnapPic&channel=0").as_deref(),
            Some("https://192.0.2.157/cgi-bin/api.cgi?cmd=onvifSnapPic&channel=0")
        );
        assert_eq!(over_https("https://x/y"), None);
        assert_eq!(request_uri("http://h:80/a/b?c=d"), "/a/b?c=d");
        assert_eq!(request_uri("http://h"), "/");
    }

    #[test]
    fn a_redirect_keeps_what_it_leaves_out() {
        assert_eq!(absolute("http://h:80/a?b", "https://h/c?d"), "https://h/c?d");
        assert_eq!(absolute("http://h:80/a?b", "/c?d"), "http://h:80/c?d");
        assert_eq!(absolute("http://h", "c"), "http://h/c");
        // The E1 Pro's port 80 sends the snapshot to its bare HTTPS host.
        let snap = "http://192.0.2.157/cgi-bin/api.cgi?cmd=onvifSnapPic&channel=0";
        let https = "https://192.0.2.157/cgi-bin/api.cgi?cmd=onvifSnapPic&channel=0";
        assert_eq!(absolute(snap, "https://192.0.2.157"), https);
        assert_eq!(absolute(snap, "https://192.0.2.157/"), https);
    }
}
