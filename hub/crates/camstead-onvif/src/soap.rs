//! SOAP 1.2 over HTTP with WS-Security's UsernameToken (PasswordDigest), as
//! ONVIF devices expect, and the small XML helpers the services use.
//!
//! Cameras reject a token whose `Created` time is far from their own clock,
//! so the client signs with the camera's time: [`Client::sync_clock`] reads
//! it (`GetSystemDateAndTime` needs no login) and keeps the difference.
//!
//! Some cameras check HTTP Digest instead of (or as well as) the token:
//! Hikvision's "Digest" and "Digest&ws-username token" modes, Profile T
//! devices. A `401` with a Digest challenge is answered with both from
//! then on (ADR 0051).

use std::sync::Mutex;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use camstead_core::driver::DriverError;
use chrono::{DateTime, TimeDelta, Utc};

use crate::snapshot::{Challenge, digest_authorization_for, parse_challenge, request_uri};

pub const DEVICE: &str = "http://www.onvif.org/ver10/device/wsdl";
pub const MEDIA: &str = "http://www.onvif.org/ver10/media/wsdl";
/// Media 2 (Profile T): H.265 encoders, and cameras without Media 1.
pub const MEDIA2: &str = "http://www.onvif.org/ver20/media/wsdl";
pub const PTZ: &str = "http://www.onvif.org/ver20/ptz/wsdl";
pub const EVENTS: &str = "http://www.onvif.org/ver10/events/wsdl";
pub const SCHEMA: &str = "http://www.onvif.org/ver10/schema";

/// How long one call may take (a pull of events waits longer). The E1 Pro
/// takes ~10 s per call when it's busy.
const CALL_TIMEOUT: Duration = Duration::from_secs(15);
/// `SoapError::Unreachable` for an answer that didn't come in time.
const TIMED_OUT: &str = "timed out";
/// A request to the camera's web server: the E1 Pro's takes up to 18 s for
/// TLS alone while it streams.
const WEB_TIMEOUT: Duration = Duration::from_secs(25);

#[derive(Debug, thiserror::Error)]
pub enum SoapError {
    #[error("camera unreachable: {0}")]
    Unreachable(String),
    #[error("not authorized")]
    NotAuthorized,
    #[error("SOAP fault: {0}")]
    Fault(String),
    #[error("unexpected answer: {0}")]
    Invalid(String),
}

impl From<SoapError> for DriverError {
    fn from(e: SoapError) -> Self {
        match e {
            SoapError::Unreachable(m) => DriverError::Offline(m),
            SoapError::NotAuthorized => DriverError::AuthFailed,
            SoapError::Fault(m) | SoapError::Invalid(m) => DriverError::Other(m),
        }
    }
}

/// `Base64(SHA-1(nonce + created + password))` (WS-Security UsernameToken
/// Profile 1.0).
pub fn password_digest(nonce: &[u8], created: &str, password: &str) -> String {
    let mut ctx = aws_lc_rs::digest::Context::new(&aws_lc_rs::digest::SHA1_FOR_LEGACY_USE_ONLY);
    ctx.update(nonce);
    ctx.update(created.as_bytes());
    ctx.update(password.as_bytes());
    STANDARD.encode(ctx.finish().as_ref())
}

/// Escapes text for an XML element or attribute.
pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Who signs a call: `(nonce, created, username, password)`.
pub type Security<'a> = (&'a [u8], &'a str, &'a str, &'a str);

/// WS-Addressing for a call: `(action, to)`. Subscription managers (pull
/// points) route by them; gSOAP-based cameras answer a bare fault without.
pub type Addressing<'a> = (&'a str, &'a str);

/// The envelope for `body`, signed when `security` is given.
pub fn envelope(body: &str, security: Option<Security>, addressing: Option<Addressing>) -> String {
    let mut header = String::new();
    if let Some((action, to)) = addressing {
        header.push_str(&format!(
            "<wsa:Action>{}</wsa:Action><wsa:To>{}</wsa:To>",
            escape(action),
            escape(to)
        ));
    }
    if let Some((nonce, created, username, password)) = security {
        header.push_str(&format!(
            concat!(
                "<wsse:Security s:mustUnderstand=\"1\" ",
                "xmlns:wsse=\"http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd\" ",
                "xmlns:wsu=\"http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd\">",
                "<wsse:UsernameToken><wsse:Username>{user}</wsse:Username>",
                "<wsse:Password Type=\"http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-username-token-profile-1.0#PasswordDigest\">{digest}</wsse:Password>",
                "<wsse:Nonce EncodingType=\"http://docs.oasis-open.org/wss/2004/01/oasis-200401-soap-message-security-1.0#Base64Binary\">{nonce}</wsse:Nonce>",
                "<wsu:Created>{created}</wsu:Created></wsse:UsernameToken></wsse:Security>"
            ),
            user = escape(username),
            digest = password_digest(nonce, created, password),
            nonce = STANDARD.encode(nonce),
            created = created,
        ));
    }
    let header = if header.is_empty() {
        header
    } else {
        format!("<s:Header>{header}</s:Header>")
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><s:Envelope xmlns:s=\"http://www.w3.org/2003/05/soap-envelope\" \
         xmlns:wsa=\"http://www.w3.org/2005/08/addressing\">{header}<s:Body>{body}</s:Body></s:Envelope>"
    )
}

