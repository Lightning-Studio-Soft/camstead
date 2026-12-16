//! The browser sign-in without DynamoDB: tickets, the page's address, the
//! hand-off (contracts/fixtures/auth/browser_handoff.json), the pages and
//! their CSP, and the routes up to the point a code would be stored. The
//! whole flow against DynamoDB Local: tests/auth_integration.rs.

use std::sync::Arc;

use bytes::Bytes;
use camstead_aws::Tables;
use camstead_platform::App;
use camstead_platform::clock::{Clock, FakeClock};
use camstead_platform::config::Env;
use camstead_platform::jwt::KeySet;
use camstead_platform::rate_limit::RateLimiter;
use serde_json::Value;

use super::*;
use crate::email::FakeMailer;
use crate::oidc::{APPLE_ISSUER, GOOGLE_ISSUERS};
use crate::{AuthState, PurgeMode};

const HANDOFF: &str = include_str!("../../../../../contracts/fixtures/auth/browser_handoff.json");

fn handoff() -> Value {
    serde_json::from_str(HANDOFF).unwrap()
}

fn verifier(url: &str, issuers: Vec<String>, aud: &str) -> Arc<OidcVerifier> {
    Arc::new(OidcVerifier::new(url, issuers, vec![aud.to_string()]))
}

fn browser(jwks: &str) -> BrowserSignIn {
    BrowserSignIn::new(
        "https://api.test/",
        Some(BrowserClient {
            client_id: "web.apps.googleusercontent.com".into(),
            verifier: verifier(
                jwks,
                GOOGLE_ISSUERS.iter().map(|s| s.to_string()).collect(),
                "web.apps.googleusercontent.com",
            ),
        }),
        Some(BrowserClient {
            client_id: "com.test.signin".into(),
            verifier: verifier(jwks, vec![APPLE_ISSUER.into()], "com.test.signin"),
        }),
        "pepper",
    )
}

fn ticket(idp: Idp, exp: i64) -> Ticket {
    let h = handoff();
    Ticket {
        idp,
        port: 53127,
        state: h["state"].as_str().unwrap().into(),
        challenge: h["challenge"].as_str().unwrap().into(),
        nonce: "n0nce-n0nce-n0nce-n0nc".into(),
        exp,
    }
}

#[test]
fn tickets_open_only_sealed_unexpired_and_for_their_provider() {
    let b = browser("http://127.0.0.1:9/jwks");
    let t = ticket(Idp::Google, 1_000);
    let sealed = b.seal(&t);
    assert!(sealed.len() < 400, "{} characters", sealed.len());
    assert_eq!(b.open(&sealed, Idp::Google, 1_000), Some(t.clone()));
    // Expired, another provider, another key.
    assert_eq!(b.open(&sealed, Idp::Google, 1_001), None);
    assert_eq!(b.open(&sealed, Idp::Apple, 900), None);
    let other = BrowserSignIn::new("https://api.test", None, None, "other");
    assert_eq!(other.open(&sealed, Idp::Google, 900), None);
    // Any change to the payload or the tag.
    let (payload, tag) = sealed.split_once('.').unwrap();
    let mut forged = t.clone();
    forged.port = 1025;
    let forged_payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&forged).unwrap());
    assert_eq!(
        b.open(&format!("{forged_payload}.{tag}"), Idp::Google, 900),
        None
    );
    let flipped = format!(
        "{payload}.{}",
        tag.replace(&tag[..1], if &tag[..1] == "A" { "B" } else { "A" })
    );
    assert_eq!(b.open(&flipped, Idp::Google, 900), None);
    assert_eq!(b.open("", Idp::Google, 900), None);
    assert_eq!(b.open("a.b", Idp::Google, 900), None);
    assert_eq!(b.open(&"a".repeat(2000), Idp::Google, 900), None);
    // A sealed ticket that isn't well formed (a system port) is refused.
    let mut bad = t;
    bad.port = 80;
    assert_eq!(b.open(&b.seal(&bad), Idp::Google, 900), None);
}

