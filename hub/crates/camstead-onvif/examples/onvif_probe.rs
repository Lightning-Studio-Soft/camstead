//! An ONVIF camera through the hub's driver alone, as the hub adds it:
//! `CAM_USER=… CAM_PASS=… cargo run -p camstead-onvif --example onvif_probe -- <host> [--pan] [--events <secs>]`,
//! or `-- --discover [<host>]` to list the ONVIF devices WS-Discovery finds
//! (asking `<host>` alone when given: a firewall can drop the answers to a
//! multicast probe).
//! Prints what the driver reads (no serial, no password), fetches a
//! snapshot, reads the presets, the home position and the encoders (reads
//! only, ADR 0051), and with `--events` prints detections for that long. `--pan`
//! moves the camera right and back for a second each (it trips the E1 Pro's
//! motion detection, so `--events` shows something). Never a siren.
use std::time::Duration;

use camstead_core::api::{PtzDirection, PtzRequest, StreamId};
use camstead_core::driver::{ConnectRequest, DriverFactory};
use camstead_onvif::OnvifFactory;
use futures::StreamExt;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let factory = OnvifFactory::new();
    if args.first().is_some_and(|a| a == "--discover") {
        let t = std::time::Instant::now();
        if let Some(host) = args.get(1) {
            let to = std::net::SocketAddr::new(host.parse()?, 3702);
            for f in camstead_onvif::discovery::search(&[to], Duration::from_secs(2)).await {
                println!("found: {} at {} ({:?}, {:?})", f.host, f.device_url, f.name, f.label());
            }
        } else {
            for d in factory.discover(&lan_ips()).await {
                println!("found: {} ({:?}, {:?})", d.host, d.name, d.model);
            }
        }
        println!("discovery took {:?}", t.elapsed());
        return Ok(());
    }
    let host = args.first().ok_or("usage: onvif_probe <host> [--pan] [--events <secs>]")?.clone();
    let pan = args.iter().any(|a| a == "--pan");
    let events_secs: Option<u64> = args
        .iter()
        .position(|a| a == "--events")
        .and_then(|i| args.get(i + 1)?.parse().ok());
    let t = std::time::Instant::now();
    println!("probe: {} ({:?})", factory.probe(&host).await, t.elapsed());
    let req = ConnectRequest {
        host: host.clone(),
        username: std::env::var("CAM_USER").unwrap_or_else(|_| "admin".into()),
        password: std::env::var("CAM_PASS")?,
        options: serde_json::Value::Null,
    };
    let t = std::time::Instant::now();
    let (driver, info) = factory.connect(&req).await?;
    println!("connected in {:?}", t.elapsed());
    println!(
        "name: {}, model: {:?}, firmware: {:?}, serial: {}",
        info.name,
        info.model,
        info.firmware,
        if info.serial.is_some() { "(read)" } else { "none" }
    );
    println!("capabilities: {}", serde_json::to_string(&info.capabilities)?);
    for s in &info.streams {
        println!(
            "stream {:?}: {} {}x{} @{} fps, {} kbps → {}",
            s.id,
            s.codec,
            s.width,
            s.height,
            s.fps,
            s.bitrate_kbps,
            driver.stream_source(s.id).url
        );
    }
    match driver.snapshot(StreamId::Sub).await {
        Ok(jpeg) => println!("snapshot: {} bytes, JPEG={}", jpeg.len(), jpeg.starts_with(&[0xff, 0xd8])),
        Err(e) => println!("snapshot: {e}"),
    }
    // Reads only (ADR 0051): presets, the home position, the encoders.
    if info.capabilities.ptz.as_ref().is_some_and(|p| p.presets) {
        match driver.ptz_presets().await {
            Ok(p) => println!(
                "presets: {} of {} ({})",
                p.presets.len(),
                p.max_presets,
                p.presets.iter().map(|x| x.name.as_str()).collect::<Vec<_>>().join(", ")
            ),
            Err(e) => println!("presets: {e}"),
        }
    }
    if info.capabilities.ptz.as_ref().is_some_and(|p| p.guard) {
        println!("home position: {:?}", driver.ptz_guard().await.map(|g| g.set));
    }
    match driver.video_codec().await {
        Ok(c) => println!(
            "encoders: {} (switch to H.264: {})",
            c.encoders
                .iter()
                .map(|e| format!("{} {}x{}@{}", e.codec, e.width, e.height, e.fps))
                .collect::<Vec<_>>()
                .join(", "),
            c.can_switch
        ),
        Err(e) => println!("encoders: {e}"),
    }
    // A second driver from what's kept, as after a hub restart.
    let restored = factory.restore(&host, &req.username, &req.password, &info.extra)?;
    println!("restored: {}", restored.stream_source(StreamId::Main).url);
    let watch = events_secs.map(|secs| {
        let d = std::sync::Arc::clone(&driver);
        tokio::spawn(async move {
            let t = std::time::Instant::now();
            let mut stream = match d.events().await {
                Ok(s) => s,
                Err(e) => return println!("events: {e}"),
            };
            println!("events: subscribed");
            while let Ok(Some(ev)) = tokio::time::timeout(Duration::from_secs(secs).saturating_sub(t.elapsed()), stream.next()).await {
                println!("event after {:.1?}: {ev:?}", t.elapsed());
            }
            println!("events: done after {:.1?}", t.elapsed());
        })
    });
    if pan {
        tokio::time::sleep(Duration::from_secs(3)).await;
        for dir in [PtzDirection::Right, PtzDirection::Left] {
            driver
                .ptz(&PtzRequest::Move {
                    direction: dir,
                    speed: Some(32),
                })
                .await?;
            tokio::time::sleep(Duration::from_secs(1)).await;
            driver.ptz(&PtzRequest::Stop).await?;
            println!("ptz: {dir:?} 1 s, stopped");
        }
    }
    if let Some(w) = watch {
        w.await?;
    }
    driver.close().await;
    Ok(())
}

/// This machine's address on the home network (the hub reads every
/// interface; one is enough here).
fn lan_ips() -> Vec<std::net::IpAddr> {
    let socket = camstead_udp::bind_std("0.0.0.0:0").expect("udp");
    socket.connect("192.0.2.1:9").expect("route");
    vec![socket.local_addr().expect("address").ip()]
}
