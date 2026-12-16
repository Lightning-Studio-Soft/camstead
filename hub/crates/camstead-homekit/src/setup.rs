//! The setup code: eight digits on the accessory's label or in its box,
//! `123-45-678`, often with a QR code beside them whose text is a setup
//! payload, `X-HM://` and nine base-36 characters, then a four-character
//! setup id.
//!
//! The payload is a 45-bit number: version (3 bits), reserved (4),
//! category (8), flags (4: 1 NFC, 2 IP, 4 BLE), then the code (27 bits).
//! The same rules are in the app (`homekit_setup.dart`); both are checked
//! against `contracts/fixtures/setup/homekit_setup_codes.json`.

use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SetupError {
    /// Not eight digits, or a payload that doesn't read.
    #[error("not a HomeKit setup code")]
    BadCode,
    /// A code HAP forbids (all one digit, 12345678, 87654321).
    #[error("not a HomeKit setup code (accessories never use this one)")]
    TrivialCode,
}

impl SetupError {
    /// The error's short name, as the fixture spells it.
    pub fn name(&self) -> &'static str {
        match self {
            Self::BadCode => "homekitSetup:badCode",
            Self::TrivialCode => "homekitSetup:trivialCode",
        }
    }
}

/// What a setup payload says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payload {
    /// `123-45-678`.
    pub code: String,
    /// The accessory category (17: IP camera, 18: video doorbell).
    pub category: u8,
    pub flags: u8,
    pub setup_id: String,
}

/// The setup code from what the owner typed or scanned: eight digits (with
/// dashes or spaces, or none) or a setup payload. Always `123-45-678`.
pub fn normalize(input: &str) -> Result<String, SetupError> {
    let s = input.trim();
    if s.len() > 7 && s[..7].eq_ignore_ascii_case("X-HM://") {
        return Ok(decode(s)?.code);
    }
    let digits: String = s.chars().filter(|c| !matches!(c, '-' | ' ')).collect();
    if digits.len() != 8 || !digits.chars().all(|c| c.is_ascii_digit()) {
        return Err(SetupError::BadCode);
    }
    format(&digits)
}

fn format(digits: &str) -> Result<String, SetupError> {
    let first = digits.as_bytes()[0];
    if digits.bytes().all(|b| b == first) || digits == "12345678" || digits == "87654321" {
        return Err(SetupError::TrivialCode);
    }
    Ok(format!("{}-{}-{}", &digits[..3], &digits[3..5], &digits[5..]))
}

/// Reads a setup payload (`X-HM://…`).
pub fn decode(uri: &str) -> Result<Payload, SetupError> {
    let s = uri.trim();
    if s.len() < 7 || !s[..7].eq_ignore_ascii_case("X-HM://") {
        return Err(SetupError::BadCode);
    }
    let rest = &s[7..];
    if rest.len() < 13 || !rest.is_ascii() {
        return Err(SetupError::BadCode);
    }
    let (number, setup_id) = rest.split_at(rest.len() - 4);
    let mut value: u64 = 0;
    for c in number.chars() {
        let d = c.to_digit(36).ok_or(SetupError::BadCode)?;
        value = value
            .checked_mul(36)
            .and_then(|v| v.checked_add(u64::from(d)))
            .ok_or(SetupError::BadCode)?;
    }
    if value >> 46 != 0 || !setup_id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(SetupError::BadCode);
    }
    let code = value & 0x7ff_ffff;
    if code > 99_999_999 {
        return Err(SetupError::BadCode);
    }
    Ok(Payload {
        code: format(&format!("{code:08}"))?,
        flags: ((value >> 27) & 0xf) as u8,
        category: ((value >> 31) & 0xff) as u8,
        setup_id: setup_id.to_ascii_uppercase(),
    })
}

/// A setup payload for `code` (the fake camera prints its own).
pub fn encode(code: &str, category: u8, flags: u8, setup_id: &str) -> Result<String, SetupError> {
    let code = normalize(code)?;
    let digits: u64 = code.replace('-', "").parse().map_err(|_| SetupError::BadCode)?;
    let mut value = (u64::from(category) << 31) | (u64::from(flags & 0xf) << 27) | digits;
    let mut out = Vec::new();
    while value > 0 {
        out.push(
            std::char::from_digit((value % 36) as u32, 36)
                .expect("a digit")
                .to_ascii_uppercase(),
        );
        value /= 36;
    }
    while out.len() < 9 {
        out.push('0');
    }
    out.reverse();
    Ok(format!("X-HM://{}{}", out.into_iter().collect::<String>(), setup_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_typed_every_way() {
        assert_eq!(normalize("031-45-154").unwrap(), "031-45-154");
        assert_eq!(normalize(" 03145154 ").unwrap(), "031-45-154");
        assert_eq!(normalize("031 45 154").unwrap(), "031-45-154");
        for bad in ["", "1234567", "123456789", "abc-de-fgh", "X-HM://"] {
            assert_eq!(normalize(bad), Err(SetupError::BadCode), "{bad}");
        }
        for trivial in ["000-00-000", "11111111", "12345678", "876-54-321"] {
            assert_eq!(normalize(trivial), Err(SetupError::TrivialCode), "{trivial}");
        }
    }

    #[test]
    fn payloads_round_trip() {
        let uri = encode("031-45-154", 17, 2, "7OSX").unwrap();
        assert!(uri.starts_with("X-HM://") && uri.len() == 7 + 9 + 4, "{uri}");
        let p = decode(&uri).unwrap();
        assert_eq!(
            p,
            Payload {
                code: "031-45-154".into(),
                category: 17,
                flags: 2,
                setup_id: "7OSX".into()
            }
        );
        assert_eq!(normalize(&uri.to_lowercase()).unwrap(), "031-45-154");
    }

    /// The fixture both the hub and the app read.
    #[test]
    fn the_shared_fixture() {
        let raw = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../contracts/fixtures/setup/homekit_setup_codes.json"
        ))
        .unwrap();
        let f: serde_json::Value = serde_json::from_str(&raw).unwrap();
        let mut n = 0;
        for case in f["codes"].as_array().unwrap() {
            let input = case["input"].as_str().unwrap();
            assert_eq!(normalize(input).unwrap(), case["code"].as_str().unwrap(), "{input}");
            if let Some(cat) = case["category"].as_u64() {
                let p = decode(input).unwrap();
                assert_eq!(u64::from(p.category), cat, "{input}");
                assert_eq!(p.setup_id, case["setupId"].as_str().unwrap(), "{input}");
                assert_eq!(u64::from(p.flags), case["flags"].as_u64().unwrap(), "{input}");
                // The fake camera's payload is HAP-python's.
                assert_eq!(encode(&p.code, p.category, p.flags, &p.setup_id).unwrap(), input, "{input}");
            }
            n += 1;
        }
        for case in f["refusals"].as_array().unwrap() {
            let input = case["input"].as_str().unwrap();
            let e = normalize(input).unwrap_err();
            assert_eq!(e.name(), case["error"].as_str().unwrap(), "{input}");
            n += 1;
        }
        assert!(n >= 8);
    }
}
