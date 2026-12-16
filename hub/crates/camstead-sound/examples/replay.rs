//! What the hub's sound detection makes of a recording (a QA tool):
//! `cargo run --release -p camstead-sound --example replay -- <file.alaw>
//! [sensitivity] [yamnet_class_map.csv]`.
//!
//! The file is raw 8 kHz G.711 A-law, as a camera sends it (`ffmpeg -i
//! clip.mp4 -map 0:a -c:a copy -f alaw clip.alaw`). It goes through the
//! hub's path (decode, 16 kHz, the detector with YAMNet) and prints the
//! room's level a second at a time, every loud run, the top classes of
//! every window classified, and what the detector heard when.
//!
//! Recordings of a real home stay in a gitignored `private/` folder
//! (AGENTS.md rule 11): this prints numbers, never the sound.

use camstead_media::audio::{AudioCodec, g711_decode};
use camstead_sound::detector::{Detector, HOP_FAST, Settings};
use camstead_sound::level::{self, BLOCK, Level};
use camstead_sound::resample::To16k;
use camstead_sound::yamnet::{self, Yamnet};
use camstead_sound::{Classifier, Heard, RATE, WINDOW};

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("usage: replay <file.alaw> [sensitivity] [class_map.csv]");
    let sensitivity: u8 = args.next().map_or(50, |s| s.parse().expect("sensitivity 1..100"));
    let names: Vec<String> = args
        .next()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|csv| {
            csv.lines()
                .skip(1)
                .map(|l| l.splitn(3, ',').nth(2).unwrap_or("?").trim_matches('"').to_string())
                .collect()
        })
        .unwrap_or_default();
    let name = |i: usize| names.get(i).cloned().unwrap_or_else(|| format!("#{i}"));

    let alaw = std::fs::read(&path).expect("read the file");
    let mut pcm = Vec::new();
    g711_decode(AudioCodec::Pcma, &alaw, &mut pcm);
    let mut audio = Vec::new();
    let mut r = To16k::new();
    for p in pcm.chunks(160) {
        r.push(p, 1, 8000, &mut audio);
    }
    let seconds = audio.len() as f64 / f64::from(RATE);
    println!("{path}: {seconds:.1} s, sensitivity {sensitivity}");
    let (margin, absolute) = level::thresholds(sensitivity);
    println!("loud: {margin:.1} dB over the floor and over {absolute:.1} dBFS");

    // The level, a second at a time, and every loud run.
    let mut meter = Level::new(sensitivity);
    let mut floor_before = Vec::new();
    let dbs: Vec<f32> = audio.as_chunks::<BLOCK>().0.iter().map(|b| level::dbfs(b)).collect();
    let mut loud_from: Option<usize> = None;
    for (i, &db) in dbs.iter().enumerate() {
        floor_before.push(meter.floor().unwrap_or(level::SILENCE_DB));
        let loud = meter.block(db);
        match (loud, loud_from) {
            (true, None) => loud_from = Some(i),
            (false, Some(from)) => {
                let peak = dbs[from.saturating_sub(1)..i].iter().copied().fold(level::SILENCE_DB, f32::max);
                println!(
                    "loud run {:6.1} s for {:.1} s: peak {peak:.1} dBFS, floor {:.1}",
                    from as f64 * 0.1 - 0.1,
                    (i - from + 1) as f64 * 0.1,
                    floor_before[from.saturating_sub(1)]
                );
                loud_from = None;
            }
            _ => {}
        }
    }
    println!("second: min / median / max block dBFS, floor");
    for (s, sec) in dbs.chunks(10).enumerate() {
        let mut v = sec.to_vec();
        v.sort_by(f32::total_cmp);
        println!(
            "{s:4}: {:6.1} {:6.1} {:6.1}  floor {:6.1}",
            v[0],
            v[v.len() / 2],
            v[v.len() - 1],
            floor_before[s * 10]
        );
    }

    // The classifier on every half window that isn't silent, top three.
    let model = Yamnet::load().expect("model loads");
    let mut at = 0;
    while at + WINDOW <= audio.len() {
        let w = &audio[at..at + WINDOW];
        let scores = model.all_scores(w).expect("classify");
        let mut idx: Vec<usize> = (0..scores.len()).collect();
        idx.sort_by(|a, b| scores[*b].total_cmp(&scores[*a]));
        let top: Vec<String> = idx[..3].iter().map(|i| format!("{} {:.2}", name(*i), scores[*i])).collect();
        println!(
            "window {:6.2} s: peak {:6.1} dBFS, cry {:.2}: {}",
            at as f64 / f64::from(RATE),
            w.chunks(BLOCK).map(level::dbfs).fold(level::SILENCE_DB, f32::max),
            scores[yamnet::CRYING].max(scores[yamnet::BABY_CRY]),
            top.join(", ")
        );
        at += HOP_FAST;
    }

    // What the detector heard, as the hub runs it.
    let settings = Settings {
        loud: true,
        cry: true,
        sensitivity,
    };
    let mut d = Detector::new(settings, model.hop());
    let mut last = Heard::default();
    for (n, p) in audio.chunks(320).enumerate() {
        d.push(p, Some(&model as &dyn Classifier));
        let h = d.heard();
        if h != last {
            println!("heard at {:6.2} s: {h:?}", (n + 1) as f64 * 0.02);
            last = h;
        }
    }
    println!("{:?}", d.stats());
}
