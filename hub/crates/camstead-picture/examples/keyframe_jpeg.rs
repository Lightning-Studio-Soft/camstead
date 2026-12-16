//! The first keyframe of an Annex B H.264 file as a JPEG, and how long it
//! takes (ADR 0106). Test patterns only: never a camera's recording in git.
//!
//!   cargo run --release -p camstead-picture --example keyframe_jpeg -- <file.h264> [out.jpg] [runs]

use std::time::Instant;

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(input) = args.next() else {
        eprintln!("usage: keyframe_jpeg <file.h264> [out.jpg] [runs]");
        std::process::exit(2);
    };
    let out = args.next();
    let runs: u32 = args.next().and_then(|r| r.parse().ok()).unwrap_or(10).max(1);
    let data = std::fs::read(&input).expect("the file");
    // Everything up to and including the first IDR slice: its parameter
    // sets come before it.
    let nals = camstead_media::mp4::annexb_nals(&data);
    let Some(idr) = nals.iter().position(|n| n.first().map(|b| b & 0x1f) == Some(5)) else {
        eprintln!("no keyframe in {input}");
        std::process::exit(1);
    };
    let mut unit = Vec::new();
    for n in &nals[..=idr] {
        unit.extend_from_slice(&[0, 0, 0, 1]);
        unit.extend_from_slice(n);
    }
    let mut best = f64::MAX;
    let mut jpeg = None;
    for _ in 0..runs {
        let started = Instant::now();
        let j = camstead_picture::from_keyframe(&unit).expect("a picture");
        best = best.min(started.elapsed().as_secs_f64() * 1000.0);
        jpeg = Some(j);
    }
    let j = jpeg.expect("one run at least");
    println!(
        "{}x{}: keyframe {} bytes, JPEG {} bytes, best of {runs}: {best:.1} ms",
        j.width,
        j.height,
        unit.len(),
        j.bytes.len()
    );
    if let Some(path) = out {
        std::fs::write(&path, &j.bytes).expect("the JPEG written");
    }
}
