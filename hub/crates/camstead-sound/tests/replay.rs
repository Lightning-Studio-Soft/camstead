//! A noisy room replayed through the hub's sound path (ADR 0117,
//! `docs/qa/2026-12-05-v1/sound-tune/`): five minutes of 8 kHz A-law as a
//! Tapo C100 sends it (the mic gated: a quiet room is A-law's smallest
//! code), made here, never recorded in a home (AGENTS.md rule 11). Rounds of
//! claps every 25 s, a TV-level bed, a lone clap, a door banging and a baby
//! crying (the CC0 clip) give two loud sounds and one cry, where the 10 s
//! hold gave a loud sound per round.
#![cfg(feature = "yamnet")]

use camstead_media::audio::{AudioCodec, g711_decode};
use camstead_sound::detector::{Detector, Settings};
use camstead_sound::resample::To16k;
use camstead_sound::yamnet::Yamnet;
use camstead_sound::{Classifier, Heard};

const CRY: &[u8] = include_bytes!("fixtures/cry_8k.alaw");
const RATE: usize = 8000;

/// ITU-T G.711 A-law, as a camera encodes.
fn alaw(pcm: i16) -> u8 {
    const SEG_END: [i32; 8] = [0x1F, 0x3F, 0x7F, 0xFF, 0x1FF, 0x3FF, 0x7FF, 0xFFF];
    let mut v = i32::from(pcm) >> 3;
    let mask = if v >= 0 {
        0xD5
    } else {
        v = -v - 1;
        0x55
    };
    let Some(seg) = SEG_END.iter().position(|end| v <= *end) else {
        return 0x7F ^ mask;
    };
    let low = if seg < 2 { (v >> 1) & 0xF } else { (v >> seg) & 0xF };
    (((seg as i32) << 4) | low) as u8 ^ mask
}

/// A small deterministic noise source (no `rand` in this crate).
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

/// The room, second by second, as 8 kHz PCM.
struct Room {
    pcm: Vec<f32>,
    noise: Noise,
}

impl Room {
    fn new(seconds: usize) -> Self {
        Self {
            pcm: vec![0.0; seconds * RATE],
            noise: Noise(0x1234_5678),
        }
    }

    fn at(s: f64) -> usize {
        (s * RATE as f64) as usize
    }

    /// One clap: a 5 ms rise and a fast decay of noise, peak `peak`.
    fn clap(&mut self, at: f64, peak: f32) {
        let from = Self::at(at);
        for i in 0..(RATE / 10) {
            let t = i as f32 / RATE as f32;
            let env = if t < 0.005 { t / 0.005 } else { (-(t - 0.005) / 0.02).exp() };
            self.pcm[from + i] += peak * env * self.noise.next();
        }
    }

    /// A round of claps, like people clapping: `n`, 120 ms apart.
    fn claps(&mut self, at: f64, n: usize) {
        for k in 0..n {
            self.clap(at + 0.12 * k as f64, 0.4);
        }
    }

    /// A door banging: a thud and its rattle, 0.4 s.
    fn bang(&mut self, at: f64) {
        let from = Self::at(at);
        let mut low = 0.0f32;
        for i in 0..(RATE * 4 / 10) {
            let t = i as f32 / RATE as f32;
            let n = self.noise.next();
            low = 0.9 * low + 0.1 * n;
            self.pcm[from + i] += 0.6 * (-t / 0.12).exp() * (3.0 * low + 0.3 * n);
        }
    }

    /// A TV down the hall: a bed of noise rising and falling around −48
    /// dBFS (RMS), quieter than "loud" at the default sensitivity.
    fn tv(&mut self, at: f64, seconds: f64) {
        let from = Self::at(at);
        for i in 0..Self::at(seconds) {
            let t = i as f32 / RATE as f32;
            let swell = 1.0 + 0.5 * (2.0 * std::f32::consts::PI * 0.3 * t).sin();
            self.pcm[from + i] += 0.004 * 1.7 * swell * self.noise.next();
        }
    }

    /// As the camera sends it: 8 kHz A-law.
    fn alaw(&self) -> Vec<u8> {
        self.pcm.iter().map(|x| alaw((x.clamp(-1.0, 1.0) * 32767.0) as i16)).collect()
    }
}

/// The hub's path: A-law decoded and taken to 16 kHz in 20 ms packets, the
/// detector with YAMNet, as `camstead-hub`'s sound task runs it. The times
/// (seconds) each kind started.
fn starts(model: &Yamnet, alaw: &[u8]) -> (Vec<f64>, Vec<f64>) {
    let mut pcm = Vec::new();
    g711_decode(AudioCodec::Pcma, alaw, &mut pcm);
    let mut d = Detector::new(Settings::default(), model.hop());
    let mut r = To16k::new();
    let (mut sounds, mut cries) = (Vec::new(), Vec::new());
    let mut last = Heard::default();
    for (n, p) in pcm.chunks(160).enumerate() {
        let mut out = Vec::new();
        r.push(p, 1, 8000, &mut out);
        d.push(&out, Some(model as &dyn Classifier));
        let h = d.heard();
        let at = (n + 1) as f64 * 0.02;
        if h.sound && !last.sound {
            sounds.push(at);
        }
        if h.cry && !last.cry {
            cries.push(at);
        }
        last = h;
    }
    (sounds, cries)
}

#[test]
fn a_noisy_room_is_two_loud_sounds_and_one_cry() {
    let model = Yamnet::load().expect("model loads");
    let mut room = Room::new(320);
    // Rounds of claps every 25 s for two minutes: one loud sound.
    for at in [10.0, 35.0, 60.0, 85.0, 110.0] {
        room.claps(at, 4);
    }
    // A TV for a minute, then one clap on its own (100 ms: not loud).
    room.tv(150.0, 60.0);
    room.clap(225.0, 0.4);
    // A door bangs.
    room.bang(240.0);
    let mut alaw = room.alaw();
    // A baby cries (CC0), 6 s from 290 s.
    let at = Room::at(290.0);
    alaw[at..at + CRY.len()].copy_from_slice(CRY);

    let (sounds, cries) = starts(&model, &alaw);
    eprintln!("loud sounds at {sounds:?}, crying at {cries:?}");
    assert_eq!(sounds.len(), 2, "the claps and the bang: {sounds:?}");
    assert!((10.0..12.5).contains(&sounds[0]), "{sounds:?}");
    assert!((240.0..242.5).contains(&sounds[1]), "{sounds:?}");
    assert_eq!(cries.len(), 1, "{cries:?}");
    assert!((290.0..294.0).contains(&cries[0]), "{cries:?}");
}

#[test]
fn the_tv_bed_is_quieter_than_loud() {
    let mut room = Room::new(5);
    room.tv(0.0, 5.0);
    let mut pcm = Vec::new();
    g711_decode(AudioCodec::Pcma, &room.alaw(), &mut pcm);
    let rms = (pcm.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / pcm.len() as f64).sqrt() / 32768.0;
    let db = 20.0 * rms.log10();
    assert!((-50.0..-46.0).contains(&db), "{db}");
}
