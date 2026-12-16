//! Object detection: people, vehicles and pets with their boxes (YOLOX,
//! Apache-2.0, trained on COCO; ADR 0113).

use std::path::Path;

use crate::runtime::{Input, Model, f32_tensor, floats};
use crate::{AiError, Rgb};

/// What the hub tells apart, one for each of Camstead's AI kinds
/// (`person`, `vehicle`, `pet`); the COCO label says more (`truck`, `dog`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Person,
    Vehicle,
    Pet,
}

/// The COCO classes the hub keeps, with their kind; only these compete for
/// a box. Everything else is dropped: chairs and bottles, the boats and
/// planes a home camera rarely sees, and the farm and wild animals
/// (`bird`, `horse`, `sheep`, `cow`, `bear`…). Camstead has no kind for
/// those, and YOLOX often takes a dog for a cow: with the cow out, that
/// box is the dog it is. COCO has no "package": no permissive model the
/// hub can run finds parcels yet (ADR 0113).
pub const CLASSES: &[(usize, &str, Kind)] = &[
    (0, "person", Kind::Person),
    (1, "bicycle", Kind::Vehicle),
    (2, "car", Kind::Vehicle),
    (3, "motorcycle", Kind::Vehicle),
    (5, "bus", Kind::Vehicle),
    (7, "truck", Kind::Vehicle),
    (15, "cat", Kind::Pet),
    (16, "dog", Kind::Pet),
];

/// COCO's 80 classes, in YOLOX's output order.
pub const COCO_CLASSES: usize = 80;

/// One thing found: its kind, COCO label, score 0–1 and box in fractions
/// of the picture (0 = left or top edge, 1 = right or bottom).
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub kind: Kind,
    pub label: &'static str,
    pub score: f32,
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Found {
    fn iou(&self, o: &Found) -> f32 {
        let w = (self.right.min(o.right) - self.left.max(o.left)).max(0.0);
        let h = (self.bottom.min(o.bottom) - self.top.max(o.top)).max(0.0);
        let inter = w * h;
        let area = |f: &Found| (f.right - f.left) * (f.bottom - f.top);
        let union = area(self) + area(o) - inter;
        if union <= 0.0 { 0.0 } else { inter / union }
    }
}

/// A YOLOX model with a square input.
#[derive(Debug)]
pub struct Detector {
    model: Model,
    side: usize,
    /// A box counts from this score (0–1).
    pub threshold: f32,
}

/// Boxes overlapping more than this (same class) are one thing.
const NMS_IOU: f32 = 0.45;
/// YOLOX pads with this grey.
const PAD: f32 = 114.0;
/// At most this many things a picture.
const MAX_FOUND: usize = 50;

impl Detector {
    /// Loads a YOLOX ONNX export whose input is `side × side`.
    pub fn load(path: &Path, side: usize) -> Result<Self, AiError> {
        let model = Model::load(path, &[Input::F32(&[1, 3, side, side])])?;
        Ok(Self {
            model,
            side,
            threshold: 0.35,
        })
    }

    pub fn load_time(&self) -> std::time::Duration {
        self.model.load
    }

    /// The things in `pic`, best first.
    pub fn detect(&self, pic: &Rgb) -> Result<Vec<Found>, AiError> {
        let side = self.side;
        // Letterbox: scaled to fit, top-left, grey to the right and below;
        // YOLOX's exports take BGR, 0–255, no normalisation.
        let r = (side as f32 / pic.width as f32).min(side as f32 / pic.height as f32);
        let (sw, sh) = (
            ((pic.width as f32 * r).round() as usize).clamp(1, side),
            ((pic.height as f32 * r).round() as usize).clamp(1, side),
        );
        let scaled = pic.resize_planar((0.0, 0.0, pic.width as f32, pic.height as f32), sw, sh, |_, v| v);
        let plane = side * side;
        let mut input = vec![PAD; plane * 3];
        for c in 0..3 {
            // RGB in, BGR out.
            let (from, to) = (c * sw * sh, (2 - c) * plane);
            for y in 0..sh {
                input[to + y * side..to + y * side + sw].copy_from_slice(&scaled[from + y * sw..from + (y + 1) * sw]);
            }
        }
        let out = self.model.run(vec![f32_tensor(&[1, 3, side, side], input)?])?;
        let (shape, v) = floats(out.first().ok_or_else(|| AiError::Inference("no output".into()))?)?;
        decode(&shape, &v, side, (pic.width as f32 * r, pic.height as f32 * r), self.threshold)
    }
}

