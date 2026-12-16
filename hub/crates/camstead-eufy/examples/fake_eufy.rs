//! A fake eufy cloud and station for QA (ADR 0060): made-up account,
//! ids and keys, a test pattern and a tone, nothing of a real device's.
//!
//! `cargo run -p camstead-eufy --features fake --example fake_eufy -- [--http PORT] [--ip IP] [--p2p PORT] [--codec h264|h265] [--home-base] [--code CODE]`
//!
//! A hub built with `--features camstead-eufy/qa` and run with
//! `CAMSTEAD_QA_EUFY_CLOUD=http://127.0.0.1:PORT CAMSTEAD_QA_EUFY_P2P_PORT=P2P`
//! logs in to this cloud and reaches this station. `POST /_qa/outage?on=1`
//! (`on=0`) takes the cloud down (back up); `GET /_qa/stats` counts its
//! requests, logins and codes sent.

use std::net::IpAddr;

use camstead_cloudkeys::VideoCodec;
use camstead_eufy::crypto;
use camstead_eufy::fake::{FakeAccount, FakeCamera, FakeCloud, FakeStation, StationConfig, cipher_list, device_records};

pub const EMAIL: &str = "qa.owner@example.com";
pub const PASSWORD: &str = "fake-eufy-password-1";

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let (mut http, mut ip, mut p2p, mut codec, mut home_base, mut code) =
        (0u16, "127.0.0.1".to_string(), 32108u16, VideoCodec::H264, false, None);
    while let Some(a) = args.next() {
        let mut value = || args.next().expect("a value");
        match a.as_str() {
            "--http" => http = value().parse().expect("a port"),
            "--ip" => ip = value(),
            "--p2p" => p2p = value().parse().expect("a port"),
            "--codec" => codec = if value() == "h265" { VideoCodec::H265 } else { VideoCodec::H264 },
            "--home-base" => home_base = true,
            "--code" => code = Some(value()),
            other => panic!("unknown argument {other}"),
        }
    }
    let ip: IpAddr = ip.parse().expect("an IP address");
    let cameras = if home_base {
        vec![
            FakeCamera { channel: 0, codec },
            FakeCamera {
                channel: 1,
                codec: VideoCodec::H264,
            },
        ]
    } else {
        vec![FakeCamera { channel: 0, codec }]
    };
    let cfg = StationConfig {
        ip,
        lookup_port: p2p,
        sn: if home_base { "T8010FAKE00000001" } else { "T8410FAKE00000001" }.into(),
        did: "FAKEDID-000001-FAKEX".into(),
        cipher_id: 7,
        ecc: crypto::new_ec_key(),
        cameras,
        home_base,
        encrypt_video: !home_base,
        reorder_every: Some(9),
    };
    let station = FakeStation::start(cfg.clone()).await?;
    let cloud = FakeCloud::start(
        http,
        vec![FakeAccount {
            email: EMAIL.into(),
            password: PASSWORD.into(),
            code,
        }],
        device_records(&cfg),
        cipher_list(&cfg),
    )
    .await?;
    println!("fake eufy cloud: {}", cloud.url());
    println!(
        "fake eufy station: {} ({})",
        station.lookup,
        if home_base {
            "a HomeBase, cameras on channels 0 and 1"
        } else {
            "a camera on its own"
        }
    );
    println!("account: {EMAIL} / {PASSWORD}");
    println!(
        "hub: CAMSTEAD_QA_EUFY_CLOUD={} CAMSTEAD_QA_EUFY_P2P_PORT={}",
        cloud.url(),
        station.lookup.port()
    );
    println!("outage: curl -X POST '{}/_qa/outage?on=1'", cloud.url());
    tokio::signal::ctrl_c().await?;
    Ok(())
}
