//! What hub-side zones cost (ADR 0112): decoding every frame of a stream
//! with OpenH264, decoding only its keyframes, and encoding it again (the
//! cost of a privacy mask burnt into recordings).
//!
//! `cargo run --release -p camstead-picture --example zones_cost -- <file.h264> <fps>`
//! The file is Annex B with access unit delimiters, e.g.
//! `ffmpeg -f lavfi -i testsrc2=size=640x360:rate=15 -t 20 -c:v libx264 -g 30 -bsf:v h264_metadata=aud=insert sub.h264`.

use std::time::Instant;

use openh264::decoder::Decoder;
use openh264::encoder::Encoder;
use openh264::formats::{YUVBuffer, YUVSource};

fn units(data: &[u8]) -> Vec<&[u8]> {
    // Split before each access unit delimiter (NAL type 9).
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
    starts.windows(2).map(|w| &data[w[0]..w[1]]).collect()
}

fn is_key(unit: &[u8]) -> bool {
    camstead_media::mp4::annexb_nals(unit)
        .iter()
        .any(|n| n.first().map(|b| b & 0x1f) == Some(5))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let data = std::fs::read(&args[1]).expect("file");
    let fps: f64 = args.get(2).and_then(|f| f.parse().ok()).unwrap_or(15.0);
    let aus = units(&data);
    let keys = aus.iter().filter(|u| is_key(u)).count();
    let seconds = aus.len() as f64 / fps;

    // Every frame, and the luma averaged into a 64 × 36 grid.
    let mut dec = Decoder::new().expect("decoder");
    let mut size = (0, 0);
    let mut grid_ns = 0u128;
    let t = Instant::now();
    let mut frames = Vec::new();
    for au in &aus {
        if let Ok(Some(p)) = dec.decode(au) {
            size = p.dimensions();
            let g = Instant::now();
            let (w, h) = size;
            let (ys, _, _) = p.strides();
            let y = p.y();
            let mut cells = [0u32; 64 * 36];
            for row in 0..h {
                let cy = row * 36 / h;
                for col in (0..w).step_by(2) {
                    cells[cy * 64 + col * 64 / w] += u32::from(y[row * ys + col]);
                }
            }
            std::hint::black_box(&cells);
            grid_ns += g.elapsed().as_nanos();
            if frames.len() < 60 {
                let (ys, us, vs) = p.strides();
                let mut buf = Vec::with_capacity(w * h * 3 / 2);
                for r in 0..h {
                    buf.extend_from_slice(&p.y()[r * ys..r * ys + w]);
                }
                for r in 0..h / 2 {
                    buf.extend_from_slice(&p.u()[r * us..r * us + w / 2]);
                }
                for r in 0..h / 2 {
                    buf.extend_from_slice(&p.v()[r * vs..r * vs + w / 2]);
                }
                frames.push(buf);
            }
        }
    }
    let all = t.elapsed();

    // Keyframes only, one decoder.
    let mut dec = Decoder::new().expect("decoder");
    let t = Instant::now();
    for au in aus.iter().filter(|u| is_key(u)) {
        let _ = dec.decode(au);
        let _ = dec.flush_remaining();
    }
    let key = t.elapsed();

    // Encoding again (as burning a mask into recordings would).
    let mut enc = Encoder::new().expect("encoder");
    let t = Instant::now();
    for f in &frames {
        let yuv = YUVBuffer::from_vec(f.clone(), size.0, size.1);
        let _ = enc.encode(&yuv).expect("encode");
    }
    let enc_ms = t.elapsed().as_secs_f64() * 1000.0 / frames.len().max(1) as f64;

    let per_all = all.as_secs_f64() * 1000.0 / aus.len() as f64;
    let per_key = key.as_secs_f64() * 1000.0 / keys.max(1) as f64;
    println!(
        "{}x{} {} frames ({} keyframes) at {} fps over {:.0} s",
        size.0,
        size.1,
        aus.len(),
        keys,
        fps,
        seconds
    );
    println!(
        "decode every frame: {per_all:.2} ms a frame, {:.1} % of one core",
        all.as_secs_f64() / seconds * 100.0
    );
    println!("of which the luma grid: {:.3} ms a frame", grid_ns as f64 / 1e6 / aus.len() as f64);
    println!(
        "decode keyframes only: {per_key:.2} ms a keyframe, {:.2} % of one core",
        key.as_secs_f64() / seconds * 100.0
    );
    println!(
        "encode (OpenH264 defaults): {enc_ms:.2} ms a frame, {:.0} % of one core at {fps} fps",
        enc_ms * fps / 10.0
    );
}