#[test]
fn the_page_address_is_checked() {
    let h = handoff();
    let page = h["page"].as_str().unwrap();
    let (_, query) = page.split_once('?').unwrap();
    let r = page_request(query).unwrap();
    assert_eq!(r.idp, Idp::Google);
    assert_eq!(r.port, 53127);
    assert_eq!(r.state, h["state"].as_str().unwrap());
    assert_eq!(r.challenge, h["challenge"].as_str().unwrap());
    let state = "s".repeat(43);
    let ch = "c".repeat(43);
    let ok = |q: String| page_request(&q).is_some();
    assert!(ok(format!(
        "provider=apple&port=1024&state={state}&challenge={ch}"
    )));
    assert!(ok(format!(
        "provider=apple&port=65535&state={state}&challenge={ch}"
    )));
    for bad in [
        format!("provider=github&port=5000&state={state}&challenge={ch}"),
        format!("provider=google&port=80&state={state}&challenge={ch}"),
        format!("provider=google&port=70000&state={state}&challenge={ch}"),
        format!("provider=google&port=x&state={state}&challenge={ch}"),
        format!("provider=google&port=5000&state=short&challenge={ch}"),
        format!(
            "provider=google&port=5000&state={}&challenge={ch}",
            "s".repeat(129)
        ),
        format!("provider=google&port=5000&state=%3Cscript%3E{state}&challenge={ch}"),
        format!(
            "provider=google&port=5000&state={state}&challenge={}=",
            "c".repeat(42)
        ),
        format!("provider=google&port=5000&state={state}"),
        String::new(),
    ] {
        assert!(!ok(bad.clone()), "{bad}");
    }
}

/// The contract's hand-off, from the cloud's side: the challenge of the
/// app's verifier, and the only two addresses a code or a cancel goes to.
#[test]
fn hand_off_matches_the_contract_and_stays_on_loopback() {
    let h = handoff();
    let s = |k: &str| h[k].as_str().unwrap().to_string();
    assert_eq!(challenge_of(&s("verifier")), s("challenge"));
    let port = h["port"].as_u64().unwrap() as u16;
    assert_eq!(callback_url(port, &s("state"), &s("code")), s("callback"));
    assert_eq!(cancelled_url(port, &s("state")), s("cancelled"));
    assert!(s("callback").starts_with("http://127.0.0.1:53127/callback?"));
    assert!(valid_code(&s("code")) && valid_verifier(&s("verifier")));
    assert_eq!(
        Notice::from_result(s("done").rsplit_once("result=").unwrap().1),
        Some(Notice::Done)
    );
}

