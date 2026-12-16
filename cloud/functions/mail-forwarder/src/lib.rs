//! support@mycamstead.com's inbox. SES receives the message (the
//! domain's MX points at SES inbound; a rule in the account's active receipt
//! rule set, prod only), stores the raw MIME in S3 and invokes this. We
//! rewrite the sender headers so the re-send passes SPF/DKIM as our own
//! domain, set Reply-To to the original sender so "Reply" in the support
//! inbox answers them, and send it on. The body is passed through untouched.
//!

/// Where the raw message is, from the SES receipt event (`None`: not one).
pub fn message_id(event: &serde_json::Value) -> Option<&str> {
    event["Records"][0]["ses"]["mail"]["messageId"].as_str()
}

/// SES's virus verdict for the message (`FAIL` messages are dropped).
pub fn virus_failed(event: &serde_json::Value) -> bool {
    event["Records"][0]["ses"]["receipt"]["virusVerdict"]["status"].as_str() == Some("FAIL")
}

/// True when SES marked the inbound message as failing either the virus or
/// spam check.
pub fn spam_or_virus_failed(event: &serde_json::Value) -> bool {
    let receipt = &event["Records"][0]["ses"]["receipt"];
    receipt["virusVerdict"]["status"].as_str() == Some("FAIL")
        || receipt["spamVerdict"]["status"].as_str() == Some("FAIL")
}

