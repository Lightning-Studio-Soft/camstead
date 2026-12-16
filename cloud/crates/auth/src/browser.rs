//! Google and Apple sign-in in the system browser, for the desktop apps
//! (ADR 0111, contracts/accounts.md → "Signing in on a computer"). No
//! OAuth secret ships in the app, and Apple works on Windows and Linux.
//!
//! 1. The app listens on `127.0.0.1:<port>`, makes a `state` and a PKCE
//!    verifier, and opens `GET /v1/auth/browser?provider&port&state&challenge`
//!    (the verifier's S256 challenge).
//! 2. That seals a **ticket** (HMAC, [`TICKET_SECS`]) over the four and a
//!    random nonce, and answers Google's page (Google Identity Services
//!    with the web client and the nonce) or a redirect to Apple's (the
//!    Services ID, `form_post` back here, the ticket as Apple's `state`).
//! 3. The provider's ID token comes back here (`POST …/google` from the
//!    page, `POST …/apple` from Apple). Its audience is that one client
//!    and its nonce the ticket's. It becomes a one-time **code** (256 bits,
//!    stored hashed, [`CODE_SECS`], bound to the challenge), and the browser
//!    is sent to `http://127.0.0.1:<port>/callback?state&code`: the only
//!    place this module ever redirects to, besides Apple's own page.
//! 4. The app checks the state, swaps the code and its verifier for a
//!    session (`POST …/exchange`) and sends the browser to `…/done`.
//!
//! The pages are HTML with a strict Content Security Policy: no script
//! but the one inline script of Google's page (allowed by its hash) and
//! Google's own. Tokens and codes are never logged.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use aws_lc_rs::{digest, hmac};
use aws_sdk_dynamodb::types::ReturnValue;
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use camstead_aws::ddb;
use camstead_domain::auth::{BrowserExchangeRequest, BrowserProvidersResponse, Provider};
use camstead_platform::body::{Body, Response, json};
use camstead_platform::error::{ApiError, ErrorCode};
use camstead_platform::i18n::Bundle;
use camstead_platform::ids::{ct_eq, random_token, sha256_hex};
use http::{HeaderValue, StatusCode, header};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, Serialize};

use crate::handlers::{C, R, Verified, sign_in};
use crate::oidc::OidcVerifier;
use crate::profile::IdentityKey;
use crate::state::AuthState;

/// How long the page's ticket lasts: the person signs in with Google or
/// Apple meanwhile.
pub const TICKET_SECS: i64 = 600;
/// How long the app has to swap a code (it does so at once).
pub const CODE_SECS: i64 = 120;
/// Per IP and hour: pages opened, returns from Google or Apple, swaps.
const PAGES_PER_HOUR: u32 = 60;
const RETURNS_PER_HOUR: u32 = 60;
const EXCHANGES_PER_HOUR: u32 = 60;
const HOUR: i64 = 3600;
/// Google Identity Services' script, and Apple's authorization page.
pub const GIS_CLIENT: &str = "https://accounts.google.com/gsi/client";
pub const APPLE_AUTHORIZE: &str = "https://appleid.apple.com/auth/authorize";
/// A ticket longer than this isn't one of ours.
const MAX_TICKET: usize = 1024;

/// The two providers a computer signs in with in the browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Idp {
    Google,
    Apple,
}

impl Idp {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "google" => Some(Idp::Google),
            "apple" => Some(Idp::Apple),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Idp::Google => "google",
            Idp::Apple => "apple",
        }
    }
}

/// One provider's client for the browser: Google's web client or Apple's
/// Services ID, with a verifier whose only audience is that client.
pub struct BrowserClient {
    pub client_id: String,
    pub verifier: Arc<OidcVerifier>,
}

/// What the browser sign-in runs with, built once per process.
pub struct BrowserSignIn {
    /// The API's origin (`https://api.mycamstead.com`): Apple sends the
    /// person back to `<origin>/v1/auth/browser/apple`.
    origin: String,
    google: Option<BrowserClient>,
    apple: Option<BrowserClient>,
    /// Seals tickets; derived from a server secret (the OTP pepper).
    key: hmac::Key,
}

