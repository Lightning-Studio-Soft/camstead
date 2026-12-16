//! Loud sound and crying from one camera's 16 kHz mono PCM (ADR 0117).

use std::collections::VecDeque;

use crate::level::{self, BLOCK, Level};
use crate::{Classifier, ClassifyError, RATE, WINDOW};

/// A loud sound ends this long after the last loud block: sounds that come
/// back within it (talk, a TV, someone clapping every few seconds) are one
/// event, as Frigate's audio events are (its `max_not_heard`, 30 s). At
/// 10 s a room with a sound every 25 s or so made a new event, and a push,
/// each time (`docs/qa/2026-12-05-v1/sound-tune/`).
pub const SOUND_HOLD: u64 = 30 * RATE as u64;
/// Crying ends this long after the last window that heard it.
pub const CRY_HOLD: u64 = 20 * RATE as u64;
/// Windows in a row at or over the threshold that start a cry.
pub const CRY_WINDOWS: u32 = 2;
/// A window is classified only when its loudest block is this far over
/// the room's quiet, and over [`CLASSIFY_ABOVE_DB`] (or a cry goes on).
pub const CLASSIFY_MARGIN_DB: f32 = 6.0;
pub const CLASSIFY_ABOVE_DB: f32 = -60.0;
/// Windows overlap by half where one inference is cheap, else they don't.
pub const HOP_FAST: usize = 7680;
pub const HOP_SLOW: usize = 15_360;

/// A camera's choices: loud sound, crying, how sensitive (1..=100).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub loud: bool,
    pub cry: bool,
    pub sensitivity: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            loud: true,
            cry: true,
            sensitivity: 50,
        }
    }
}

/// The cry score a window must reach at a sensitivity: 0.8 at 1, 0.3 at 100.
pub fn cry_threshold(sensitivity: u8) -> f32 {
    0.8 - 0.5 * f32::from(sensitivity.clamp(1, 100) - 1) / 99.0
}

/// What the detector hears now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Heard {
    pub sound: bool,
    pub cry: bool,
}

/// Counts for the measurements and the logs (never the sound itself).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    pub windows_classified: u64,
    pub windows_quiet: u64,
    pub windows_busy: u64,
    pub windows_failed: u64,
}

/// One camera's detector. Feed it PCM with [`Detector::push`]; ask
/// [`Detector::heard`].
pub struct Detector {
    settings: Settings,
    level: Level,
    threshold: f32,
    hop: usize,
    /// The last [`WINDOW`] samples.
    window: VecDeque<f32>,
    block: Vec<f32>,
    /// Each block's level in the current window, newest last.
    blocks_db: VecDeque<f32>,
    since_window: usize,
    /// Samples taken so far: the detector's clock.
    now: u64,
    sound_until: u64,
    cry_until: u64,
    cry_run: u32,
    /// A loud sound waiting for the classifier: when it began.
    loud_pending: Option<u64>,
    /// How long a loud sound waits for the classifier's look before it
    /// counts as a loud sound (and not the start of a cry): a whole window
    /// of it, and one hop more for that window to come.
    sound_wait: u64,
    stats: Stats,
}

impl Detector {
    /// `hop`: samples between windows ([`HOP_FAST`] or [`HOP_SLOW`]).
    pub fn new(settings: Settings, hop: usize) -> Self {
        let hop = hop.max(BLOCK);
        Self {
            level: Level::new(settings.sensitivity),
            threshold: cry_threshold(settings.sensitivity),
            settings,
            hop,
            sound_wait: (WINDOW + hop + 2 * BLOCK) as u64,
            window: VecDeque::with_capacity(WINDOW + BLOCK),
            block: Vec::with_capacity(BLOCK),
            blocks_db: VecDeque::new(),
            since_window: 0,
            now: 0,
            sound_until: 0,
            cry_until: 0,
            cry_run: 0,
            loud_pending: None,
            stats: Stats::default(),
        }
    }

    pub fn settings(&self) -> Settings {
        self.settings
    }

    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// Samples taken so far.
    pub fn now(&self) -> u64 {
        self.now
    }

    pub fn heard(&self) -> Heard {
        let cry = self.settings.cry && self.now < self.cry_until;
        Heard {
            cry,
            sound: self.settings.loud && !cry && self.now < self.sound_until,
        }
    }

