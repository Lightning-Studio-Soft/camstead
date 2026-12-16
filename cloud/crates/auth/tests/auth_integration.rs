//! Auth against DynamoDB Local. Run with `make test-integration`
//! (these are `#[ignore]`d so `cargo test` works without DynamoDB Local).
//! A spy `AccountHooks` stands in for what other crates do with accounts.

use std::sync::{Arc, Mutex};

use aws_lc_rs::encoding::AsDer as _;
use aws_lc_rs::rsa::{KeyPair, KeySize};
use aws_lc_rs::signature::KeyPair as _;
use base64::Engine as _;
use bytes::Bytes;
use camstead_auth::browser::{BrowserClient, BrowserSignIn, CODE_SECS, challenge_of};
use camstead_auth::email::FakeMailer;
use camstead_auth::oidc::{
    APPLE_ISSUER, AppleClient, AppleClientConfig, GOOGLE_ISSUERS, OidcVerifier,
};
use camstead_auth::{AuthState, PurgeMode};
use camstead_aws::Tables;
use camstead_aws::ddb::{self, testing};
use camstead_domain::auth::{ExportResponse, MergeResponse};
use camstead_platform::App;
use camstead_platform::clock::{Clock, FakeClock};
use camstead_platform::config::Env;
use camstead_platform::hooks::AccountHooks;
use camstead_platform::ids::sha256_hex;
use camstead_platform::jwt::KeySet;
use chrono::Duration;
use http::{Method, StatusCode};
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const APPLE_AUD: &str = "com.mycamstead.app";
const GOOGLE_AUD: &str = "google-client";
/// The browser's clients (ADR 0111): Google's web client, Apple's
/// Services ID.
const BROWSER_GOOGLE: &str = "google-web-client";
const BROWSER_APPLE: &str = "com.mycamstead.signin";
const BROWSER_ORIGIN: &str = "https://api.test";
const REVIEW_EMAIL: &str = "review@test.local";
const REVIEW_CODE: &str = "135790";
const E2E_DOMAIN: &str = "e2e.camstead.test";

/// Records every hook call, and adds data to merges and exports.
#[derive(Default)]
struct Spy {
    review: Mutex<Vec<String>>,
    merges: Mutex<Vec<(String, String)>>,
    purges: Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl AccountHooks for Spy {
    fn name(&self) -> &'static str {
        "spy"
    }

    async fn export(
        &self,
        user_id: &str,
        out: &mut ExportResponse,
    ) -> Result<(), camstead_platform::ApiError> {
        out.sections
            .insert("spy".into(), json!({ "userId": user_id }));
        Ok(())
    }

    async fn merge(
        &self,
        from: &str,
        to: &str,
        out: &mut MergeResponse,
    ) -> Result<(), camstead_platform::ApiError> {
        self.merges
            .lock()
            .unwrap()
            .push((from.to_string(), to.to_string()));
        out.moved.insert("movedSpyThings".into(), json!(1));
        Ok(())
    }

    async fn purge(&self, user_id: &str) -> Result<(), camstead_platform::ApiError> {
        self.purges.lock().unwrap().push(user_id.to_string());
        Ok(())
    }

    async fn review_account(&self, user_id: &str) -> Result<(), camstead_platform::ApiError> {
        self.review.lock().unwrap().push(user_id.to_string());
        Ok(())
    }
}

struct Idp {
    key: EncodingKey,
    server: MockServer,
}

impl Idp {
    async fn start() -> Self {
        let pair = KeyPair::generate(KeySize::Rsa2048).unwrap();
        let der = pair.as_der().unwrap();
        let pem = format!(
            "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
            base64::engine::general_purpose::STANDARD.encode(der.as_ref())
        );
        let b64 = |b: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b);
        let public = pair.public_key();
        let jwks = json!({ "keys": [{ "kty": "RSA", "alg": "RS256", "use": "sig", "kid": "t1",
            "n": b64(public.modulus().big_endian_without_leading_zero()),
            "e": b64(public.exponent().big_endian_without_leading_zero()) }]});
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/jwks"))
            .respond_with(ResponseTemplate::new(200).set_body_json(jwks))
            .mount(&server)
            .await;
        Self {
            key: EncodingKey::from_rsa_pem(pem.as_bytes()).unwrap(),
            server,
        }
    }

    fn url(&self) -> String {
        format!("{}/jwks", self.server.uri())
    }

    /// Sign in with Apple's REST API on this server, with a new ES256 key.
    async fn apple_rest(&self) -> AppleClient {
        use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair};
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(
            &ECDSA_P256_SHA256_FIXED_SIGNING,
            &aws_lc_rs::rand::SystemRandom::new(),
        )
        .unwrap();
        let pem = format!(
            "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
            base64::engine::general_purpose::STANDARD.encode(pkcs8.as_ref())
        );
        Mock::given(method("POST"))
            .and(path("/auth/token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "refresh_token": "apple-web-refresh" })),
            )
            .mount(&self.server)
            .await;
        Mock::given(method("POST"))
            .and(path("/auth/revoke"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&self.server)
            .await;
        AppleClient::with_base_url(
            AppleClientConfig {
                team_id: "TEAM123456".into(),
                key_id: "KEY1234567".into(),
                private_key_pem: pem,
                client_id: APPLE_AUD.into(),
            },
            self.server.uri(),
        )
    }

    /// The form bodies Apple's REST API received at `path`.
    async fn apple_forms(&self, at: &str) -> Vec<std::collections::HashMap<String, String>> {
        self.server
            .received_requests()
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|r| r.url.path() == at)
            .map(|r| serde_urlencoded::from_bytes(&r.body).unwrap())
            .collect()
    }

    fn token(&self, iss: &str, aud: &str, sub: &str, extra: Value, now: i64) -> String {
        let mut claims =
            json!({ "iss": iss, "aud": aud, "sub": sub, "iat": now, "exp": now + 600 });
        if let (Some(c), Some(e)) = (claims.as_object_mut(), extra.as_object()) {
            c.extend(e.clone());
        }
        let mut header = Header::new(Algorithm::RS256);
        header.kid = Some("t1".into());
        jsonwebtoken::encode(&header, &claims, &self.key).unwrap()
    }
}

