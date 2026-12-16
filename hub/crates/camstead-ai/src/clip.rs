//! Picture and text embeddings for smart search (CLIP ViT-B/32, MIT;
//! ADR 0113): an event's picture and the words typed in History land close
//! together when they show the same thing.

use std::path::Path;

use crate::runtime::{Input, Model, f32_tensor, floats, i64_tensor};
use crate::tokenizer::ClipTokenizer;
use crate::{AiError, Rgb};

/// CLIP ViT-B/32 embeds into this many dimensions.
pub const DIM: usize = 512;
const SIDE: usize = 224;
const CONTEXT: usize = 77;
const MEAN: [f32; 3] = [0.481_454_66, 0.457_827_5, 0.408_210_73];
const STD: [f32; 3] = [0.268_629_5, 0.261_302_6, 0.275_777_1];

/// Unit-length embedding.
pub type Embedding = Vec<f32>;

fn the_embedding(outputs: &[tract_onnx::prelude::Tensor]) -> Result<Embedding, AiError> {
    for t in outputs {
        let (shape, v) = floats(t)?;
        if shape == [1, DIM] {
            return Ok(normalise(v));
        }
    }
    Err(AiError::Inference("no [1, 512] output".into()))
}

pub fn normalise(mut v: Vec<f32>) -> Vec<f32> {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 0.0 {
        v.iter_mut().for_each(|x| *x /= n);
    }
    v
}

/// Cosine similarity of two unit-length embeddings.
pub fn similarity(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// CLIP's picture side.
#[derive(Debug)]
pub struct ImageEmbedder {
    model: Model,
}

impl ImageEmbedder {
    pub fn load(path: &Path) -> Result<Self, AiError> {
        Ok(Self {
            model: Model::load(path, &[Input::F32(&[1, 3, SIDE, SIDE])])?,
        })
    }

    pub fn embed(&self, pic: &Rgb) -> Result<Embedding, AiError> {
        // The shorter side to 224, the middle square.
        let side = pic.width.min(pic.height) as f32;
        let crop = ((pic.width as f32 - side) / 2.0, (pic.height as f32 - side) / 2.0, side, side);
        let input = pic.resize_planar(crop, SIDE, SIDE, |c, v| (v / 255.0 - MEAN[c]) / STD[c]);
        the_embedding(&self.model.run(vec![f32_tensor(&[1, 3, SIDE, SIDE], input)?])?)
    }
}

/// CLIP's text side.
pub struct TextEmbedder {
    model: Model,
    tokenizer: ClipTokenizer,
}

impl std::fmt::Debug for TextEmbedder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TextEmbedder")
    }
}

impl TextEmbedder {
    /// The ONNX text model, CLIP's `vocab.json` and `merges.txt`.
    pub fn load(model: &Path, vocab: &Path, merges: &Path) -> Result<Self, AiError> {
        let read = |p: &Path| {
            std::fs::read_to_string(p).map_err(|e| AiError::BadFile {
                file: p.display().to_string(),
                reason: e.to_string(),
            })
        };
        let tokenizer = ClipTokenizer::new(&read(vocab)?, &read(merges)?)?;
        Ok(Self {
            model: Model::load(model, &[Input::I64(&[1, CONTEXT])])?,
            tokenizer,
        })
    }

    pub fn embed(&self, text: &str) -> Result<Embedding, AiError> {
        let ids = self.tokenizer.encode(text, CONTEXT);
        the_embedding(&self.model.run(vec![i64_tensor(&[1, CONTEXT], ids)?])?)
    }
}

/// An embedding as stored: little-endian f32s.
pub fn to_bytes(e: &[f32]) -> Vec<u8> {
    e.iter().flat_map(|x| x.to_le_bytes()).collect()
}

pub fn from_bytes(b: &[u8]) -> Option<Embedding> {
    if !b.len().is_multiple_of(4) {
        return None;
    }
    Some(b.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embeddings_round_trip_through_bytes_and_compare_by_cosine() {
        let a = normalise(vec![3.0, 4.0]);
        assert_eq!(a, vec![0.6, 0.8]);
        assert_eq!(from_bytes(&to_bytes(&a)), Some(a.clone()));
        assert!((similarity(&a, &a) - 1.0).abs() < 1e-6);
        assert_eq!(from_bytes(&[0, 1, 2]), None);
    }
}