/// An ONVIF device's SOAP endpoint user. The password stays in memory only.
pub struct Client {
    /// SOAP calls, a connection each.
    soap: reqwest::Client,
    /// The camera's web server (snapshots), connections kept.
    web: reqwest::Client,
    username: String,
    password: String,
    /// Camera clock minus ours.
    offset: Mutex<TimeDelta>,
    /// The camera's last HTTP Digest challenge and how many requests used
    /// its nonce: sent with every call once the camera asked for it.
    digest: Mutex<Option<(Challenge, u32)>>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").field("username", &self.username).finish_non_exhaustive()
    }
}

impl Client {
    pub fn new(username: &str, password: &str) -> Result<Self, SoapError> {
        let built = |b: reqwest::ClientBuilder| b.build().map_err(|e| SoapError::Invalid(e.to_string()));
        // A new connection for every call: the E1 Pro's ONVIF server reads a
        // second request on a kept connection wrongly (it waits ~9 s, then
        // answers `ter:NoProfile` to a GetStreamUri).
        let soap = built(
            reqwest::Client::builder()
                .timeout(CALL_TIMEOUT)
                // Cameras on the home network: self-signed when they're https.
                .tls_danger_accept_invalid_certs(true)
                .pool_max_idle_per_host(0),
        )?;
        let web = built(
            reqwest::Client::builder()
                .timeout(WEB_TIMEOUT)
                .tls_danger_accept_invalid_certs(true)
                // A snapshot redirect needs logging in again (`crate::snapshot`).
                .redirect(reqwest::redirect::Policy::none()),
        )?;
        Ok(Self {
            soap,
            web,
            username: username.to_string(),
            password: password.to_string(),
            offset: Mutex::new(TimeDelta::zero()),
            digest: Mutex::new(None),
        })
    }

    /// The camera asked for HTTP Digest (tests, logs).
    pub fn uses_digest(&self) -> bool {
        self.digest.lock().expect("poisoned").is_some()
    }

    /// The camera's clock minus ours, as last read.
    pub fn clock_offset(&self) -> TimeDelta {
        *self.offset.lock().expect("poisoned")
    }

    /// `Authorization` for a POST to `url` with the camera's challenge, if it
    /// sent one (the nonce count goes up each time).
    fn digest_header(&self, url: &str) -> Option<String> {
        let mut digest = self.digest.lock().expect("poisoned");
        let (challenge, count) = digest.as_mut()?;
        *count += 1;
        let mut cnonce = [0u8; 8];
        aws_lc_rs::rand::fill(&mut cnonce).ok()?;
        digest_authorization_for(
            challenge,
            "POST",
            &self.username,
            &self.password,
            &request_uri(url),
            &hex::encode(cnonce),
            *count,
        )
    }

    /// For the camera's web server (snapshots).
    pub fn http(&self) -> &reqwest::Client {
        &self.web
    }

    pub fn credentials(&self) -> (&str, &str) {
        (&self.username, &self.password)
    }

    /// Reads the camera's clock (no login needed) and signs with it from now
    /// on.
    pub async fn sync_clock(&self, device_url: &str) -> Result<(), SoapError> {
        let body = format!("<GetSystemDateAndTime xmlns=\"{DEVICE}\"/>");
        let raw = self.post(device_url, &envelope(&body, None, None), Duration::from_secs(6)).await?;
        let camera = parse_utc_time(&raw)?;
        let offset = camera.map_or_else(TimeDelta::zero, |t| t - Utc::now());
        *self.offset.lock().expect("poisoned") = offset;
        Ok(())
    }

