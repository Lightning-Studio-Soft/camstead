//! The classifier on real sound (ADR 0117): the embedded model is the one
//! its README names, a baby crying (CC0, `tests/fixtures/README.md`) after
//! a camera's 8 kHz A-law is crying and not a loud sound, a loud tone is a
//! loud sound and not crying.
#![cfg(feature = "yamnet")]

use camstead_media::audio::{AudioCodec, g711_decode};
use camstead_sound::detector::{Detector, HOP_FAST, Settings};
use camstead_sound::resample::To16k;
use camstead_sound::yamnet::{self, Yamnet};
use camstead_sound::{Classifier, Heard, WINDOW};
use sha2::{Digest, Sha256};

const CRY: &[u8] = include_bytes!("fixtures/cry_8k.alaw");

fn alaw_to_16k(alaw: &[u8]) -> Vec<f32> {
    let mut pcm = Vec::new();
    g711_decode(AudioCodec::Pcma, alaw, &mut pcm);
    let mut out = Vec::new();
    let mut r = To16k::new();
    // In 20 ms packets, as a camera sends.
    for p in pcm.chunks(160) {
        r.push(p, 1, 8000, &mut out);
    }
    out
}

fn quiet(seconds: f64) -> Vec<f32> {
    (0..(seconds * 16_000.0) as usize)
        .map(|i| if i % 2 == 0 { 0.0003 } else { -0.0003 })
        .collect()
}

fn heard(model: &Yamnet, parts: &[&[f32]]) -> Vec<Heard> {
    let mut d = Detector::new(Settings::default(), HOP_FAST);
    let mut out = Vec::new();
    for part in parts {
        for p in part.chunks(320) {
            d.push(p, Some(model as &dyn Classifier));
            out.push(d.heard());
        }
    }
    out
}

#[test]
fn the_embedded_model_is_the_one_named() {
    assert_eq!(hex::encode(Sha256::digest(yamnet::MODEL)), yamnet::MODEL_SHA256);
    assert_eq!(yamnet::MODEL.len(), 16_093_355);
}

#[test]
fn hears_crying_and_loud_sounds_apart() {
    let model = Yamnet::load().expect("model loads");
    eprintln!("one inference at load: {:?}", model.inference());
    assert!(model.affordable(), "{:?}", model.inference());

    let cry = alaw_to_16k(CRY);
    assert!(cry.len().abs_diff(6 * 16_000) <= 2, "{}", cry.len());
    // The windows score high for crying.
    let best = cry
        .as_chunks::<WINDOW>()
        .0
        .iter()
        .map(|w| model.classify(w).unwrap().cry)
        .fold(0.0f32, f32::max);
    assert!(best > 0.8, "{best}");

    let h = heard(&model, &[&quiet(3.0), &cry, &quiet(2.0)]);
    assert!(h.iter().any(|h| h.cry), "a baby crying is heard");
    assert!(!h.iter().any(|h| h.sound), "and isn't also a loud sound");

    // A beeping 1 kHz tone (a loud sound that isn't crying).
    let tone: Vec<f32> = (0..3 * 16_000)
        .map(|i| {
            let on = (i / 4000) % 2 == 0;
            if on {
                0.3 * (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / 16_000.0).sin()
            } else {
                0.0003
            }
        })
        .collect();
    let h = heard(&model, &[&quiet(3.0), &tone, &quiet(2.0)]);
    assert!(h.iter().any(|h| h.sound), "a loud tone is a loud sound");
    assert!(!h.iter().any(|h| h.cry), "not crying");

    // A quiet room: nothing.
    let h = heard(&model, &[&quiet(10.0)]);
    assert!(h.iter().all(|h| *h == Heard::default()));
}
