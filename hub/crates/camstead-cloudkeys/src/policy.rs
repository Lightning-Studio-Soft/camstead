//! The opt-in (ADR 0060 §1): a camera whose keys come from its maker's
//! cloud connects only when its owner turned "Uses the maker's servers to
//! connect" on, for that camera. Off by default: a request or a stored
//! camera without it is refused before anything is sent anywhere.

use camstead_core::driver::{DriverError, MakerCloudError};

/// The request's option (`AddCameraRequest::maker_cloud`) and the stored
/// camera's `extra` key.
pub const OPT_IN: &str = "makerCloud";

/// The request's option for the code a maker's login sent
/// (`AddCameraRequest::maker_code`).
pub const CODE: &str = "makerCode";

/// Whether `options` (a connect request's) or `extra` (a stored camera's)
/// carries the owner's opt-in. Only `true` counts: missing, `false`, a
/// string, all mean off.
pub fn opted_in(value: &serde_json::Value) -> bool {
    value.get(OPT_IN).and_then(serde_json::Value::as_bool) == Some(true)
}

/// Refuses unless the owner opted in: [`MakerCloudError::Off`] for `maker`.
pub fn require(value: &serde_json::Value, maker: &str) -> Result<(), DriverError> {
    if opted_in(value) {
        Ok(())
    } else {
        Err(DriverError::maker(maker, MakerCloudError::Off))
    }
}

/// The code the owner typed after the maker sent one, trimmed; `None`
/// when there's none.
pub fn code(options: &serde_json::Value) -> Option<String> {
    options
        .get(CODE)
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map(str::to_string)
}

/// The one line the app shows by the switch (ADR 0060 §1), for logs and
/// the catalog's tests: what it says, not how the app words it.
pub fn label(maker: &str) -> String {
    format!("Uses {maker}'s servers to connect")
}

/// An email or phone shown masked: the first character and the domain
/// (`a***@example.com`), or the last two digits.
pub fn mask(address: &str) -> String {
    let address = address.trim();
    if let Some((user, domain)) = address.split_once('@') {
        let first: String = user.chars().take(1).collect();
        return format!("{first}***@{domain}");
    }
    let digits: Vec<char> = address.chars().filter(char::is_ascii_digit).collect();
    if digits.len() >= 4 {
        let tail: String = digits[digits.len() - 2..].iter().collect();
        return format!("***{tail}");
    }
    "***".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn off_unless_it_says_true() {
        for v in [
            json!({}),
            json!({"makerCloud": false}),
            json!({"makerCloud": "true"}),
            json!({"makerCloud": 1}),
            json!(null),
        ] {
            assert!(!opted_in(&v), "{v}");
            assert_eq!(require(&v, "Xiaomi"), Err(DriverError::maker("Xiaomi", MakerCloudError::Off)));
        }
        assert!(opted_in(&json!({"makerCloud": true})));
        assert!(require(&json!({"makerCloud": true}), "Xiaomi").is_ok());
    }

    #[test]
    fn codes_are_trimmed() {
        assert_eq!(code(&json!({"makerCode": " 123456 "})), Some("123456".into()));
        assert_eq!(code(&json!({"makerCode": ""})), None);
        assert_eq!(code(&json!({"makerCode": null})), None);
        assert_eq!(code(&json!({})), None);
    }

    #[test]
    fn masks() {
        assert_eq!(mask("someone@example.com"), "s***@example.com");
        assert_eq!(mask("+1 555 0100 42"), "***42");
        assert_eq!(mask("ab"), "***");
        assert_eq!(label("Xiaomi"), "Uses Xiaomi's servers to connect");
    }
}
