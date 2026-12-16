//! The owner's check on a real Reolink NVR or Home Hub (read-only: no siren,
//! no settings; like adding it, it switches on HTTPS and RTSP if they're off):
//!
//! `NVR_PASS=… cargo run -p camstead-reolink --example nvr_probe -- <host>`
//!   lists the device and its channels, as the app's picker gets them.
//! `NVR_PASS=… cargo run -p camstead-reolink --example nvr_probe -- <host> <channel> [<channel>…] [--listen <s>] [--snapshot <dir>]`
//!   adds those channels the way the hub does (one shared session), prints
//!   each one's details and RTSP addresses, saves a small snapshot of each to
//!   `<dir>` (use a `private/` folder: real homes never go in git), and
//!   prints each channel's detections for `<s>` seconds.
//!
//! `… nvr_probe -- <host> --raw <dir>` also saves the device's raw
//!   `GetDevInfo`, `GetChannelstatus` and `GetAbility` replies to
//!   `<dir>/nvr_replies.json` (a `private/` folder only: they hold serials),
//!   to correct `tests/fixtures`.
//!
//! `NVR_USER` overrides the user (`admin`). The password is never printed.

use std::time::Duration;

use camstead_core::api::StreamId;
use camstead_core::driver::{ConnectRequest, DriverError, DriverEvent, DriverFactory};
use camstead_reolink::ReolinkFactory;
use camstead_reolink::baichuan::Credentials;
use camstead_reolink::http::HttpApi;
use futures::StreamExt;
use serde_json::json;

/// The raw replies the fixtures are built after, into a private folder.
async fn save_raw(host: &str, username: &str, password: &str, dir: &str) -> Result<(), Box<dyn std::error::Error>> {
    let path = std::path::Path::new(dir);
    if !path.components().any(|part| part.as_os_str() == "private") {
        return Err("raw replies hold serials: save them under a private/ folder".into());
    }
    let creds = Credentials {
        username: username.to_string(),
        password: password.to_string(),
    };
    let http = HttpApi::new(host, 443, creds.clone())?;
    let mut raw = serde_json::Map::new();
    for (cmd, param) in [
        ("GetDevInfo", json!({})),
        ("GetChannelstatus", json!({})),
        ("GetAbility", json!({ "User": { "userName": creds.username } })),
    ] {
        let reply = http
            .cmd_full(cmd, 0, param)
            .await
            .unwrap_or_else(|e| json!({ "error": e.to_string() }));
        raw.insert(cmd.to_string(), reply);
    }
    http.logout().await;
    std::fs::create_dir_all(path)?;
    let file = path.join("nvr_replies.json");
    std::fs::write(&file, serde_json::to_string_pretty(&raw)?)?;
    println!("raw replies → {} (remove serials and UIDs before sharing)", file.display());
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let mut args = std::env::args().skip(1);
    let host = args
        .next()
        .ok_or("usage: nvr_probe <host> [<channel>…] [--listen <s>] [--snapshot <dir>]")?;
    let (mut channels, mut listen, mut snapshot_dir, mut raw_dir) = (Vec::new(), 0u64, None, None);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--listen" => listen = args.next().and_then(|s| s.parse().ok()).ok_or("--listen <seconds>")?,
            "--snapshot" => snapshot_dir = Some(args.next().ok_or("--snapshot <dir>")?),
            "--raw" => raw_dir = Some(args.next().ok_or("--raw <private dir>")?),
            n => channels.push(n.parse::<u8>().map_err(|_| format!("not a channel: {n}"))?),
        }
    }
    let username = std::env::var("NVR_USER").unwrap_or_else(|_| "admin".into());
    let password = std::env::var("NVR_PASS").map_err(|_| "set NVR_PASS")?;
    let req = |channel: Option<u8>| ConnectRequest {
        host: host.clone(),
        username: username.clone(),
        password: password.clone(),
        options: json!({ "channel": channel }),
    };
    let factory = ReolinkFactory::new();

    if channels.is_empty() {
        match factory.connect(&req(None)).await {
            Err(DriverError::ChooseChannel(device)) => {
                println!("{}", serde_json::to_string_pretty(&device)?);
            }
            Ok((_, info)) => println!("a camera on its own, not an NVR or Home Hub: {} ({:?})", info.name, info.model),
            Err(e) => return Err(e.into()),
        }
        if let Some(dir) = raw_dir {
            save_raw(&host, &username, &password, &dir).await?;
        }
        return Ok(());
    }

    let mut cams = Vec::new();
    for &n in &channels {
        let (cam, info) = factory.connect(&req(Some(n))).await?;
        println!(
            "channel {n}: {}",
            serde_json::to_string_pretty(&json!({
                "name": info.name, "model": info.model, "channel": info.channel,
                "capabilities": info.capabilities, "streams": info.streams, "extra": info.extra,
            }))?
        );
        println!("  rtsp main: {}", cam.stream_source(StreamId::Main).url);
        println!("  rtsp sub:  {}", cam.stream_source(StreamId::Sub).url);
        if let Some(dir) = &snapshot_dir {
            match cam.snapshot(StreamId::Sub).await {
                Ok(jpeg) => {
                    let path = std::path::Path::new(dir).join(format!("channel_{n}.jpg"));
                    std::fs::create_dir_all(dir)?;
                    std::fs::write(&path, &jpeg)?;
                    println!("  snapshot: {} bytes → {}", jpeg.len(), path.display());
                }
                Err(e) => println!("  snapshot failed: {e}"),
            }
        }
        cams.push((n, cam));
    }
    println!(
        "devices held: {} (one per NVR: the channels share its session)",
        factory.devices().live()
    );

    if listen > 0 {
        let mut streams = Vec::new();
        for (n, cam) in &cams {
            streams.push(cam.events().await?.map(move |e| (*n, e)).boxed());
        }
        println!("listening {listen} s; walk past one camera: only its channel should report");
        let mut all = futures::stream::select_all(streams);
        let deadline = tokio::time::sleep(Duration::from_secs(listen));
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                _ = &mut deadline => break,
                next = all.next() => match next {
                    Some((n, DriverEvent::Detections(d))) => println!("channel {n}: {d:?}"),
                    Some((n, DriverEvent::Privacy(on))) => println!("channel {n}: privacy {on}"),
                    Some((n, DriverEvent::Positions(p))) => println!("channel {n}: boxes {p:?}"),
                    None => { println!("the session closed"); break }
                },
            }
        }
    }
    for (_, cam) in &cams {
        cam.close().await;
    }
    Ok(())
}
