//! Manual check: pull a stream through the engine's RTSP source and write the
//! Annex B frames to a file for ffprobe.
//! `CAM_USER=… CAM_PASS=… cargo run -p camstead-media --example dump_h264 -- rtsp://192.0.2.157/h264Preview_01_sub out.h264 5`

use std::io::Write;
use std::time::Duration;

use camstead_media::{Source, SourceConfig};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let url = args.next().expect("url");
    let out = args.next().expect("output file");
    let secs: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(5);
    let src = Source::new(SourceConfig {
        label: "dump".into(),
        url,
        username: std::env::var("CAM_USER").unwrap_or_else(|_| "admin".into()),
        password: std::env::var("CAM_PASS")?,
    });
    src.start();
    let (_, mut rx) = src.subscribe();
    let mut file = std::fs::File::create(&out)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
    let (mut n, mut keys) = (0, 0);
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => break,
            f = rx.recv() => {
                let f = f?;
                if n == 0 && !f.keyframe { continue; }
                file.write_all(&f.data)?;
                n += 1;
                if f.keyframe { keys += 1; }
                if n <= 3 || f.keyframe { println!("frame {n}: key={} bytes={} ts={} head={:02x?}", f.keyframe, f.data.len(), f.ts90k, &f.data[..f.data.len().min(12)]); }
            }
        }
    }
    println!("{n} frames, {keys} keyframes, params {:?}", src.params());
    Ok(())
}
