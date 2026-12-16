//! Secrets out of messages (ADR 0060 §3, rule 3): a driver's errors can
//! quote what a maker's server answered, and a server can echo a token or
//! an address back. Every message a driver logs or returns goes through
//! [`scrub`] with the account's secrets.

/// `text` with each of `secrets` (three characters or more; shorter ones
/// would garble the message more than they hide) replaced by `***`,
/// as written and percent-encoded, and cut to `max` characters.
pub fn scrub(text: &str, secrets: &[&str], max: usize) -> String {
    let mut out = text.to_string();
    for s in secrets.iter().filter(|s| s.chars().count() >= 3) {
        out = out.replace(s, "***");
        let encoded = percent(s);
        if encoded != *s {
            out = out.replace(&encoded, "***");
        }
    }
    if out.chars().count() > max {
        out = out.chars().take(max).collect::<String>() + "…";
    }
    out
}

fn percent(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_secrets_as_written_and_encoded() {
        let s = scrub("login a@b.c with p@ss w0rd failed (p%40ss%20w0rd)", &["p@ss w0rd", "a@b.c"], 200);
        assert_eq!(s, "login *** with *** failed (***)");
        assert_eq!(scrub("ab and ab", &["ab"], 200), "ab and ab");
        assert_eq!(scrub("0123456789", &[], 4), "0123…");
    }
}
