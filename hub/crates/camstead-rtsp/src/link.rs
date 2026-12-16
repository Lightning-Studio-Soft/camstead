//! A stream link and the login it may carry (ADR 0052).
//!
//! The hub never keeps a password in a link. A pasted
//! `rtsp://user:pass@host:554/path` is split into the link and its login;
//! a Xiongmai-style link with the login in its path
//! (`/user=admin&password=…&channel=1&stream=0.sdp?real_stream`) keeps
//! `{user}` and `{pass}` where the values were, and the hub puts the
//! camera's login back only when it hands the link to the RTSP client
//! ([`fill_login`]). Logs get [`redact`]ed links.

use std::borrow::Cow;

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};

/// The placeholders a stored link has for a login in its path.
pub const USER: &str = "{user}";
pub const PASS: &str = "{pass}";

/// Keys that name a login in a path or query (`user=admin&password=…`).
const USER_KEYS: &[&str] = &["user", "username", "usr", "loginuse", "account"];
const PASS_KEYS: &[&str] = &["password", "pwd", "pass", "passwd", "loginpas"];

/// What stays readable when a login goes into a path: RFC 3986's
/// unreserved characters.
const IN_PATH: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');

/// A link without its login.
#[derive(Clone, PartialEq, Eq)]
pub struct Split {
    /// The link: no `user:pass@`, and `{user}`/`{pass}` where a path held them.
    pub url: String,
    pub username: Option<String>,
    pub password: Option<String>,
}

impl std::fmt::Debug for Split {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Split")
            .field("url", &self.url)
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

impl Split {
    /// Whether the link needs the login put back in it to play.
    pub fn login_in_path(&self) -> bool {
        login_in_path(&self.url)
    }
}

/// Splits `raw` into the link and the login it carried, if any. The link
/// keeps everything else as it was typed (no re-encoding).
pub fn split_login(raw: &str) -> Split {
    let raw = raw.trim();
    let (mut username, mut password) = (None, None);
    let mut url = raw.to_string();
    // The authority: after "scheme://", up to the first '/', '?' or '#'.
    if let Some(start) = raw.find("://").map(|i| i + 3) {
        let rest = &raw[start..];
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let authority = &rest[..end];
        if let Some(at) = authority.rfind('@') {
            let info = &authority[..at];
            let (u, p) = match info.split_once(':') {
                Some((u, p)) => (u, Some(p)),
                None => (info, None),
            };
            username = Some(decode(u)).filter(|u| !u.is_empty());
            password = p.map(decode);
            url = format!("{}{}{}", &raw[..start], &authority[at + 1..], &rest[end..]);
        }
    }
    // A login in the path or the query: `key=value` pairs split by '&', '?'
    // or '/'.
    let (path_user, path_pass, templated) = template_path(&url);
    if path_user.is_some() || path_pass.is_some() {
        url = templated;
        username = username.or(path_user);
        password = password.or(path_pass);
    }
    Split { url, username, password }
}

/// Replaces the values of login keys after the authority with the
/// placeholders; returns what they were.
fn template_path(url: &str) -> (Option<String>, Option<String>, String) {
    let Some(start) = url.find("://").map(|i| i + 3) else {
        return (None, None, url.to_string());
    };
    let after = url[start..].find(['/', '?']).map_or(url.len(), |i| start + i);
    let (head, tail) = url.split_at(after);
    let (mut user, mut pass) = (None, None);
    let mut out = String::with_capacity(tail.len());
    // Walk `tail` in pieces separated by '&', '?' or '/', keeping the separators.
    let mut piece = String::new();
    let mut flush = |piece: &mut String, out: &mut String| {
        if let Some((key, value)) = piece.split_once('=') {
            let k = key.to_ascii_lowercase();
            let k = k.trim_start_matches('/');
            if USER_KEYS.contains(&k) && value != USER {
                user.get_or_insert_with(|| decode(value));
                out.push_str(key);
                out.push('=');
                out.push_str(USER);
                piece.clear();
                return;
            }
            if PASS_KEYS.contains(&k) && value != PASS {
                pass.get_or_insert_with(|| decode(value));
                out.push_str(key);
                out.push('=');
                out.push_str(PASS);
                piece.clear();
                return;
            }
        }
        out.push_str(piece);
        piece.clear();
    };
    for c in tail.chars() {
        if matches!(c, '&' | '?' | '/' | '#') {
            flush(&mut piece, &mut out);
            out.push(c);
        } else {
            piece.push(c);
        }
    }
    flush(&mut piece, &mut out);
    (user, pass, format!("{head}{out}"))
}

fn decode(s: &str) -> String {
    percent_decode_str(s).decode_utf8_lossy().into_owned()
}

/// Whether `url` has `{user}` or `{pass}` (as typed or percent-encoded).
pub fn login_in_path(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    ["{user}", "{pass}", "%7buser%7d", "%7bpass%7d"].iter().any(|p| lower.contains(p))
}

/// The link with the login put back where `{user}` and `{pass}` are
/// (percent-encoded). Only for the RTSP client: never stored or logged.
pub fn fill_login<'a>(url: &'a str, username: &str, password: &str) -> Cow<'a, str> {
    if !login_in_path(url) {
        return Cow::Borrowed(url);
    }
    let user = utf8_percent_encode(username, IN_PATH).to_string();
    let pass = utf8_percent_encode(password, IN_PATH).to_string();
    let mut out = url.to_string();
    for (from, to) in [("{user}", &user), ("{pass}", &pass)] {
        out = replace_ignore_case(&out, from, to);
        let encoded = from.replace('{', "%7B").replace('}', "%7D");
        out = replace_ignore_case(&out, &encoded, to);
    }
    Cow::Owned(out)
}

