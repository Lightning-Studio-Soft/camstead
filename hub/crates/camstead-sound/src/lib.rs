//! Sound detection done by the hub (ADR 0117), for every camera with a
//! microphone: loud sound by level ([`level`]), crying by a classifier
//! behind the [`Classifier`] trait (YAMNet on tract: [`yamnet`]). The
//! [`Detector`] takes 16 kHz mono PCM ([`resample::To16k`] makes it from the
//! camera's) and says what it hears now. Time is the sound's own (samples),
//! never the wall clock.
//!
//! Privacy: sound is looked at a window at a time, in memory, and dropped;
//! nothing here stores, logs or sends it.

pub mod detector;
pub mod level;
pub mod resample;
#[cfg(feature = "yamnet")]
pub mod yamnet;

pub use detector::{Detector, Heard, Settings};

/// The rate everything here works at.
pub const RATE: u32 = 16_000;
/// One classifier window: 0.975 s, YAMNet's 96 frames of 10 ms plus its
/// 25 ms analysis window.
pub const WINDOW: usize = 15_600;

/// What a classifier heard in one window, 0.0 to 1.0 per kind.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Scores {
    /// Someone crying (a baby above all).
    pub cry: f32,
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum ClassifyError {
    /// Another window is being classified (one at a time per hub): this
    /// one is skipped.
    #[error("classifier busy")]
    Busy,
    #[error("classifier failed: {0}")]
    Failed(String),
}

/// A sound classifier: one window of [`WINDOW`] samples of 16 kHz mono PCM
/// in [-1, 1] in, scores out. Blocking (CPU-bound): call it off the async
/// runtime. Shared by every camera of a hub.
pub trait Classifier: Send + Sync {
    fn classify(&self, window: &[f32]) -> Result<Scores, ClassifyError>;
}