fn header_name(h: &str) -> String {
    h.split(':')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

fn header_value(h: &str) -> String {
    let v = h.split_once(':').map(|(_, v)| v).unwrap_or("");
    // Unfold continuation lines.
    v.split(['\r', '\n'])
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The display name of `Name <addr>` (quotes removed), if any.
fn display_name(from: &str) -> Option<String> {
    if from.bytes().filter(|&b| b == b'<').count() != 1
        || from.bytes().filter(|&b| b == b'>').count() != 1
    {
        return None;
    }
    let (name, rest) = from.rsplit_once('<')?;
    if !rest.trim_end().ends_with('>') {
        return None;
    }
    let name: String = name.trim().chars().filter(|c| !c.is_control()).collect();
    let name = name
        .strip_prefix('"')
        .and_then(|n| n.strip_suffix('"'))
        .unwrap_or(&name)
        .replace("\\\"", "\"");
    (!name.is_empty()).then_some(name)
}

/// The From we send as: the sender's name kept, our address.
pub fn rewritten_from(original: &str, our_address: &str) -> String {
    match display_name(original) {
        // An RFC 2047 encoded word can't sit inside quotes; keep it as is.
        Some(name) if name.starts_with("=?") => format!("{name} <{our_address}>"),
        Some(name) => {
            let quoted = name.replace('\\', "\\\\").replace('"', "\\\"");
            format!("\"{quoted} via Camstead support\" <{our_address}>")
        }
        None => format!("Camstead support <{our_address}>"),
    }
}

/// The message with From/Reply-To rewritten and the headers that break once
/// the sender changes removed (Return-Path, Sender, DKIM-Signature).
pub fn rewrite(raw: &[u8], our_address: &str) -> Vec<u8> {
    let split = [&b"\r\n\r\n"[..], &b"\n\n"[..]]
        .iter()
        .filter_map(|sep| raw.windows(sep.len()).position(|w| w == *sep))
        .min()
        .unwrap_or(raw.len());
    let head = String::from_utf8_lossy(&raw[..split]).to_string();
    let body: &[u8] = if split < raw.len() {
        &raw[split..]
    } else {
        b"\r\n\r\n"
    };

    // Logical headers: a line starting with whitespace continues the last.
    let mut headers: Vec<String> = Vec::new();
    for line in head.split('\n') {
        let line = line.trim_end_matches('\r');
        if (line.starts_with(' ') || line.starts_with('\t')) && !headers.is_empty() {
            let last = headers.last_mut().expect("checked");
            last.push_str("\r\n");
            last.push_str(line);
        } else if !line.is_empty() {
            headers.push(line.to_string());
        }
    }

    let original_from = headers
        .iter()
        .find(|h| header_name(h) == "from")
        .map(|h| header_value(h))
        .unwrap_or_default();
    headers.retain(|h| {
        !matches!(
            header_name(h).as_str(),
            "return-path" | "sender" | "dkim-signature" | "reply-to" | "from"
        )
    });
    headers.insert(
        0,
        format!("From: {}", rewritten_from(&original_from, our_address)),
    );
    if !original_from.is_empty() {
        headers.push(format!("Reply-To: {original_from}"));
    }

    let mut out = headers.join("\r\n").into_bytes();
    out.extend_from_slice(body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const US: &str = "support@mycamstead.com";

    fn text(raw: &str) -> String {
        String::from_utf8(rewrite(raw.as_bytes(), US)).unwrap()
    }

    #[test]
    fn from_becomes_ours_and_reply_to_the_sender() {
        let out = text(
            "Return-Path: <alex@example.com>\r\n\
             DKIM-Signature: v=1; a=rsa-sha256; d=example.com;\r\n\tb=abc\r\n\
             From: Alex Doe <alex@example.com>\r\n\
             Reply-To: other@example.com\r\n\
             To: support@mycamstead.com\r\n\
             Subject: Timer bug\r\n\
             \r\n\
             Hello,\r\nthe timer stops.\r\n",
        );
        assert!(
            out.starts_with("From: \"Alex Doe via Camstead support\" <support@mycamstead.com>\r\n")
        );
        assert!(out.contains("\r\nReply-To: Alex Doe <alex@example.com>\r\n\r\nHello,"));
        assert!(!out.contains("Return-Path") && !out.contains("DKIM") && !out.contains("other@"));
        assert!(out.contains("To: support@mycamstead.com\r\nSubject: Timer bug\r\n"));
        assert!(out.ends_with("\r\n\r\nHello,\r\nthe timer stops.\r\n"));
    }

    #[test]
    fn folded_and_quoted_names_and_bare_addresses() {
        let out = text("From: \"Doe, Alex\"\r\n <alex@example.com>\nSubject: x\n\nbody");
        assert!(
            out.starts_with("From: \"Doe, Alex via Camstead support\" <support@mycamstead.com>"),
            "{out}"
        );
        assert!(
            out.contains("Reply-To: \"Doe, Alex\" <alex@example.com>"),
            "{out}"
        );
        assert!(out.ends_with("\n\nbody"));
        let bare = text("From: alex@example.com\r\n\r\nhi");
        assert!(bare.starts_with("From: Camstead support <support@mycamstead.com>\r\n"));
        assert!(bare.contains("Reply-To: alex@example.com\r\n\r\nhi"));
        let encoded = text("From: =?UTF-8?B?w4lyaWNh?= <e@example.com>\r\n\r\nhi");
        assert!(encoded.starts_with("From: =?UTF-8?B?w4lyaWNh?= <support@mycamstead.com>"));
    }

    #[test]
    fn a_body_that_is_not_utf8_is_kept_byte_for_byte() {
        let mut raw = b"From: a@example.com\r\nSubject: s\r\n\r\n".to_vec();
        raw.extend_from_slice(&[0xE9, 0x00, 0xFF, b'\r', b'\n']);
        let out = rewrite(&raw, US);
        assert!(out.ends_with(&[b'\r', b'\n', b'\r', b'\n', 0xE9, 0x00, 0xFF, b'\r', b'\n']));
    }

    #[test]
    fn reads_the_ses_event_and_drops_spam_or_spoofed_brackets() {
        let event = serde_json::json!({ "Records": [{ "ses": {
            "mail": { "messageId": "abc123" },
            "receipt": { "virusVerdict": { "status": "FAIL" } } } }] });
        assert_eq!(message_id(&event), Some("abc123"));
        assert!(virus_failed(&event));
        assert!(spam_or_virus_failed(&event));
        let spam = serde_json::json!({ "Records": [{ "ses": {
            "mail": { "messageId": "s1" },
            "receipt": { "virusVerdict": { "status": "PASS" }, "spamVerdict": { "status": "FAIL" } } } }] });
        assert!(spam_or_virus_failed(&spam));
        assert_eq!(
            rewritten_from("Spoof <a@b.test> <c@d.test>", US),
            "Camstead support <support@mycamstead.com>"
        );
        assert_eq!(message_id(&serde_json::json!({})), None);
    }
}
