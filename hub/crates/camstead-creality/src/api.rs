//! A Creality K2's camera service (`webrtc_local` on port 8000; go2rtc's
//! `creality` source, MIT, rewritten): its page at `/` (the check that
//! it's there), and `POST /call/webrtc_local`: the offer as base64 of
//! `{"type":"offer","sdp":…}` (`Content-Type: plain/text`), the answer back
//! the same way. The answer's first video codec isn't the one it sends,
//! and a second `fmtp` for one codec (`x-google-…`) trips SDP readers:
//! both are taken out, as go2rtc does.

use std::time::Duration;

use base64::Engine as _;
use serde_json::{Value, json};

pub const PORT: u16 = 8000;
pub const CALL: &str = "/call/webrtc_local";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("not a Creality printer's camera: {0}")]
    NotCreality(String),
    #[error("{0}")]
    Failed(String),
}

fn client(timeout: Duration) -> Result<reqwest::Client, Error> {
    camstead_bridge::http_client(&camstead_bridge::Trust::first_use(), timeout).map_err(Error::Failed)
}

/// `http://host:port`.
pub fn base(host: &str, port: u16) -> String {
    format!("http://{}:{port}", camstead_bridge::endpoint::url_host(host))
}

/// The page the printer serves its camera on names `/call/webrtc_local`.
pub async fn hello(base: &str, timeout: Duration) -> Result<(), Error> {
    let resp = client(timeout)?
        .get(format!("{base}/"))
        .send()
        .await
        .map_err(|e| Error::Failed(camstead_bridge::transport_error(&e)))?;
    if !resp.status().is_success() {
        return Err(Error::NotCreality(format!("its page answered {}", resp.status().as_u16())));
    }
    let page = resp.text().await.map_err(|e| Error::Failed(camstead_bridge::transport_error(&e)))?;
    if page.contains(CALL) {
        Ok(())
    } else {
        Err(Error::NotCreality("its page doesn't call webrtc_local".into()))
    }
}

/// The offer's JSON in base64, as the printer's page sends it.
pub fn wrap(kind: &str, sdp: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(json!({ "type": kind, "sdp": sdp }).to_string())
}

/// The SDP in an answer's base64 JSON.
pub fn unwrap(body: &str) -> Option<String> {
    let raw = base64::engine::general_purpose::STANDARD.decode(body.trim()).ok()?;
    let v: Value = serde_json::from_slice(&raw).ok()?;
    v["sdp"].as_str().map(str::to_string)
}

/// Sends the (complete) offer, returns the printer's answer, fixed.
pub async fn exchange(base: &str, offer: &str, timeout: Duration) -> Result<String, Error> {
    let resp = client(timeout)?
        .post(format!("{base}{CALL}"))
        .header("content-type", "plain/text")
        .body(wrap("offer", offer))
        .send()
        .await
        .map_err(|e| Error::Failed(camstead_bridge::transport_error(&e)))?;
    if !resp.status().is_success() {
        return Err(Error::Failed(format!("the printer answered {}", resp.status().as_u16())));
    }
    let body = resp.text().await.map_err(|e| Error::Failed(camstead_bridge::transport_error(&e)))?;
    let answer = unwrap(&body).ok_or_else(|| Error::Failed("the printer's answer didn't read".into()))?;
    Ok(lan_only(&fix_answer(&answer)))
}

/// go2rtc's fix of the K2's answer: its first media's first payload type
/// out of the `m=` line with its `rtpmap` and `fmtp`, and every `fmtp`
/// carrying `x-google`.
pub fn fix_answer(sdp: &str) -> String {
    let eol = if sdp.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out: Vec<String> = Vec::new();
    let mut media = 0usize;
    let mut skip: Option<String> = None;
    for line in sdp.lines() {
        if let Some(rest) = line.strip_prefix("m=") {
            media += 1;
            if media == 1 {
                let mut f: Vec<&str> = rest.split_whitespace().collect();
                // kind, port, proto, then the payload types.
                if f.len() > 4 {
                    skip = Some(f.remove(3).to_string());
                    out.push(format!("m={}", f.join(" ")));
                    continue;
                }
            }
            out.push(line.to_string());
            continue;
        }
        if media == 1 {
            let attr = line.strip_prefix("a=rtpmap:").or_else(|| line.strip_prefix("a=fmtp:"));
            if let Some(value) = attr
                && (skip.as_deref().is_some_and(|s| value.split_whitespace().next() == Some(s)) || value.contains("x-google"))
            {
                continue;
            }
        }
        out.push(line.to_string());
    }
    let mut s = out.join(eol);
    s.push_str(eol);
    s
}

/// Only candidates on the home network (the printer is there).
pub fn lan_only(sdp: &str) -> String {
    let eol = if sdp.contains("\r\n") { "\r\n" } else { "\n" };
    let mut s: String = sdp
        .lines()
        .filter(|l| {
            let Some(c) = l.strip_prefix("a=candidate:") else { return true };
            c.split_whitespace()
                .nth(4)
                .and_then(|a| a.parse::<std::net::IpAddr>().ok())
                .is_some_and(|ip| camstead_bridge::endpoint::at_home(&ip.to_string()))
        })
        .collect::<Vec<_>>()
        .join(eol);
    s.push_str(eol);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_is_fixed_as_go2rtc_fixes_it() {
        let answer = "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96 102\r\na=rtpmap:96 VP8/90000\r\na=rtpmap:102 H264/90000\r\na=fmtp:102 profile-level-id=42e01f;packetization-mode=1\r\na=fmtp:102 x-google-max-bitrate=2500\r\na=candidate:1 1 udp 2122260223 192.168.1.20 50000 typ host\r\na=candidate:2 1 udp 1686052607 203.0.113.9 50000 typ srflx raddr 192.168.1.20 rport 50000\r\n";
        let fixed = lan_only(&fix_answer(answer));
        assert!(fixed.contains("m=video 9 UDP/TLS/RTP/SAVPF 102\r\n"), "{fixed}");
        assert!(!fixed.contains("VP8") && !fixed.contains("x-google"), "{fixed}");
        assert!(fixed.contains("a=fmtp:102 profile-level-id=42e01f"));
        assert!(fixed.contains("192.168.1.20 50000 typ host") && !fixed.contains("203.0.113.9"));
    }

    #[test]
    fn the_wrapping_round_trips() {
        let w = wrap("offer", "v=0\r\n");
        assert_eq!(unwrap(&w).as_deref(), Some("v=0\r\n"));
        assert_eq!(unwrap("not base64"), None);
    }
}