    /// A signed call; the answer's XML. Asked twice when the first answer
    /// doesn't come in time: a busy camera (the E1 Pro while it streams)
    /// drops one now and then. Every call through here can be repeated.
    pub async fn call(&self, url: &str, body: &str) -> Result<String, SoapError> {
        match self.call_with(url, body, None, CALL_TIMEOUT).await {
            Err(SoapError::Unreachable(why)) if why == TIMED_OUT => self.call_with(url, body, None, CALL_TIMEOUT).await,
            answer => answer,
        }
    }

    /// A signed call with WS-Addressing's `Action` and `To` (a subscription
    /// manager), waiting up to `timeout`.
    pub async fn call_with(&self, url: &str, body: &str, action: Option<&str>, timeout: Duration) -> Result<String, SoapError> {
        let mut nonce = [0u8; 16];
        aws_lc_rs::rand::fill(&mut nonce).map_err(|_| SoapError::Invalid("rng".into()))?;
        let offset = *self.offset.lock().expect("poisoned");
        let created = (Utc::now() + offset).format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let envelope = envelope(
            body,
            Some((&nonce, &created, &self.username, &self.password)),
            action.map(|a| (a, url)),
        );
        self.post(url, &envelope, timeout).await
    }

    async fn post(&self, url: &str, envelope: &str, timeout: Duration) -> Result<String, SoapError> {
        let started = std::time::Instant::now();
        let sent_digest = self.digest_header(url);
        let had_digest = sent_digest.is_some();
        let mut answer = self.post_once(url, envelope, timeout, sent_digest).await?;
        // A Digest challenge: answered once with it (a camera that checks
        // HTTP Digest, or whose nonce ran out). Never without a login (a
        // probe): an empty one would only count as a failed attempt.
        if answer.status == reqwest::StatusCode::UNAUTHORIZED
            && !self.username.is_empty()
            && let Some(challenge) = answer.challenge.take()
            && (!had_digest || challenge.stale || !self.same_nonce(&challenge))
        {
            *self.digest.lock().expect("poisoned") = Some((challenge, 0));
            let auth = self.digest_header(url);
            answer = self.post_once(url, envelope, timeout, auth).await?;
        }
        let result = answer.result();
        tracing::debug!(call = %operation(envelope), took = ?started.elapsed(), ok = result.is_ok(), "ONVIF call");
        result
    }

    fn same_nonce(&self, c: &Challenge) -> bool {
        self.digest
            .lock()
            .expect("poisoned")
            .as_ref()
            .is_some_and(|(old, _)| old.nonce == c.nonce)
    }

    async fn post_once(&self, url: &str, envelope: &str, timeout: Duration, authorization: Option<String>) -> Result<Answer, SoapError> {
        let mut req = self
            .soap
            .post(url)
            .timeout(timeout)
            .header("content-type", "application/soap+xml; charset=utf-8")
            .body(envelope.to_string());
        if let Some(auth) = authorization {
            req = req.header(reqwest::header::AUTHORIZATION, auth);
        }
        let resp = req.send().await.map_err(|e| SoapError::Unreachable(without_url(&e)))?;
        let status = resp.status();
        let challenge = resp
            .headers()
            .get_all(reqwest::header::WWW_AUTHENTICATE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find_map(parse_challenge);
        let text = resp.text().await.map_err(|e| SoapError::Unreachable(without_url(&e)))?;
        Ok(Answer { status, challenge, text })
    }
}

/// What came back for one POST.
struct Answer {
    status: reqwest::StatusCode,
    challenge: Option<Challenge>,
    text: String,
}

impl Answer {
    fn result(self) -> Result<String, SoapError> {
        if let Some(fault) = fault(&self.text) {
            return Err(fault);
        }
        if self.status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(SoapError::NotAuthorized);
        }
        if !self.status.is_success() {
            return Err(SoapError::Fault(format!("HTTP {}", self.status)));
        }
        Ok(self.text)
    }
}

/// reqwest's message without the URL (which can hold a query secret).
fn without_url(e: &reqwest::Error) -> String {
    let kind = if e.is_timeout() {
        TIMED_OUT
    } else if e.is_connect() {
        "connection refused or unreachable"
    } else {
        "request failed"
    };
    kind.to_string()
}

