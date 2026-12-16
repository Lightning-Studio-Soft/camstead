//! Auth e2e. `#[ignore]`d: run through `make e2e` / `make e2e ENV=dev`.

use camstead_e2e::{Api, Session, b64url, e2e_email, sha256_hex};
use reqwest::{Method, StatusCode};
use serde_json::json;

#[tokio::test]
#[ignore = "needs a running cloud (make e2e)"]
async fn guest_refresh_rotation_and_reuse_revocation() {
    let api = Api::from_env();
    let _clock = api.exclusive_clock().await;
    let g = api.guest().await;
    let (s, me) = api.get("/v1/me", &g.access).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(me["kind"], "guest");

    let (s, r1) = api
        .post(
            "/v1/auth/refresh",
            None,
            json!({ "refreshToken": g.refresh }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r1}");
    let r1 = Session::from(r1);
    assert_ne!(r1.refresh, g.refresh);
    // Racing refresh with the old token inside the grace window → same new token.
    let (s, again) = api
        .post(
            "/v1/auth/refresh",
            None,
            json!({ "refreshToken": g.refresh }),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(Session::from(again).refresh, r1.refresh);
    // After the 30 s grace window, the old token is theft → session revoked.
    api.wait(32).await;
    let (s, v) = api
        .post(
            "/v1/auth/refresh",
            None,
            json!({ "refreshToken": g.refresh }),
        )
        .await;
    assert_eq!(
        (s, v["error"]["code"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("session_revoked"))
    );
    let (s, _) = api
        .post(
            "/v1/auth/refresh",
            None,
            json!({ "refreshToken": r1.refresh }),
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    api.delete(&r1).await;
}

#[tokio::test]
#[ignore = "needs a running cloud (make e2e)"]
async fn link_collision_and_merge() {
    let api = Api::from_env();
    if api.is_prod() {
        eprintln!("skipped: prod gives e2e addresses no fixed email code");
        return;
    }
    let _clock = api.exclusive_clock().await;
    let email = e2e_email();
    let g1 = api.guest().await;
    let (s, v) = api.email(&email, Some(&g1.access)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let member = Session::from(v);
    assert_eq!(member.user_id, g1.user_id);
    assert_eq!(member.raw["user"]["kind"], "member");

    let g2 = api.guest().await;
    api.wait(31).await; // email resend cooldown
    let (s, v) = api.email(&email, Some(&g2.access)).await;
    assert_eq!(
        (s, v["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("existing_account"))
    );
    let (s, v) = api
        .post(
            "/v1/auth/merge",
            Some(&member.access),
            json!({ "guestRefreshToken": g2.refresh }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, _) = api
        .post(
            "/v1/auth/refresh",
            None,
            json!({ "refreshToken": g2.refresh }),
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    api.delete(&member).await;
}

#[tokio::test]
#[ignore = "needs a running cloud (make e2e)"]
async fn account_lifecycle_logout_and_delete() {
    let api = Api::from_env();
    if api.is_prod() {
        eprintln!("skipped: prod gives e2e addresses no fixed email code");
        return;
    }
    let _clock = api.exclusive_clock().await;
    let email = e2e_email();
    let (s, v) = api.email(&email, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["isNewUser"], true);
    let me = Session::from(v);

    let (s, v) = api
        .call(
            Method::PATCH,
            "/v1/me",
            Some(&me.access),
            Some(json!({ "displayName": "E2E" })),
        )
        .await;
    assert_eq!(
        (s, v["displayName"].as_str()),
        (StatusCode::OK, Some("E2E"))
    );

    // A second device signs in, then logs out: only that session ends.
    api.wait(31).await;
    let (s, v) = api.email(&email, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let second = Session::from(v);
    let (s, sessions) = api.get("/v1/auth/sessions", &me.access).await;
    assert_eq!(s, StatusCode::OK);
    let list = sessions["sessions"].as_array().unwrap();
    assert_eq!(list.len(), 2, "{sessions}");
    assert_eq!(list.iter().filter(|x| x["current"] == true).count(), 1);
    let (s, _) = api
        .call(Method::POST, "/v1/auth/logout", Some(&second.access), None)
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, v) = api
        .post(
            "/v1/auth/refresh",
            None,
            json!({ "refreshToken": second.refresh }),
        )
        .await;
    assert_eq!(
        (s, v["error"]["code"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("session_revoked"))
    );

    let (s, export) = api.get("/v1/me/export", &me.access).await;
    assert_eq!(
        (s, export["user"]["email"].as_str()),
        (StatusCode::OK, Some(email.as_str()))
    );
    assert_eq!(export["sessions"].as_array().unwrap().len(), 1);
    let (s, jwks) = api
        .call(Method::GET, "/.well-known/jwks.json", None, None)
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(jwks["keys"][0]["crv"], "Ed25519");

    api.delete(&me).await;
    let (s, _) = api
        .post(
            "/v1/auth/refresh",
            None,
            json!({ "refreshToken": me.refresh }),
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _) = api.get("/v1/me", &me.access).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    api.wait(31).await;
    let (s, v) = api.email(&email, None).await;
    assert_eq!((s, v["isNewUser"].as_bool()), (StatusCode::OK, Some(true)));
    assert_ne!(v["user"]["id"].as_str(), Some(me.user_id.as_str()));
    api.delete(&Session::from(v)).await;
}

#[tokio::test]
#[ignore = "needs a running cloud (make e2e)"]
async fn local_only_apple_google_and_real_email_codes() {
    let api = Api::from_env();
    if !api.is_local() {
        return; // needs the fake identity provider and mail outbox
    }
    let sub = format!("apple-{}", camstead_e2e::tag());
    let raw_nonce = "e2e-raw-nonce";
    // The app sends SHA-256(rawNonce) to Apple; the token carries it back.
    let hashed = sha256_hex(raw_nonce.as_bytes());
    let (_, t) = api.post("/_local/id-token", None, json!({ "provider": "apple", "sub": sub, "nonce": hashed, "email": format!("{sub}@privaterelay.appleid.com"), "emailVerified": true })).await;
    let (s, v) = api.post("/v1/auth/apple", None, json!({ "identityToken": t["idToken"], "rawNonce": raw_nonce, "displayName": "Apple E2E" })).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let apple = Session::from(v);
    assert_eq!(apple.raw["user"]["providers"], json!(["apple"]));

    let gsub = format!("google-{}", camstead_e2e::tag());
    let (_, t) = api.post("/_local/id-token", None, json!({ "provider": "google", "sub": gsub, "email": "g@example.com", "emailVerified": true })).await;
    let (s, v) = api
        .post(
            "/v1/auth/google",
            Some(&apple.access),
            json!({ "idToken": t["idToken"] }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["user"]["providers"], json!(["apple", "google"]));

    // A normal address goes through the (fake) mailer.
    let email = format!("real-{}@example.com", camstead_e2e::tag());
    let (s, _) = api
        .post("/v1/auth/email/start", None, json!({ "email": email }))
        .await;
    assert_eq!(s, StatusCode::ACCEPTED);
    let (_, outbox) = api
        .call(
            Method::GET,
            &format!("/_local/outbox?email={email}"),
            None,
            None,
        )
        .await;
    let code = outbox["codes"][0]["code"].as_str().unwrap().to_string();
    assert_eq!(
        outbox["codes"][0]["subject"],
        format!("{code} is your Camstead code")
    );
    let (s, v) = api
        .post(
            "/v1/auth/email/verify",
            None,
            json!({ "email": email, "code": code }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    api.delete(&Session::from(v)).await;
    api.delete(&apple).await;
}

#[tokio::test]
#[ignore = "needs a running cloud (make e2e)"]
async fn turn_returns_ice_servers_to_signed_in_users() {
    let api = Api::from_env();
    let g = api.guest().await;
    let (s, v) = api.get("/v1/turn", &g.access).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let urls = v["iceServers"][0]["urls"].as_array().unwrap();
    assert!(
        urls.iter()
            .all(|u| u.as_str().unwrap().starts_with("stun:")),
        "{v}"
    );
    assert!(v["ttlSeconds"].as_u64().unwrap() > 0);
    let (s, _) = api.call(Method::GET, "/v1/turn", None, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    api.delete(&g).await;
}

/// A computer's browser sign-in (ADR 0111) against the local server: this
/// test is the app (state, PKCE verifier, the code swap), the browser
/// (the page, the form posts, the redirects, read but not followed to the
/// app's port) and Google and Apple (the fake provider's ID tokens with
/// the page's nonce, for the browser's clients).
#[tokio::test]
#[ignore = "needs a running cloud (make e2e)"]
async fn local_only_browser_sign_in_google_and_apple() {
    let api = Api::from_env();
    if !api.is_local() {
        return; // needs the fake identity provider
    }
    let browser = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let (s, v) = api
        .call(Method::GET, "/v1/auth/browser/providers", None, None)
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["providers"], json!(["google", "apple"]));

    let state = b64url(&rand_bytes());
    let verifier = b64url(&rand_bytes());
    let challenge = {
        use sha2::Digest as _;
        b64url(&sha2::Sha256::digest(verifier.as_bytes()))
    };
    let page = |provider: &str| {
        format!(
            "{}/v1/auth/browser?provider={provider}&port=53127&state={state}&challenge={challenge}",
            api.base
        )
    };
    let callback = format!("http://127.0.0.1:53127/callback?state={state}&code=");
    let swap = |code: String| {
        api.post(
            "/v1/auth/browser/exchange",
            None,
            json!({ "code": code, "verifier": verifier }),
        )
    };

    // Google: the page, its nonce and ticket, the token posted back.
    let resp = browser.get(page("google")).send().await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let csp = resp.headers()["content-security-policy"]
        .to_str()
        .unwrap()
        .to_string();
    assert!(
        csp.contains("form-action 'self' http://127.0.0.1:53127;"),
        "{csp}"
    );
    let html = resp.text().await.unwrap();
    let ticket = between(&html, "name=\"ticket\" value=\"", "\"");
    let nonce = between(&html, "data-nonce=\"", "\"");
    let gsub = format!("google-browser-{}", camstead_e2e::tag());
    let (_, t) = api.post("/_local/id-token", None, json!({ "provider": "google", "aud": "local-google-browser", "sub": gsub, "nonce": nonce, "email": "gb@example.com", "emailVerified": true })).await;
    let resp = browser
        .post(format!("{}/v1/auth/browser/google", api.base))
        .form(&[
            ("ticket", ticket),
            ("credential", t["idToken"].as_str().unwrap()),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SEE_OTHER);
    let location = resp.headers()["location"].to_str().unwrap().to_string();
    let code = location
        .strip_prefix(&callback)
        .unwrap_or_else(|| panic!("{location}"))
        .to_string();
    let (s, v) = swap(code.clone()).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["user"]["providers"], json!(["google"]));
    let google = Session::from(v);
    let (s, v) = swap(code).await;
    assert_eq!(
        (s, v["error"]["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_code"))
    );
    // A token minted for the native client, not the browser's, is refused.
    let html = browser
        .get(page("google"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let ticket = between(&html, "name=\"ticket\" value=\"", "\"");
    let nonce = between(&html, "data-nonce=\"", "\"");
    let (_, t) = api
        .post(
            "/_local/id-token",
            None,
            json!({ "provider": "google", "sub": gsub, "nonce": nonce }),
        )
        .await;
    let resp = browser
        .post(format!("{}/v1/auth/browser/google", api.base))
        .form(&[
            ("ticket", ticket),
            ("credential", t["idToken"].as_str().unwrap()),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    assert!(resp.headers().get("location").is_none());

    // Apple: straight to Apple's page; Apple's form post comes back here.
    let resp = browser.get(page("apple")).send().await.unwrap();
    assert_eq!(resp.status(), StatusCode::SEE_OTHER);
    let to_apple = resp.headers()["location"].to_str().unwrap().to_string();
    let (base, query) = to_apple.split_once('?').unwrap();
    assert_eq!(base, "https://appleid.apple.com/auth/authorize");
    let q: std::collections::HashMap<String, String> = query
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| {
            let v = percent_encoding::percent_decode_str(v).decode_utf8_lossy();
            (k.to_string(), v.to_string())
        })
        .collect();
    assert_eq!(q["response_mode"], "form_post");
    assert!(
        q["redirect_uri"].ends_with("/v1/auth/browser/apple"),
        "{}",
        q["redirect_uri"]
    );
    let asub = format!("apple-browser-{}", camstead_e2e::tag());
    let (_, t) = api.post("/_local/id-token", None, json!({ "provider": "apple", "aud": q["client_id"], "sub": asub, "nonce": q["nonce"], "email": format!("{asub}@privaterelay.appleid.com"), "emailVerified": true })).await;
    let resp = browser
        .post(format!("{}/v1/auth/browser/apple", api.base))
        .form(&[
            ("state", q["state"].as_str()),
            ("id_token", t["idToken"].as_str().unwrap()),
            ("user", r#"{"name":{"firstName":"Ada","lastName":"E2E"}}"#),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SEE_OTHER);
    let location = resp.headers()["location"].to_str().unwrap().to_string();
    let code = location
        .strip_prefix(&callback)
        .unwrap_or_else(|| panic!("{location}"))
        .to_string();
    let (s, v) = swap(code).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["user"]["displayName"], "Ada E2E");
    let apple = Session::from(v);

    // Where the app sends the browser last.
    let resp = browser
        .get(format!("{}/v1/auth/browser/done?result=done", api.base))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(resp.text().await.unwrap().contains("Signed in"));
    api.delete(&google).await;
    api.delete(&apple).await;
}

fn rand_bytes() -> [u8; 32] {
    let mut b = [0u8; 32];
    aws_lc_rs::rand::fill(&mut b).unwrap();
    b
}

fn between<'a>(s: &'a str, start: &str, end: &str) -> &'a str {
    let from = s
        .find(start)
        .map(|i| i + start.len())
        .unwrap_or_else(|| panic!("{start} in {s}"));
    &s[from..from + s[from..].find(end).unwrap()]
}
