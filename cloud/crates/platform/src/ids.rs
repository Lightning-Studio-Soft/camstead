//! Identifiers and random secrets.

use base64::Engine as _;

/// A new UUIDv7 (time-ordered) as a string.
pub fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

/// A new ULID string (ledger rows, usage rows).
pub fn new_ulid() -> String {
    ulid::Ulid::generate().to_string()
}

/// `n` random bytes, base64url without padding.
pub fn random_token(n: usize) -> String {
    let mut bytes = vec![0u8; n];
    rand::fill(&mut bytes[..]);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// A random decimal code of `digits` length (leading zeros kept).
pub fn random_digits(digits: u32) -> String {
    let max = 10u64.pow(digits);
    let n = rand::random_range(0..max);
    format!("{n:0width$}", width = digits as usize)
}

/// Lowercase hex SHA-256.
pub fn sha256_hex(input: impl AsRef<[u8]>) -> String {
    use sha2::Digest as _;
    hex::encode(sha2::Sha256::digest(input.as_ref()))
}

/// Constant-time string equality (for secrets and hashes).
pub fn ct_eq(a: &str, b: &str) -> bool {
    use subtle::ConstantTimeEq as _;
    a.len() == b.len() && bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_tokens() {
        assert_eq!(new_id().len(), 36);
        assert_eq!(random_token(32).len(), 43);
        assert_eq!(random_digits(6).len(), 6);
        assert!(ct_eq("abc", "abc"));
        assert!(!ct_eq("abc", "abd"));
        assert_eq!(
            sha256_hex("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
