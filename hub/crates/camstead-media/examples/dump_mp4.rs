//! Manual check: record N seconds of a stream into a fragmented MP4 with our muxer.
//! `CAM_USER=… CAM_PASS=… cargo run -p camstead-media --example dump_mp4 -- rtsp://192.0.2.157/h264Preview_01_sub out.mp4 6 896 512`

use std::io::Write;
use std::time::Duration;

use camstead_media::mp4::{Fmp4Writer, Sample, VideoConfig};
use camstead_media::{Source, SourceConfig};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut a = std::env::args().skip(1);
    let (url, out) = (a.next().expect("url"), a.next().expect("out.mp4"));
    let secs: u64 = a.next().and_then(|s| s.parse().ok()).unwrap_or(6);
    let w: u16 = a.next().and_then(|s| s.parse().ok()).unwrap_or(896);
    let h: u16 = a.next().and_then(|s| s.parse().ok()).unwrap_or(512);
    let src = Source::new(SourceConfig {
        label: "mp4".into(),
        url,
        username: std::env::var("CAM_USER").unwrap_or_else(|_| "admin".into()),
        password: std::env::var("CAM_PASS")?,
    });
    src.start();
    let (_, mut rx) = src.subscribe();
    let mut file = std::fs::File::create(&out)?;
    let mut writer = Fmp4Writer::new();
    let mut gop: Vec<(Vec<u8>, bool, u64)> = Vec::new();
    let mut started = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
    let flush =
        |gop: &mut Vec<(Vec<u8>, bool, u64)>, next_ts: u64, writer: &mut Fmp4Writer, file: &mut std::fs::File| -> std::io::Result<usize> {
            let samples: Vec<Sample> = gop
                .iter()
                .enumerate()
                .map(|(i, (d, k, ts))| {
                    let end = gop.get(i + 1).map_or(next_ts, |n| n.2);
                    Sample {
                        annexb: d.clone(),
                        keyframe: *k,
                        duration: end.saturating_sub(*ts).clamp(1, 90_000) as u32,
                    }
                })
                .collect();
            file.write_all(&writer.fragment(&samples))?;
            let n = samples.len();
            gop.clear();
            Ok(n)
        };
    let mut total = 0;
    loop {
        let f = tokio::select! { _ = tokio::time::sleep_until(deadline) => break, f = rx.recv() => f? };
        if !started {
            if !f.keyframe {
                continue;
            }
            let config = VideoConfig::of(&f).expect("parameter sets on the keyframe");
            file.write_all(&writer.init_segment(&config, w, h))?;
            started = true;
        }
        if f.keyframe && !gop.is_empty() {
            total += flush(&mut gop, f.ts90k, &mut writer, &mut file)?;
        }
        gop.push((f.data.to_vec(), f.keyframe, f.ts90k));
    }
    if !gop.is_empty() {
        let last = gop.last().unwrap().2 + 9000;
        total += flush(&mut gop, last, &mut writer, &mut file)?;
    }
    println!("wrote {total} frames to {out}");
    Ok(())
}