impl BrowserSignIn {
    /// `secret` is a server secret (SSM `auth/otp_pepper`): the ticket key
    /// is derived from it, so no new secret is needed. A provider without
    /// a client id is off; Apple is also off without an origin.
    pub fn new(
        origin: &str,
        google: Option<BrowserClient>,
        apple: Option<BrowserClient>,
        secret: &str,
    ) -> Self {
        let origin = origin.trim().trim_end_matches('/').to_string();
        let has_origin = origin.starts_with("https://") || origin.starts_with("http://");
        let mut seed = b"camstead/browser-ticket/v1\0".to_vec();
        seed.extend_from_slice(secret.as_bytes());
        let derived = digest::digest(&digest::SHA256, &seed);
        Self {
            origin,
            google: google.filter(|c| !c.client_id.trim().is_empty()),
            apple: apple.filter(|c| has_origin && !c.client_id.trim().is_empty()),
            key: hmac::Key::new(hmac::HMAC_SHA256, derived.as_ref()),
        }
    }

    /// Nothing offered (tests, a server without the clients).
    pub fn off() -> Self {
        Self::new("", None, None, "")
    }

    /// The providers offered here, Google first.
    pub fn offered(&self) -> Vec<Provider> {
        let mut out = Vec::new();
        if self.google.is_some() {
            out.push(Provider::Google);
        }
        if self.apple.is_some() {
            out.push(Provider::Apple);
        }
        out
    }

    pub fn client(&self, idp: Idp) -> Option<&BrowserClient> {
        match idp {
            Idp::Google => self.google.as_ref(),
            Idp::Apple => self.apple.as_ref(),
        }
    }

    /// Where Apple posts its answer (the Services ID's return URL).
    pub fn apple_return_url(&self) -> String {
        format!("{}/v1/auth/browser/apple", self.origin)
    }

    /// `<payload>.<tag>`, both base64url: the ticket and its HMAC-SHA256.
    pub fn seal(&self, t: &Ticket) -> String {
        let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(t).unwrap_or_default());
        let tag = hmac::sign(&self.key, payload.as_bytes());
        format!("{payload}.{}", URL_SAFE_NO_PAD.encode(tag.as_ref()))
    }

    /// The ticket, if it is ours (constant-time check), for `idp`, still
    /// valid at `now` and well formed.
    pub fn open(&self, raw: &str, idp: Idp, now: i64) -> Option<Ticket> {
        if raw.len() > MAX_TICKET {
            return None;
        }
        let (payload, tag) = raw.split_once('.')?;
        let tag = URL_SAFE_NO_PAD.decode(tag).ok()?;
        hmac::verify(&self.key, payload.as_bytes(), &tag).ok()?;
        let t: Ticket = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()?;
        (t.idp == idp && t.exp >= now && t.well_formed()).then_some(t)
    }

    /// Apple's authorization page for a ticket: `form_post` back here,
    /// with the name and email, the ticket as Apple's `state`.
    pub fn apple_authorize_url(&self, client_id: &str, ticket: &str, nonce: &str) -> String {
        let return_url = self.apple_return_url();
        let q = [
            ("client_id", client_id),
            ("redirect_uri", return_url.as_str()),
            ("response_type", "code id_token"),
            ("scope", "name email"),
            ("response_mode", "form_post"),
            ("state", ticket),
            ("nonce", nonce),
        ]
        .iter()
        .map(|(k, v)| format!("{k}={}", utf8_percent_encode(v, QUERY)))
        .collect::<Vec<_>>()
        .join("&");
        format!("{APPLE_AUTHORIZE}?{q}")
    }
}

/// Percent-encodes all but RFC 3986's unreserved characters.
const QUERY: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

/// What the page's ticket binds: the provider, the app's port, state and
/// challenge, the nonce the ID token must carry, and the expiry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ticket {
    #[serde(rename = "p")]
    pub idp: Idp,
    pub port: u16,
    #[serde(rename = "s")]
    pub state: String,
    #[serde(rename = "c")]
    pub challenge: String,
    #[serde(rename = "n")]
    pub nonce: String,
    #[serde(rename = "e")]
    pub exp: i64,
}

impl Ticket {
    fn well_formed(&self) -> bool {
        valid_port(self.port)
            && valid_state(&self.state)
            && valid_challenge(&self.challenge)
            && !self.nonce.is_empty()
            && b64url_chars(&self.nonce)
    }
}

