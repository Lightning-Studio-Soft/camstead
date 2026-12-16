//! The one inference runtime (ADR 0113): tract, pure Rust, on the CPU.
//!
//! Every model is loaded with fixed input shapes and optimised once; a run
//! takes one thread (the caller's), so a hub runs one inference at a time
//! on a thread of its own and never starves live video or recording.

use std::path::Path;
use std::time::{Duration, Instant};

use tract_onnx::prelude::*;

use crate::AiError;

/// An input of a model: its element type and its fixed shape.
#[derive(Debug, Clone, Copy)]
pub enum Input<'a> {
    F32(&'a [usize]),
    I64(&'a [usize]),
}

/// A loaded, optimised model.
pub struct Model {
    plan: std::sync::Arc<TypedRunnableModel>,
    /// How long loading and optimising took.
    pub load: Duration,
}

impl std::fmt::Debug for Model {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Model(loaded in {:?})", self.load)
    }
}

impl Model {
    /// Loads the ONNX file at `path` with `inputs` in the model's order.
    pub fn load(path: &Path, inputs: &[Input<'_>]) -> Result<Self, AiError> {
        let started = Instant::now();
        // The exports name their batch dimension in every intermediate shape;
        // fixed inputs contradict it, so those hints are dropped.
        let onnx = tract_onnx::onnx().with_ignore_value_info(true).with_ignore_output_shapes(true);
        let mut model = onnx.model_for_path(path).map_err(|e| AiError::BadFile {
            file: path.display().to_string(),
            reason: format!("{e:#}"),
        })?;
        for (i, input) in inputs.iter().enumerate() {
            let fact = match input {
                Input::F32(shape) => f32::fact(*shape),
                Input::I64(shape) => i64::fact(*shape),
            };
            model = model.with_input_fact(i, fact.into())?;
        }
        let plan = model.into_optimized()?.into_runnable()?;
        Ok(Self {
            plan,
            load: started.elapsed(),
        })
    }

    /// Runs the model; the outputs in its order.
    pub fn run(&self, inputs: Vec<Tensor>) -> Result<Vec<Tensor>, AiError> {
        let out = self.plan.run(inputs.into_iter().map(TValue::from).collect())?;
        Ok(out.into_iter().map(TValue::into_tensor).collect())
    }
}

/// A float tensor of `shape` from `data`.
pub fn f32_tensor(shape: &[usize], data: Vec<f32>) -> Result<Tensor, AiError> {
    Ok(tract_ndarray::ArrayD::from_shape_vec(shape, data)
        .map_err(|e| AiError::Inference(e.to_string()))?
        .into())
}

/// An integer tensor of `shape` from `data`.
pub fn i64_tensor(shape: &[usize], data: Vec<i64>) -> Result<Tensor, AiError> {
    Ok(tract_ndarray::ArrayD::from_shape_vec(shape, data)
        .map_err(|e| AiError::Inference(e.to_string()))?
        .into())
}

/// A float output's values, row-major, and its shape.
pub fn floats(t: &Tensor) -> Result<(Vec<usize>, Vec<f32>), AiError> {
    let view = t.to_plain_array_view::<f32>()?;
    Ok((view.shape().to_vec(), view.iter().copied().collect()))
}
