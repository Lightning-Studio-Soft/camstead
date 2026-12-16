//! The fake Xiaomi cloud and a fake miss camera for QA (ADR 0060;
//! `docs/qa/2026-10-21-cloud-keys`): made-up accounts, ids and keys, a test
//! pattern and a tone. Point a `qa` build of the hub at them with
//! `CAMSTEAD_QA_XIAOMI_CLOUD=<cloud url>` and `CAMSTEAD_QA_XIAOMI_CS2_PORT=<port>`.
//!
//! `cargo run -p camstead-xiaomi --features fake --example fake_xiaomi -- <cloud addr> <camera addr> [h264|h265] [pcma|opus|none] [udp|tcp]`
//!
//! e.g. `127.0.0.1:18700 127.0.0.2:18708 h265 opus udp`. Two accounts, both
//! with the password in `XIAOMI_QA_PASSWORD` (a made-up one when it's
//! unset): `qa-xiaomi@example.com`, and `qa-code@example.com`, whose login
//! asks for the code `482913`. `POST <cloud>/_qa/outage?mode=error|hang|off`
//! takes "Xiaomi's servers" down; `GET <cloud>/_qa/counts` counts requests.

use std::net::SocketAddr;

use camstead_cloudkeys::VideoCodec;
use camstead_xiaomi::fake::{CameraConfig, FakeAccount, FakeCamera, FakeCloud, Sound, device};

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize, d: &str| args.get(i).cloned().unwrap_or_else(|| d.to_string());
    let cloud_addr: SocketAddr = arg(0, "127.0.0.1:18700").parse().expect("the cloud's address");
    let camera_addr: SocketAddr = arg(1, "127.0.0.2:18708").parse().expect("the camera's address");
    let codec = if arg(2, "h265") == "h264" {
        VideoCodec::H264
    } else {
        VideoCodec::H265
    };
    let sound = match arg(3, "opus").as_str() {
        "pcma" => Sound::Pcma,
        "none" => Sound::None,
        _ => Sound::Opus,
    };
    let tcp = arg(4, "udp") == "tcp";
    let password = std::env::var("XIAOMI_QA_PASSWORD").unwrap_or_else(|_| "fake-mi-password-1".into());
    let dev = device("100000001", "chuangmi.camera.fake01", &camera_addr.ip().to_string(), "de");
    let private = dev.private;
    let cloud = FakeCloud::start(
        cloud_addr,
        vec![
            FakeAccount {
                user: "qa-xiaomi@example.com".into(),
                password: password.clone(),
                code: None,
            },
            FakeAccount {
                user: "qa-code@example.com".into(),
                password,
                code: Some("482913".into()),
            },
        ],
        vec![dev],
    )
    .await?;
    let camera = FakeCamera::start(
        camera_addr,
        CameraConfig {
            codec,
            sound,
            tcp,
            private,
            sign_secret: cloud.state.sign_secret.clone(),
        },
    )
    .await?;
    println!("fake xiaomi cloud: {}", cloud.url);
    println!(
        "fake xiaomi camera: {} ({codec:?}, sound {sound:?}, {})",
        camera.addr,
        if tcp { "tcp" } else { "udp" }
    );
    println!("accounts: qa-xiaomi@example.com, qa-code@example.com (code 482913)");
    // `tutk:<addr>:<16|25>` (ADR 0082): the cloud names TUTK, and a miss
    // camera on TUTK's session 16 or 25 answers at <addr> (a QA hub with
    // CAMSTEAD_QA_TUTK_PORT at its port). Its made-up keys go to
    // XIAOMI_QA_KEYS (a file in the QA's private folder), for go2rtc's own
    // client in the interop check.
    let mut _tutk = None;
    if let Some(spec) = args.get(5).and_then(|a| a.strip_prefix("tutk:")) {
        let (addr, version) = spec.rsplit_once(':').expect("tutk:<addr>:<16|25>");
        let addr: SocketAddr = addr.parse().expect("the TUTK camera's address");
        let version = if version == "25" {
            camstead_tutk::legacy::Version::S25
        } else {
            camstead_tutk::legacy::Version::S16
        };
        cloud.state.vendor.store(1, std::sync::atomic::Ordering::SeqCst);
        let config = CameraConfig {
            codec,
            sound,
            tcp: false,
            private,
            sign_secret: cloud.state.sign_secret.clone(),
        };
        let cam = camstead_xiaomi::fake::FakeTutkCamera::start(addr, config, version).await?;
        println!("fake xiaomi camera on TUTK ({version:?}): {}", cam.addr());
        if let Ok(path) = std::env::var("XIAOMI_QA_KEYS") {
            let public = camstead_xiaomi::fake::device("x", "x", "x", "x");
            let mut d = public;
            d.private = private;
            std::fs::write(
                path,
                format!(
                    "{{\"uid\":\"{}\",\"devicePublic\":\"{}\",\"secret\":\"{}\"}}\n",
                    camstead_xiaomi::fake::TUTK_UID,
                    d.public_hex(),
                    cloud.state.sign_secret
                ),
            )?;
        }
        _tutk = Some(cam);
    }
    tokio::signal::ctrl_c().await?;
    Ok(())
}