/// A SOAP fault in an answer, if any.
pub fn fault(xml: &str) -> Option<SoapError> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let f = doc.descendants().find(|n| n.tag_name().name() == "Fault")?;
    let codes: Vec<&str> = f
        .descendants()
        .filter(|n| n.tag_name().name() == "Value")
        .filter_map(|n| n.text())
        .collect();
    let reason = f
        .descendants()
        .find(|n| n.tag_name().name() == "Text")
        .and_then(|n| n.text())
        .unwrap_or("")
        .trim()
        .to_string();
    let auth = codes
        .iter()
        .any(|c| c.ends_with("NotAuthorized") || c.ends_with("FailedAuthentication"))
        || reason.to_ascii_lowercase().contains("not authorized");
    if auth {
        return Some(SoapError::NotAuthorized);
    }
    Some(SoapError::Fault(match (codes.last(), reason.is_empty()) {
        (Some(code), false) => format!("{code}: {reason}"),
        (Some(code), true) => code.to_string(),
        (None, _) => reason,
    }))
}

/// The camera's UTC clock from `GetSystemDateAndTimeResponse` (none when it
/// doesn't say).
pub fn parse_utc_time(xml: &str) -> Result<Option<DateTime<Utc>>, SoapError> {
    let doc = parse(xml)?;
    let named = |name: &str| doc.descendants().find(|n| n.is_element() && n.tag_name().name() == name);
    if let Some(utc) = named("UTCDateTime").and_then(date_time) {
        return Ok(Some(utc));
    }
    // No UTC (some cameras give only their local time): local time less
    // the offset its POSIX zone names (`CST-8` is 8 hours east).
    let Some(local) = named("LocalDateTime").and_then(date_time) else {
        return Ok(None);
    };
    let west = named("TZ").and_then(|n| n.text()).and_then(posix_offset_west).unwrap_or(0);
    Ok(Some(local + TimeDelta::seconds(west)))
}

/// A `tt:DateTime` (`Date` and `Time` parts), read as UTC. None for one
/// that isn't a time (Hikvision's `0000-00-00`).
fn date_time(node: roxmltree::Node) -> Option<DateTime<Utc>> {
    let num = |parent: &str, name: &str| -> Option<i64> {
        node.descendants()
            .find(|n| n.tag_name().name() == parent)?
            .children()
            .find(|n| n.tag_name().name() == name)?
            .text()?
            .trim()
            .parse()
            .ok()
    };
    let (y, mo, d) = (num("Date", "Year")?, num("Date", "Month")?, num("Date", "Day")?);
    let (h, mi, s) = (num("Time", "Hour")?, num("Time", "Minute")?, num("Time", "Second")?);
    let text = format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z");
    DateTime::parse_from_rfc3339(&text).ok().map(|t| t.with_timezone(&Utc))
}

/// The standard offset of a POSIX `TZ` value, in seconds west of UTC
/// (`EST5EDT,M3.2.0,M11.1.0` → 18000, `CST-8` → -28800, `<+0330>-3:30` →
/// -12600). Summer time is left out: a few seconds' difference is what
/// matters for signing, and an hour off only on a camera without UTC.
pub fn posix_offset_west(tz: &str) -> Option<i64> {
    let tz = tz.trim();
    // The zone's name: letters, or anything in angle brackets.
    let rest = if let Some(r) = tz.strip_prefix('<') {
        &r[r.find('>')? + 1..]
    } else {
        tz.trim_start_matches(|c: char| c.is_ascii_alphabetic())
    };
    let (sign, rest) = match rest.as_bytes().first()? {
        b'-' => (-1, &rest[1..]),
        b'+' => (1, &rest[1..]),
        b'0'..=b'9' => (1, rest),
        _ => return None,
    };
    let end = rest.find(|c: char| !(c.is_ascii_digit() || c == ':')).unwrap_or(rest.len());
    let mut parts = rest[..end].split(':').map(|p| p.parse::<i64>().ok());
    let hours = parts.next()??;
    let minutes = parts.next().flatten().unwrap_or(0);
    let seconds = parts.next().flatten().unwrap_or(0);
    (hours <= 24).then_some(sign * (hours * 3600 + minutes * 60 + seconds))
}

pub fn parse(xml: &str) -> Result<roxmltree::Document<'_>, SoapError> {
    roxmltree::Document::parse(xml).map_err(|e| SoapError::Invalid(format!("XML: {e}")))
}

/// The first descendant named `local` (any namespace).
pub fn find<'a, 'i>(node: roxmltree::Node<'a, 'i>, local: &str) -> Option<roxmltree::Node<'a, 'i>> {
    node.descendants().find(|n| n.is_element() && n.tag_name().name() == local)
}

