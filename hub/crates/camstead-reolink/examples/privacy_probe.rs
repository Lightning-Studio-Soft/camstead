//! Privacy mode against a real camera:
//! `CAM_USER=… CAM_PASS=… cargo run -p camstead-reolink --example privacy_probe -- 192.0.2.157 [--round-trip]`
//! Reads the state (cmd 574). With `--round-trip`, switches it (575) from a
//! second connection while the first listens for the camera's push, then
//! restores the original state. Prints states and timings only.

use std::time::{Duration, Instant};

use camstead_reolink::baichuan::{BaichuanClient, Credentials, DEFAULT_PORT, Push};
use tokio::sync::broadcast;

async fn wait_push(rx: &mut broadcast::Receiver<Push>, want: bool) -> Option<Duration> {
    let t = Instant::now();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => return None,
            msg = rx.recv() => match msg {
                Ok(Push::Privacy(states)) if states.iter().any(|s| s.channel == 0 && s.on == want) => return Some(t.elapsed()),
                Ok(Push::Privacy(states)) => println!("  other privacy push {states:?}"),
                Ok(Push::Other { cmd_id, .. }) => println!("  push cmd {cmd_id}"),
                Ok(Push::Alarm(_)) => {}
                Ok(Push::Disconnected) | Err(_) => return None,
            }
        }
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let host = args.iter().find(|a| !a.starts_with("--")).map_or("192.0.2.157", String::as_str);
    let round_trip = args.iter().any(|a| a == "--round-trip");
    let creds = Credentials {
        username: std::env::var("CAM_USER").unwrap_or_else(|_| "admin".into()),
        password: std::env::var("CAM_PASS")?,
    };

    let listener = BaichuanClient::connect(host, DEFAULT_PORT, &creds).await?;
    let t = Instant::now();
    let original = listener.privacy(0).await?;
    println!("privacy mode: {} (read in {:?})", if original { "on" } else { "off" }, t.elapsed());
    if !round_trip {
        return Ok(());
    }

    let mut pushes = listener.subscribe().await?;
    let switcher = BaichuanClient::connect(host, DEFAULT_PORT, &creds).await?;
    for want in [!original, original] {
        let t = Instant::now();
        let reported = switcher.set_privacy(0, want).await?;
        println!("set {want}: camera reports {reported} after {:?}", t.elapsed());
        match wait_push(&mut pushes, want).await {
            Some(after) => println!("  push seen by the other connection {after:?} later"),
            None => println!("  no privacy push within 15 s"),
        }
        let read = listener.privacy(0).await?;
        println!("  other connection reads {read}");
        if reported != want || read != want {
            return Err(format!("privacy mode did not switch to {want}").into());
        }
    }
    println!("restored to {}", if original { "on" } else { "off" });
    Ok(())
}