fn replace_ignore_case(s: &str, from: &str, to: &str) -> String {
    let lower = s.to_ascii_lowercase();
    let needle = from.to_ascii_lowercase();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while let Some(found) = lower[i..].find(&needle) {
        out.push_str(&s[i..i + found]);
        out.push_str(to);
        i += found + needle.len();
    }
    out.push_str(&s[i..]);
    out
}

/// Whether `url` itself carries a login (`user:pass@`, or a login key with
/// a real value): such a link must not be kept.
pub fn has_login(url: &str) -> bool {
    let s = split_login(url);
    s.password.is_some() || s.username.is_some()
}

/// `url` for a log line: no login, whether in its authority or its path.
pub fn redact(url: &str) -> String {
    let s = split_login(url);
    s.url.replace(USER, "***").replace(PASS, "***")
}

/// Only `scheme://host:port` of `url`, for a log line about a link whose
/// path may itself be the credential (a UniFi Protect alias, ADR 0056).
pub fn origin(url: &str) -> String {
    let s = split_login(url);
    match url::Url::parse(&s.url) {
        Ok(u) => format!(
            "{}://{}{}/…",
            u.scheme(),
            u.host_str().unwrap_or("?"),
            u.port().map(|p| format!(":{p}")).unwrap_or_default()
        ),
        Err(_) => "(not a link)".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_origin_names_no_path_and_no_login() {
        assert_eq!(origin("rtsp://192.168.1.1:7447/AbCdEf0123456789"), "rtsp://192.168.1.1:7447/…");
        assert_eq!(origin("rtsp://admin:s3cret@10.0.0.5/live0?token=x"), "rtsp://10.0.0.5/…");
        assert_eq!(origin("nonsense"), "(not a link)");
    }

    #[test]
    fn a_login_before_the_host_is_split_off() {
        let s = split_login(" rtsp://admin:s3cret@192.168.1.20:554/Streaming/Channels/101 ");
        assert_eq!(s.url, "rtsp://192.168.1.20:554/Streaming/Channels/101");
        assert_eq!(s.username.as_deref(), Some("admin"));
        assert_eq!(s.password.as_deref(), Some("s3cret"));
        assert!(!s.login_in_path());
    }

    #[test]
    fn percent_encoded_logins_come_out_as_typed() {
        // An '@' and a ':' in the password, as the app encodes them.
        let s = split_login("rtsp://cam%20user:p%40ss%3Aword@10.0.0.5/live0");
        assert_eq!(s.url, "rtsp://10.0.0.5/live0");
        assert_eq!(s.username.as_deref(), Some("cam user"));
        assert_eq!(s.password.as_deref(), Some("p@ss:word"));
        // A user without a password.
        let s = split_login("rtsp://viewer@10.0.0.5/live0");
        assert_eq!(s.username.as_deref(), Some("viewer"));
        assert_eq!(s.password, None);
    }

    #[test]
    fn dahua_queries_stay_as_they_were() {
        let s = split_login("rtsp://admin:pw@10.0.0.9:554/cam/realmonitor?channel=1&subtype=1");
        assert_eq!(s.url, "rtsp://10.0.0.9:554/cam/realmonitor?channel=1&subtype=1");
        assert_eq!(s.password.as_deref(), Some("pw"));
        let none = split_login("rtsp://10.0.0.9:554/cam/realmonitor?channel=1&subtype=1");
        assert_eq!(none.url, "rtsp://10.0.0.9:554/cam/realmonitor?channel=1&subtype=1");
        assert_eq!((none.username, none.password), (None, None));
    }

    #[test]
    fn a_xiongmai_login_in_the_path_becomes_placeholders() {
        let s = split_login("rtsp://192.168.1.10:554/user=admin&password=Xm%2Fpw1&channel=1&stream=0.sdp?real_stream");
        assert_eq!(
            s.url,
            "rtsp://192.168.1.10:554/user={user}&password={pass}&channel=1&stream=0.sdp?real_stream"
        );
        assert_eq!(s.username.as_deref(), Some("admin"));
        assert_eq!(s.password.as_deref(), Some("Xm/pw1"));
        assert!(s.login_in_path());
        // An empty factory password is still a login.
        let s = split_login("rtsp://192.168.1.10/user=admin&password=&channel=1&stream=1.sdp");
        assert_eq!(s.password.as_deref(), Some(""));
        assert_eq!(s.url, "rtsp://192.168.1.10/user={user}&password={pass}&channel=1&stream=1.sdp");
    }

    #[test]
    fn a_login_in_the_query_becomes_placeholders_too() {
        let s = split_login("rtsp://10.0.0.7:10554/tcp/av0_0?usr=admin&pwd=888888");
        assert_eq!(s.url, "rtsp://10.0.0.7:10554/tcp/av0_0?usr={user}&pwd={pass}");
        assert_eq!(s.password.as_deref(), Some("888888"));
        // Both places: the authority's wins.
        let s = split_login("rtsp://a:b@10.0.0.7/live?user=c&password=d");
        assert_eq!((s.username.as_deref(), s.password.as_deref()), (Some("a"), Some("b")));
        assert_eq!(s.url, "rtsp://10.0.0.7/live?user={user}&password={pass}");
    }

    #[test]
    fn a_stored_link_with_placeholders_splits_to_itself() {
        let stored = "rtsp://h:554/user={user}&password={pass}&channel=2&stream=1.sdp";
        let s = split_login(stored);
        assert_eq!(s.url, stored);
        assert_eq!((s.username, s.password), (None, None));
        assert!(!has_login(stored));
    }

    #[test]
    fn the_login_goes_back_encoded_and_only_for_the_client() {
        let stored = "rtsp://h:554/user={user}&password={pass}&channel=1&stream=0.sdp?real_stream";
        assert_eq!(
            fill_login(stored, "admin", "a&b/c d"),
            "rtsp://h:554/user=admin&password=a%26b%2Fc%20d&channel=1&stream=0.sdp?real_stream"
        );
        // As url::Url would have stored it.
        let encoded = "rtsp://h:554/user=%7Buser%7D&password=%7bpass%7d&channel=1";
        assert_eq!(fill_login(encoded, "u", "p"), "rtsp://h:554/user=u&password=p&channel=1");
        // Nothing to fill: the same link.
        assert!(matches!(fill_login("rtsp://h/stream1", "u", "p"), Cow::Borrowed(_)));
    }

    #[test]
    fn logs_never_see_a_login() {
        assert_eq!(redact("rtsp://admin:s3cret@h/stream1"), "rtsp://h/stream1");
        assert_eq!(
            redact("rtsp://h/user=admin&password=s3cret&channel=1"),
            "rtsp://h/user=***&password=***&channel=1"
        );
        assert!(has_login("rtsp://h/user=admin&password=s3cret&channel=1"));
        assert!(has_login("rtsp://admin:pw@h/x"));
        assert!(!has_login("rtsp://h/cam/realmonitor?channel=1&subtype=0"));
    }

    #[test]
    fn a_split_link_never_prints_its_password() {
        let s = split_login("rtsp://admin:s3cret@h/stream1");
        assert!(!format!("{s:?}").contains("s3cret"));
    }
}