struct Harness {
    app: App,
    clock: Arc<FakeClock>,
    mailer: Arc<FakeMailer>,
    idp: Idp,
    state: Arc<AuthState>,
    spy: Arc<Spy>,
    client: aws_sdk_dynamodb::Client,
    tables: Tables,
}

impl Harness {
    async fn new() -> Self {
        Self::build(false).await
    }

    /// With `apple_rest`, Sign in with Apple's REST API is the mock server
    /// (`/auth/token` answers a refresh token, `/auth/revoke` 200).
    async fn build(apple_rest: bool) -> Self {
        Self::build_with(apple_rest, |_| Vec::new()).await
    }

    /// With `more`, other services' hooks after the spy (given the clock).
    async fn build_with(
        apple_rest: bool,
        more: impl FnOnce(Arc<dyn Clock>) -> Vec<Arc<dyn AccountHooks>>,
    ) -> Self {
        let (client, tables) = testing::isolated_tables().await;
        let clock = Arc::new(FakeClock::at_rfc3339("2026-10-04T12:00:00Z"));
        let mailer = Arc::new(FakeMailer::new());
        let idp = Idp::start().await;
        let keys = Arc::new(KeySet::generate_dev().unwrap());
        let dyn_clock: Arc<dyn Clock> = clock.clone();
        let spy = Arc::new(Spy::default());
        let state = Arc::new(AuthState {
            ddb: client.clone(),
            tables: tables.clone(),
            keys,
            clock: dyn_clock,
            env: Env::Local,
            mailer: mailer.clone(),
            apple: Arc::new(OidcVerifier::new(
                idp.url(),
                vec![APPLE_ISSUER.into()],
                vec![APPLE_AUD.into()],
            )),
            google: Arc::new(OidcVerifier::new(
                idp.url(),
                GOOGLE_ISSUERS.iter().map(|s| s.to_string()).collect(),
                vec![GOOGLE_AUD.into()],
            )),
            apple_client: if apple_rest {
                Some(idp.apple_rest().await)
            } else {
                None
            },
            browser: BrowserSignIn::new(
                BROWSER_ORIGIN,
                Some(BrowserClient {
                    client_id: BROWSER_GOOGLE.into(),
                    verifier: Arc::new(OidcVerifier::new(
                        idp.url(),
                        GOOGLE_ISSUERS.iter().map(|s| s.to_string()).collect(),
                        vec![BROWSER_GOOGLE.into()],
                    )),
                }),
                Some(BrowserClient {
                    client_id: BROWSER_APPLE.into(),
                    verifier: Arc::new(OidcVerifier::new(
                        idp.url(),
                        vec![APPLE_ISSUER.into()],
                        vec![BROWSER_APPLE.into()],
                    )),
                }),
                "pepper",
            ),
            otp_pepper: "pepper".into(),
            e2e_email_code: Some("424242".into()),
            e2e_email_domain: E2E_DOMAIN.into(),
            review: Some(camstead_auth::ReviewAccount {
                email: REVIEW_EMAIL.into(),
                code: REVIEW_CODE.into(),
            }),
            hooks: {
                let mut hooks: Vec<Arc<dyn AccountHooks>> = vec![spy.clone()];
                hooks.extend(more(clock.clone() as Arc<dyn Clock>));
                hooks
            },
            purge: PurgeMode::Inline,
            rate: camstead_aws::rate_limiter(client.clone(), tables.identity.clone()),
        });
        let app = App::new().mount(camstead_auth::router(state.clone()).into_service());
        Self {
            app,
            clock,
            mailer,
            idp,
            state,
            spy,
            client,
            tables,
        }
    }

    /// A browser's request: a GET, or a form post. The status, the
    /// `Location` and the body.
    async fn browse(
        &self,
        m: Method,
        uri: &str,
        form: Option<&str>,
    ) -> (StatusCode, String, String) {
        let mut b = http::Request::builder()
            .method(m)
            .uri(uri)
            .header("x-camstead-source-ip", "198.51.100.7");
        if form.is_some() {
            b = b.header("content-type", "application/x-www-form-urlencoded");
        }
        let resp = self
            .app
            .handle(
                b.body(Bytes::from(form.unwrap_or_default().to_string()))
                    .unwrap(),
            )
            .await;
        let status = resp.status();
        let location = resp
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_string();
        let raw = resp.into_body().collect().await.unwrap();
        (status, location, String::from_utf8_lossy(&raw).to_string())
    }

    async fn call(
        &self,
        m: Method,
        uri: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut b = http::Request::builder()
            .method(m)
            .uri(uri)
            .header("x-camstead-platform", "android")
            .header("x-camstead-device-name", "Pixel test");
        if let Some(t) = token {
            b = b.header("authorization", format!("Bearer {t}"));
        }
        let bytes = body.map(|v| Bytes::from(v.to_string())).unwrap_or_default();
        let resp = self.app.handle(b.body(bytes).unwrap()).await;
        let status = resp.status();
        let raw = resp.into_body().collect().await.unwrap();
        let json = if raw.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&raw).unwrap_or(Value::Null)
        };
        (status, json)
    }

    async fn guest(&self, install: &str) -> Value {
        let (s, v) = self
            .call(Method::POST, "/v1/auth/guest", None, Some(json!({ "installId": install, "deviceSecret": format!("{install}-secret-0123456789abcdefghij"), "platform": "android", "appVersion": "1.0.0" })))
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    }

    async fn email_sign_in(&self, email: &str, bearer: Option<&str>) -> (StatusCode, Value) {
        let (s, v) = self
            .call(
                Method::POST,
                "/v1/auth/email/start",
                None,
                Some(json!({ "email": email })),
            )
            .await;
        assert_eq!(s, StatusCode::ACCEPTED, "{v}");
        let code = self
            .mailer
            .codes_for(email)
            .last()
            .map(|c| c.code.clone())
            .unwrap();
        self.call(
            Method::POST,
            "/v1/auth/email/verify",
            bearer,
            Some(json!({ "email": email, "code": code })),
        )
        .await
    }

    async fn cleanup(self) {
        ddb::drop_tables(&self.client, &self.tables).await;
    }
}