fn b64url_chars(s: &str) -> bool {
    s.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The app's port: not a system one.
pub fn valid_port(port: u16) -> bool {
    port >= 1024
}

/// 20 to 128 base64url characters (the app sends 43).
pub fn valid_state(s: &str) -> bool {
    (20..=128).contains(&s.len()) && b64url_chars(s)
}

/// An S256 challenge: 43 base64url characters.
pub fn valid_challenge(s: &str) -> bool {
    s.len() == 43 && b64url_chars(s)
}

/// A code this module made: 43 base64url characters (256 bits).
pub fn valid_code(s: &str) -> bool {
    s.len() == 43 && b64url_chars(s)
}

/// A PKCE verifier (RFC 7636 §4.1): 43 to 128 unreserved characters.
pub fn valid_verifier(s: &str) -> bool {
    (43..=128).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
}

/// The S256 challenge of `verifier` (RFC 7636 §4.2).
pub fn challenge_of(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, verifier.as_bytes()))
}

/// Where a code goes: the app's listener on this computer's loopback
/// address. The port and state come from a sealed ticket; nothing else is
/// ever a redirect target.
pub fn callback_url(port: u16, state: &str, code: &str) -> String {
    format!("http://127.0.0.1:{port}/callback?state={state}&code={code}")
}

/// The person closed Apple's page: the app stops waiting.
pub fn cancelled_url(port: u16, state: &str) -> String {
    format!("http://127.0.0.1:{port}/callback?state={state}&error=cancelled")
}

/// The page's address, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageRequest {
    pub idp: Idp,
    pub port: u16,
    pub state: String,
    pub challenge: String,
}

#[derive(Debug, Default, Deserialize)]
struct PageQuery {
    provider: Option<String>,
    port: Option<String>,
    state: Option<String>,
    challenge: Option<String>,
}

/// The page's query, or `None` when any part isn't what the app sends.
pub fn page_request(query: &str) -> Option<PageRequest> {
    let q: PageQuery = serde_urlencoded::from_str(query).ok()?;
    let idp = Idp::parse(q.provider.as_deref()?)?;
    let port: u16 = q.port.as_deref()?.parse().ok()?;
    let state = q.state?;
    let challenge = q.challenge?;
    (valid_port(port) && valid_state(&state) && valid_challenge(&challenge)).then_some(
        PageRequest {
            idp,
            port,
            state,
            challenge,
        },
    )
}

// ---- pages ----------------------------------------------------------------

/// What a page tells the person, with a headline and one line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    /// The app signed in (`done?result=done`).
    Done,
    /// The app had a code but couldn't sign in, or the provider's token
    /// didn't check out.
    Failed,
    /// The person closed Apple's page.
    Cancelled,
    /// A ticket that ended, or a hand-off the app wasn't waiting for.
    Expired,
    /// An address the app didn't make.
    Invalid,
    /// That provider isn't set up on this server.
    Unavailable,
    TooMany,
}

impl Notice {
    /// From `done?result=…` (what the app's listener says).
    pub fn from_result(s: &str) -> Option<Self> {
        match s {
            "done" => Some(Notice::Done),
            "failed" => Some(Notice::Failed),
            "cancelled" => Some(Notice::Cancelled),
            "expired" => Some(Notice::Expired),
            _ => None,
        }
    }

    fn keys(self) -> (&'static str, &'static str) {
        match self {
            Notice::Done => ("doneTitle", "doneLine"),
            Notice::Failed => ("failedTitle", "failedLine"),
            Notice::Cancelled => ("cancelledTitle", "cancelledLine"),
            Notice::Expired => ("expiredTitle", "expiredLine"),
            Notice::Invalid => ("invalidTitle", "invalidLine"),
            Notice::Unavailable => ("unavailableTitle", "unavailableLine"),
            Notice::TooMany => ("tooManyTitle", "tooManyLine"),
        }
    }
}

fn bundle() -> &'static Bundle {
    static BUNDLE: OnceLock<Bundle> = OnceLock::new();
    BUNDLE.get_or_init(|| {
        Bundle::from_sources(camstead_platform::i18n_sources!("../browser", ["en"]))
    })
}

fn text(locale: &str, key: &str) -> String {
    bundle().text(locale, key, &BTreeMap::new())
}