#[test]
fn pkce_and_formats() {
    // RFC 7636 appendix B.
    assert_eq!(
        challenge_of("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
        "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );
    assert!(!valid_verifier(&"a".repeat(42)));
    assert!(valid_verifier(&"a~b.c-d_e".repeat(5)));
    assert!(!valid_verifier(&format!("{}+", "a".repeat(43))));
    assert!(!valid_code(&format!("{}=", "a".repeat(42))));
    assert_eq!(random_token(32).len(), 43);
    assert!(valid_code(&random_token(32)));
}

#[test]
fn apples_page_returns_here_with_the_ticket_and_nonce() {
    let b = browser("http://127.0.0.1:9/jwks");
    assert_eq!(
        b.apple_return_url(),
        "https://api.test/v1/auth/browser/apple"
    );
    let url = b.apple_authorize_url("com.test.signin", "pay.load_tag-1", "n0nce");
    let (base, query) = url.split_once('?').unwrap();
    assert_eq!(base, APPLE_AUTHORIZE);
    let q: std::collections::HashMap<String, String> = serde_urlencoded::from_str(query).unwrap();
    assert_eq!(q["client_id"], "com.test.signin");
    assert_eq!(q["redirect_uri"], "https://api.test/v1/auth/browser/apple");
    assert_eq!(q["response_type"], "code id_token");
    assert_eq!(q["response_mode"], "form_post");
    assert_eq!(q["scope"], "name email");
    assert_eq!(q["state"], "pay.load_tag-1");
    assert_eq!(q["nonce"], "n0nce");
    assert!(query.contains("response_type=code%20id_token"), "{query}");
}

#[test]
fn providers_need_their_client_and_apple_an_origin() {
    let jwks = "http://127.0.0.1:9/jwks";
    assert_eq!(
        browser(jwks).offered(),
        vec![Provider::Google, Provider::Apple]
    );
    assert!(BrowserSignIn::off().offered().is_empty());
    let no_origin = BrowserSignIn::new(
        "",
        Some(BrowserClient {
            client_id: "web".into(),
            verifier: verifier(jwks, vec![], "web"),
        }),
        Some(BrowserClient {
            client_id: "com.test.signin".into(),
            verifier: verifier(jwks, vec![], "com.test.signin"),
        }),
        "p",
    );
    assert_eq!(no_origin.offered(), vec![Provider::Google]);
}

#[test]
fn googles_page_escapes_and_allows_only_its_script_and_the_loopback_port() {
    let html = google_html("en", "web\"><script>x</script>", "n0nce", "t.k");
    assert!(!html.contains("<script>x"), "{html}");
    assert!(html.contains("data-client=\"web&quot;&gt;&lt;script&gt;x&lt;/script&gt;\""));
    assert!(html.contains("name=\"ticket\" value=\"t.k\""));
    assert!(html.contains("action=\"/v1/auth/browser/google\""));
    // One inline script and one style, both the hashed ones.
    assert_eq!(html.matches("<script>").count(), 1);
    assert!(html.contains(&format!("<script>{GOOGLE_SCRIPT}</script>")));
    assert!(html.contains(&format!("<style>{STYLE}</style>")));
    let csp = google_csp(53127);
    assert!(csp.starts_with("default-src 'none'; "));
    assert!(csp.contains(&format!(
        "script-src {} {GIS_CLIENT};",
        csp_hash(GOOGLE_SCRIPT)
    )));
    assert!(csp.contains("form-action 'self' http://127.0.0.1:53127;"));
    assert!(csp.contains("frame-ancestors 'none'"));
    // Inline styles for Google's button, never inline or evaluated script;
    // no hash beside 'unsafe-inline' (browsers would ignore it).
    let script_src = csp
        .split(';')
        .find(|d| d.trim().starts_with("script-src"))
        .unwrap();
    assert!(!script_src.contains("unsafe"), "{script_src}");
    assert!(csp.contains("style-src 'unsafe-inline' https://accounts.google.com/gsi/style;"));
    assert_eq!(csp.matches("unsafe").count(), 1);
    assert!(!notice_csp().contains("unsafe"));
    // The ID token goes back by a form post, never in an address.
    assert!(GOOGLE_SCRIPT.contains("form.submit()"));
    assert!(!GOOGLE_SCRIPT.contains("location"));
}

#[test]
fn notice_pages_have_no_script() {
    for n in [
        Notice::Done,
        Notice::Failed,
        Notice::Cancelled,
        Notice::Expired,
        Notice::Invalid,
        Notice::Unavailable,
        Notice::TooMany,
    ] {
        let html = notice_html(n, "en");
        assert!(!html.contains("<script"), "{n:?}");
        let (title, line) = n.keys();
        assert!(html.contains(&esc(&text("en", title))), "{n:?}");
        assert!(html.contains(&esc(&text("en", line))), "{n:?}");
        assert!(!text("en", title).is_empty() && text("en", title) != title);
    }
    let csp = notice_csp();
    assert!(csp.contains("form-action 'none'") && !csp.contains("script-src"));
    assert!(bundle().check().is_empty(), "{:?}", bundle().check());
    assert_eq!(Notice::from_result("redirect"), None);
}

#[test]
fn apples_user_field_gives_a_name() {
    assert_eq!(
        apple_user_name(r#"{"name":{"firstName":"Ann","lastName":"Lee"},"email":"a@b.c"}"#),
        Some("Ann Lee".into())
    );
    assert_eq!(
        apple_user_name(r#"{"name":{"firstName":" Ann "}}"#),
        Some("Ann".into())
    );
    assert_eq!(apple_user_name(r#"{"email":"a@b.c"}"#), None);
    assert_eq!(apple_user_name("not json"), None);
    assert_eq!(
        apple_user_name(&format!(
            r#"{{"name":{{"firstName":"{}"}}}}"#,
            "x".repeat(60)
        ))
        .map(|n| n.len()),
        Some(40)
    );
}

// ---- the routes, without DynamoDB ------------------------------------------

struct Routes {
    app: App,
    state: Arc<AuthState>,
}

/// An Apple or Google stand-in: a JWKS on a mock server and its key.
struct FakeIdp {
    key: jsonwebtoken::EncodingKey,
    server: wiremock::MockServer,
}

impl FakeIdp {
    async fn start() -> Self {
        use aws_lc_rs::encoding::AsDer as _;
        use aws_lc_rs::rsa::{KeyPair, KeySize};
        use aws_lc_rs::signature::KeyPair as _;
        let pair = KeyPair::generate(KeySize::Rsa2048).unwrap();
        let der = pair.as_der().unwrap();
        let pem = format!(
            "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
            STANDARD.encode(der.as_ref())
        );
        let public = pair.public_key();
        let jwks = serde_json::json!({ "keys": [{ "kty": "RSA", "alg": "RS256", "use": "sig", "kid": "t1",
            "n": URL_SAFE_NO_PAD.encode(public.modulus().big_endian_without_leading_zero()),
            "e": URL_SAFE_NO_PAD.encode(public.exponent().big_endian_without_leading_zero()) }]});
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path("/jwks"))
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(jwks))
            .mount(&server)
            .await;
        Self {
            key: jsonwebtoken::EncodingKey::from_rsa_pem(pem.as_bytes()).unwrap(),
            server,
        }
    }

    fn url(&self) -> String {
        format!("{}/jwks", self.server.uri())
    }

    fn token(&self, iss: &str, aud: &str, sub: &str, extra: Value, now: i64) -> String {
        let mut claims =
            serde_json::json!({ "iss": iss, "aud": aud, "sub": sub, "iat": now, "exp": now + 600 });
        if let (Some(c), Some(e)) = (claims.as_object_mut(), extra.as_object()) {
            c.extend(e.clone());
        }
        let mut header = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::RS256);
        header.kid = Some("t1".into());
        jsonwebtoken::encode(&header, &claims, &self.key).unwrap()
    }
}

/// The auth routes with a DynamoDB client that is never reached (a call
/// would fail) and counters in memory.
async fn routes(jwks: &str) -> Routes {
    routes_with(jwks, browser(jwks)).await
}

async fn routes_with(jwks: &str, browser: BrowserSignIn) -> Routes {
    let clock: Arc<dyn Clock> = Arc::new(FakeClock::at_rfc3339("2026-10-27T12:00:00Z"));
    let state = Arc::new(AuthState {
        ddb: camstead_aws::ddb::client(Some("http://127.0.0.1:9")).await,
        tables: Tables::with_suffix("unit"),
        keys: Arc::new(KeySet::generate_dev().unwrap()),
        clock,
        env: Env::Local,
        mailer: Arc::new(FakeMailer::new()),
        apple: verifier(jwks, vec![APPLE_ISSUER.into()], "com.test.app"),
        google: verifier(jwks, vec![], "native"),
        apple_client: None,
        browser,
        otp_pepper: "pepper".into(),
        e2e_email_code: None,
        e2e_email_domain: "e2e.test".into(),
        review: None,
        hooks: vec![],
        purge: PurgeMode::Inline,
        rate: RateLimiter::memory(),
    });
    Routes {
        app: App::new().mount(crate::router(state.clone()).into_service()),
        state,
    }
}

async fn call(
    app: &App,
    method: &str,
    uri: &str,
    form: Option<&str>,
) -> (u16, http::HeaderMap, String) {
    let mut b = http::Request::builder()
        .method(method)
        .uri(uri)
        .header("x-camstead-source-ip", "203.0.113.9");
    if form.is_some() {
        b = b.header("content-type", "application/x-www-form-urlencoded");
    }
    let resp = app
        .handle(
            b.body(Bytes::from(form.unwrap_or_default().to_string()))
                .unwrap(),
        )
        .await;
    let status = resp.status().as_u16();
    let headers = resp.headers().clone();
    let body = resp.into_body().collect().await.unwrap();
    (status, headers, String::from_utf8_lossy(&body).to_string())
}

fn header<'a>(h: &'a http::HeaderMap, name: &str) -> &'a str {
    h.get(name)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
}

fn between<'a>(s: &'a str, start: &str, end: &str) -> &'a str {
    let from = s.find(start).map(|i| i + start.len()).unwrap();
    &s[from..from + s[from..].find(end).unwrap()]
}

