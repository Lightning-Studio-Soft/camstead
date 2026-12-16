//! Secrets out of anything logged or returned (AGENTS.md rule 3): a
//! server's error text can echo the token or password it was sent, and a
//! stream's link can carry a login or a session.

/// `text` with each of `secrets` (four characters or more) as `***`.
pub fn redact(text: &str, secrets: &[&str]) -> String {
    let mut out = text.to_string();
    for s in secrets.iter().filter(|s| s.len() >= 4) {
        out = out.replace(*s, "***");
    }
    out
}

/// A link as logs show it: its scheme, host and port only (paths and
/// queries can be credentials: a session id, a token).
pub fn origin(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    if scheme.is_empty() {
        host.to_string()
    } else {
        format!("{scheme}://{host}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_and_paths_stay_out() {
        assert_eq!(redact("bad token eyJabc.def", &["eyJabc.def", "", "x"]), "bad token ***");
        assert_eq!(origin("rtsp://u:p@10.0.0.2:554/Sms=3.unicast?sid=abc"), "rtsp://10.0.0.2:554");
        assert_eq!(origin("https://ha.local:8123/api/hls/TOKEN/master.m3u8"), "https://ha.local:8123");
        assert_eq!(origin("10.0.0.2"), "10.0.0.2");
    }
}