/// The pages' one style sheet, allowed by its hash. The default theme's
/// teal and neutrals, light and dark (like the sign-in email).
const STYLE: &str = r#":root{color-scheme:light dark;--bg:#F4F8F7;--card:#FFFFFF;--ink:#10201E;--muted:#4B5F5C;--line:#D8E2E0;--accent:#0D9488;--on-accent:#FFFFFF}
@media (prefers-color-scheme:dark){:root{--bg:#0B1514;--card:#13201F;--ink:#E6F0EE;--muted:#9FB3AF;--line:#22322F;--accent:#2DD4BF;--on-accent:#06201D}}
*{box-sizing:border-box}
[hidden]{display:none!important}
html,body{margin:0;min-height:100%;background:var(--bg);color:var(--ink)}
body{display:flex;align-items:center;justify-content:center;min-height:100vh;padding:24px 16px;font:16px/1.5 system-ui,-apple-system,"Segoe UI",Roboto,"Noto Sans",sans-serif}
main{width:100%;max-width:400px;padding:32px 24px;text-align:center;background:var(--card);border:1px solid var(--line);border-radius:20px}
.mark{display:flex;align-items:center;justify-content:center;width:56px;height:56px;margin:0 auto 16px;border-radius:16px;background:var(--accent);color:var(--on-accent)}
.mark svg{width:30px;height:30px;fill:currentColor}
h1{margin:0 0 8px;font-size:22px;line-height:1.3}
p{margin:0;color:var(--muted)}
#button{display:flex;justify-content:center;min-height:44px;margin-top:24px}
#status{margin-top:16px}
#status:empty{display:none}"#;

/// A camera, drawn inline (no image to fetch).
const MARK: &str = r#"<div class="mark" aria-hidden="true"><svg viewBox="0 0 24 24"><path d="M4 7a3 3 0 0 1 3-3h7a3 3 0 0 1 3 3v1.2l3.4-2a1 1 0 0 1 1.6.8v10a1 1 0 0 1-1.6.8l-3.4-2V17a3 3 0 0 1-3 3H7a3 3 0 0 1-3-3z"/></svg></div>"#;

/// Google's page script, allowed by its hash: loads Google Identity
/// Services, shows Google's button and posts the ID token back here with
/// the ticket (a top-level form post, not a fetch).
const GOOGLE_SCRIPT: &str = r#"(function () {
  var m = document.getElementById('cs');
  var status = document.getElementById('status');
  var form = document.getElementById('handoff');
  var button = document.getElementById('button');
  var sent = false;
  function handOff(credential) {
    if (sent || !credential) return;
    sent = true;
    form.elements.credential.value = credential;
    button.hidden = true;
    status.textContent = m.dataset.returning;
    form.submit();
  }
  var dark = window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches;
  var s = document.createElement('script');
  s.src = 'https://accounts.google.com/gsi/client';
  s.async = true;
  s.onerror = function () { status.textContent = m.dataset.failed; };
  s.onload = function () {
    google.accounts.id.initialize({
      client_id: m.dataset.client,
      nonce: m.dataset.nonce,
      ux_mode: 'popup',
      auto_select: false,
      callback: function (r) { handOff(r && r.credential); }
    });
    google.accounts.id.renderButton(button, {
      type: 'standard',
      theme: dark ? 'filled_black' : 'outline',
      size: 'large',
      text: 'continue_with',
      shape: 'pill',
      logo_alignment: 'center',
      width: 280,
      locale: document.documentElement.lang
    });
  };
  document.head.appendChild(s);
})();"#;

/// `'sha256-…'` of an inline script or style, for the CSP.
pub fn csp_hash(source: &str) -> String {
    format!(
        "'sha256-{}'",
        STANDARD.encode(digest::digest(&digest::SHA256, source.as_bytes()))
    )
}

fn style_hash() -> &'static str {
    static HASH: OnceLock<String> = OnceLock::new();
    HASH.get_or_init(|| csp_hash(STYLE))
}

fn script_hash() -> &'static str {
    static HASH: OnceLock<String> = OnceLock::new();
    HASH.get_or_init(|| csp_hash(GOOGLE_SCRIPT))
}

/// Escapes text for HTML content and double-quoted attributes.
pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn document(locale: &str, title: &str, body: &str) -> String {
    format!(
        "<!doctype html>\n<html lang=\"{lang}\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <meta name=\"robots\" content=\"noindex\">\n<title>{title}</title>\n\
         <style>{STYLE}</style>\n</head>\n<body>\n{body}\n</body>\n</html>\n",
        lang = esc(locale),
        title = esc(title),
    )
}

/// A page with a headline and one line.
pub fn notice_html(notice: Notice, locale: &str) -> String {
    let (title, line) = notice.keys();
    let (title, line) = (text(locale, title), text(locale, line));
    document(
        locale,
        &title,
        &format!(
            "<main>{MARK}<h1>{}</h1><p>{}</p></main>",
            esc(&title),
            esc(&line)
        ),
    )
}

/// The CSP of a page without script.
pub fn notice_csp() -> String {
    format!(
        "default-src 'none'; style-src {}; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        style_hash()
    )
}

