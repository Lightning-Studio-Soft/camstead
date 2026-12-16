//! Entity ids: UUIDv7 strings (time-ordered, so newest-first queries can sort by id).

use uuid::Uuid;

/// A new UUIDv7 as a lowercase hyphenated string.
pub fn new_id() -> String {
    Uuid::now_v7().to_string()
}

/// True if `s` is a well-formed UUID (any version).
pub fn is_id(s: &str) -> bool {
    Uuid::parse_str(s).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_uuids_and_sort_by_creation() {
        let a = new_id();
        let b = new_id();
        assert!(is_id(&a) && is_id(&b));
        assert!(a < b, "v7 ids sort by time: {a} !< {b}");
        assert!(!is_id("not-an-id"));
    }
}
