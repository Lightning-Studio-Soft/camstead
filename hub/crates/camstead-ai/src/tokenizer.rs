//! Byte-level BPE as CLIP and GPT-2 use it: CLIP's encoder for search
//! text, GPT-2's decoder for captions. Small enough to keep here rather than
//! pull in a tokenizer library with C dependencies.

use std::collections::HashMap;

use crate::AiError;

/// GPT-2's map from bytes to printable characters (`bytes_to_unicode`).
fn byte_chars() -> [char; 256] {
    let mut out = ['\0'; 256];
    let mut n = 0u32;
    for b in 0..=255u8 {
        let printable = matches!(b, b'!'..=b'~' | 0xA1..=0xAC | 0xAE..=0xFF);
        out[usize::from(b)] = if printable {
            char::from(b)
        } else {
            n += 1;
            char::from_u32(255 + n).unwrap_or('?')
        };
    }
    out
}

/// CLIP's tokenizer: lower-cased words, byte-level BPE with `</w>` ending
/// each word.
pub struct ClipTokenizer {
    vocab: HashMap<String, i64>,
    ranks: HashMap<(String, String), usize>,
    bytes: [char; 256],
}

pub const CLIP_START: i64 = 49406;
pub const CLIP_END: i64 = 49407;

impl ClipTokenizer {
    /// From CLIP's `vocab.json` (token → id) and `merges.txt`.
    pub fn new(vocab_json: &str, merges: &str) -> Result<Self, AiError> {
        let vocab: HashMap<String, i64> = serde_json::from_str(vocab_json).map_err(|e| AiError::BadFile {
            file: "vocab.json".into(),
            reason: e.to_string(),
        })?;
        let ranks = merges
            .lines()
            .filter(|l| !l.starts_with("#version") && !l.trim().is_empty())
            .enumerate()
            .filter_map(|(i, l)| {
                let (a, b) = l.split_once(' ')?;
                Some(((a.to_string(), b.to_string()), i))
            })
            .collect();
        Ok(Self {
            vocab,
            ranks,
            bytes: byte_chars(),
        })
    }

    /// `text` as `len` ids: start, the words, end, then end again as padding
    /// (CLIP pools at the first end token).
    pub fn encode(&self, text: &str, len: usize) -> Vec<i64> {
        let mut ids = vec![CLIP_START];
        for word in words(&text.to_lowercase()) {
            for piece in self.bpe(&word) {
                if let Some(id) = self.vocab.get(&piece) {
                    ids.push(*id);
                }
            }
        }
        ids.truncate(len.saturating_sub(1));
        ids.resize(len, CLIP_END);
        ids
    }

    fn bpe(&self, word: &str) -> Vec<String> {
        let mut parts: Vec<String> = word.bytes().map(|b| self.bytes[usize::from(b)].to_string()).collect();
        if let Some(last) = parts.last_mut() {
            last.push_str("</w>");
        }
        loop {
            let best = parts
                .windows(2)
                .enumerate()
                .filter_map(|(i, w)| self.ranks.get(&(w[0].clone(), w[1].clone())).map(|r| (*r, i)))
                .min();
            let Some((_, i)) = best else { break };
            let (a, b) = (parts[i].clone(), parts[i + 1].clone());
            let mut next = Vec::with_capacity(parts.len());
            let mut j = 0;
            while j < parts.len() {
                if j + 1 < parts.len() && parts[j] == a && parts[j + 1] == b {
                    next.push(format!("{a}{b}"));
                    j += 2;
                } else {
                    next.push(parts[j].clone());
                    j += 1;
                }
            }
            parts = next;
        }
        parts
    }
}

/// CLIP's word split: runs of letters, single digits, runs of anything else
/// that isn't a space, and English contractions.
fn words(text: &str) -> Vec<String> {
    #[derive(PartialEq, Clone, Copy)]
    enum Class {
        Letter,
        Other,
    }
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut class = None;
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            let rest: String = chars[i + 1..].iter().take(2).collect();
            let suffix = ["ll", "re", "ve"]
                .into_iter()
                .find(|s| rest.starts_with(s))
                .or_else(|| ["s", "t", "m", "d"].into_iter().find(|s| rest.starts_with(s)));
            if let Some(s) = suffix {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                out.push(format!("'{s}"));
                class = None;
                i += 1 + s.len();
                continue;
            }
        }
        if c.is_whitespace() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            class = None;
        } else if c.is_numeric() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            out.push(c.to_string());
            class = None;
        } else {
            let k = if c.is_alphabetic() { Class::Letter } else { Class::Other };
            if class != Some(k) && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            cur.push(c);
            class = Some(k);
        }
        i += 1;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// GPT-2's decoder: ids back to text.
pub struct Gpt2Decoder {
    tokens: HashMap<i64, String>,
    bytes: HashMap<char, u8>,
}

impl Gpt2Decoder {
    /// From GPT-2's `vocab.json` (token → id).
    pub fn new(vocab_json: &str) -> Result<Self, AiError> {
        let vocab: HashMap<String, i64> = serde_json::from_str(vocab_json).map_err(|e| AiError::BadFile {
            file: "vocab.json".into(),
            reason: e.to_string(),
        })?;
        let bytes = byte_chars().iter().enumerate().map(|(b, c)| (*c, b as u8)).collect();
        Ok(Self {
            tokens: vocab.into_iter().map(|(t, id)| (id, t)).collect(),
            bytes,
        })
    }

    pub fn decode(&self, ids: &[i64]) -> String {
        let raw: Vec<u8> = ids
            .iter()
            .filter_map(|id| self.tokens.get(id))
            .flat_map(|t| t.chars().filter_map(|c| self.bytes.get(&c).copied()).collect::<Vec<_>>())
            .collect();
        String::from_utf8_lossy(&raw).into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_split_as_clip_s_pattern_does() {
        assert_eq!(words("a white truck, 2 dogs!"), ["a", "white", "truck", ",", "2", "dogs", "!"]);
        assert_eq!(words("it's the dog's"), ["it", "'s", "the", "dog", "'s"]);
        assert_eq!(words("caf\u{e9}  x"), ["caf\u{e9}", "x"]);
    }

    #[test]
    fn bpe_merges_by_rank_and_pads_with_the_end_token() {
        let vocab = r#"{"d":1,"o":2,"g</w>":3,"do":4,"dog</w>":5,"a</w>":6}"#;
        let merges = "#version: 0.2\nd o\ndo g</w>\n";
        let t = ClipTokenizer::new(vocab, merges).unwrap();
        assert_eq!(t.encode("Dog a", 6), vec![CLIP_START, 5, 6, CLIP_END, CLIP_END, CLIP_END]);
        assert_eq!(t.encode("dog dog dog dog", 3), vec![CLIP_START, 5, CLIP_END]);
    }

    #[test]
    fn gpt2_decodes_its_space_marker() {
        let d = Gpt2Decoder::new(r#"{"a":0,"Ġdog":1,"Ġon":2}"#).unwrap();
        assert_eq!(d.decode(&[0, 1, 2]), "a dog on");
    }
}
