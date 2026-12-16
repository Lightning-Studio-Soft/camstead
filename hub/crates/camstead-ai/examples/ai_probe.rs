//! Loads each model from a folder and times it on pictures:
//! `cargo run --release -p camstead-ai --example ai_probe -- <models> <pictures…>`
use std::path::PathBuf;
use std::time::Instant;

use camstead_ai::{Rgb, caption::Captioner, clip, detect::Detector};

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(args.next().expect("models folder"));
    let pics: Vec<(String, Rgb)> = args
        .map(|p| (p.clone(), Rgb::from_jpeg(&std::fs::read(&p).unwrap()).unwrap()))
        .collect();
    let only = std::env::var("ONLY").unwrap_or_default();
    let want = |k: &str| only.is_empty() || only.split(',').any(|o| o == k);
    for (file, side) in [("yolox_nano.onnx", 416), ("yolox_tiny.onnx", 416), ("yolox_s.onnx", 640)] {
        if !want(file) {
            continue;
        }
        let d = Detector::load(&dir.join(file), side).unwrap();
        println!("{file}: load {:?}", d.load_time());
        for (name, pic) in &pics {
            let _ = d.detect(pic).unwrap();
            let t = Instant::now();
            let n = 5;
            let mut found = Vec::new();
            for _ in 0..n {
                found = d.detect(pic).unwrap();
            }
            println!("  {name}: {:?}/run", t.elapsed() / n);
            for f in found.iter().take(6) {
                println!(
                    "    {} {:.2} [{:.2} {:.2} {:.2} {:.2}]",
                    f.label, f.score, f.left, f.top, f.right, f.bottom
                );
            }
        }
    }
    for (v, t) in [("clip_vision_q.onnx", "clip_text_q.onnx"), ("clip_vision.onnx", "clip_text.onnx")] {
        if !want(v) {
            continue;
        }
        let s = Instant::now();
        let img = match clip::ImageEmbedder::load(&dir.join(v)) {
            Ok(m) => m,
            Err(e) => {
                println!("{v}: {e}");
                continue;
            }
        };
        println!("{v}: load {:?}", s.elapsed());
        let s = Instant::now();
        let txt = match clip::TextEmbedder::load(&dir.join(t), &dir.join("clip_vocab.json"), &dir.join("clip_merges.txt")) {
            Ok(m) => m,
            Err(e) => {
                println!("{t}: {e}");
                continue;
            }
        };
        println!("{t}: load {:?}", s.elapsed());
        let queries = [
            "a person walking",
            "an orange pickup truck",
            "a dog on a beach",
            "a white car",
            "a person with a dog",
            "an empty street",
        ];
        let qs: Vec<_> = queries
            .iter()
            .map(|q| {
                let s = Instant::now();
                let e = txt.embed(q).unwrap();
                (q, e, s.elapsed())
            })
            .collect();
        println!("  text embed {:?}", qs[1].2);
        for (name, pic) in &pics {
            let s = Instant::now();
            let e = img.embed(pic).unwrap();
            let e2 = Instant::now();
            let _ = img.embed(pic).unwrap();
            println!("  {name}: image embed {:?} (first {:?})", e2.elapsed(), e2 - s);
            let scores: Vec<String> = qs.iter().map(|(q, te, _)| format!("{q}={:.3}", clip::similarity(&e, te))).collect();
            println!("    {}", scores.join("  "));
        }
    }
    if want("caption") {
        for (enc, dec) in [("cap_encoder_q.onnx", "cap_decoder_q.onnx")] {
            let s = Instant::now();
            let c = match Captioner::load(&dir.join(enc), &dir.join(dec), &dir.join("cap_vocab.json")) {
                Ok(c) => c,
                Err(e) => {
                    println!("{enc}: {e}");
                    continue;
                }
            };
            println!("{enc}: load {:?}", s.elapsed());
            for (name, pic) in &pics {
                let s = Instant::now();
                let text = c.caption(pic).unwrap();
                println!("  {name}: {text:?} in {:?}", s.elapsed());
            }
        }
    }
}
