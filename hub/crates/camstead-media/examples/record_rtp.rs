//! Records a stream's video RTP packets, as the hub reads them, into a
//! fixture for the depacketizer tests (ADR 0049). Test patterns only: the
//! file is the camera's own bitstream.
//!
//! `cargo run -p camstead-media --example record_rtp -- rtsp://127.0.0.1:8554/h265 out.rtp 3`
//!
//! The file: a line `CSRTP1 <encoding name> <clock rate>\n`, then per
//! packet: marker (1 byte), RTP timestamp from the stream's start (u32
//! BE), sequence number (u16 BE), payload length (u16 BE), payload.

use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use retina::client::{
    Credentials, PacketItem, PlayOptions, Session, SessionGroup, SessionOptions, SetupOptions, TcpTransportOptions, Transport,
};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let url = url::Url::parse(&args.next().expect("rtsp url"))?;
    let out = args.next().expect("output file");
    let secs: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(3);
    let creds = std::env::var("CAM_PASS").ok().map(|password| Credentials {
        username: std::env::var("CAM_USER").unwrap_or_else(|_| "admin".into()),
        password,
    });
    let opts = SessionOptions::default()
        .creds(creds)
        .user_agent("camstead-record-rtp".into())
        .session_group(Arc::new(SessionGroup::default()));
    let mut session = Session::describe(url, opts).await?;
    let (video, name, rate) = session
        .streams()
        .iter()
        .enumerate()
        .find(|(_, s)| s.media() == "video")
        .map(|(i, s)| (i, s.encoding_name().to_string(), s.clock_rate_hz()))
        .ok_or("no video")?;
    session
        .setup(
            video,
            SetupOptions::default().transport(Transport::Tcp(TcpTransportOptions::default())),
        )
        .await?;
    let mut session = session.play(PlayOptions::default()).await?;
    let mut file = std::fs::File::create(&out)?;
    writeln!(file, "CSRTP1 {name} {rate}")?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
    let mut packets = 0u32;
    loop {
        let item = tokio::select! {
            _ = tokio::time::sleep_until(deadline) => break,
            i = session.next() => match i { Some(i) => i?, None => break },
        };
        let PacketItem::Rtp(pkt) = item else { continue };
        if pkt.stream_id() != video {
            continue;
        }
        let payload = pkt.payload();
        file.write_all(&[u8::from(pkt.mark())])?;
        file.write_all(&(pkt.timestamp().elapsed().max(0) as u32).to_be_bytes())?;
        file.write_all(&pkt.sequence_number().to_be_bytes())?;
        file.write_all(&u16::try_from(payload.len())?.to_be_bytes())?;
        file.write_all(payload)?;
        packets += 1;
    }
    println!("{packets} {name} packets in {out}");
    Ok(())
}
