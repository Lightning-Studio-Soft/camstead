//! The models the hub may download (ADR 0113 "Models"): each file pinned
//! by URL (a release asset or a Hugging Face commit), size and SHA-256.
//! Permissive licences only, for code and weights; each is listed in
//! `NOTICE` too. Nothing here is in git or in the hub's binary.

use serde::Serialize;

use crate::tier::Tier;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Task {
    Detection,
    Search,
    Captions,
}

impl Task {
    pub const ALL: [Task; 3] = [Task::Detection, Task::Search, Task::Captions];

    pub fn as_str(self) -> &'static str {
        match self {
            Task::Detection => "detection",
            Task::Search => "search",
            Task::Captions => "captions",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.as_str() == s)
    }

    /// Whether a hub of `tier` runs this task.
    pub fn allowed(self, tier: Tier) -> bool {
        match self {
            Task::Detection => tier.detection(),
            Task::Search => tier.search(),
            Task::Captions => tier.captions(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ModelFile {
    /// The name it's kept under in the model's folder.
    pub name: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Spec {
    pub id: &'static str,
    pub task: Task,
    /// Its name and licence as the settings page shows them.
    pub title: &'static str,
    pub licence: &'static str,
    /// Where the weights come from (for `NOTICE` and the ADR).
    pub source: &'static str,
    pub files: &'static [ModelFile],
    /// The tiers this model is the one for its task.
    pub tiers: &'static [Tier],
    /// The detector's input side (YOLOX), unused otherwise.
    pub side: usize,
}

impl Spec {
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

macro_rules! yolox {
    ($p:literal) => {
        concat!("https://github.com/Megvii-BaseDetection/YOLOX/releases/download/0.1.1rc0", $p)
    };
}
macro_rules! clip {
    ($p:literal) => {
        concat!(
            "https://huggingface.co/Xenova/clip-vit-base-patch32/resolve/6b7c523703ae26e39be4b03774966f8571c7f523",
            $p
        )
    };
}
macro_rules! vit_gpt2 {
    ($p:literal) => {
        concat!(
            "https://huggingface.co/Xenova/vit-gpt2-image-captioning/resolve/077550ae0729f9af280c9d885ea9b0380fc8e815",
            $p
        )
    };
}

pub const MODELS: &[Spec] = &[
    Spec {
        id: "yolox-nano",
        task: Task::Detection,
        title: "YOLOX-Nano",
        licence: "Apache-2.0",
        source: "Megvii YOLOX 0.1.1rc0 release, COCO weights (github.com/Megvii-BaseDetection/YOLOX)",
        files: &[ModelFile {
            name: "model.onnx",
            url: yolox!("/yolox_nano.onnx"),
            sha256: "c789161ed43c8269fcd4e67c67eeeb4e80c622da2eb296a20bc6007bd18a0b7d",
            size: 3_659_407,
        }],
        tiers: &[Tier::Phone, Tier::Small],
        side: 416,
    },
    Spec {
        id: "yolox-tiny",
        task: Task::Detection,
        title: "YOLOX-Tiny",
        licence: "Apache-2.0",
        source: "Megvii YOLOX 0.1.1rc0 release, COCO weights (github.com/Megvii-BaseDetection/YOLOX)",
        files: &[ModelFile {
            name: "model.onnx",
            url: yolox!("/yolox_tiny.onnx"),
            sha256: "427cc366d34e27ff7a03e2899b5e3671425c262ea2291f88bb942bc1cc70b0f7",
            size: 20_219_662,
        }],
        tiers: &[Tier::Desktop],
        side: 416,
    },
    Spec {
        id: "clip-vit-b32",
        task: Task::Search,
        title: "CLIP ViT-B/32 (8-bit)",
        licence: "MIT",
        source: "OpenAI CLIP ViT-B/32, ONNX export by Xenova (huggingface.co/Xenova/clip-vit-base-patch32)",
        files: &[
            ModelFile {
                name: "vision.onnx",
                url: clip!("/onnx/vision_model_quantized.onnx"),
                sha256: "583fd1110a514667812fee7d684952aaf82a99b959760c8d7dca7e0ab9839299",
                size: 89_117_001,
            },
            ModelFile {
                name: "text.onnx",
                url: clip!("/onnx/text_model_quantized.onnx"),
                sha256: "73baab855d406190da9faa498cfedf65f15cf309f4cc7385b7b032e6d08e5c3a",
                size: 64_504_507,
            },
            ModelFile {
                name: "vocab.json",
                url: clip!("/vocab.json"),
                sha256: "5047b556ce86ccaf6aa22b3ffccfc52d391ea4accdab9c2f2407da5b742d4363",
                size: 862_328,
            },
            ModelFile {
                name: "merges.txt",
                url: clip!("/merges.txt"),
                sha256: "9fd691f7c8039210e0fced15865466c65820d09b63988b0174bfe25de299051a",
                size: 524_619,
            },
        ],
        tiers: &[Tier::Desktop],
        side: 0,
    },
    Spec {
        id: "vit-gpt2",
        task: Task::Captions,
        title: "ViT-GPT2 captions (8-bit)",
        licence: "Apache-2.0",
        source: "nlpconnect/vit-gpt2-image-captioning, ONNX export by Xenova (huggingface.co/Xenova/vit-gpt2-image-captioning)",
        files: &[
            ModelFile {
                name: "encoder.onnx",
                url: vit_gpt2!("/onnx/encoder_model_quantized.onnx"),
                sha256: "6f6e2e27c11303cf533682184543333e7ecb930a734197a0272a1e408aba2766",
                size: 87_453_213,
            },
            ModelFile {
                name: "decoder.onnx",
                url: vit_gpt2!("/onnx/decoder_model_quantized.onnx"),
                sha256: "4cd3a527b1acd9893dec2ef8f02b5e759c0365e365976a2f44313c6095a8a256",
                size: 156_278_186,
            },
            ModelFile {
                name: "vocab.json",
                url: vit_gpt2!("/vocab.json"),
                sha256: "3ba3c3109ff33976c4bd966589c11ee14fcaa1f4c9e5e154c2ed7f99d80709e7",
                size: 798_156,
            },
        ],
        tiers: &[Tier::Desktop],
        side: 0,
    },
];

/// The model for `task` on a hub of `tier`, if it runs that task.
pub fn for_task(task: Task, tier: Tier) -> Option<&'static Spec> {
    if !task.allowed(tier) {
        return None;
    }
    MODELS.iter().find(|m| m.task == task && m.tiers.contains(&tier))
}

pub fn by_id(id: &str) -> Option<&'static Spec> {
    MODELS.iter().find(|m| m.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_file_is_pinned_and_every_licence_permissive() {
        for m in MODELS {
            assert!(
                ["Apache-2.0", "MIT", "BSD-3-Clause", "BSD-2-Clause"].contains(&m.licence),
                "{}",
                m.id
            );
            for f in m.files {
                assert!(f.url.starts_with("https://"), "{}", f.url);
                assert!(
                    f.url.contains("/releases/download/") || f.url.contains("/resolve/") && f.url.len() > 80,
                    "{}",
                    f.url
                );
                assert_eq!(f.sha256.len(), 64);
                assert!(f.sha256.bytes().all(|b| b.is_ascii_hexdigit()));
                assert!(f.size > 0);
            }
        }
        assert!(by_id("yolox-nano").unwrap().files[0].url.ends_with("/0.1.1rc0/yolox_nano.onnx"));
    }

    #[test]
    fn each_tier_gets_its_models() {
        assert_eq!(for_task(Task::Detection, Tier::Phone).unwrap().id, "yolox-nano");
        assert_eq!(for_task(Task::Detection, Tier::Small).unwrap().id, "yolox-nano");
        assert_eq!(for_task(Task::Detection, Tier::Desktop).unwrap().id, "yolox-tiny");
        assert_eq!(for_task(Task::Search, Tier::Desktop).unwrap().id, "clip-vit-b32");
        assert_eq!(for_task(Task::Captions, Tier::Desktop).unwrap().id, "vit-gpt2");
        assert!(for_task(Task::Search, Tier::Small).is_none());
        assert!(for_task(Task::Detection, Tier::Off).is_none());
    }
}
