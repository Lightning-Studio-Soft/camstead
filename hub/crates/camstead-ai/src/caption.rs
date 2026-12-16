//! A short caption for a picture (ViT-GPT2 image captioning, Apache-2.0;
//! ADR 0113): "a man walking down a street with a dog". Desktop hubs only.

use std::path::Path;

use crate::runtime::{Input, Model, f32_tensor, floats, i64_tensor};
use crate::tokenizer::Gpt2Decoder;
use crate::{AiError, Rgb};

const SIDE: usize = 224;
/// GPT-2's end-of-text, also the start of every caption.
const END: i64 = 50256;
/// A caption has at most this many tokens; the decoder always runs this
/// long, padded at the end (it's causal: padding never changes what comes
/// before), so it's loaded once with fixed shapes.
pub const MAX_TOKENS: usize = 16;
/// ViT-base's patches plus its class token, and its width.
const PATCHES: usize = 197;
const WIDTH: usize = 768;

pub struct Captioner {
    encoder: Model,
    decoder: Model,
    words: Gpt2Decoder,
}

impl std::fmt::Debug for Captioner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Captioner")
    }
}

impl Captioner {
    /// The ONNX encoder and decoder (without past keys) and GPT-2's
    /// `vocab.json`.
    pub fn load(encoder: &Path, decoder: &Path, vocab: &Path) -> Result<Self, AiError> {
        let vocab = std::fs::read_to_string(vocab).map_err(|e| AiError::BadFile {
            file: vocab.display().to_string(),
            reason: e.to_string(),
        })?;
        Ok(Self {
            encoder: Model::load(encoder, &[Input::F32(&[1, 3, SIDE, SIDE])])?,
            decoder: Model::load(decoder, &[Input::I64(&[1, MAX_TOKENS]), Input::F32(&[1, PATCHES, WIDTH])])?,
            words: Gpt2Decoder::new(&vocab)?,
        })
    }

    pub fn caption(&self, pic: &Rgb) -> Result<String, AiError> {
        let input = pic.resize_planar((0.0, 0.0, pic.width as f32, pic.height as f32), SIDE, SIDE, |_, v| {
            (v / 255.0 - 0.5) / 0.5
        });
        let out = self.encoder.run(vec![f32_tensor(&[1, 3, SIDE, SIDE], input)?])?;
        let (shape, hidden) = floats(out.first().ok_or_else(|| AiError::Inference("no encoder output".into()))?)?;
        if shape != [1, PATCHES, WIDTH] {
            return Err(AiError::Inference(format!("encoder gave {shape:?}")));
        }
        // Greedy, one token a run.
        let mut ids = vec![END];
        while ids.len() < MAX_TOKENS {
            let mut padded = ids.clone();
            padded.resize(MAX_TOKENS, END);
            let out = self.decoder.run(vec![
                i64_tensor(&[1, MAX_TOKENS], padded)?,
                f32_tensor(&[1, PATCHES, WIDTH], hidden.clone())?,
            ])?;
            let (shape, logits) = floats(out.first().ok_or_else(|| AiError::Inference("no decoder output".into()))?)?;
            let vocab = match shape.as_slice() {
                [1, n, v] if *n == MAX_TOKENS => *v,
                other => return Err(AiError::Inference(format!("decoder gave {other:?}"))),
            };
            let at = (ids.len() - 1) * vocab;
            let next = logits[at..at + vocab]
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .map_or(END, |(i, _)| i as i64);
            if next == END {
                break;
            }
            ids.push(next);
        }
        Ok(tidy(&self.words.decode(&ids[1..])))
    }
}

/// One line, no doubled spaces, a capital first letter.
fn tidy(s: &str) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn captions_are_one_tidy_line() {
        assert_eq!(super::tidy("  a dog   on a\nbeach "), "A dog on a beach");
        assert_eq!(super::tidy(""), "");
    }
}
