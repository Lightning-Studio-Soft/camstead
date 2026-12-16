//! Manual check against a real camera:
//! `CAM_USER=… CAM_PASS=… cargo run -p camstead-reolink --example bc_probe -- 192.0.2.157 20`
//! Logs in over Baichuan, prints the port states, then prints pushes for N seconds.

use std::time::{Duration, Instant};

use camstead_reolink::baichuan::{BaichuanClient, Credentials, DEFAULT_PORT, Push};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let host = args.next().unwrap_or_else(|| "192.0.2.157".into());
    let secs: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(10);
    let creds = Credentials {
        username: std::env::var("CAM_USER").unwrap_or_else(|_| "admin".into()),
        password: std::env::var("CAM_PASS")?,
    };

    let t = Instant::now();
    let client = BaichuanClient::connect(&host, DEFAULT_PORT, &creds).await?;
    println!("logged in in {:?}: {:?}", t.elapsed(), client.login_info());
    println!("ports: {:?}", client.ports().await?);

    let mut rx = client.subscribe().await?;
    println!("subscribed; listening {secs} s");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => break,
            msg = rx.recv() => match msg {
                Ok(Push::Alarm(states)) => println!("{:?} alarm {states:?}", t.elapsed()),
                Ok(Push::Privacy(states)) => println!("{:?} privacy {states:?}", t.elapsed()),
                Ok(Push::Other { cmd_id, xml }) => println!("{:?} push cmd {cmd_id} ({} bytes)", t.elapsed(), xml.len()),
                Ok(Push::Disconnected) => { println!("disconnected"); break }
                Err(e) => println!("recv error: {e}"),
            }
        }
    }
    Ok(())
}