    /// 16 kHz mono samples in [-1, 1]. `classifier`: `None` where crying
    /// isn't listened for (off, or the hub can't afford it).
    pub fn push(&mut self, pcm: &[f32], classifier: Option<&dyn Classifier>) {
        let classifier = classifier.filter(|_| self.settings.cry);
        for &x in pcm {
            self.block.push(x);
            if self.block.len() < BLOCK {
                continue;
            }
            let db = level::dbfs(&self.block);
            self.window.extend(self.block.drain(..));
            while self.window.len() > WINDOW {
                self.window.pop_front();
            }
            self.now += BLOCK as u64;
            self.since_window += BLOCK;
            self.on_block(db, classifier.is_some());
            if self.since_window >= self.hop && self.window.len() == WINDOW {
                self.since_window = 0;
                if let Some(c) = classifier {
                    self.on_window(c);
                }
            }
        }
    }

    fn on_block(&mut self, db: f32, classifying: bool) {
        // Blocks per window, plus one for a window that isn't whole.
        self.blocks_db.push_back(db);
        while self.blocks_db.len() > WINDOW / BLOCK + 1 {
            self.blocks_db.pop_front();
        }
        let loud = self.level.block(db);
        let crying = self.now < self.cry_until;
        if loud && !crying {
            if classifying {
                self.loud_pending.get_or_insert(self.now);
            } else {
                self.sound_until = self.now + SOUND_HOLD;
            }
        }
        // Nobody looked in time (busy, or quiet windows), and no cry is
        // starting: it's a loud sound.
        if let Some(at) = self.loud_pending
            && self.now >= at + self.sound_wait
            && self.cry_run == 0
        {
            self.loud_pending = None;
            if !crying {
                self.sound_until = self.now + SOUND_HOLD;
            }
        }
    }