/// Google's page: Google's button, the ticket in the hand-off form.
pub fn google_html(locale: &str, client_id: &str, nonce: &str, ticket: &str) -> String {
    let title = text(locale, "googleTitle");
    let body = format!(
        "<main id=\"cs\" data-client=\"{client}\" data-nonce=\"{nonce}\" data-returning=\"{returning}\" data-failed=\"{failed}\">\
         {MARK}<h1>{title}</h1><p>{line}</p>\
         <div id=\"button\"></div>\
         <noscript><p>{noscript}</p></noscript>\
         <p id=\"status\" role=\"status\" aria-live=\"polite\"></p>\
         <form id=\"handoff\" method=\"post\" action=\"/v1/auth/browser/google\">\
         <input type=\"hidden\" name=\"ticket\" value=\"{ticket}\">\
         <input type=\"hidden\" name=\"credential\" value=\"\"></form>\
         </main>\n<script>{GOOGLE_SCRIPT}</script>",
        client = esc(client_id),
        nonce = esc(nonce),
        returning = esc(&text(locale, "returning")),
        failed = esc(&text(locale, "googleFailed")),
        title = esc(&title),
        line = esc(&text(locale, "googleLine")),
        noscript = esc(&text(locale, "googleNoScript")),
        ticket = esc(ticket),
    );
    document(locale, &title, &body)
}

/// Google's page's CSP: its own script by hash, Google Identity Services'
/// script, frames and style sheet (Google's list), and forms only to this
/// origin and the app's loopback port (Chrome checks a form's redirects
/// against it too). Styles are `'unsafe-inline'` here: Google's script
/// styles its button inline, and with only hashes Chromium refused those
/// styles and the button fell apart (docs/qa/2026-10-27-browser-sign-in).
/// A hash beside it would make browsers ignore `'unsafe-inline'`. Scripts
/// stay as strict.
pub fn google_csp(port: u16) -> String {
    format!(
        "default-src 'none'; script-src {script} {GIS_CLIENT}; \
         style-src 'unsafe-inline' https://accounts.google.com/gsi/style; \
         frame-src https://accounts.google.com/gsi/; connect-src https://accounts.google.com/gsi/; \
         form-action 'self' http://127.0.0.1:{port}; base-uri 'none'; frame-ancestors 'none'",
        script = script_hash(),
    )
}

fn html_response(status: StatusCode, html: String, csp: &str, google: bool) -> Response {
    let mut resp = http::Response::new(Body::Full(html.into()));
    *resp.status_mut() = status;
    let h = resp.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    if let Ok(v) = HeaderValue::from_str(csp) {
        h.insert(header::CONTENT_SECURITY_POLICY, v);
    }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert("x-robots-tag", HeaderValue::from_static("noindex"));
    // Google's button wants this page's origin (never its address: the
    // state and challenge stay here); its popup needs the opener.
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static(if google {
            "strict-origin-when-cross-origin"
        } else {
            "no-referrer"
        }),
    );
    h.insert(
        "cross-origin-opener-policy",
        HeaderValue::from_static(if google {
            "same-origin-allow-popups"
        } else {
            "same-origin"
        }),
    );
    resp
}

/// A notice page with `status`.
pub fn notice_response(notice: Notice, locale: &str, status: StatusCode) -> Response {
    html_response(status, notice_html(notice, locale), &notice_csp(), false)
}

/// `303 See Other` to `location` (the app's loopback listener or Apple).
fn redirect(location: &str) -> Response {
    let mut resp = http::Response::new(Body::Empty);
    *resp.status_mut() = StatusCode::SEE_OTHER;
    let h = resp.headers_mut();
    if let Ok(v) = HeaderValue::from_str(location) {
        h.insert(header::LOCATION, v);
    }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    resp
}

// ---- handlers -------------------------------------------------------------

/// Why a browser route answers a notice page instead.
struct Refused {
    notice: Notice,
    status: StatusCode,
    code: &'static str,
}

impl Refused {
    fn new(notice: Notice, status: StatusCode, code: &'static str) -> Self {
        Self {
            notice,
            status,
            code,
        }
    }
}

impl From<ApiError> for Refused {
    fn from(e: ApiError) -> Self {
        let notice = match e.code {
            ErrorCode::RateLimited => Notice::TooMany,
            _ => Notice::Failed,
        };
        let status = if e.status().is_server_error() || e.code == ErrorCode::RateLimited {
            e.status()
        } else {
            StatusCode::BAD_REQUEST
        };
        Self::new(notice, status, e.code.as_str())
    }
}

