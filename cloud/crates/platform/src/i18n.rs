//! Translated strings for user-facing server text (push copy, sign-in
//! email). Each service keeps flat JSON files named after
//! the locale (`en.json`, `pt-BR.json`, …) and embeds them with
//! [`i18n_sources!`]. Lookups fall back locale → base language → English.

use std::collections::{BTreeMap, HashMap};

use crate::locale;

/// Embeds `<dir>/<locale>.json` for each listed locale (paths are relative
/// to the calling file, like `include_str!`). List exactly
/// [`crate::locale::SUPPORTED`]; [`Bundle::check`] reports a mismatch.
///
/// ```text
/// Bundle::from_sources(i18n_sources!("../email", ["en"]))
/// ```
#[macro_export]
macro_rules! i18n_sources {
    ($dir:literal, [$($loc:literal),+ $(,)?]) => {
        &[$(($loc, include_str!(concat!($dir, "/", $loc, ".json")))),+]
    };
}

/// Parsed strings for every locale of one resource set.
#[derive(Debug, Default)]
pub struct Bundle {
    by_locale: HashMap<&'static str, BTreeMap<String, String>>,
}

impl Bundle {
    /// Parses embedded JSON sources. A malformed file is logged and skipped
    /// (its lookups fall back to English), never a crash.
    pub fn from_sources(sources: &[(&'static str, &'static str)]) -> Self {
        let mut by_locale = HashMap::new();
        for (loc, src) in sources {
            match serde_json::from_str::<BTreeMap<String, serde_json::Value>>(src) {
                Ok(map) => {
                    let strings = map
                        .into_iter()
                        .filter(|(k, _)| !k.starts_with('@'))
                        .filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_string())))
                        .collect();
                    by_locale.insert(*loc, strings);
                }
                Err(e) => tracing::error!(locale = %loc, error = %e, "bad i18n resource"),
            }
        }
        Self { by_locale }
    }

    fn lookup(&self, loc: &str, key: &str) -> Option<&str> {
        self.by_locale
            .get(loc)
            .and_then(|m| m.get(key))
            .map(String::as_str)
            .filter(|s| !s.trim().is_empty())
    }

    /// The string for `key` in `locale` (any tag; resolved and negotiated),
    /// falling back to the base language (`pt-BR` → `pt`) and then English.
    pub fn get(&self, locale: &str, key: &str) -> Option<&str> {
        let loc = locale::normalize(locale);
        let base = loc.split('-').next().unwrap_or(loc);
        self.lookup(loc, key)
            .or_else(|| (base != loc).then(|| self.lookup(base, key)).flatten())
            .or_else(|| self.lookup(locale::DEFAULT, key))
    }

    /// Like [`Bundle::get`], with `{name}` placeholders filled.
    pub fn text(&self, locale: &str, key: &str, params: &BTreeMap<String, String>) -> String {
        fill(self.get(locale, key).unwrap_or(key), params)
    }

    /// Keys of the English source.
    pub fn keys(&self) -> Vec<&str> {
        self.by_locale
            .get(locale::DEFAULT)
            .map(|m| m.keys().map(String::as_str).collect())
            .unwrap_or_default()
    }

    /// Checks every locale has every English key with the same placeholders.
    /// Returns human-readable problems (empty = consistent). Used by tests.
    pub fn check(&self) -> Vec<String> {
        let mut problems = Vec::new();
        let Some(en) = self.by_locale.get(locale::DEFAULT) else {
            return vec!["missing en".into()];
        };
        for loc in locale::SUPPORTED {
            let Some(map) = self.by_locale.get(loc) else {
                problems.push(format!("{loc}: missing or unparseable"));
                continue;
            };
            for (k, v) in en {
                match map.get(k) {
                    None => problems.push(format!("{loc}: missing {k}")),
                    Some(t) if t.trim().is_empty() => problems.push(format!("{loc}: empty {k}")),
                    Some(t) if placeholders(t) != placeholders(v) => {
                        problems.push(format!("{loc}: placeholders differ in {k}"));
                    }
                    Some(_) => {}
                }
            }
        }
        problems
    }
}

/// `{name}` tokens in a template, sorted.
pub fn placeholders(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else { break };
        let name = &after[..close];
        if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            out.push(name.to_string());
        }
        rest = &after[close + 1..];
    }
    out.sort();
    out
}

/// Replaces `{name}` with `params[name]`.
pub fn fill(template: &str, params: &BTreeMap<String, String>) -> String {
    let mut out = template.to_string();
    for (k, v) in params {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundle() -> Bundle {
        Bundle::from_sources(&[
            (
                "en",
                r#"{"hi": "Hi {name}", "bye": "Bye", "@note": "ignored"}"#,
            ),
            ("xx", r#"{"hi": "unsupported locales are never served"}"#),
        ])
    }

    #[test]
    fn english_with_placeholders_and_fallbacks() {
        let b = bundle();
        let mut p = BTreeMap::new();
        p.insert("name".to_string(), "Ana".to_string());
        assert_eq!(b.text("en-US", "hi", &p), "Hi Ana");
        // Unsupported languages fall back to English.
        assert_eq!(b.text("xx", "hi", &p), "Hi Ana");
        assert_eq!(b.text("de", "bye", &p), "Bye");
        // Unknown keys come back as the key.
        assert_eq!(b.text("en", "missing", &p), "missing");
        assert_eq!(b.keys(), vec!["bye", "hi"]);
        assert!(b.check().is_empty(), "{:?}", b.check());
    }

    #[test]
    fn placeholder_parsing_and_missing_english() {
        assert_eq!(
            placeholders("{b} x {a} {not a placeholder} {}"),
            vec!["a", "b"]
        );
        let none = Bundle::from_sources(&[("xx", "{}")]);
        assert_eq!(none.check(), vec!["missing en".to_string()]);
    }
}
