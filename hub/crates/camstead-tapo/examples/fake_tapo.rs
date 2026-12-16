//! The fake Tapo camera or H200 hub from the tests, on ports, for QA
//! (`docs/qa/2026-10-21-tapo`, ADR 0059):
//!
//! ```text
//! cargo run -p camstead-tapo --example fake_tapo -- --bind 127.0.0.2 [--api-port 18443] [--stream-port 8800] \
//!     --control 18444 [--hub] [--h265] [--login secure|plain|tpap] [--password …] [--snapshot picture.jpg] \
//!     [--onvif-port 2020 --rtsp rtsp://127.0.0.1:18614] [--doorbell-port 20005]
//! ```
//!
//! The local API over HTTPS on `--api-port` and the encrypted stream on
//! `--stream-port`, both on `--bind` (give each fake its own loopback
//! address: the hub reaches every Tapo device on the same ports). `--hub`:
//! an H200 with a battery camera and a doorbell. `--onvif-port` with
//! `--rtsp`: the Camera Account's ONVIF (camstead-onvif's fake, user
//! `camstead`, password `fake-camera-pw`), its streams at `<rtsp>/main` and
//! `/sub`. Control over HTTP on `--control` at the same address, no login:
//! `POST /qa/ring` (a doorbell press from this address), `POST
//! /qa/person?seconds=4` (ONVIF's IsPeople on, then off), `GET /qa/state`.

// The fake's own `#![allow(dead_code)]` covers what the example leaves unused.
#[path = "../tests/fake/mod.rs"]
mod fake;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::{Query, State};
use axum::routing::{get, post};
use serde_json::{Value, json};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

struct Qa {
    fake: fake::Fake,
    onvif: Option<Arc<fake::onvif::Cam>>,
}

async fn ring(State(qa): State<Arc<Qa>>) -> &'static str {
    qa.fake.ring();
    "rang\n"
}

async fn person(State(qa): State<Arc<Qa>>, Query(q): Query<HashMap<String, String>>) -> &'static str {
    let Some(onvif) = qa.onvif.clone() else {
        return "no ONVIF here\n";
    };
    let secs = q.get("seconds").and_then(|s| s.parse().ok()).unwrap_or(4u64);
    onvif.push(fake::onvif::tapo_message("IsPeople", "true"));
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(secs)).await;
        onvif.push(fake::onvif::tapo_message("IsPeople", "false"));
    });
    "a person\n"
}

async fn state(State(qa): State<Arc<Qa>>) -> axum::Json<Value> {
    let s = qa.fake.state();
    let by = |m: &HashMap<String, bool>| {
        m.iter()
            .map(|(k, v)| (if k.is_empty() { "device".to_string() } else { k.clone() }, *v))
            .collect::<HashMap<_, _>>()
    };
    axum::Json(json!({
        "loginRequests": s.login_requests,
        "passwordTries": s.password_tries,
        "refusals": s.refusals,
        "blocked": s.blocked_until.is_some_and(|t| t > tokio::time::Instant::now()),
        "streamLogins": s.stream_logins,
        "streamRefusals": s.stream_refusals,
        "previews": s.previews,
        "viewers": s.viewers,
        "pictures": s.pictures,
        "talks": s.talks,
        "talkBytes": s.talk_bytes,
        "presets": s.presets.get("").cloned().unwrap_or_default().iter().map(|(id, name)| json!({ "id": id, "name": name })).collect::<Vec<_>>(),
        "privacy": by(&s.privacy),
        "light": by(&s.light),
        "siren": by(&s.siren),
        "moves": s.moves.len(),
        "wakes": s.wakes,
        "childCalls": s.calls.iter().filter(|(c, _)| !c.is_empty()).count(),
        "calls": s.calls.len(),
    }))
}

#[tokio::main]
async fn main() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let args: Vec<String> = std::env::args().collect();
    let num = |name: &str, default: u16| arg(&args, name).map_or(default, |v| v.parse().expect(name));
    let mut cfg = if args.iter().any(|a| a == "--hub") {
        fake::Config::hub()
    } else {
        fake::Config::camera()
    };
    cfg.bind = arg(&args, "--bind").unwrap_or_else(|| "127.0.0.1".into());
    cfg.api_port = num("--api-port", 18443);
    cfg.stream_port = num("--stream-port", 8800);
    cfg.doorbell_port = num("--doorbell-port", 20005);
    cfg.device.h265 = args.iter().any(|a| a == "--h265");
    if let Some(p) = arg(&args, "--password") {
        cfg.password = p;
    }
    if let Some(path) = arg(&args, "--snapshot") {
        cfg.picture = std::fs::read(path).expect("--snapshot");
    }
    cfg.login = match arg(&args, "--login").as_deref() {
        Some("plain") => fake::Login::Plain,
        Some("tpap") => fake::Login::Tpap,
        _ => fake::Login::Secure,
    };
    let bind = cfg.bind.clone();
    let fake = fake::Fake::start(cfg).await;
    let onvif = match (arg(&args, "--onvif-port"), arg(&args, "--rtsp")) {
        (Some(port), Some(rtsp)) => {
            let kind = fake::onvif::Kind {
                rtsp: Some(rtsp),
                hold_pulls: true,
                ..Default::default()
            };
            let (cam, at) = fake::onvif::start_on(kind, &format!("{bind}:{port}")).await;
            println!("its ONVIF on {at}");
            Some(cam)
        }
        _ => None,
    };
    println!("fake Tapo: API {}, stream {}", fake.api, fake.stream);
    let qa = Arc::new(Qa { fake, onvif });
    let app = Router::new()
        .route("/qa/ring", post(ring))
        .route("/qa/person", post(person))
        .route("/qa/state", get(state))
        .with_state(Arc::clone(&qa));
    let control = tokio::net::TcpListener::bind((bind.as_str(), num("--control", 18444)))
        .await
        .expect("--control");
    tokio::select! {
        _ = axum::serve(control, app) => {}
        _ = tokio::signal::ctrl_c() => {}
    }
}