    fn on_window(&mut self, classifier: &dyn Classifier) {
        let floor = self.level.floor().unwrap_or(level::SILENCE_DB);
        let loudest = self.blocks_db.iter().copied().fold(level::SILENCE_DB, f32::max);
        let going_on = self.cry_run > 0 || self.now < self.cry_until;
        if !going_on && (loudest < floor + CLASSIFY_MARGIN_DB || loudest < CLASSIFY_ABOVE_DB) {
            self.stats.windows_quiet += 1;
            self.cry_run = 0;
            return;
        }
        let (front, back) = self.window.as_slices();
        let mut samples = Vec::with_capacity(WINDOW);
        samples.extend_from_slice(front);
        samples.extend_from_slice(back);
        match classifier.classify(&samples) {
            Ok(scores) => {
                self.stats.windows_classified += 1;
                if scores.cry >= self.threshold {
                    self.cry_run += 1;
                    if self.cry_run >= CRY_WINDOWS || self.now < self.cry_until {
                        self.cry_until = self.now + CRY_HOLD;
                        // The loud sound was the cry.
                        self.sound_until = 0;
                        self.loud_pending = None;
                    }
                } else {
                    self.cry_run = 0;
                    // A window that began before the loud sound did hears
                    // mostly the quiet before it (a cry's first half second
                    // scores 0.1): only a window of the sound itself rules
                    // a cry out.
                    if let Some(at) = self.loud_pending
                        && self.now + (2 * BLOCK) as u64 >= at + WINDOW as u64
                    {
                        self.loud_pending = None;
                        if self.now >= self.cry_until {
                            self.sound_until = self.now + SOUND_HOLD;
                        }
                    }
                }
            }
            Err(ClassifyError::Busy) => self.stats.windows_busy += 1,
            Err(ClassifyError::Failed(_)) => self.stats.windows_failed += 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;
    use crate::Scores;

    /// Says the same about every window it's shown, or what `script` says
    /// in turn; counts the windows.
    struct Fake {
        result: Result<f32, ClassifyError>,
        script: Mutex<Vec<f32>>,
        calls: AtomicU32,
    }

    impl Fake {
        fn says(cry: f32) -> Self {
            Self {
                result: Ok(cry),
                script: Mutex::new(Vec::new()),
                calls: AtomicU32::new(0),
            }
        }

        fn busy() -> Self {
            Self {
                result: Err(ClassifyError::Busy),
                ..Self::says(0.0)
            }
        }

        fn calls(&self) -> u32 {
            self.calls.load(Ordering::SeqCst)
        }
    }

    impl Classifier for Fake {
        fn classify(&self, window: &[f32]) -> Result<Scores, ClassifyError> {
            assert_eq!(window.len(), WINDOW);
            self.calls.fetch_add(1, Ordering::SeqCst);
            // Quiet windows (the room after the sound) score nothing.
            if crate::level::dbfs(window) < -40.0 {
                return self.result.clone().map(|_| Scores::default());
            }
            let mut script = self.script.lock().unwrap();
            if !script.is_empty() {
                return Ok(Scores { cry: script.remove(0) });
            }
            self.result.clone().map(|cry| Scores { cry })
        }
    }

    fn tone(seconds: f64, amplitude: f32) -> Vec<f32> {
        (0..(seconds * f64::from(RATE)) as usize)
            .map(|i| amplitude * (2.0 * std::f32::consts::PI * 700.0 * i as f32 / RATE as f32).sin())
            .collect()
    }

    fn quiet(seconds: f64) -> Vec<f32> {
        // A quiet room: −70 dBFS of hiss, not digital silence.
        (0..(seconds * f64::from(RATE)) as usize)
            .map(|i| if i % 2 == 0 { 0.0003 } else { -0.0003 })
            .collect()
    }

    /// Feeds `pcm` in 20 ms pieces; what was heard after each piece.
    fn run(d: &mut Detector, pcm: &[f32], c: Option<&dyn Classifier>) -> Vec<Heard> {
        pcm.chunks(320)
            .map(|p| {
                d.push(p, c);
                d.heard()
            })
            .collect()
    }

    fn first(heard: &[Heard], f: impl Fn(&Heard) -> bool) -> Option<f64> {
        heard.iter().position(f).map(|i| (i + 1) as f64 * 0.02)
    }

    #[test]
    fn thresholds_follow_sensitivity() {
        assert!((cry_threshold(1) - 0.8).abs() < 1e-6);
        assert!((cry_threshold(100) - 0.3).abs() < 1e-6);
        assert!((cry_threshold(50) - 0.55).abs() < 0.01);
    }

    #[test]
    fn a_quiet_room_hears_nothing_and_classifies_nothing() {
        let fake = Fake::says(0.99);
        let mut d = Detector::new(Settings::default(), HOP_FAST);
        let heard = run(&mut d, &quiet(30.0), Some(&fake));
        assert!(heard.iter().all(|h| *h == Heard::default()));
        assert_eq!(fake.calls(), 0);
        assert!(d.stats().windows_quiet > 50);
    }

    #[test]
    fn loud_sound_by_level_without_a_classifier() {
        let mut d = Detector::new(Settings::default(), HOP_FAST);
        run(&mut d, &quiet(5.0), None);
        let heard = run(&mut d, &tone(1.0, 0.3), None);
        let at = first(&heard, |h| h.sound).expect("heard");
        assert!(at <= 0.25, "within two blocks: {at}");
        assert!(!heard.iter().any(|h| h.cry));
        // Ends 30 s after the last loud block.
        let after = run(&mut d, &quiet(32.0), None);
        let end = first(&after, |h| !h.sound).expect("ends");
        assert!((29.8..=30.2).contains(&end), "{end}");
    }

    #[test]
    fn sounds_that_come_back_within_the_hold_are_one_sound() {
        // A clap every 25 s for two minutes: heard from the first to 30 s
        // after the last, never ending in between.
        let mut d = Detector::new(Settings::default(), HOP_FAST);
        run(&mut d, &quiet(5.0), None);
        let mut heard = Vec::new();
        for _ in 0..5 {
            heard.extend(run(&mut d, &tone(0.3, 0.3), None));
            heard.extend(run(&mut d, &quiet(24.7), None));
        }
        let from = heard.iter().position(|h| h.sound).expect("heard");
        assert!(heard[from..].iter().all(|h| h.sound), "one sound, no gap");
        let after = run(&mut d, &quiet(10.0), None);
        let end = first(&after, |h| !h.sound).expect("ends");
        assert!((5.0..=5.5).contains(&end), "30 s after the last clap: {end}");
    }

    #[test]
    fn a_cry_is_crying_not_a_loud_sound() {
        let fake = Fake::says(0.9);
        let mut d = Detector::new(Settings::default(), HOP_FAST);
        run(&mut d, &quiet(5.0), Some(&fake));
        let heard = run(&mut d, &tone(4.0, 0.3), Some(&fake));
        let at = first(&heard, |h| h.cry).expect("crying");
        assert!(at <= 1.5, "two windows: {at}");
        assert!(!heard.iter().any(|h| h.sound), "never a loud sound too");
        let after = run(&mut d, &quiet(25.0), Some(&fake));
        let end = first(&after, |h| !h.cry).expect("ends");
        assert!((19.0..=21.0).contains(&end), "{end}");
    }

    #[test]
    fn a_loud_sound_the_classifier_rules_out_is_a_loud_sound() {
        let fake = Fake::says(0.1);
        let mut d = Detector::new(Settings::default(), HOP_FAST);
        run(&mut d, &quiet(5.0), Some(&fake));
        let heard = run(&mut d, &tone(2.0, 0.3), Some(&fake));
        let at = first(&heard, |h| h.sound).expect("heard");
        assert!(at <= 1.5, "after a look at a whole window of it: {at}");
        assert!(!heard.iter().any(|h| h.cry));
    }

    #[test]
    fn one_window_isnt_a_cry() {
        let fake = Fake::says(0.1);
        fake.script.lock().unwrap().push(0.95);
        let mut d = Detector::new(Settings::default(), HOP_FAST);
        run(&mut d, &quiet(5.0), Some(&fake));
        let heard = run(&mut d, &tone(3.0, 0.3), Some(&fake));
        assert!(!heard.iter().any(|h| h.cry));
        assert!(heard.iter().any(|h| h.sound));
    }

    #[test]
    fn a_busy_classifier_still_gives_a_loud_sound() {
        let fake = Fake::busy();
        let mut d = Detector::new(Settings::default(), HOP_FAST);
        run(&mut d, &quiet(5.0), Some(&fake));
        let heard = run(&mut d, &tone(3.0, 0.3), Some(&fake));
        let at = first(&heard, |h| h.sound).expect("heard");
        assert!(at <= 2.0, "after two blocks, a whole window and a hop: {at}");
        assert!(d.stats().windows_busy > 0);
    }

    #[test]
    fn settings_turn_each_kind_off() {
        let fake = Fake::says(0.9);
        let no_cry = Settings {
            cry: false,
            ..Settings::default()
        };
        let mut d = Detector::new(no_cry, HOP_FAST);
        run(&mut d, &quiet(5.0), Some(&fake));
        let heard = run(&mut d, &tone(3.0, 0.3), Some(&fake));
        assert_eq!(fake.calls(), 0);
        assert!(heard.iter().any(|h| h.sound) && !heard.iter().any(|h| h.cry));

        let no_loud = Settings {
            loud: false,
            ..Settings::default()
        };
        let mut d = Detector::new(no_loud, HOP_FAST);
        run(&mut d, &quiet(5.0), Some(&Fake::says(0.1)));
        let heard = run(&mut d, &tone(3.0, 0.3), Some(&Fake::says(0.1)));
        assert!(heard.iter().all(|h| *h == Heard::default()));
    }

    #[test]
    fn the_slow_hop_classifies_half_as_often() {
        let (fast, slow) = (Fake::says(0.9), Fake::says(0.9));
        let mut a = Detector::new(Settings::default(), HOP_FAST);
        let mut b = Detector::new(Settings::default(), HOP_SLOW);
        for (d, f) in [(&mut a, &fast), (&mut b, &slow)] {
            run(d, &quiet(2.0), Some(f));
            let heard = run(d, &tone(10.0, 0.3), Some(f));
            assert!(heard.iter().any(|h| h.cry) && !heard.iter().any(|h| h.sound));
        }
        let (f, s) = (fast.calls(), slow.calls());
        assert!(f >= 2 * s - 2 && f <= 2 * s + 2, "{f} vs {s}");
    }
}
