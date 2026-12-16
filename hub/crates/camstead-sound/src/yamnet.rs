//! Crying by Google's YAMNet (Apache-2.0; `model/README.md`) on tract
//! (ADR 0117 point 4). One model per hub, shared by every camera; one
//! window at a time.

use std::sync::{Mutex, TryLockError};
use std::time::{Duration, Instant};

use tract_onnx::prelude::*;

use crate::{Classifier, ClassifyError, Scores, WINDOW};

/// The ONNX export, embedded: no download, works offline (rule 1).
pub static MODEL: &[u8] = include_bytes!("../model/yamnet.onnx");
/// Its SHA-256 (`model/README.md`).
pub const MODEL_SHA256: &str = "d3835ffbbd4a1bb3e777f0ca217b5007907f5171dd5d17c4236b95b2af8f908e";
/// AudioSet classes read: "Crying, sobbing" and "Baby cry, infant cry".
pub const CRYING: usize = 19;
pub const BABY_CRY: usize = 20;
const CLASSES: usize = 521;

/// One inference slower than this: the hub can't afford crying detection
/// (a quarter of a core at one window a second).
pub const AFFORDABLE: Duration = Duration::from_millis(250);
/// One inference faster than this: windows may overlap by half.
pub const FAST: Duration = Duration::from_millis(50);

type Plan = Arc<TypedRunnableModel>;

pub struct Yamnet {
    plan: Mutex<Plan>,
    /// How long one inference took when the model was loaded.
    inference: Duration,
}

impl Yamnet {
    /// Loads and optimises the model, then times one inference on silence.
    pub fn load() -> Result<Self, ClassifyError> {
        let failed = |e: TractError| ClassifyError::Failed(e.to_string());
        let plan = tract_onnx::onnx()
            .model_for_read(&mut std::io::Cursor::new(MODEL))
            .and_then(|m| m.with_input_fact(0, f32::fact([WINDOW]).into()))
            .and_then(|m| m.into_optimized())
            .and_then(|m| m.into_runnable())
            .map_err(failed)?;
        let silence = vec![0.0f32; WINDOW];
        let started = Instant::now();
        run(&plan, &silence)?;
        let inference = started.elapsed();
        Ok(Self {
            plan: Mutex::new(plan),
            inference,
        })
    }

    /// How long one inference took at load.
    pub fn inference(&self) -> Duration {
        self.inference
    }

    /// Whether this hub can afford it ([`AFFORDABLE`]).
    pub fn affordable(&self) -> bool {
        self.inference <= AFFORDABLE
    }

    /// The hop between windows this hub can afford.
    pub fn hop(&self) -> usize {
        if self.inference <= FAST {
            crate::detector::HOP_FAST
        } else {
            crate::detector::HOP_SLOW
        }
    }

    /// Every class's score for one window (tests and measurements).
    pub fn all_scores(&self, window: &[f32]) -> Result<Vec<f32>, ClassifyError> {
        let plan = self.plan.lock().map_err(|_| ClassifyError::Failed("poisoned".into()))?;
        run(&plan, window)
    }
}

fn run(plan: &Plan, window: &[f32]) -> Result<Vec<f32>, ClassifyError> {
    if window.len() != WINDOW {
        return Err(ClassifyError::Failed(format!("{} samples, not {WINDOW}", window.len())));
    }
    let failed = |e: TractError| ClassifyError::Failed(e.to_string());
    let input = tract_ndarray::Array1::from_vec(window.to_vec()).into_tensor();
    let out = plan.run(tvec!(input.into())).map_err(failed)?;
    let scores = out[0].to_plain_array_view::<f32>().map_err(failed)?;
    let scores: Vec<f32> = scores.iter().copied().collect();
    if scores.len() < CLASSES {
        return Err(ClassifyError::Failed(format!("{} scores", scores.len())));
    }
    Ok(scores)
}

impl Classifier for Yamnet {
    fn classify(&self, window: &[f32]) -> Result<Scores, ClassifyError> {
        let plan = match self.plan.try_lock() {
            Ok(plan) => plan,
            Err(TryLockError::WouldBlock) => return Err(ClassifyError::Busy),
            Err(TryLockError::Poisoned(_)) => return Err(ClassifyError::Failed("poisoned".into())),
        };
        let scores = run(&plan, window)?;
        Ok(Scores {
            cry: scores[CRYING].max(scores[BABY_CRY]),
        })
    }
}