fn answer(ctx: &C, out: Result<Response, Refused>) -> R {
    Ok(match out {
        Ok(resp) => resp,
        Err(r) => {
            if r.status.is_server_error() {
                tracing::error!(code = r.code, "browser sign-in failed");
            } else {
                tracing::info!(
                    code = r.code,
                    status = r.status.as_u16(),
                    "browser sign-in refused"
                );
            }
            notice_response(r.notice, ctx.locale(), r.status)
        }
    })
}

fn now(ctx: &C) -> i64 {
    ctx.state.clock.now_secs()
}

fn form<T: for<'de> Deserialize<'de>>(ctx: &C) -> Result<T, Refused> {
    let urlencoded = ctx
        .header(header::CONTENT_TYPE.as_str())
        .is_some_and(|ct| ct.starts_with("application/x-www-form-urlencoded"));
    if !urlencoded {
        return Err(Refused::new(
            Notice::Failed,
            StatusCode::BAD_REQUEST,
            "bad_request",
        ));
    }
    serde_urlencoded::from_bytes(ctx.req.body())
        .map_err(|_| Refused::new(Notice::Failed, StatusCode::BAD_REQUEST, "bad_request"))
}

/// `GET /v1/auth/browser?provider&port&state&challenge`: Google's page, or
/// a redirect to Apple's.
pub async fn page(ctx: C) -> R {
    let out = page_inner(&ctx).await;
    answer(&ctx, out)
}

async fn page_inner(ctx: &C) -> Result<Response, Refused> {
    let st = &ctx.state;
    let req = page_request(ctx.raw_query())
        .ok_or_else(|| Refused::new(Notice::Invalid, StatusCode::BAD_REQUEST, "bad_request"))?;
    let client = st
        .browser
        .client(req.idp)
        .ok_or_else(|| Refused::new(Notice::Unavailable, StatusCode::NOT_FOUND, "not_found"))?;
    let t = now(ctx);
    st.rate
        .hit("browser_page", ctx.source_ip(), PAGES_PER_HOUR, HOUR, t)
        .await?;
    let ticket = Ticket {
        idp: req.idp,
        port: req.port,
        state: req.state,
        challenge: req.challenge,
        nonce: random_token(16),
        exp: t + TICKET_SECS,
    };
    let sealed = st.browser.seal(&ticket);
    Ok(match req.idp {
        Idp::Google => html_response(
            StatusCode::OK,
            google_html(ctx.locale(), &client.client_id, &ticket.nonce, &sealed),
            &google_csp(ticket.port),
            true,
        ),
        Idp::Apple => redirect(&st.browser.apple_authorize_url(
            &client.client_id,
            &sealed,
            &ticket.nonce,
        )),
    })
}

/// `GET /v1/auth/browser/providers`.
pub async fn providers(ctx: C) -> R {
    let mut resp = json(&BrowserProvidersResponse {
        providers: ctx.state.browser.offered(),
    })?;
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=300"),
    );
    Ok(resp)
}

/// `GET /v1/auth/browser/done?result=done|failed|cancelled|expired`: where
/// the app's listener sends the browser last.
pub async fn done(ctx: C) -> R {
    #[derive(Deserialize)]
    struct Q {
        result: Option<String>,
    }
    let notice = ctx
        .query::<Q>()
        .ok()
        .and_then(|q| q.result)
        .and_then(|r| Notice::from_result(&r))
        .unwrap_or(Notice::Invalid);
    Ok(notice_response(notice, ctx.locale(), StatusCode::OK))
}

#[derive(Deserialize)]
struct GoogleReturn {
    #[serde(default)]
    credential: String,
    #[serde(default)]
    ticket: String,
}

/// `POST /v1/auth/browser/google` (form: `credential`, `ticket`), from
/// Google's page.
pub async fn google_return(ctx: C) -> R {
    let out = google_inner(&ctx).await;
    answer(&ctx, out)
}

