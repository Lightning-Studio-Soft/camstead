//! The hub's local AI (ADR 0113): everything runs on the hub's own CPU,
//! nothing leaves the home.
//!
//! - [`detect`]: objects (people, vehicles, pets) with their boxes, YOLOX.
//! - [`clip`]: picture and text embeddings for smart search, CLIP ViT-B/32.
//! - [`caption`]: a short description of a picture, ViT-GPT2.
//! - [`catalog`]: the models, pinned by URL, size and SHA-256; [`models`]:
//!   checking and finding them in the hub's data folder.
//! - [`tier`]: what this machine can afford.
//!
//! One runtime for all of them, [`runtime`] (tract, pure Rust, CPU, one
//! thread a model): a new task (faces, ADR 0113 "Later") is a catalog entry
//! and a module that turns a [`Rgb`] picture into the model's input and its
//! output into the hub's types.

pub mod caption;
pub mod catalog;
pub mod clip;
pub mod detect;
pub mod image;
pub mod models;
pub mod runtime;
pub mod tier;
mod tokenizer;

pub use image::Rgb;

#[derive(Debug, thiserror::Error)]
pub enum AiError {
    #[error("picture: {0}")]
    Picture(String),
    #[error("model {0} isn't downloaded")]
    Missing(&'static str),
    #[error("model file {file}: {reason}")]
    BadFile { file: String, reason: String },
    #[error("inference: {0}")]
    Inference(String),
}

impl From<tract_onnx::prelude::TractError> for AiError {
    fn from(e: tract_onnx::prelude::TractError) -> Self {
        AiError::Inference(format!("{e:#}"))
    }
}
