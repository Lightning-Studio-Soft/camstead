//! What sound detection costs on this machine (ADR 0117 "Measurements"):
//! `cargo run --release -p camstead-sound --example cost`.
//!
//! Model load, one inference (median and worst), and per camera the share
//! of one core for a minute of sound: a quiet room (level meter only),
//! a loud room (the classifier every hop), and the camera's G.711 decoded
//! and resampled. One thread, as the hub runs one inference at a time.

use std::time::{Duration, Instant};

use camstead_media::audio::{AudioCodec, g711_decode};
use camstead_sound::detector::{Detector, Settings};
use camstead_sound::resample::To16k;
use camstead_sound::yamnet::Yamnet;
use camstead_sound::{Classifier, WINDOW};

const CRY: &[u8] = include_bytes!("../tests/fixtures/cry_8k.alaw");
const SECONDS: usize = 60;

fn rss_mb() -> Option<f64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|l| l.starts_with("VmRSS:"))?;
    let kb: f64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb / 1024.0)
}

fn share(spent: Duration) -> String {
    format!("{:.2} % of one core", spent.as_secs_f64() / SECONDS as f64 * 100.0)
}

fn main() {
    let before = rss_mb();
    let started = Instant::now();
    let model = Yamnet::load().expect("model loads");
    let load = started.elapsed();
    println!("model load and optimise: {load:?} (one inference at load: {:?})", model.inference());
    println!("hop: {} samples ({:.2} s)", model.hop(), model.hop() as f64 / 16_000.0);

    // A minute of the camera's sound: the cry clip again and again, as
    // 8 kHz A-law in 1024-sample frames.
    let alaw: Vec<u8> = CRY.iter().copied().cycle().take(SECONDS * 8000).collect();

    let started = Instant::now();
    let mut pcm16k = Vec::new();
    let mut r = To16k::new();
    let mut pcm = Vec::new();
    for frame in alaw.chunks(1024) {
        pcm.clear();
        g711_decode(AudioCodec::Pcma, frame, &mut pcm);
        r.push(&pcm, 1, 8000, &mut pcm16k);
    }
    let decode = started.elapsed();
    println!("G.711 decode and resample, a minute: {decode:?} = {}", share(decode));

    let mut times: Vec<Duration> = pcm16k
        .as_chunks::<WINDOW>()
        .0
        .iter()
        .map(|w| {
            let t = Instant::now();
            model.classify(w).unwrap();
            t.elapsed()
        })
        .collect();
    times.sort();
    println!(
        "one inference: median {:?}, worst {:?} ({} windows)",
        times[times.len() / 2],
        times[times.len() - 1],
        times.len()
    );

    let quiet: Vec<f32> = (0..SECONDS * 16_000).map(|i| if i % 2 == 0 { 0.0003 } else { -0.0003 }).collect();
    let mut d = Detector::new(Settings::default(), model.hop());
    let started = Instant::now();
    for p in quiet.chunks(1024) {
        d.push(p, Some(&model));
    }
    let spent = started.elapsed();
    println!(
        "quiet room, a minute: {spent:?} = {} ({} windows classified)",
        share(spent),
        d.stats().windows_classified
    );

    let mut d = Detector::new(Settings::default(), model.hop());
    let started = Instant::now();
    for p in pcm16k.chunks(1024) {
        d.push(p, Some(&model));
    }
    let spent = started.elapsed();
    println!(
        "crying room, a minute: {spent:?} = {} ({} windows classified)",
        share(spent),
        d.stats().windows_classified
    );

    let mut d = Detector::new(
        Settings {
            cry: false,
            ..Settings::default()
        },
        model.hop(),
    );
    let started = Instant::now();
    for p in pcm16k.chunks(1024) {
        d.push(p, None);
    }
    let spent = started.elapsed();
    println!("loud sound only (no classifier), a minute: {spent:?} = {}", share(spent));

    if let (Some(b), Some(a)) = (before, rss_mb()) {
        println!("resident memory: {b:.0} MB before the model, {a:.0} MB after ({:+.0} MB)", a - b);
    }
}
