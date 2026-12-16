//! Times fresh HTTPS connections to a camera with the hub's client settings
//! (no login: the camera answers an error, the handshake is what counts).
//! `cargo run -p camstead-reolink --example tls_probe -- 192.0.2.157 [n]`
use std::time::{Duration, Instant};

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let host = args.next().expect("camera host");
    let n: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(5);
    for i in 0..n {
        // A new client each time: no pooled connection to reuse.
        let client = reqwest::Client::builder()
            .tls_danger_accept_invalid_certs(true)
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(15))
            .build()
            .expect("client");
        let started = Instant::now();
        let r = client.get(format!("https://{host}/cgi-bin/api.cgi?cmd=GetDevInfo")).send().await;
        match r {
            Ok(resp) => println!("{i}: {} in {} ms", resp.status(), started.elapsed().as_millis()),
            Err(e) => println!("{i}: failed after {} ms: {e:?}", started.elapsed().as_millis()),
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}