/// Every descendant named `local`.
pub fn find_all<'a, 'i: 'a>(node: roxmltree::Node<'a, 'i>, local: &'a str) -> impl Iterator<Item = roxmltree::Node<'a, 'i>> + 'a {
    node.descendants().filter(move |n| n.is_element() && n.tag_name().name() == local)
}

/// The trimmed text of the first descendant named `local`.
pub fn text<'a>(node: roxmltree::Node<'a, '_>, local: &str) -> Option<&'a str> {
    find(node, local).and_then(|n| n.text()).map(str::trim).filter(|t| !t.is_empty())
}

/// The operation an envelope asks for (its body's first element), for logs.
fn operation(envelope: &str) -> &str {
    envelope
        .split_once("<s:Body><")
        .and_then(|(_, rest)| rest.split([' ', '>', '/']).next())
        .unwrap_or("?")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_digest_is_sha1_of_nonce_created_password() {
        // `printf '%s' '0123456789abcdef2026-10-12T16:00:00Zpw' | sha1sum`,
        // in base64: what a camera computes to check it.
        assert_eq!(
            password_digest(b"0123456789abcdef", "2026-10-12T16:00:00Z", "pw"),
            "VSu0HTX287A2cIArT5arn10eUdE="
        );
    }

    #[test]
    fn faults_say_whether_the_login_was_refused() {
        let auth = r#"<?xml version="1.0"?><s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope" xmlns:ter="http://www.onvif.org/ver10/error"><s:Body><s:Fault><s:Code><s:Value>s:Sender</s:Value><s:Subcode><s:Value>ter:NotAuthorized</s:Value></s:Subcode></s:Code><s:Reason><s:Text xml:lang="en">Sender not Authorized</s:Text></s:Reason></s:Fault></s:Body></s:Envelope>"#;
        assert!(matches!(fault(auth), Some(SoapError::NotAuthorized)));
        let other = auth
            .replace("ter:NotAuthorized", "ter:ActionNotSupported")
            .replace("Sender not Authorized", "No PTZ");
        assert!(matches!(fault(&other), Some(SoapError::Fault(m)) if m.contains("ActionNotSupported")));
        assert!(fault("<a/>").is_none());
    }

    #[test]
    fn the_cameras_clock() {
        let xml = r#"<Envelope><Body><GetSystemDateAndTimeResponse><SystemDateAndTime><UTCDateTime><Time><Hour>16</Hour><Minute>5</Minute><Second>9</Second></Time><Date><Year>2026</Year><Month>10</Month><Day>12</Day></Date></UTCDateTime></SystemDateAndTime></GetSystemDateAndTimeResponse></Body></Envelope>"#;
        assert_eq!(parse_utc_time(xml).unwrap().unwrap().to_rfc3339(), "2026-10-12T16:05:09+00:00");
        assert_eq!(parse_utc_time("<a/>").unwrap(), None);
        assert_eq!(escape("<a&'\">"), "&lt;a&amp;&apos;&quot;&gt;");
        // Local time only, in a zone 8 hours east (ONVIF Core's example TZ).
        let local = r#"<Envelope><Body><GetSystemDateAndTimeResponse><SystemDateAndTime><TimeZone><TZ>CST-8</TZ></TimeZone><LocalDateTime><Time><Hour>0</Hour><Minute>5</Minute><Second>9</Second></Time><Date><Year>2026</Year><Month>10</Month><Day>13</Day></Date></LocalDateTime></SystemDateAndTime></GetSystemDateAndTimeResponse></Body></Envelope>"#;
        assert_eq!(parse_utc_time(local).unwrap().unwrap().to_rfc3339(), "2026-10-12T16:05:09+00:00");
        // Hikvision's empty times read as none, not as an error.
        let zero = xml
            .replace("<Year>2026</Year>", "<Year>0</Year>")
            .replace("<Month>10</Month>", "<Month>0</Month>");
        assert_eq!(parse_utc_time(&zero).unwrap(), None);
    }

    #[test]
    fn posix_zones_give_their_offset() {
        assert_eq!(posix_offset_west("EST5EDT,M3.2.0,M11.1.0"), Some(18000));
        assert_eq!(posix_offset_west("CST-8"), Some(-28800));
        assert_eq!(posix_offset_west("<+0330>-3:30"), Some(-12600));
        assert_eq!(posix_offset_west("UTC0"), Some(0));
        assert_eq!(posix_offset_west("GMT+0BST-1,M3.5.0/1,M10.5.0"), Some(0));
        assert_eq!(posix_offset_west("Europe/Paris"), None);
        assert_eq!(posix_offset_west(""), None);
    }
}
