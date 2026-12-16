//! The fake DVRIP device from the tests, on ports, for QA
//! (`docs/qa/2026-10-19-dvrip`):
//!
//! ```text
//! cargo run -p camstead-dvrip --example fake_dvrip -- [--port 34567] --rtsp-port 18712 --upstream 18714 \
//!     --control 18711 [--password …] [--main-codec H.265] [--channels 4] [--alive 20] [--snapshot picture.jpg]
//! ```
//!
//! DVRIP on `--port`; its RTSP server on `--rtsp-port`, relaying a checked
//! `/user=…&password=…&channel=N&stream=S.sdp` to mediamtx on `--upstream`
//! (`xm_main`, `xm_main265`, `xm_sub`). Control over HTTP on `--control`,
//! no login: `POST /qa/alarm?channel=0&event=HumanDetect&status=Start`
//! (no `status`: none sent), `POST /qa/drop` (closes every session),
//! `GET /qa/state`.

#[allow(dead_code)]
#[path = "../tests/fake/mod.rs"]
mod fake;

use std::collections::HashMap;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Query, State};
use axum::routing::{get, post};
use serde_json::{Value, json};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

struct Qa {
    fake: fake::Fake,
    front: fake::rtsp::Front,
}

async fn alarm(State(qa): State<Arc<Qa>>, Query(q): Query<HashMap<String, String>>) -> &'static str {
    let channel = q.get("channel").and_then(|c| c.parse().ok()).unwrap_or(0);
    let event = q.get("event").map_or("VideoMotion", String::as_str);
    qa.fake.alarm(channel, event, q.get("status").map(String::as_str));
    "sent\n"
}

async fn drop_sessions(State(qa): State<Arc<Qa>>) -> &'static str {
    qa.fake.drop_sessions();
    "dropped\n"
}

async fn state(State(qa): State<Arc<Qa>>) -> axum::Json<Value> {
    let s = qa.fake.stats();
    let f = qa.front.stats();
    axum::Json(json!({
        "connections": s.connections, "goodLogins": s.good_logins, "failedLogins": s.failed_logins,
        "beforeLogin": s.before_login, "logouts": s.logouts, "keepalives": s.keepalives, "guards": s.guards,
        "openSessions": s.open_sessions, "guardedSessions": s.guarded_sessions, "locked": s.locked, "snaps": s.snaps,
        "ptz": s.ptz,
        "presets": s.presets.iter().map(|((ch, id), name)| json!({ "channel": ch, "id": id, "name": name })).collect::<Vec<_>>(),
        "mainCodec": s.main_codec, "subCodec": s.sub_codec,
        "rtspGood": f.good, "rtspRefused": f.refused, "rtspNotFound": f.not_found,
    }))
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let num = |name: &str, default: u16| arg(&args, name).map_or(default, |v| v.parse().expect(name));
    let mut cfg = fake::Config {
        port: num("--port", 34567),
        alive_interval: u32::from(num("--alive", 20)),
        ..fake::Config::default()
    };
    let rtsp_port = num("--rtsp-port", 18712);
    cfg.rtsp_port = Some(rtsp_port);
    if let Some(p) = arg(&args, "--password") {
        cfg.password = p;
    }
    if let Some(c) = arg(&args, "--main-codec") {
        cfg.main_codec = c;
    }
    if let Some(path) = arg(&args, "--snapshot") {
        cfg.snapshot = Some(std::fs::read(path).expect("--snapshot"));
    }
    let channels = num("--channels", 1);
    if channels > 1 {
        cfg.device_type = "NVR".into();
        cfg.analog = 0;
        cfg.digital = u32::from(channels);
        cfg.titles = (1..=channels).map(|i| format!("CAM{i:02}")).collect();
    }
    let fake = fake::Fake::start(cfg).await;
    let front = fake.rtsp_front(rtsp_port, num("--upstream", 18714)).await;
    println!("fake DVRIP on {}, RTSP on 127.0.0.1:{}", fake.host(), front.port);
    let qa = Arc::new(Qa { fake, front });
    let app = Router::new()
        .route("/qa/alarm", post(alarm))
        .route("/qa/drop", post(drop_sessions))
        .route("/qa/state", get(state))
        .with_state(Arc::clone(&qa));
    let control = tokio::net::TcpListener::bind(("127.0.0.1", num("--control", 18711)))
        .await
        .expect("--control");
    tokio::select! {
        _ = axum::serve(control, app) => {}
        _ = tokio::signal::ctrl_c() => {}
    }
    let s = qa.fake.stats();
    println!(
        "logins {} good, {} failed; keepalives {}; logouts {}",
        s.good_logins, s.failed_logins, s.keepalives, s.logouts
    );
}