#[tokio::test]
async fn the_page_route_answers_googles_page_or_apples_redirect() {
    let r = routes("http://127.0.0.1:9/jwks").await;
    let h = handoff();
    let page = h["page"].as_str().unwrap();
    let path = &page[page.find("/v1/").unwrap()..];
    let (status, headers, html) = call(&r.app, "GET", path, None).await;
    assert_eq!(status, 200, "{html}");
    assert_eq!(header(&headers, "content-type"), "text/html; charset=utf-8");
    assert_eq!(
        header(&headers, "content-security-policy"),
        google_csp(53127)
    );
    assert_eq!(header(&headers, "cache-control"), "no-store");
    assert_eq!(header(&headers, "x-frame-options"), "DENY");
    assert_eq!(
        header(&headers, "referrer-policy"),
        "strict-origin-when-cross-origin"
    );
    // The ticket on the page opens, bound to the address's four values and
    // to the nonce Google is given.
    let sealed = between(&html, "name=\"ticket\" value=\"", "\"");
    let nonce = between(&html, "data-nonce=\"", "\"");
    let t = r
        .state
        .browser
        .open(sealed, Idp::Google, r.state.clock.now_secs())
        .unwrap();
    assert_eq!((t.port, t.nonce.as_str()), (53127, nonce));
    assert_eq!(t.state, h["state"].as_str().unwrap());
    assert_eq!(t.challenge, h["challenge"].as_str().unwrap());
    assert_eq!(t.exp, r.state.clock.now_secs() + TICKET_SECS);
    assert!(html.contains("data-client=\"web.apps.googleusercontent.com\""));

    // Apple: straight to Apple's page, which returns to this origin.
    let apple_path = path.replace("provider=google", "provider=apple");
    let (status, headers, _) = call(&r.app, "GET", &apple_path, None).await;
    assert_eq!(status, 303);
    let location = header(&headers, "location");
    assert!(
        location.starts_with(&format!("{APPLE_AUTHORIZE}?client_id=com.test.signin&")),
        "{location}"
    );
    let q: std::collections::HashMap<String, String> =
        serde_urlencoded::from_str(location.split_once('?').unwrap().1).unwrap();
    let t = r
        .state
        .browser
        .open(&q["state"], Idp::Apple, r.state.clock.now_secs())
        .unwrap();
    assert_eq!(t.nonce, q["nonce"]);

    // A bad address, and a provider that isn't set up.
    let (status, headers, html) = call(
        &r.app,
        "GET",
        "/v1/auth/browser?provider=google&port=80",
        None,
    )
    .await;
    assert_eq!(status, 400);
    assert!(html.contains("Open this from Camstead"));
    assert_eq!(header(&headers, "content-security-policy"), notice_csp());
}

