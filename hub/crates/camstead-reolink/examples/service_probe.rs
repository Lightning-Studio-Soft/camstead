//! Read service health over Baichuan. --restart-https restarts only an
//! already-enabled HTTPS service; it does not reboot or change other ports.
use camstead_reolink::baichuan::{BaichuanClient, Credentials, DEFAULT_PORT};
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let host = args.first().map_or("192.0.2.157", String::as_str);
    let camera = BaichuanClient::connect(
        host,
        DEFAULT_PORT,
        &Credentials {
            username: std::env::var("CAM_USER").unwrap_or_else(|_| "admin".into()),
            password: std::env::var("CAM_PASS")?,
        },
    )
    .await?;
    let ports = camera.ports().await?;
    println!("HTTPS: {:?}; RTSP: {:?}", ports.https, ports.rtsp);
    if args.iter().any(|a| a == "--restart-https") {
        if !ports.https.is_some_and(|p| p.enabled) {
            return Err("HTTPS is not enabled; refusing restart".into());
        }
        camera.set_port_enabled("https", false).await?;
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        let restored = camera.set_port_enabled("https", true).await;
        if restored.is_err() {
            camera.set_port_enabled("https", true).await?;
        }
        println!("HTTPS restarted and enabled");
    }
    // Read-only native privacy discovery. No raw XML or identifiers in logs.
    match camera.request(574, None, "").await {
        Ok(xml) => println!(
            "Native privacy sleep state: {:?}",
            camstead_reolink::baichuan::xml::parse(&xml)?.int_of("sleep")
        ),
        Err(_) => println!("Native privacy query unavailable"),
    }
    if args.iter().any(|a| a == "--reboot") {
        camera.reboot().await?;
        println!("Camera reboot requested over Baichuan");
    }
    Ok(())
}
