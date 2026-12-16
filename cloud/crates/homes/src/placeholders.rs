//! Placeholder camera serials (`contracts/homes.md` §3,
//! `fixtures/homes/placeholder_serials.json`).
//!
//! Hubs without the rule send the hash of a placeholder serial (`0`,
//! `000000`, `unknown`, ...) as if it named one camera, and the first home to
//! claim it would lock every other home out. The cloud never sees a serial,
//! only hashes, so it computes them once for every placeholder the fixture
//! names and every brand id the hub has, and treats a claim for one of them
//! as no claim at all.

use std::collections::HashSet;
use std::sync::LazyLock;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use sha2::{Digest, Sha256};

const FIXTURE: &str = include_str!("../../../../contracts/fixtures/homes/placeholder_serials.json");

#[derive(Deserialize)]
struct Fixture {
    words: Vec<String>,
    brands: Vec<String>,
    serials: Vec<Sample>,
}

#[derive(Deserialize)]
struct Sample {
    serial: String,
    placeholder: bool,
}

/// The hub's `camera_hash` (`contracts/homes.md` §3).
fn camera_hash(brand: &str, serial: &str) -> String {
    let input = format!(
        "camstead-camera-v1\n{brand}\n{}",
        serial.trim().to_uppercase()
    );
    URL_SAFE_NO_PAD.encode(Sha256::digest(input.as_bytes()))
}

/// Every placeholder hash, built on first use (the router's start).
static HASHES: LazyLock<HashSet<String>> = LazyLock::new(|| {
    let f: Fixture = serde_json::from_str(FIXTURE).expect("placeholder_serials.json");
    let serials: HashSet<String> = f
        .words
        .iter()
        .cloned()
        .chain(
            f.serials
                .into_iter()
                .filter(|s| s.placeholder)
                .map(|s| s.serial),
        )
        .map(|s| s.trim().to_uppercase())
        .collect();
    f.brands
        .iter()
        .flat_map(|b| serials.iter().map(move |s| camera_hash(b, s)))
        .collect()
});

/// Whether this camera hash is a placeholder serial's, for some brand.
pub fn is_placeholder(hash: &str) -> bool {
    HASHES.contains(hash)
}

/// Builds the table now (so the first claim doesn't).
pub fn warm_up() {
    LazyLock::force(&HASHES);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fixture_names_placeholders_for_every_brand_and_only_them() {
        let f: Fixture = serde_json::from_str(FIXTURE).unwrap();
        assert!(f.brands.len() > 30 && f.brands.iter().any(|b| b == "reolink"));
        for brand in &f.brands {
            for s in &f.serials {
                assert_eq!(
                    is_placeholder(&camera_hash(brand, &s.serial)),
                    s.placeholder,
                    "{brand} {:?}",
                    s.serial
                );
            }
            for w in &f.words {
                assert!(is_placeholder(&camera_hash(brand, w)), "{brand} {w}");
            }
        }
        // Another brand's real serial, and a brand the hub hasn't.
        assert!(!is_placeholder(&camera_hash("reolink", "ABC123DEF456")));
        assert!(!is_placeholder(&camera_hash("nobrand", "0")));
    }

    #[test]
    fn the_contract_vector_is_not_a_placeholder() {
        assert!(!is_placeholder(
            "QO71oyWRt6NFE9YyebwmuOox1dTU4Duy2H7Y746rdAc"
        ));
        assert_eq!(
            camera_hash("reolink", " abc123def456 "),
            "QO71oyWRt6NFE9YyebwmuOox1dTU4Duy2H7Y746rdAc"
        );
    }
}