/// YOLOX's raw output (`[1, rows, 5 + classes]`, one row an anchor on the
/// 8, 16 and 32 grids of a `side` square) to the things in it, best
/// first. `scaled`: the picture's size inside the square, to give the
/// boxes back as fractions of the picture. Only [`CLASSES`] compete: an
/// anchor's best kept class names it, or nothing does.
pub fn decode(shape: &[usize], v: &[f32], side: usize, scaled: (f32, f32), threshold: f32) -> Result<Vec<Found>, AiError> {
    let (rows, cols) = match shape {
        [1, rows, cols] if *cols >= 5 + COCO_CLASSES => (*rows, *cols),
        other => return Err(AiError::Inference(format!("unexpected output shape {other:?}"))),
    };
    if v.len() < rows * cols {
        return Err(AiError::Inference("output shorter than its shape".into()));
    }
    let (pw, ph) = scaled;
    let mut found = Vec::new();
    let mut row = 0;
    for stride in [8usize, 16, 32] {
        let g = side / stride;
        for gy in 0..g {
            for gx in 0..g {
                if row >= rows {
                    return Err(AiError::Inference("output shorter than its grid".into()));
                }
                let p = &v[row * cols..(row + 1) * cols];
                row += 1;
                let obj = p[4];
                if obj < threshold {
                    continue;
                }
                let Some((label, kind, score)) = CLASSES
                    .iter()
                    .map(|(i, label, kind)| (*label, *kind, obj * p[5 + i]))
                    .max_by(|a, b| a.2.total_cmp(&b.2))
                else {
                    continue;
                };
                if score < threshold {
                    continue;
                }
                let s = stride as f32;
                let (cx, cy) = ((p[0] + gx as f32) * s, (p[1] + gy as f32) * s);
                let (w, h) = (p[2].exp() * s, p[3].exp() * s);
                found.push(Found {
                    kind,
                    label,
                    score,
                    left: ((cx - w / 2.0) / pw).clamp(0.0, 1.0),
                    top: ((cy - h / 2.0) / ph).clamp(0.0, 1.0),
                    right: ((cx + w / 2.0) / pw).clamp(0.0, 1.0),
                    bottom: ((cy + h / 2.0) / ph).clamp(0.0, 1.0),
                });
            }
        }
    }
    Ok(nms(found))
}

/// Keeps the best of each group of overlapping boxes of one label.
fn nms(mut found: Vec<Found>) -> Vec<Found> {
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<Found> = Vec::new();
    for f in found {
        if f.right <= f.left || f.bottom <= f.top {
            continue;
        }
        if kept.iter().any(|k| k.label == f.label && k.iou(&f) > NMS_IOU) {
            continue;
        }
        kept.push(f);
        if kept.len() == MAX_FOUND {
            break;
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(label: &'static str, score: f32, left: f32) -> Found {
        Found {
            kind: Kind::Person,
            label,
            score,
            left,
            top: 0.1,
            right: left + 0.2,
            bottom: 0.5,
        }
    }

    #[test]
    fn overlapping_boxes_of_one_label_are_one_thing() {
        let kept = nms(vec![
            f("person", 0.6, 0.11),
            f("person", 0.9, 0.1),
            f("person", 0.7, 0.6),
            f("dog", 0.5, 0.1),
        ]);
        let scores: Vec<f32> = kept.iter().map(|k| k.score).collect();
        assert_eq!(scores, vec![0.9, 0.7, 0.5]);
    }
}
