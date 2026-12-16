//! An RTSP camera's pictures from its brand preset's address (ADR 0052),
//! against a small HTTP camera here: Basic and Digest logins, a login in
//! the query filled only for the request, a refused login not asked again,
//! and what the check at setup keeps.

use std::sync::{Arc, Mutex};

use camstead_core::api::StreamId;
use camstead_core::driver::{DriverError, DriverFactory};
use camstead_rtsp::snapshot::{Challenge, checked_preset, digest_authorization_for, parse_challenge, request_uri};
use camstead_rtsp::{RtspFactory, SNAPSHOT_URL};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const USER: &str = "admin";
const PASS: &str = "p@ss w&rd";
const JPEG: &[u8] = b"\xff\xd8\xff\xe0 a picture \xff\xd9";

#[derive(Clone, Copy, PartialEq)]
enum Login {
    Basic,
    Digest,
    /// `usr=` and `pwd=` in the query (Foscam), no challenge.
    InQuery,
    /// Refuses every login.
    Never,
}

/// Each request's first line and `Authorization`, in order.
type Requests = Mutex<Vec<(String, Option<String>)>>;

/// A camera's web server: `/snap.jpg` (a JPEG), `/page` (HTML),
/// `/moved` (a redirect to `/snap.jpg`).
struct Camera {
    port: u16,
    seen: Arc<Requests>,
}

async fn camera(login: Login) -> Camera {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let s = Arc::clone(&seen);
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let seen = Arc::clone(&s);
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                loop {
                    let Ok(n) = sock.read(&mut chunk).await else { return };
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    while let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..end]).into_owned();
                        buf.drain(..end + 4);
                        let reply = answer(&head, login, &seen);
                        if sock.write_all(&reply).await.is_err() {
                            return;
                        }
                    }
                }
            });
        }
    });
    Camera { port, seen }
}

const NONCE: &str = "dcd98b7102dd2f0e8b11d0f600bfb0c093";

fn answer(head: &str, login: Login, seen: &Requests) -> Vec<u8> {
    let mut lines = head.lines();
    let first = lines.next().unwrap_or_default().to_string();
    let auth = lines.find_map(|l| {
        l.split_once(':')
            .filter(|(k, _)| k.eq_ignore_ascii_case("authorization"))
            .map(|(_, v)| v.trim().to_string())
    });
    seen.lock().unwrap().push((first.clone(), auth.clone()));
    let target = first.split(' ').nth(1).unwrap_or_default().to_string();
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let refused =
        |challenge: &str| format!("HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: {challenge}\r\nContent-Length: 0\r\n\r\n").into_bytes();
    let ok = match login {
        Login::Basic => {
            use base64::Engine;
            let want = format!(
                "Basic {}",
                base64::engine::general_purpose::STANDARD.encode(format!("{USER}:{PASS}"))
            );
            if auth.as_deref() != Some(want.as_str()) {
                return refused("Basic realm=\"cam\"");
            }
            true
        }
        Login::Digest => {
            let challenge = format!("Digest realm=\"cam\", qop=\"auth\", nonce=\"{NONCE}\"");
            let Some(got) = auth.filter(|a| a.starts_with("Digest ")) else {
                return refused(&challenge);
            };
            // What a right answer to this request would be, with its cnonce.
            let c: Challenge = parse_challenge(&challenge).unwrap();
            let cnonce = got.split("cnonce=\"").nth(1).and_then(|r| r.split('"').next()).unwrap_or_default();
            let want = digest_authorization_for(&c, "GET", USER, PASS, &request_uri(&format!("http://h{target}")), cnonce, 1).unwrap();
            if got != want {
                return refused(&challenge);
            }
            true
        }
        Login::InQuery => query.contains("usr=admin") && query.contains("pwd=p%40ss%20w%26rd"),
        Login::Never => return refused("Basic realm=\"cam\""),
    };
    if !ok {
        return b"HTTP/1.1 200 OK\r\nContent-Type: text/xml\r\nContent-Length: 13\r\n\r\n<result>-2</result>"[..].to_vec();
    }
    match path {
        "/snap.jpg" | "/cgi-bin/CGIProxy.fcgi" => {
            let mut out = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n",
                JPEG.len()
            )
            .into_bytes();
            out.extend_from_slice(JPEG);
            out
        }
        "/page" => b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 6\r\n\r\n<html>".to_vec(),
        "/moved" => b"HTTP/1.1 302 Found\r\nLocation: /snap.jpg\r\nContent-Length: 0\r\n\r\n".to_vec(),
        _ => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_vec(),
    }
}

