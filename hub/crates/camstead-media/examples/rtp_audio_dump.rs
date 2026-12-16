//! Records an RTSP stream's sound as it arrives, RTP packet by packet, into
//! a test fixture (ADR 0050): `cargo run -p camstead-media --example
//! rtp_audio_dump -- rtsp://127.0.0.1:8554/cam out.rtp 3` (login from
//! `CAM_USER` / `CAM_PASS`, empty by default). For test patterns only:
//! never a real home's sound in git.
//!
//! The file: `CSRTP1\n`, then `<encoding> <clock rate> <channels>\n` as
//! retina reads the SDP, then per packet its time on the sound's clock
//! from the PLAY's start (u32, big-endian), packets lost before it (u8),
//! its payload's length (u16) and the payload.

use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use retina::client::{
    Credentials, PacketItem, PlayOptions, Session, SessionGroup, SessionOptions, SetupOptions, TcpTransportOptions, Transport,
};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut a = std::env::args().skip(1);
    let (url, out) = (a.next().expect("url"), a.next().expect("out.rtp"));
    let secs: u64 = a.next().and_then(|s| s.parse().ok()).unwrap_or(3);
    let opts = SessionOptions::default()
        .creds(Some(Credentials {
            username: std::env::var("CAM_USER").unwrap_or_default(),
            password: std::env::var("CAM_PASS").unwrap_or_default(),
        }))
        .user_agent("camstead-fixture".to_string())
        .session_group(Arc::new(SessionGroup::default()));
    let mut session = Session::describe(url::Url::parse(&url)?, opts).await?;
    let audio = session
        .streams()
        .iter()
        .position(|s| s.media() == "audio")
        .ok_or("no audio in the stream")?;
    let s = &session.streams()[audio];
    let header = format!(
        "CSRTP1\n{} {} {}\n",
        s.encoding_name(),
        s.clock_rate_hz(),
        s.channels().map_or(1, |c| c.get())
    );
    eprintln!("{}", header.trim_end().replace('\n', ": "));
    session
        .setup(
            audio,
            SetupOptions::default().transport(Transport::Tcp(TcpTransportOptions::default())),
        )
        .await?;
    let mut session = session.play(PlayOptions::default()).await?;
    let mut file = std::fs::File::create(&out)?;
    file.write_all(header.as_bytes())?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
    let mut packets = 0u32;
    while let Ok(Some(item)) = tokio::time::timeout_at(deadline, session.next()).await {
        let PacketItem::Rtp(pkt) = item? else { continue };
        let payload = pkt.payload();
        file.write_all(&(pkt.timestamp().elapsed().max(0) as u32).to_be_bytes())?;
        file.write_all(&[pkt.loss().min(255) as u8])?;
        file.write_all(&(payload.len() as u16).to_be_bytes())?;
        file.write_all(payload)?;
        packets += 1;
    }
    eprintln!("{packets} packets in {out}");
    Ok(())
}