async fn google_inner(ctx: &C) -> Result<Response, Refused> {
    let st = &ctx.state;
    let f: GoogleReturn = form(ctx)?;
    let t = now(ctx);
    st.rate
        .hit("browser_return", ctx.source_ip(), RETURNS_PER_HOUR, HOUR, t)
        .await?;
    let client = st
        .browser
        .client(Idp::Google)
        .ok_or_else(|| Refused::new(Notice::Unavailable, StatusCode::NOT_FOUND, "not_found"))?;
    let ticket = st
        .browser
        .open(&f.ticket, Idp::Google, t)
        .ok_or_else(|| Refused::new(Notice::Expired, StatusCode::BAD_REQUEST, "expired"))?;
    let token = client.verifier.verify(&f.credential, t).await?;
    check_nonce(token.nonce.as_deref(), &ticket)?;
    let id = Verified {
        key: IdentityKey::Google(token.sub),
        email: token.email.filter(|_| token.email_verified),
        display_name: token.name.map(|n| n.chars().take(40).collect()),
        apple_refresh_token: None,
        apple_refresh_client: None,
    };
    let code = store_code(st, &ticket, &id, t).await?;
    tracing::info!(provider = "google", "browser sign-in handed to the app");
    Ok(redirect(&callback_url(ticket.port, &ticket.state, &code)))
}

#[derive(Deserialize)]
struct AppleReturn {
    #[serde(default)]
    state: String,
    code: Option<String>,
    id_token: Option<String>,
    /// JSON with the person's name, the first time only.
    user: Option<String>,
    error: Option<String>,
}

/// `POST /v1/auth/browser/apple`: Apple's `form_post` (the Services ID's
/// return URL).
pub async fn apple_return(ctx: C) -> R {
    let out = apple_inner(&ctx).await;
    answer(&ctx, out)
}

async fn apple_inner(ctx: &C) -> Result<Response, Refused> {
    let st = &ctx.state;
    let f: AppleReturn = form(ctx)?;
    let t = now(ctx);
    st.rate
        .hit("browser_return", ctx.source_ip(), RETURNS_PER_HOUR, HOUR, t)
        .await?;
    let client = st
        .browser
        .client(Idp::Apple)
        .ok_or_else(|| Refused::new(Notice::Unavailable, StatusCode::NOT_FOUND, "not_found"))?;
    let ticket = st
        .browser
        .open(&f.state, Idp::Apple, t)
        .ok_or_else(|| Refused::new(Notice::Expired, StatusCode::BAD_REQUEST, "expired"))?;
    if let Some(error) = f.error.as_deref() {
        if error == "user_cancelled_authorize" {
            tracing::info!(provider = "apple", "browser sign-in cancelled");
            return Ok(redirect(&cancelled_url(ticket.port, &ticket.state)));
        }
        return Err(Refused::new(
            Notice::Failed,
            StatusCode::BAD_REQUEST,
            "provider_error",
        ));
    }
    let id_token = f.id_token.as_deref().unwrap_or_default();
    let token = client.verifier.verify(id_token, t).await?;
    check_nonce(token.nonce.as_deref(), &ticket)?;
    // Kept only so deleting the account can revoke the sign-in with Apple.
    let mut refresh = None;
    if let (Some(apple), Some(code)) = (&st.apple_client, f.code.as_deref())
        && !code.is_empty()
    {
        refresh = apple
            .exchange_web_code(&client.client_id, &st.browser.apple_return_url(), code, t)
            .await
            .unwrap_or_else(|e| {
                tracing::warn!(code = e.code.as_str(), "apple web code exchange failed");
                None
            });
    }
    let id = Verified {
        key: IdentityKey::Apple(token.sub),
        email: token.email.filter(|_| token.email_verified),
        display_name: f.user.as_deref().and_then(apple_user_name),
        apple_refresh_client: refresh.as_ref().map(|_| client.client_id.clone()),
        apple_refresh_token: refresh,
    };
    let code = store_code(st, &ticket, &id, t).await?;
    tracing::info!(provider = "apple", "browser sign-in handed to the app");
    Ok(redirect(&callback_url(ticket.port, &ticket.state, &code)))
}

fn check_nonce(token_nonce: Option<&str>, ticket: &Ticket) -> Result<(), Refused> {
    if token_nonce.is_some_and(|n| ct_eq(n, &ticket.nonce)) {
        Ok(())
    } else {
        Err(Refused::new(
            Notice::Failed,
            StatusCode::BAD_REQUEST,
            "invalid_token",
        ))
    }
}

/// The name in Apple's `user` field (`{"name":{"firstName","lastName"}}`),
/// trimmed to 40 characters like the app's.
pub fn apple_user_name(user: &str) -> Option<String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Name {
        first_name: Option<String>,
        last_name: Option<String>,
    }
    #[derive(Deserialize)]
    struct User {
        name: Option<Name>,
    }
    let name = serde_json::from_str::<User>(user).ok()?.name?;
    let full = [name.first_name, name.last_name]
        .into_iter()
        .flatten()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let full: String = full.chars().take(40).collect();
    (!full.is_empty()).then_some(full)
}

