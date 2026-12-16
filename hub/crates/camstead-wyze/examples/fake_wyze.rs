//! A fake Wyze cloud for QA (ADR 0070): the sign-in with the developer key
//! and Wyze's code, the refresh, the device list (a Cam v3, a Video
//! Doorbell v2, a Battery Cam Pro, a Cam Pan v4 and a plug), the event
//! list, thumbnails, the web viewer's `get-streams` and a Kinesis channel
//! with a str0m master sending a test pattern and a tone.
//!
//! `cargo run -p camstead-wyze --features fake --example fake_wyze -- --port 19500 [--mfa sms|email|totp|none] [--no-rotate]
//!  [--tutk <ip>,<ip>,<ip> --tutk-port 19940 --tutk-control 19921]`
//!
//! The account: `owner@example.com`, password `Fake-wyze-pass-1`, the key
//! id `fake-key-id-0001` and API key `not-a-real-wyze-api-key-0000000001`,
//! code `135790` (all made up). Point a QA hub (`--features qa`) at it
//! with `CAMSTEAD_QA_WYZE_CLOUD=http://127.0.0.1:19500/`. Controls:
//! `POST /_fake/motion/{mac}?person=1`, `/_fake/ding/{mac}`,
//! `/_fake/expire`, `/_fake/revoke`, `/_fake/down`, `/_fake/up`,
//! `/_fake/offline/{mac}/{0|1}`, `/_fake/remaining/{n}`; `GET
//! /_fake/state`.
//!
//! With `--tutk` (ADR 0082), the porch camera, the doorbell and a first
//! Video Doorbell ("Side Door") are also fake TUTK cameras at home, at
//! those addresses and `--tutk-port` (a QA hub with
//! `CAMSTEAD_QA_TUTK_PORT`): the Cam v3 on the plain form with a DTLS
//! cookie and 16-bit PCM, the Doorbell v2 on CC51 with µ-law, the Side
//! Door with A-law and the older resolution command
//! (`camstead_wyze::fake::camera::HOMES`). Their controls on
//! `--tutk-control`: `POST /tutk/{mac}/power/{0|1}`, `GET /tutk` (what
//! each saw).

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::routing::{get, post};
use camstead_tutk::fake::Stats;
use camstead_wyze::fake::camera::{FakeCamera, HOMES};
use camstead_wyze::fake::{FakeDevice, FakeTutk, FakeWyze, Mfa, Options};
use serde_json::{Value, json};

type Cameras = Arc<Vec<(&'static str, FakeCamera)>>;

#[tokio::main]
async fn main() {
    let mut opts = Options::default();
    let mut port = 19500u16;
    let mut tutk: Vec<String> = Vec::new();
    let mut tutk_port = 19940u16;
    let mut control = 19921u16;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--port" => port = args.next().and_then(|p| p.parse().ok()).expect("--port <n>"),
            "--mfa" => {
                opts.mfa = match args.next().as_deref() {
                    Some("sms") => Mfa::Sms,
                    Some("email") => Mfa::Email,
                    Some("totp") => Mfa::Totp,
                    Some("none") => Mfa::None,
                    other => panic!("--mfa sms|email|totp|none, not {other:?}"),
                }
            }
            "--no-rotate" => opts.rotate = false,
            "--tutk" => tutk = args.next().expect("--tutk <ip>,<ip>,<ip>").split(',').map(str::to_string).collect(),
            "--tutk-port" => tutk_port = args.next().and_then(|p| p.parse().ok()).expect("--tutk-port <n>"),
            "--tutk-control" => control = args.next().and_then(|p| p.parse().ok()).expect("--tutk-control <n>"),
            other => panic!("unknown argument {other}"),
        }
    }
    let mut cameras = Vec::new();
    for (home, ip) in HOMES.iter().zip(&tutk) {
        let addr = format!("{ip}:{tutk_port}").parse().expect("an address");
        let cam = FakeCamera::start(
            addr,
            home.uid,
            home.enr,
            home.mac,
            home.cc51,
            home.hello_verify,
            home.audio,
            home.status,
        )
        .await
        .expect("the fake TUTK camera's address");
        let keys = FakeTutk {
            uid: home.uid.into(),
            enr: home.enr.into(),
            ip: ip.clone(),
            dtls: true,
        };
        match opts.devices.iter_mut().find(|d| d.mac == home.mac) {
            Some(d) => d.tutk = Some(keys),
            None => opts
                .devices
                .push(FakeDevice::new(home.mac, home.name, home.model, "Camera").with_tutk(keys)),
        }
        println!("  a fake TUTK camera at {addr}: {} ({})", home.name, home.model);
        cameras.push((home.mac, cam));
    }
    let fake = FakeWyze::start_on(opts, port).await;
    println!("fake Wyze cloud on {}", fake.url());
    for d in &fake.options().devices {
        println!("  {} {} ({}, {})", d.mac, d.name, d.model, d.kind);
    }
    if !cameras.is_empty() {
        let cams: Cameras = Arc::new(cameras);
        let app = axum::Router::new()
            .route("/tutk", get(state))
            .route("/tutk/{mac}/power/{on}", post(power))
            .with_state(Arc::clone(&cams));
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", control))
            .await
            .expect("the control port");
        println!("the fake TUTK cameras' controls on http://127.0.0.1:{control}/tutk");
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        tokio::signal::ctrl_c().await.expect("ctrl-c");
        drop(cams);
        return;
    }
    tokio::signal::ctrl_c().await.expect("ctrl-c");
}

async fn state(State(cams): State<Cameras>) -> Json<Value> {
    let mut out = serde_json::Map::new();
    for (mac, c) in cams.iter() {
        let mut m: serde_json::Map<String, Value> = c
            .camera
            .stats
            .snapshot()
            .into_iter()
            .map(|(k, v)| (k.to_string(), json!(v)))
            .collect();
        m.insert("challengesAccepted".into(), json!(Stats::get(&c.seen.accepted)));
        m.insert("challengesRefused".into(), json!(Stats::get(&c.seen.refused)));
        m.insert("frameSizes".into(), json!(*c.seen.frame_sizes.lock().unwrap()));
        m.insert("speakerOpens".into(), json!(Stats::get(&c.seen.speaker_opens)));
        m.insert("off".into(), json!(c.camera.power.is_off()));
        out.insert((*mac).to_string(), Value::Object(m));
    }
    Json(Value::Object(out))
}

async fn power(State(cams): State<Cameras>, Path((mac, on)): Path<(String, u8)>) -> axum::http::StatusCode {
    match cams.iter().find(|(m, _)| *m == mac) {
        Some((_, c)) => {
            c.camera.power.set_off(on == 0);
            if on == 0 {
                c.camera.drop_sessions();
            }
            axum::http::StatusCode::NO_CONTENT
        }
        None => axum::http::StatusCode::NOT_FOUND,
    }
}