fn tok(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_string()
}

#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn guest_accounts_are_device_bound() {
    let h = Harness::new().await;
    let a = h.guest("install-a").await;
    assert_eq!(a["isNewUser"], true);
    assert_eq!(a["user"]["kind"], "guest");
    let again = h.guest("install-a").await;
    assert_eq!(again["user"]["id"], a["user"]["id"]);
    assert_eq!(again["isNewUser"], false);
    let (s, _) = h
        .call(Method::POST, "/v1/auth/guest", None, Some(json!({ "installId": "install-a", "deviceSecret": "x".repeat(40), "platform": "ios", "appVersion": "1" })))
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _) = h
        .call(Method::POST, "/v1/auth/guest", None, Some(json!({ "installId": "bad id!", "deviceSecret": "x".repeat(40), "platform": "ios", "appVersion": "1" })))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, me) = h
        .call(Method::GET, "/v1/me", Some(&tok(&a, "accessToken")), None)
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(me["id"], a["user"]["id"]);
    let (s, _) = h.call(Method::GET, "/v1/me", None, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    h.cleanup().await;
}

/// The App Review account (SSM review/account): its fixed code signs it in
/// without an email, wrong codes still count, and every sign-in asks the
/// services to unlock it (`review_account`). Other addresses are untouched.
#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn review_account_signs_in_with_its_code_and_is_unlocked() {
    let h = Harness::new().await;
    let start = |email: &'static str| {
        h.call(
            Method::POST,
            "/v1/auth/email/start",
            None,
            Some(json!({ "email": email })),
        )
    };
    let verify = |email: &'static str, code: &'static str| {
        h.call(
            Method::POST,
            "/v1/auth/email/verify",
            None,
            Some(json!({ "email": email, "code": code })),
        )
    };
    let (s, v) = start("Review@Test.Local").await;
    assert_eq!(s, StatusCode::ACCEPTED, "{v}");
    assert!(h.mailer.codes_for(REVIEW_EMAIL).is_empty(), "no mail");
    let (s, _) = verify(REVIEW_EMAIL, "000000").await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, v) = verify(REVIEW_EMAIL, REVIEW_CODE).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["user"]["email"], REVIEW_EMAIL);
    let uid = tok(&v["user"], "id");
    assert_eq!(*h.spy.review.lock().unwrap(), vec![uid.clone()]);

    // Again later: same account, unlocked again.
    h.clock.advance(Duration::seconds(31));
    let (s, _) = start(REVIEW_EMAIL).await;
    assert_eq!(s, StatusCode::ACCEPTED);
    let (s, v) = verify(REVIEW_EMAIL, REVIEW_CODE).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["isNewUser"], false);
    assert_eq!(*h.spy.review.lock().unwrap(), vec![uid.clone(), uid]);

    // Anyone else: a mailed code, no unlock.
    let (s, v) = h.email_sign_in("someone@example.com", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(h.spy.review.lock().unwrap().len(), 2);
    h.cleanup().await;
}