// ---- codes ----------------------------------------------------------------

/// `BROWSER#<sha256(code)>` / `BROWSER` in the identity table.
fn code_key(code: &str) -> ddb::Item {
    ddb::key(format!("BROWSER#{}", sha256_hex(code)), "BROWSER")
}

/// Stores the verified identity under a new one-time code bound to the
/// ticket's challenge, and returns the code.
async fn store_code(
    st: &AuthState,
    ticket: &Ticket,
    id: &Verified,
    now: i64,
) -> Result<String, ApiError> {
    let (idp, sub) = match &id.key {
        IdentityKey::Google(s) => ("google", s),
        IdentityKey::Apple(s) => ("apple", s),
        _ => return Err(ApiError::internal("browser sign-in: not Google or Apple")),
    };
    let code = random_token(32);
    let mut item = code_key(&code);
    item.insert("idp".into(), ddb::s(idp));
    item.insert("sub".into(), ddb::s(sub));
    if let Some(e) = &id.email {
        item.insert("email".into(), ddb::s(e));
    }
    if let Some(n) = &id.display_name {
        item.insert("displayName".into(), ddb::s(n));
    }
    if let Some(r) = &id.apple_refresh_token {
        item.insert("appleRefreshToken".into(), ddb::s(r));
    }
    if let Some(c) = &id.apple_refresh_client {
        item.insert("appleRefreshClient".into(), ddb::s(c));
    }
    item.insert("challenge".into(), ddb::s(&ticket.challenge));
    item.insert("expiresAt".into(), ddb::n(now + CODE_SECS));
    item.insert(ddb::TTL.into(), ddb::n(now + CODE_SECS + HOUR));
    st.ddb
        .put_item()
        .table_name(&st.tables.identity)
        .set_item(Some(item))
        .condition_expression("attribute_not_exists(pk)")
        .send()
        .await
        .map_err(ddb::sdk_err("put browser code"))?;
    Ok(code)
}

fn invalid_code() -> ApiError {
    ApiError::new(ErrorCode::InvalidCode)
}

/// `POST /v1/auth/browser/exchange {code, verifier}`: the app's session.
/// A code works once, for [`CODE_SECS`], with the verifier whose challenge
/// opened the page; the first try spends it, right or wrong.
pub async fn exchange(ctx: C) -> R {
    let req: BrowserExchangeRequest = ctx.json()?;
    let st = &ctx.state;
    let t = now(&ctx);
    st.rate
        .hit(
            "browser_exchange",
            ctx.source_ip(),
            EXCHANGES_PER_HOUR,
            HOUR,
            t,
        )
        .await?;
    if !valid_code(&req.code) || !valid_verifier(&req.verifier) {
        return Err(invalid_code());
    }
    let out = st
        .ddb
        .delete_item()
        .table_name(&st.tables.identity)
        .set_key(Some(code_key(&req.code)))
        .condition_expression("attribute_exists(pk)")
        .return_values(ReturnValue::AllOld)
        .send()
        .await;
    let item = match out {
        Ok(o) => o.attributes.ok_or_else(invalid_code)?,
        Err(e) if ddb::is_conditional_failure(&e) => return Err(invalid_code()),
        Err(e) => return Err(ApiError::internal(format!("take browser code: {e:?}"))),
    };
    let expires: i64 = ddb::get_n(&item, "expiresAt").unwrap_or(0);
    let challenge = ddb::get_s(&item, "challenge").unwrap_or_default();
    if expires < t || !ct_eq(challenge, &challenge_of(&req.verifier)) {
        return Err(invalid_code());
    }
    let sub = ddb::req_s(&item, "sub")?;
    let key = match ddb::get_s(&item, "idp") {
        Some("google") => IdentityKey::Google(sub),
        Some("apple") => IdentityKey::Apple(sub),
        _ => return Err(ApiError::internal("browser code without a provider")),
    };
    let owned = |name: &str| ddb::get_s(&item, name).map(str::to_string);
    sign_in(
        &ctx,
        Verified {
            key,
            email: owned("email"),
            display_name: owned("displayName"),
            apple_refresh_token: owned("appleRefreshToken"),
            apple_refresh_client: owned("appleRefreshClient"),
        },
    )
    .await
}

#[cfg(test)]
mod tests;
