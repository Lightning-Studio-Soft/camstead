//! Opens the standard camera backchannel, sends only silence, then tears it down.
//! No siren, recorded speech, or microphone capture. `CAM_USER` (default
//! `admin`) and `CAM_PASS` are the camera's login.
use camstead_core::driver::TalkSink;
use camstead_rtsp::talk::RtspTalk;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let host = std::env::args().nth(1).unwrap_or_else(|| "192.0.2.157".into());
    let user = std::env::var("CAM_USER").unwrap_or_else(|_| "admin".into());
    let password = std::env::var("CAM_PASS")?;
    let mut talk = RtspTalk::open(&format!("rtsp://{host}/h264Preview_01_sub"), &user, &password).await?;
    println!("Talk backchannel open: {} Hz", talk.sample_rate());
    for _ in 0..10 {
        if let Err(error) = talk.send_pcm(&[0; 160]).await {
            talk.close().await;
            return Err(error.into());
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    talk.close().await;
    println!("Sent 200 ms of silence; TEARDOWN complete");
    Ok(())
}
