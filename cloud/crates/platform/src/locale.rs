//! Supported languages and `Accept-Language` negotiation.
//!
//! The app sends `Accept-Language: <active locale>` on every request. The
//! cloud answers user-facing text (the sign-in email) in the best supported
//! match, falling back to English. Camstead ships English only for now: add
//! a tag to [`SUPPORTED`] (and the matching `<locale>.json` resource files)
//! to add a language.

/// Every locale the cloud has strings for, as BCP-47 tags (resource files
/// use the same names, e.g. `email/pt-BR.json`).
pub const SUPPORTED: &[&str] = &["en"];

pub const DEFAULT: &str = "en";

/// Resolves one language tag (`pt_BR`, `zh-TW`, `EN-us`) to a supported
/// locale, or `None` if the language isn't supported.
pub fn resolve(tag: &str) -> Option<&'static str> {
    let tag = tag.trim().replace('_', "-").to_ascii_lowercase();
    let mut parts = tag.split('-').filter(|p| !p.is_empty());
    let lang = parts.next()?;
    let rest: Vec<&str> = parts.collect();
    let has = |x: &str| rest.contains(&x);
    // Script/region variants we would ship as separate resources.
    let candidate = match lang {
        "zh" if has("hant") || has("tw") || has("hk") || has("mo") => "zh-Hant".to_string(),
        "zh" => "zh-Hans".to_string(),
        "pt" if has("br") => "pt-BR".to_string(),
        // Legacy code some Android versions still report.
        "in" => "id".to_string(),
        other => other.to_string(),
    };
    SUPPORTED
        .iter()
        .copied()
        .find(|s| s.eq_ignore_ascii_case(&candidate))
        .or_else(|| {
            // `pt-BR` unsupported but `pt` supported → `pt`.
            let base = candidate.split('-').next().unwrap_or_default();
            SUPPORTED.iter().copied().find(|s| *s == base)
        })
}

/// Picks the best supported locale from an `Accept-Language` header value
/// (`q` weights honored, `*` ignored). English when nothing matches.
pub fn negotiate(header: Option<&str>) -> &'static str {
    let Some(header) = header else {
        return DEFAULT;
    };
    let mut ranked: Vec<(f32, usize, &str)> = header
        .split(',')
        .enumerate()
        .filter_map(|(i, part)| {
            let mut bits = part.split(';');
            let tag = bits.next()?.trim();
            if tag.is_empty() || tag == "*" {
                return None;
            }
            let q = bits
                .find_map(|b| b.trim().strip_prefix("q="))
                .and_then(|q| q.trim().parse::<f32>().ok())
                .unwrap_or(1.0);
            (q > 0.0).then_some((q, i, tag))
        })
        .collect();
    // Highest q first; ties keep header order.
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    ranked
        .into_iter()
        .find_map(|(_, _, tag)| resolve(tag))
        .unwrap_or(DEFAULT)
}

/// Normalizes a stored locale the same way.
pub fn normalize(stored: &str) -> &'static str {
    resolve(stored).unwrap_or(DEFAULT)
}

/// Right-to-left scripts (for `dir="rtl"` in emails).
pub fn is_rtl(locale: &str) -> bool {
    let lang = locale
        .trim()
        .split(['-', '_'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(lang.as_str(), "ar" | "he" | "fa" | "ur")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_supported_tags_only() {
        assert_eq!(resolve("en"), Some("en"));
        assert_eq!(resolve("en-GB"), Some("en"));
        assert_eq!(resolve("EN_us"), Some("en"));
        assert_eq!(resolve("de-DE"), None);
        assert_eq!(resolve("zh-TW"), None);
        assert_eq!(resolve(""), None);
    }

    #[test]
    fn negotiates_accept_language() {
        assert_eq!(negotiate(None), "en");
        assert_eq!(negotiate(Some("")), "en");
        assert_eq!(negotiate(Some("sv-SE, de;q=0.8, en;q=0.5")), "en");
        assert_eq!(negotiate(Some("ja")), "en");
        assert_eq!(negotiate(Some("en;q=0, fr")), "en");
    }

    #[test]
    fn every_supported_locale_resolves_to_itself() {
        for l in SUPPORTED {
            assert_eq!(resolve(l), Some(*l), "{l}");
        }
    }

    #[test]
    fn rtl() {
        assert!(is_rtl("ar-SA"));
        assert!(!is_rtl("en"));
    }
}