fn restored(snapshot_url: Option<String>) -> Arc<dyn camstead_core::driver::CameraDriver> {
    RtspFactory
        .restore(
            "127.0.0.1",
            USER,
            PASS,
            &json!({ "mainUrl": "rtsp://127.0.0.1/main", "subUrl": null, SNAPSHOT_URL: snapshot_url }),
        )
        .unwrap()
}

#[tokio::test]
async fn a_picture_with_a_basic_login() {
    let cam = camera(Login::Basic).await;
    let driver = restored(Some(format!("http://127.0.0.1:{}/snap.jpg", cam.port)));
    assert_eq!(driver.snapshot(StreamId::Sub).await.unwrap().as_ref(), JPEG);
    // Asked without a login first, then with the one the camera asked for.
    let seen = cam.seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    assert!(seen[0].1.is_none() && seen[1].1.as_deref().is_some_and(|a| a.starts_with("Basic ")));
}

#[tokio::test]
async fn a_picture_with_a_digest_login() {
    let cam = camera(Login::Digest).await;
    let driver = restored(Some(format!("http://127.0.0.1:{}/snap.jpg", cam.port)));
    assert_eq!(driver.snapshot(StreamId::Sub).await.unwrap().as_ref(), JPEG);
    let seen = cam.seen.lock().unwrap();
    assert!(seen[1].1.as_deref().is_some_and(|a| a.starts_with("Digest ")), "{:?}", seen[1]);
}

#[tokio::test]
async fn a_login_in_the_query_is_filled_for_the_request_only() {
    let cam = camera(Login::InQuery).await;
    let url = format!(
        "http://127.0.0.1:{}/cgi-bin/CGIProxy.fcgi?cmd=snapPicture2&usr={{user}}&pwd={{pass}}",
        cam.port
    );
    let driver = restored(Some(url.clone()));
    assert_eq!(driver.snapshot(StreamId::Sub).await.unwrap().as_ref(), JPEG);
    let first = cam.seen.lock().unwrap()[0].0.clone();
    assert!(first.contains("usr=admin&pwd=p%40ss%20w%26rd"), "percent-encoded: {first}");
    // The check at setup keeps the address as it was, never the filled one.
    assert_eq!(checked_preset(&url, USER, PASS).await.as_deref(), Some(url.as_str()));
}

#[tokio::test]
async fn a_refused_login_is_not_asked_again_for_a_while() {
    let cam = camera(Login::Never).await;
    let driver = restored(Some(format!("http://127.0.0.1:{}/snap.jpg", cam.port)));
    assert!(matches!(driver.snapshot(StreamId::Sub).await, Err(DriverError::AuthFailed)));
    let asked = cam.seen.lock().unwrap().len();
    assert_eq!(asked, 2, "one try without a login, one with it");
    for _ in 0..3 {
        assert!(matches!(driver.snapshot(StreamId::Sub).await, Err(DriverError::AuthFailed)));
    }
    assert_eq!(cam.seen.lock().unwrap().len(), asked, "held: the camera isn't asked again");
}

#[tokio::test]
async fn without_an_address_there_are_no_pictures() {
    assert!(matches!(
        restored(None).snapshot(StreamId::Sub).await,
        Err(DriverError::Unsupported(_))
    ));
}

#[tokio::test]
async fn the_check_at_setup_keeps_only_an_address_that_gave_a_jpeg() {
    let cam = camera(Login::Basic).await;
    let at = |path: &str| format!("http://127.0.0.1:{}{path}", cam.port);
    assert_eq!(checked_preset(&at("/snap.jpg"), USER, PASS).await, Some(at("/snap.jpg")));
    // Past a redirect: where it went.
    assert_eq!(checked_preset(&at("/moved"), USER, PASS).await, Some(at("/snap.jpg")));
    assert_eq!(checked_preset(&at("/page"), USER, PASS).await, None, "not a JPEG");
    assert_eq!(checked_preset(&at("/nothing"), USER, PASS).await, None, "404");
    assert_eq!(checked_preset(&at("/snap.jpg"), USER, "wrong").await, None, "refused");
    assert_eq!(checked_preset("rtsp://127.0.0.1:80/live/jpeg", USER, PASS).await, None, "not HTTP");
    // Nothing listening.
    let closed = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = closed.local_addr().unwrap().port();
    drop(closed);
    assert_eq!(checked_preset(&format!("http://127.0.0.1:{port}/snap.jpg"), USER, PASS).await, None);
}