#[tokio::test]
async fn providers_done_and_unavailable() {
    let r = routes("http://127.0.0.1:9/jwks").await;
    let (status, headers, body) = call(&r.app, "GET", "/v1/auth/browser/providers", None).await;
    assert_eq!(status, 200);
    assert_eq!(body, r#"{"providers":["google","apple"]}"#);
    assert_eq!(header(&headers, "cache-control"), "public, max-age=300");
    for (result, words) in [
        ("done", "Signed in"),
        ("failed", "Not signed in"),
        ("cancelled", "Sign-in cancelled"),
        ("expired", "This sign-in has ended"),
        ("https://evil.example", "Open this from Camstead"),
    ] {
        let (status, headers, html) = call(
            &r.app,
            "GET",
            &format!("/v1/auth/browser/done?result={result}"),
            None,
        )
        .await;
        assert_eq!(status, 200);
        assert!(html.contains(words), "{result}: {html}");
        assert!(headers.get("location").is_none());
    }
    // Nothing set up: the page says so; nothing is offered.
    let app = routes_with("http://127.0.0.1:9/jwks", BrowserSignIn::off())
        .await
        .app;
    let h = handoff();
    let page = h["page"].as_str().unwrap();
    let (status, _, html) = call(&app, "GET", &page[page.find("/v1/").unwrap()..], None).await;
    assert_eq!(status, 404);
    assert!(html.contains("Not available yet"));
    let (_, _, body) = call(&app, "GET", "/v1/auth/browser/providers", None).await;
    assert_eq!(body, r#"{"providers":[]}"#);
}

#[tokio::test]
async fn returns_need_a_live_ticket_for_their_provider_and_its_nonce() {
    let idp = FakeIdp::start().await;
    let r = routes(&idp.url()).await;
    let now = r.state.clock.now_secs();
    let google = r.state.browser.seal(&ticket(Idp::Google, now + 60));
    let apple = r.state.browser.seal(&ticket(Idp::Apple, now + 60));
    let old = r.state.browser.seal(&ticket(Idp::Google, now - 1));
    let token = |aud: &str, iss: &str, nonce: &str| {
        idp.token(
            iss,
            aud,
            "sub-1",
            serde_json::json!({ "nonce": nonce }),
            now,
        )
    };
    let good = token(
        "web.apps.googleusercontent.com",
        GOOGLE_ISSUERS[0],
        "n0nce-n0nce-n0nce-n0nc",
    );
    let post = |ticket: &str, credential: &str| {
        format!(
            "ticket={}&credential={}",
            utf8_percent_encode(ticket, QUERY),
            credential
        )
    };
    let cases = [
        // The ticket is for Apple, has ended, or is missing.
        (post(&apple, &good), 400, "This sign-in has ended"),
        (post(&old, &good), 400, "This sign-in has ended"),
        (format!("credential={good}"), 400, "This sign-in has ended"),
        // Another nonce, another audience (the native client), no token.
        (
            post(
                &google,
                &token("web.apps.googleusercontent.com", GOOGLE_ISSUERS[0], "other"),
            ),
            400,
            "Not signed in",
        ),
        (
            post(
                &google,
                &token("native", GOOGLE_ISSUERS[0], "n0nce-n0nce-n0nce-n0nc"),
            ),
            400,
            "Not signed in",
        ),
        (post(&google, ""), 400, "Not signed in"),
    ];
    for (form, status, words) in cases {
        let (s, headers, html) = call(&r.app, "POST", "/v1/auth/browser/google", Some(&form)).await;
        assert_eq!((s, html.contains(words)), (status, true), "{form}: {html}");
        assert!(headers.get("location").is_none());
    }
    // A good return gets as far as storing its code (no DynamoDB here).
    let (s, headers, _) = call(
        &r.app,
        "POST",
        "/v1/auth/browser/google",
        Some(&post(&google, &good)),
    )
    .await;
    assert_eq!(s, 500);
    assert!(headers.get("location").is_none());
    // Not a form.
    let resp = r
        .app
        .handle(
            http::Request::builder()
                .method("POST")
                .uri("/v1/auth/browser/google")
                .header("content-type", "application/json")
                .body(Bytes::from("{}"))
                .unwrap(),
        )
        .await;
    assert_eq!(resp.status(), 400);

    // Apple: a cancel goes back to the app's port with its state, never
    // anywhere else; any other error is a page.
    let form = format!(
        "state={}&error=user_cancelled_authorize",
        utf8_percent_encode(&apple, QUERY)
    );
    let (s, headers, _) = call(&r.app, "POST", "/v1/auth/browser/apple", Some(&form)).await;
    assert_eq!(s, 303);
    assert_eq!(
        header(&headers, "location"),
        cancelled_url(53127, &ticket(Idp::Apple, 0).state)
    );
    let form = format!(
        "state={}&error=invalid_request",
        utf8_percent_encode(&apple, QUERY)
    );
    let (s, headers, _) = call(&r.app, "POST", "/v1/auth/browser/apple", Some(&form)).await;
    assert_eq!(s, 400);
    assert!(headers.get("location").is_none());
    let form = format!(
        "state={}&error=user_cancelled_authorize",
        utf8_percent_encode(&google, QUERY)
    );
    let (s, _, html) = call(&r.app, "POST", "/v1/auth/browser/apple", Some(&form)).await;
    assert_eq!((s, html.contains("This sign-in has ended")), (400, true));
    let wrong_nonce = token("com.test.signin", APPLE_ISSUER, "other");
    let form = format!(
        "state={}&id_token={wrong_nonce}",
        utf8_percent_encode(&apple, QUERY)
    );
    let (s, _, html) = call(&r.app, "POST", "/v1/auth/browser/apple", Some(&form)).await;
    assert_eq!((s, html.contains("Not signed in")), (400, true));
}

#[tokio::test]
async fn exchange_refuses_malformed_codes_before_any_lookup() {
    let r = routes("http://127.0.0.1:9/jwks").await;
    for body in [
        r#"{"code":"short","verifier":"dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"}"#.to_string(),
        format!(r#"{{"code":"{}","verifier":"short"}}"#, "a".repeat(43)),
    ] {
        let resp = r
            .app
            .handle(
                http::Request::builder()
                    .method("POST")
                    .uri("/v1/auth/browser/exchange")
                    .header("content-type", "application/json")
                    .body(Bytes::from(body))
                    .unwrap(),
            )
            .await;
        assert_eq!(resp.status(), 400);
        let raw = resp.into_body().collect().await.unwrap();
        let v: Value = serde_json::from_slice(&raw).unwrap();
        assert_eq!(v["error"]["code"], "invalid_code");
    }
}

#[tokio::test]
async fn pages_are_rate_limited_per_address() {
    let r = routes("http://127.0.0.1:9/jwks").await;
    let h = handoff();
    let page = h["page"].as_str().unwrap();
    let path = &page[page.find("/v1/").unwrap()..];
    for _ in 0..PAGES_PER_HOUR {
        assert_eq!(call(&r.app, "GET", path, None).await.0, 200);
    }
    let (status, _, html) = call(&r.app, "GET", path, None).await;
    assert_eq!(status, 429);
    assert!(html.contains("Too many tries"));
}
