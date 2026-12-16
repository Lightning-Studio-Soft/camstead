//! Hub zones on ffmpeg's test pattern (ADR 0112): SMPTE bars with sensor
//! noise and a white box drawn moving inside the zone (the left half,
//! 1–4 s), then outside it (the right half, 6–10 s), encoded with x264 as
//! a camera's sub stream (640 × 360, 15 fps, a keyframe every 2 s), decoded
//! by `MotionDecoder` and watched by the hub's `MotionDetector`. Needs
//! `ffmpeg` (the dev shell has it); without it the test says so and passes.

use std::process::Command;

use camstead_core::motion::{GRID_H, GRID_W, MotionDetector};
use camstead_picture::zones::MotionDecoder;

const FPS: u64 = 15;

fn pattern() -> Option<Vec<u8>> {
    let dir = std::env::temp_dir().join(format!("camstead-zones-{}", std::process::id()));
    std::fs::create_dir_all(&dir).ok()?;
    let out = dir.join("pattern.h264");
    // drawbox can't move with time (its `t` is the thickness): a white
    // square overlaid where `t` says, off the picture in between.
    let graph = "smptehdbars=s=640x360:r=15,noise=alls=6:allf=t[bg];color=c=white:s=48x48:r=15[box];\
        [bg][box]overlay=x='if(between(t,1,4),20+(t-1)*66,if(between(t,6,10),380+(t-6)*50,-100))':y=150:shortest=1[v]";
    let status = Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-loglevel",
            "error",
            "-y",
            "-filter_complex",
            graph,
            "-map",
            "[v]",
            "-t",
            "10",
        ])
        .args([
            "-c:v", "libx264", "-preset", "veryfast", "-g", "30", "-bf", "0", "-pix_fmt", "yuv420p",
        ])
        .args(["-bsf:v", "h264_metadata=aud=insert"])
        .arg(&out)
        .status()
        .ok()?;
    let data = status.success().then(|| std::fs::read(&out).ok()).flatten();
    let _ = std::fs::remove_dir_all(&dir);
    data
}

/// Access units, split at each access unit delimiter.
fn units(data: &[u8]) -> Vec<(Vec<u8>, bool)> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 4 < data.len() {
        if data[i..i + 3] == [0, 0, 1] && data[i + 3] & 0x1f == 9 {
            starts.push(if i > 0 && data[i - 1] == 0 { i - 1 } else { i });
            i += 3;
        }
        i += 1;
    }
    starts.push(data.len());
    starts
        .windows(2)
        .map(|w| {
            let unit = data[w[0]..w[1]].to_vec();
            let key = camstead_media::mp4::annexb_nals(&unit)
                .iter()
                .any(|n| n.first().map(|b| b & 0x1f) == Some(5));
            (unit, key)
        })
        .collect()
}

#[test]
fn ffmpeg_s_moving_box_is_motion_only_inside_the_zone() {
    let Some(data) = pattern() else {
        eprintln!("no ffmpeg on PATH: skipped (run it in the dev shell)");
        return;
    };
    let aus = units(&data);
    assert!(aus.len() >= 140, "{} frames", aus.len());
    let mask: Vec<bool> = (0..GRID_W * GRID_H).map(|i| i % GRID_W < GRID_W / 2).collect();
    for sensitivity in [3, 5, 8] {
        let mut dec = MotionDecoder::new().unwrap();
        let mut det = MotionDetector::new(sensitivity, mask.clone(), false);
        let mut active = Vec::new();
        for (n, (unit, key)) in aus.iter().enumerate() {
            let at = n as u64 * 1000 / FPS;
            let Some(grid) = dec.decode(unit, *key).expect("decodes") else {
                continue;
            };
            if det.wants(at) {
                let a = det.push(at, &grid);
                if std::env::var_os("ZONES_DEBUG").is_some() {
                    eprintln!("s{sensitivity} {at} changed {} light {} active {}", a.changed, a.light, a.active);
                }
                if a.active {
                    active.push(at);
                }
            }
        }
        assert!(!active.is_empty(), "sensitivity {sensitivity}: the box in the zone was seen");
        assert!(
            (1000..2000).contains(&active[0]),
            "sensitivity {sensitivity}: first at {} ms",
            active[0]
        );
        assert!(
            active.iter().all(|t| (1000..7_500).contains(t)),
            "sensitivity {sensitivity}: noise or the box outside the zone counted: {active:?}"
        );
    }
}