#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn email_codes_single_use_attempts_and_cooldown() {
    let h = Harness::new().await;
    let (s, v) = h.email_sign_in("Alex@Example.com", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["user"]["email"], "alex@example.com");
    assert_eq!(v["user"]["providers"], json!(["email"]));
    assert_eq!(v["isNewUser"], true);
    let sent = h.mailer.codes_for("alex@example.com");
    assert_eq!(
        sent.last().unwrap().subject,
        format!("{} is your Camstead code", sent.last().unwrap().code)
    );

    // The code was consumed.
    let code = sent.last().unwrap().code.clone();
    let (s, v) = h
        .call(
            Method::POST,
            "/v1/auth/email/verify",
            None,
            Some(json!({ "email": "alex@example.com", "code": code })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(v["error"]["code"], "invalid_code");

    // Cooldown, then wrong codes lock after 5 attempts.
    let (s, _) = h
        .call(
            Method::POST,
            "/v1/auth/email/start",
            None,
            Some(json!({ "email": "bo@example.com" })),
        )
        .await;
    assert_eq!(s, StatusCode::ACCEPTED);
    let (s, v) = h
        .call(
            Method::POST,
            "/v1/auth/email/start",
            None,
            Some(json!({ "email": "bo@example.com" })),
        )
        .await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS, "{v}");
    for _ in 0..5 {
        let (s, _) = h
            .call(
                Method::POST,
                "/v1/auth/email/verify",
                None,
                Some(json!({ "email": "bo@example.com", "code": "000000" })),
            )
            .await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
    }
    let real = h
        .mailer
        .codes_for("bo@example.com")
        .last()
        .unwrap()
        .code
        .clone();
    let (s, _) = h
        .call(
            Method::POST,
            "/v1/auth/email/verify",
            None,
            Some(json!({ "email": "bo@example.com", "code": real })),
        )
        .await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);

    // Expiry.
    h.clock.advance(Duration::seconds(31));
    let (s, _) = h
        .call(
            Method::POST,
            "/v1/auth/email/start",
            None,
            Some(json!({ "email": "cy@example.com" })),
        )
        .await;
    assert_eq!(s, StatusCode::ACCEPTED);
    h.clock.advance(Duration::minutes(11));
    let code = h
        .mailer
        .codes_for("cy@example.com")
        .last()
        .unwrap()
        .code
        .clone();
    let (s, _) = h
        .call(
            Method::POST,
            "/v1/auth/email/verify",
            None,
            Some(json!({ "email": "cy@example.com", "code": code })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // e2e addresses: fixed code, nothing mailed.
    let e2e = format!("t1@{E2E_DOMAIN}");
    let (s, _) = h
        .call(
            Method::POST,
            "/v1/auth/email/start",
            None,
            Some(json!({ "email": e2e })),
        )
        .await;
    assert_eq!(s, StatusCode::ACCEPTED);
    assert!(h.mailer.codes_for(&e2e).is_empty());
    let (s, _) = h
        .call(
            Method::POST,
            "/v1/auth/email/verify",
            None,
            Some(json!({ "email": e2e, "code": "424242" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    // A look-alike domain is a normal address.
    let lookalike = format!("t1@x{E2E_DOMAIN}");
    let (s, _) = h
        .call(
            Method::POST,
            "/v1/auth/email/start",
            None,
            Some(json!({ "email": lookalike })),
        )
        .await;
    assert_eq!(s, StatusCode::ACCEPTED);
    assert_eq!(h.mailer.codes_for(&lookalike).len(), 1);

    let (s, v) = h
        .call(
            Method::POST,
            "/v1/auth/email/start",
            None,
            Some(json!({ "email": "nope" })),
        )
        .await;
    assert_eq!(
        (s, v["error"]["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_email"))
    );
    h.cleanup().await;
}

#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn refresh_rotates_with_grace_and_detects_reuse() {
    let h = Harness::new().await;
    let s0 = h.guest("install-r").await;
    let r0 = tok(&s0, "refreshToken");
    let (s, s1) = h
        .call(
            Method::POST,
            "/v1/auth/refresh",
            None,
            Some(json!({ "refreshToken": r0 })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let r1 = tok(&s1, "refreshToken");
    assert_ne!(r0, r1);
    // Racing request with the old token inside the grace window gets the same new token.
    h.clock.advance(Duration::seconds(10));
    let (s, again) = h
        .call(
            Method::POST,
            "/v1/auth/refresh",
            None,
            Some(json!({ "refreshToken": r0 })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(tok(&again, "refreshToken"), r1);
    // Normal rotation continues.
    let (s, s2) = h
        .call(
            Method::POST,
            "/v1/auth/refresh",
            None,
            Some(json!({ "refreshToken": r1 })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let r2 = tok(&s2, "refreshToken");
    // Replaying r0 long after → theft → the whole session dies.
    h.clock.advance(Duration::seconds(60));
    let (s, v) = h
        .call(
            Method::POST,
            "/v1/auth/refresh",
            None,
            Some(json!({ "refreshToken": r0 })),
        )
        .await;
    assert_eq!(
        (s, v["error"]["code"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("session_revoked"))
    );
    let (s, _) = h
        .call(
            Method::POST,
            "/v1/auth/refresh",
            None,
            Some(json!({ "refreshToken": r2 })),
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    // Garbage secret for a real session is a plain 401 and doesn't revoke.
    let s3 = h.guest("install-r").await;
    let sid = tok(&s3, "refreshToken")
        .split('.')
        .next()
        .unwrap()
        .to_string();
    let (s, v) = h
        .call(
            Method::POST,
            "/v1/auth/refresh",
            None,
            Some(json!({ "refreshToken": format!("{sid}.{}", "g".repeat(43)) })),
        )
        .await;
    assert_eq!(
        (s, v["error"]["code"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("unauthorized"))
    );
    let (s, _) = h
        .call(
            Method::POST,
            "/v1/auth/refresh",
            None,
            Some(json!({ "refreshToken": tok(&s3, "refreshToken") })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    // Access tokens expire after 15 minutes.
    let at = tok(&s3, "accessToken");
    h.clock.advance(Duration::minutes(16));
    let (s, v) = h.call(Method::GET, "/v1/me", Some(&at), None).await;
    assert_eq!(
        (s, v["error"]["code"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("token_expired"))
    );
    h.cleanup().await;
}

#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn logout_revokes_only_this_session() {
    let h = Harness::new().await;
    let (_, a) = h.email_sign_in("lo@example.com", None).await;
    h.clock.advance(Duration::seconds(31));
    let (_, b) = h.email_sign_in("lo@example.com", None).await;
    let (s, _) = h
        .call(
            Method::POST,
            "/v1/auth/logout",
            Some(&tok(&a, "accessToken")),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    // Its record is gone, device name and all; the other's is there.
    let sessions = h
        .client
        .scan()
        .table_name(&h.tables.identity)
        .filter_expression("sk = :s")
        .expression_attribute_values(":s", ddb::s("SESSION"))
        .send()
        .await
        .unwrap();
    assert_eq!(sessions.items().len(), 1);
    let (s, v) = h
        .call(
            Method::POST,
            "/v1/auth/refresh",
            None,
            Some(json!({ "refreshToken": tok(&a, "refreshToken") })),
        )
        .await;
    assert_eq!(
        (s, v["error"]["code"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("session_revoked"))
    );
    let (s, _) = h
        .call(
            Method::POST,
            "/v1/auth/refresh",
            None,
            Some(json!({ "refreshToken": tok(&b, "refreshToken") })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    h.cleanup().await;
}

#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn link_collision_and_merge() {
    let h = Harness::new().await;
    // A guest links email: same user id, now a member.
    let g = h.guest("install-l").await;
    let gat = tok(&g, "accessToken");
    let (s, v) = h.email_sign_in("lin@example.com", Some(&gat)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["user"]["id"], g["user"]["id"]);
    assert_eq!(v["user"]["kind"], "member");

    // A second device's guest tries to link the same email.
    let g2 = h.guest("install-l2").await;
    let g2at = tok(&g2, "accessToken");
    h.clock.advance(Duration::seconds(31));
    let (s, v) = h.email_sign_in("lin@example.com", Some(&g2at)).await;
    assert_eq!(
        (s, v["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("existing_account"))
    );

    // Sign in without the bearer, then merge the guest in.
    h.clock.advance(Duration::seconds(31));
    let (s, member) = h.email_sign_in("lin@example.com", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(member["user"]["id"], g["user"]["id"]);
    let mat = tok(&member, "accessToken");
    let (s, v) = h
        .call(
            Method::POST,
            "/v1/auth/merge",
            Some(&mat),
            Some(json!({ "guestRefreshToken": tok(&g2, "refreshToken") })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["movedSpyThings"], 1);
    assert_eq!(
        *h.spy.merges.lock().unwrap(),
        vec![(tok(&g2["user"], "id"), tok(&member["user"], "id"))]
    );
    // The guest is gone and purged.
    assert!(
        h.spy
            .purges
            .lock()
            .unwrap()
            .contains(&tok(&g2["user"], "id"))
    );
    let (s, _) = h
        .call(
            Method::POST,
            "/v1/auth/refresh",
            None,
            Some(json!({ "refreshToken": tok(&g2, "refreshToken") })),
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    // The same device can start a fresh guest again.
    let fresh = h.guest("install-l2").await;
    assert_eq!(fresh["isNewUser"], true);
    assert_ne!(fresh["user"]["id"], g2["user"]["id"]);
    // A guest can't merge.
    let (s, _) = h
        .call(
            Method::POST,
            "/v1/auth/merge",
            Some(&tok(&fresh, "accessToken")),
            Some(json!({ "guestRefreshToken": tok(&fresh, "refreshToken") })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    h.cleanup().await;
}

#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn apple_and_google() {
    let h = Harness::new().await;
    let now = h.clock.now_secs();
    let raw_nonce = "raw-nonce-123";
    let apple = h.idp.token(APPLE_ISSUER, APPLE_AUD, "apple-sub-1", json!({ "nonce": sha256_hex(raw_nonce), "email": "x@privaterelay.appleid.com", "email_verified": "true" }), now);
    let (s, v) = h
        .call(
            Method::POST,
            "/v1/auth/apple",
            None,
            Some(json!({ "identityToken": apple, "rawNonce": raw_nonce, "displayName": "Ann" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["user"]["providers"], json!(["apple"]));
    assert_eq!(v["user"]["displayName"], "Ann");
    let (s, v2) = h
        .call(
            Method::POST,
            "/v1/auth/apple",
            None,
            Some(json!({ "identityToken": apple, "rawNonce": raw_nonce })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v2["user"]["id"], v["user"]["id"]);
    // Wrong nonce, wrong audience, expired.
    let (s, _) = h
        .call(
            Method::POST,
            "/v1/auth/apple",
            None,
            Some(json!({ "identityToken": apple, "rawNonce": "other" })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let wrong_aud = h.idp.token(
        APPLE_ISSUER,
        "other.app",
        "apple-sub-1",
        json!({ "nonce": sha256_hex(raw_nonce) }),
        now,
    );
    let (s, v) = h
        .call(
            Method::POST,
            "/v1/auth/apple",
            None,
            Some(json!({ "identityToken": wrong_aud, "rawNonce": raw_nonce })),
        )
        .await;
    assert_eq!(
        (s, v["error"]["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_token"))
    );
    let old = h.idp.token(
        APPLE_ISSUER,
        APPLE_AUD,
        "apple-sub-1",
        json!({ "nonce": sha256_hex(raw_nonce) }),
        now - 3600,
    );
    let (s, _) = h
        .call(
            Method::POST,
            "/v1/auth/apple",
            None,
            Some(json!({ "identityToken": old, "rawNonce": raw_nonce })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // Google: unverified email is not stored.
    let g = h.idp.token(
        GOOGLE_ISSUERS[0],
        GOOGLE_AUD,
        "g-1",
        json!({ "email": "g@example.com", "email_verified": false, "name": "Gus" }),
        now,
    );
    let (s, v) = h
        .call(
            Method::POST,
            "/v1/auth/google",
            None,
            Some(json!({ "idToken": g })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["user"]["email"], Value::Null);
    assert_eq!(v["user"]["displayName"], "Gus");
    // Link Google to the Apple account → 409 (it's already someone else's).
    let (s, _) = h
        .call(
            Method::POST,
            "/v1/auth/google",
            Some(&tok(&v2, "accessToken")),
            Some(json!({ "idToken": g })),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    // Link a fresh Google identity to the Apple account.
    let g2 = h.idp.token(
        GOOGLE_ISSUERS[1],
        GOOGLE_AUD,
        "g-2",
        json!({ "email": "ann@example.com", "email_verified": true }),
        now,
    );
    let (s, linked) = h
        .call(
            Method::POST,
            "/v1/auth/google",
            Some(&tok(&v2, "accessToken")),
            Some(json!({ "idToken": g2 })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(linked["user"]["id"], v2["user"]["id"]);
    assert_eq!(linked["user"]["providers"], json!(["apple", "google"]));
    h.cleanup().await;
}

#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn sessions_export_and_delete() {
    let h = Harness::new().await;
    let (_, a) = h.email_sign_in("del@example.com", None).await;
    h.clock.advance(Duration::seconds(31));
    let (_, b) = h.email_sign_in("del@example.com", None).await;
    let at = tok(&b, "accessToken");

    let (s, v) = h
        .call(Method::GET, "/v1/auth/sessions", Some(&at), None)
        .await;
    assert_eq!(s, StatusCode::OK);
    let sessions = v["sessions"].as_array().unwrap().clone();
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions.iter().filter(|s| s["current"] == true).count(), 1);
    assert_eq!(sessions[0]["deviceName"], "Pixel test");
    assert_eq!(sessions[0]["platform"], "android");
    let other = sessions.iter().find(|s| s["current"] == false).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (s, _) = h
        .call(
            Method::DELETE,
            &format!("/v1/auth/sessions/{other}"),
            Some(&at),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = h
        .call(
            Method::POST,
            "/v1/auth/refresh",
            None,
            Some(json!({ "refreshToken": tok(&a, "refreshToken") })),
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    // Someone else's session id is a 404.
    let (_, stranger) = h.email_sign_in("stranger@example.com", None).await;
    let (s, _) = h
        .call(
            Method::DELETE,
            &format!("/v1/auth/sessions/{other}"),
            Some(&tok(&stranger, "accessToken")),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let (s, v) = h
        .call(
            Method::PATCH,
            "/v1/me",
            Some(&at),
            Some(json!({ "displayName": "  Dee " })),
        )
        .await;
    assert_eq!(
        (s, v["displayName"].as_str()),
        (StatusCode::OK, Some("Dee"))
    );

    let (s, export) = h.call(Method::GET, "/v1/me/export", Some(&at), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(export["user"]["email"], "del@example.com");
    assert_eq!(export["sessions"].as_array().unwrap().len(), 1);
    assert_eq!(export["spy"]["userId"], export["user"]["id"]);

    let uid = b["user"]["id"].as_str().unwrap().to_string();
    let (s, _) = h.call(Method::DELETE, "/v1/me", Some(&at), None).await;
    assert_eq!(s, StatusCode::ACCEPTED);
    assert!(h.spy.purges.lock().unwrap().contains(&uid));
    // Everything is gone; the same email starts a brand-new account.
    let out = h
        .client
        .query()
        .table_name(&h.tables.identity)
        .key_condition_expression("pk = :p")
        .expression_attribute_values(":p", ddb::s(format!("USER#{uid}")))
        .send()
        .await
        .unwrap();
    assert_eq!(out.count(), 0);
    let (s, _) = h.call(Method::GET, "/v1/me", Some(&at), None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    h.clock.advance(Duration::seconds(31));
    let (s, fresh) = h.email_sign_in("del@example.com", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(fresh["isNewUser"], true);
    assert_ne!(fresh["user"]["id"].as_str(), Some(uid.as_str()));

    let (s, jwks) = h
        .call(Method::GET, "/.well-known/jwks.json", None, None)
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(jwks["keys"][0]["kid"], h.state.keys.active_kid());
    assert_eq!(jwks["keys"][0]["crv"], "Ed25519");
    h.cleanup().await;
}

// ---- a computer's browser sign-in (ADR 0111) --------------------------------

/// An app's side: its state, verifier and the page it opens.
struct Desktop {
    state: String,
    verifier: String,
}

impl Desktop {
    fn new(tag: &str) -> Self {
        Self {
            state: format!("state-{tag}-0123456789abcdefghijklmn"),
            verifier: format!("verifier-{tag}-0123456789abcdefghijklmnopqrstuvwxyz"),
        }
    }

    fn page(&self, provider: &str) -> String {
        format!(
            "/v1/auth/browser?provider={provider}&port=53127&state={}&challenge={}",
            self.state,
            challenge_of(&self.verifier)
        )
    }
}

fn between<'a>(s: &'a str, start: &str, end: &str) -> &'a str {
    let from = s.find(start).map(|i| i + start.len()).unwrap();
    &s[from..from + s[from..].find(end).unwrap()]
}

fn enc(s: &str) -> String {
    serde_urlencoded::to_string([("v", s)]).unwrap()[2..].to_string()
}

/// The code in a hand-off to the app's port, after checking it goes there
/// with the app's state.
fn handed_code(location: &str, app: &Desktop) -> String {
    let prefix = format!("http://127.0.0.1:53127/callback?state={}&code=", app.state);
    assert!(location.starts_with(&prefix), "{location}");
    location[prefix.len()..].to_string()
}

#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn browser_google_signs_in_once_with_the_verifier() {
    let h = Harness::new().await;
    let now = h.clock.now_secs();
    let app = Desktop::new("g");
    let (s, _, html) = h.browse(Method::GET, &app.page("google"), None).await;
    assert_eq!(s, StatusCode::OK);
    let ticket = between(&html, "name=\"ticket\" value=\"", "\"").to_string();
    let nonce = between(&html, "data-nonce=\"", "\"").to_string();
    let token = h.idp.token(
        GOOGLE_ISSUERS[0],
        BROWSER_GOOGLE,
        "g-browser-1",
        json!({ "nonce": nonce, "email": "gb@example.com", "email_verified": true, "name": "Gail" }),
        now,
    );
    let form = format!("ticket={}&credential={token}", enc(&ticket));
    let (s, location, _) = h
        .browse(Method::POST, "/v1/auth/browser/google", Some(&form))
        .await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    let code = handed_code(&location, &app);

    // Only the right verifier swaps it, and only once: a wrong one spends it.
    let swap = |code: &str, verifier: &str| json!({ "code": code, "verifier": verifier });
    let (s, v) = h
        .call(
            Method::POST,
            "/v1/auth/browser/exchange",
            None,
            Some(swap(&code, &app.verifier)),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["isNewUser"], true);
    assert_eq!(v["user"]["providers"], json!(["google"]));
    assert_eq!(v["user"]["email"], "gb@example.com");
    assert_eq!(v["user"]["displayName"], "Gail");
    let (s, v2) = h
        .call(
            Method::POST,
            "/v1/auth/browser/exchange",
            None,
            Some(swap(&code, &app.verifier)),
        )
        .await;
    assert_eq!(
        (s, v2["error"]["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_code"))
    );

    // The same Google account through the page again: the same user. A
    // wrong verifier spends the code.
    let (_, _, html) = h.browse(Method::GET, &app.page("google"), None).await;
    let ticket = between(&html, "name=\"ticket\" value=\"", "\"").to_string();
    let nonce = between(&html, "data-nonce=\"", "\"").to_string();
    let token = h.idp.token(
        GOOGLE_ISSUERS[0],
        BROWSER_GOOGLE,
        "g-browser-1",
        json!({ "nonce": nonce }),
        now,
    );
    let form = format!("ticket={}&credential={token}", enc(&ticket));
    let (_, location, _) = h
        .browse(Method::POST, "/v1/auth/browser/google", Some(&form))
        .await;
    let code = handed_code(&location, &app);
    let other = Desktop::new("other");
    let (s, v3) = h
        .call(
            Method::POST,
            "/v1/auth/browser/exchange",
            None,
            Some(swap(&code, &other.verifier)),
        )
        .await;
    assert_eq!(
        (s, v3["error"]["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_code"))
    );
    let (s, _) = h
        .call(
            Method::POST,
            "/v1/auth/browser/exchange",
            None,
            Some(swap(&code, &app.verifier)),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // A third time, swapped in time: the same account, not new.
    let (_, location, _) = {
        let (_, _, html) = h.browse(Method::GET, &app.page("google"), None).await;
        let ticket = between(&html, "name=\"ticket\" value=\"", "\"").to_string();
        let nonce = between(&html, "data-nonce=\"", "\"").to_string();
        let token = h.idp.token(
            GOOGLE_ISSUERS[0],
            BROWSER_GOOGLE,
            "g-browser-1",
            json!({ "nonce": nonce }),
            now,
        );
        let form = format!("ticket={}&credential={token}", enc(&ticket));
        h.browse(Method::POST, "/v1/auth/browser/google", Some(&form))
            .await
    };
    let code = handed_code(&location, &app);
    let (s, v4) = h
        .call(
            Method::POST,
            "/v1/auth/browser/exchange",
            None,
            Some(swap(&code, &app.verifier)),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v4["isNewUser"], false);
    assert_eq!(v4["user"]["id"], v["user"]["id"]);

    // A code past its two minutes.
    let (_, _, html) = h.browse(Method::GET, &app.page("google"), None).await;
    let ticket = between(&html, "name=\"ticket\" value=\"", "\"").to_string();
    let nonce = between(&html, "data-nonce=\"", "\"").to_string();
    let token = h.idp.token(
        GOOGLE_ISSUERS[0],
        BROWSER_GOOGLE,
        "g-browser-1",
        json!({ "nonce": nonce }),
        now,
    );
    let form = format!("ticket={}&credential={token}", enc(&ticket));
    let (_, location, _) = h
        .browse(Method::POST, "/v1/auth/browser/google", Some(&form))
        .await;
    let code = handed_code(&location, &app);
    h.clock.advance(Duration::seconds(CODE_SECS + 1));
    let (s, v5) = h
        .call(
            Method::POST,
            "/v1/auth/browser/exchange",
            None,
            Some(swap(&code, &app.verifier)),
        )
        .await;
    assert_eq!(
        (s, v5["error"]["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_code"))
    );

    // The code is stored hashed: no item names it.
    let raw = h
        .client
        .scan()
        .table_name(&h.tables.identity)
        .send()
        .await
        .unwrap();
    let dump = format!("{:?}", raw.items());
    assert!(!dump.contains(&code));
    h.cleanup().await;
}

#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn browser_apple_form_post_cancel_and_revoke() {
    let h = Harness::build(true).await;
    let now = h.clock.now_secs();
    let app = Desktop::new("a");
    let (s, location, _) = h.browse(Method::GET, &app.page("apple"), None).await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    let (base, query) = location.split_once('?').unwrap();
    assert_eq!(base, "https://appleid.apple.com/auth/authorize");
    let q: std::collections::HashMap<String, String> = serde_urlencoded::from_str(query).unwrap();
    assert_eq!(q["client_id"], BROWSER_APPLE);
    assert_eq!(
        q["redirect_uri"],
        format!("{BROWSER_ORIGIN}/v1/auth/browser/apple")
    );

    // The person closes Apple's page: back to the app, cancelled.
    let form = format!("state={}&error=user_cancelled_authorize", enc(&q["state"]));
    let (s, location, _) = h
        .browse(Method::POST, "/v1/auth/browser/apple", Some(&form))
        .await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    assert_eq!(
        location,
        format!(
            "http://127.0.0.1:53127/callback?state={}&error=cancelled",
            app.state
        )
    );

    // Signs in: Apple's form post with the ID token, the code and the name.
    let token = h.idp.token(
        APPLE_ISSUER,
        BROWSER_APPLE,
        "apple-browser-1",
        json!({ "nonce": q["nonce"], "email": "ab@privaterelay.appleid.com", "email_verified": "true" }),
        now,
    );
    let user =
        r#"{"name":{"firstName":"Ada","lastName":"Byron"},"email":"ab@privaterelay.appleid.com"}"#;
    let form = format!(
        "state={}&code=apple-auth-code&id_token={token}&user={}",
        enc(&q["state"]),
        enc(user)
    );
    let (s, location, _) = h
        .browse(Method::POST, "/v1/auth/browser/apple", Some(&form))
        .await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    let code = handed_code(&location, &app);
    let (s, v) = h
        .call(
            Method::POST,
            "/v1/auth/browser/exchange",
            None,
            Some(json!({ "code": code, "verifier": app.verifier })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["user"]["providers"], json!(["apple"]));
    assert_eq!(v["user"]["displayName"], "Ada Byron");
    // Apple's code was exchanged as the Services ID, with its return URL.
    let token_forms = h.idp.apple_forms("/auth/token").await;
    assert_eq!(token_forms.len(), 1);
    assert_eq!(token_forms[0]["client_id"], BROWSER_APPLE);
    assert_eq!(
        token_forms[0]["redirect_uri"],
        format!("{BROWSER_ORIGIN}/v1/auth/browser/apple")
    );
    assert_eq!(token_forms[0]["code"], "apple-auth-code");

    // Deleting the account revokes that token as the Services ID.
    let access = tok(&v, "accessToken");
    let (s, _) = h.call(Method::DELETE, "/v1/me", Some(&access), None).await;
    assert_eq!(s, StatusCode::ACCEPTED);
    let revokes = h.idp.apple_forms("/auth/revoke").await;
    assert_eq!(revokes.len(), 1);
    assert_eq!(revokes[0]["client_id"], BROWSER_APPLE);
    assert_eq!(revokes[0]["token"], "apple-web-refresh");
    h.cleanup().await;
}

/// `DELETE /v1/me` with the recording service's hook: the request queues
/// the account's clips and returns; the purge pass deletes every one of
/// them, and nobody else's (2026-12-05, `contracts/recording.md` →
/// Deleting the account).
#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn deleting_the_account_deletes_its_cloud_clips() {
    use camstead_recording::{
        AccountRecording, FakeMinter, MemoryBucket, MemoryRecordingStore,
        MemoryRecordingSubscriptions, RecordingHooks, RecordingService, RecordingStore,
        StoredCamera, Sweeper,
    };

    let store = Arc::new(MemoryRecordingStore::default());
    let hooks_store = store.clone();
    let h = Harness::build_with(false, move |clock| {
        vec![Arc::new(RecordingHooks {
            store: hooks_store,
            clock,
        }) as Arc<dyn AccountHooks>]
    })
    .await;
    let (_, me) = h.email_sign_in("clips@example.com", None).await;
    let uid = me["user"]["id"].as_str().unwrap().to_string();
    let other = "0192a8f0-0000-7000-8000-0000000000bb";
    let owners = Arc::new(camstead_plans::MemoryHubOwners::default());
    for (account, hub, cam) in [(uid.as_str(), "h1", "c1"), (other, "h10", "c1")] {
        let mut doc = AccountRecording::default();
        doc.cameras.push(StoredCamera::new(hub, cam, "Porch"));
        assert!(store.save(account, &doc, None, 0).await.unwrap());
        owners.link(hub, account);
    }
    let bucket = Arc::new(MemoryBucket::default());
    for i in 0..2300 {
        bucket.put(&format!("r30/h1/c1/main/2026-10-04/{i:05}_4000_e_x.mp4"));
    }
    bucket.put("r7/h1/c1/sub/2026-10-04/1_4000_e_x.mp4");
    bucket.put("r30/h10/c1/main/2026-10-04/1_4000_e_x.mp4");

    let (s, _) = h
        .call(
            Method::DELETE,
            "/v1/me",
            Some(&tok(&me, "accessToken")),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::ACCEPTED);
    // Queued, not deleted inside the request.
    assert_eq!(bucket.keys().len(), 2302);
    assert!(store.load(&uid).await.unwrap().is_none());
    assert_eq!(store.purges(None, 10).await.unwrap()[0].account_id, uid);

    // The homes purge unlinks the account's hubs.
    owners.unlink("h1");
    let sweeper = Sweeper {
        service: Arc::new(RecordingService {
            store: store.clone(),
            subscriptions: Arc::new(MemoryRecordingSubscriptions::default()),
            owners,
            minter: Arc::new(FakeMinter::default()),
            clock: h.state.clock.clone(),
        }),
        bucket: bucket.clone(),
    };
    let r = sweeper.run_purges().await.unwrap();
    assert_eq!((r.objects_deleted, r.purged_accounts), (2301, 1));
    assert_eq!(
        bucket.keys(),
        vec!["r30/h10/c1/main/2026-10-04/1_4000_e_x.mp4".to_string()]
    );
    assert!(store.load(other).await.unwrap().is_some());
    h.cleanup().await;
}

/// `POST /v1/me/terms` (`contracts/accounts.md` "Accepting the terms").
#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn terms_are_recorded_once_and_deleted_with_the_account() {
    let h = Harness::new().await;
    let version = camstead_domain::auth::TERMS_VERSION;
    let (_, s) = h.email_sign_in("terms@example.com", None).await;
    let at = tok(&s, "accessToken");
    let uid = s["user"]["id"].as_str().unwrap().to_string();
    let body = json!({ "version": version });

    // Not signed in.
    let (st, _) = h
        .call(Method::POST, "/v1/me/terms", None, Some(body.clone()))
        .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Nothing accepted yet; sign-in answers carry no `terms`.
    assert!(s["user"].get("terms").is_none());
    let (st, me) = h.call(Method::GET, "/v1/me", Some(&at), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        me["terms"],
        json!({ "current": version, "accepted": null, "acceptedAt": null })
    );

    // Any version but the current one.
    for bad in [json!({ "version": "2020-01-01" }), json!({ "version": "" })] {
        let (st, v) = h
            .call(Method::POST, "/v1/me/terms", Some(&at), Some(bad))
            .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        assert_eq!(v["error"]["code"], "terms_version");
    }
    let (_, me) = h.call(Method::GET, "/v1/me", Some(&at), None).await;
    assert!(me["terms"]["accepted"].is_null());

    // 200, and `GET /v1/me` and the export show it.
    let first = h.clock.now();
    let (st, v) = h
        .call(Method::POST, "/v1/me/terms", Some(&at), Some(body.clone()))
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let accepted_at = v["acceptedAt"].as_str().unwrap().to_string();
    assert_eq!(
        v,
        json!({ "current": version, "accepted": version, "acceptedAt": accepted_at })
    );
    assert_eq!(
        accepted_at,
        camstead_platform::clock::rfc3339(first),
        "UTC time of the call"
    );
    let (_, me) = h.call(Method::GET, "/v1/me", Some(&at), None).await;
    assert_eq!(me["terms"], v);
    let (_, export) = h.call(Method::GET, "/v1/me/export", Some(&at), None).await;
    assert_eq!(export["user"]["terms"], v);

    // Idempotent: the first `acceptedAt` stays.
    h.clock.advance(Duration::minutes(5));
    let (st, again) = h
        .call(Method::POST, "/v1/me/terms", Some(&at), Some(body))
        .await;
    assert_eq!((st, &again), (StatusCode::OK, &v));
    // Other writes to the profile keep it.
    let (_, patched) = h
        .call(
            Method::PATCH,
            "/v1/me",
            Some(&at),
            Some(json!({ "displayName": "Tee" })),
        )
        .await;
    assert_eq!(patched["terms"], v);

    // Deleted with the account.
    let (st, _) = h.call(Method::DELETE, "/v1/me", Some(&at), None).await;
    assert_eq!(st, StatusCode::ACCEPTED);
    let left = h
        .client
        .query()
        .table_name(&h.tables.identity)
        .key_condition_expression("pk = :p")
        .expression_attribute_values(":p", ddb::s(format!("USER#{uid}")))
        .send()
        .await
        .unwrap();
    assert_eq!(left.count(), 0);
    let (st, _) = h
        .call(
            Method::POST,
            "/v1/me/terms",
            Some(&at),
            Some(json!({ "version": version })),
        )
        .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    h.cleanup().await;
}
