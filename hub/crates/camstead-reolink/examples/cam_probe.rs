//! Manual check: `CAM_USER=… CAM_PASS=… cargo run -p camstead-reolink --example cam_probe -- 192.0.2.157 out.jpg`

use std::time::Instant;

use camstead_reolink::ReolinkCamera;
use camstead_reolink::baichuan::Credentials;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let host = args.next().unwrap_or_else(|| "192.0.2.157".into());
    let out = args.next();
    let creds = Credentials {
        username: std::env::var("CAM_USER").unwrap_or_else(|_| "admin".into()),
        password: std::env::var("CAM_PASS")?,
    };

    let t = Instant::now();
    let (cam, info) = ReolinkCamera::connect(&host, creds).await?;
    println!("connected in {:?}", t.elapsed());
    println!("{info:#?}");
    println!("rtsp: {}", cam.rtsp_url(camstead_core::api::StreamId::Sub));

    let t = Instant::now();
    let jpeg = cam.snapshot(false).await?;
    println!("snapshot: {} bytes in {:?}", jpeg.len(), t.elapsed());
    if let Some(path) = out {
        std::fs::write(&path, &jpeg)?;
        println!("saved {path}");
    }
    cam.close().await;
    Ok(())
}
