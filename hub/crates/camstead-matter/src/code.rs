//! The owner's setup code, as typed or scanned: the 11-digit manual pairing
//! code (or its 21-digit form) or the `MT:` text of the QR code that the
//! other app shows when it shares the camera (it opens a commissioning
//! window with a new passcode). Parsed with rs-matter's own readers
//! (`QrPayload::parse`, `QrPayload::parse_pairing_code`), which check the
//! Verhoeff digit and the base-38 text.
//!
//! The code is a one-time secret: it opens a window that closes after
//! minutes, but it's never logged, stored or returned.

use std::fmt;

use rs_matter::pairing::qr::QrPayload;

/// Which part of the camera's discriminator the code carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Discriminator {
    /// The QR code's whole 12-bit discriminator.
    Long(u16),
    /// The manual code's upper 4 bits (one in sixteen cameras).
    Short(u8),
}

impl Discriminator {
    /// Whether a commissionable camera advertising `long` (its `D` TXT
    /// record) is the one this code names.
    pub fn matches(self, long: u16) -> bool {
        match self {
            Self::Long(d) => d == long,
            Self::Short(s) => u16::from(s) == long >> 8,
        }
    }

    /// The mDNS subtype that narrows a browse to it: `_L<long>` or `_S<short>`.
    pub fn subtype(self) -> String {
        match self {
            Self::Long(d) => format!("_L{d}"),
            Self::Short(s) => format!("_S{s}"),
        }
    }
}

/// A parsed setup code.
#[derive(Clone, PartialEq, Eq)]
pub struct SetupCode {
    /// The PASE passcode (27 bits).
    pub passcode: u32,
    pub discriminator: Discriminator,
    /// The vendor and product, when the code carries them (a QR code, or a
    /// 21-digit manual code).
    pub vendor_product: Option<(u16, u16)>,
}

impl fmt::Debug for SetupCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SetupCode")
            .field("discriminator", &self.discriminator)
            .field("vendor_product", &self.vendor_product)
            .finish_non_exhaustive()
    }
}

/// Why a code didn't read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CodeError {
    #[error("enter the 11-digit setup code or scan its QR code")]
    Missing,
    #[error("that setup code doesn't read; check the digits")]
    Invalid,
}

/// Passcodes the spec forbids (all one digit, and the two sequences).
const FORBIDDEN: [u32; 11] = [
    0, 11111111, 22222222, 33333333, 44444444, 55555555, 66666666, 77777777, 88888888, 12345678, 87654321,
];

impl SetupCode {
    /// Reads the 11- or 21-digit manual code (dashes and spaces ignored) or
    /// the QR code's `MT:` text.
    pub fn parse(text: &str) -> Result<Self, CodeError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(CodeError::Missing);
        }
        let code = if text.len() >= 3 && text[..3].eq_ignore_ascii_case("MT:") {
            let qr = format!("MT:{}", &text[3..]);
            let mut buf = [0u8; 256];
            let payload = QrPayload::parse(&qr, &mut buf).map_err(|_| CodeError::Invalid)?;
            Self {
                passcode: payload.passcode(),
                discriminator: Discriminator::Long(payload.discriminator()),
                vendor_product: Some((payload.vid(), payload.pid())),
            }
        } else {
            let payload = QrPayload::parse_pairing_code(text).map_err(|_| CodeError::Invalid)?;
            Self {
                passcode: payload.passcode(),
                discriminator: Discriminator::Short(payload.short_discriminator()),
                vendor_product: payload.vid_pid(),
            }
        };
        if code.passcode > 99_999_998 || FORBIDDEN.contains(&code.passcode) {
            return Err(CodeError::Invalid);
        }
        Ok(code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rs_matter::dm::devices::test::TEST_DEV_COMM;
    use rs_matter::pairing::DiscoveryCapabilities;

    #[test]
    fn the_test_devices_manual_code_reads() {
        // Passcode 20202021, discriminator 3840: the spec's example device.
        for text in ["34970112332", "3497-011-2332", " 3497 0112 332 "] {
            let c = SetupCode::parse(text).unwrap();
            assert_eq!(c.passcode, 20202021, "{text}");
            assert_eq!(c.discriminator, Discriminator::Short(15));
            assert_eq!(c.vendor_product, None);
            assert!(c.discriminator.matches(3840));
            assert!(!c.discriminator.matches(3584));
            assert_eq!(c.discriminator.subtype(), "_S15");
        }
        assert_eq!(&*TEST_DEV_COMM.compute_pairing_code(), "34970112332");
    }

    #[test]
    fn a_qr_code_from_rs_matters_own_encoder_reads() {
        let payload = QrPayload::new_from_basic_info(
            DiscoveryCapabilities::IP,
            rs_matter::pairing::qr::CommFlowType::Standard,
            TEST_DEV_COMM,
            &rs_matter::dm::devices::test::TEST_DEV_DET,
            rs_matter::pairing::qr::no_optional_data,
        );
        let mut buf = [0u8; 256];
        let (text, _) = payload.as_str(&mut buf).unwrap();
        assert!(text.starts_with("MT:"), "{text}");
        let c = SetupCode::parse(text).unwrap();
        assert_eq!(c.passcode, 20202021);
        assert_eq!(c.discriminator, Discriminator::Long(3840));
        assert_eq!(c.vendor_product, Some((0xFFF1, 0x8001)));
        assert_eq!(c.discriminator.subtype(), "_L3840");
        // Lower case as some scanners give it.
        assert_eq!(SetupCode::parse(&text.replacen("MT:", "mt:", 1)).unwrap().passcode, 20202021);
    }

    #[test]
    fn typos_and_forbidden_codes_are_refused() {
        assert_eq!(SetupCode::parse(""), Err(CodeError::Missing));
        // One digit changed: the Verhoeff digit catches it.
        assert_eq!(SetupCode::parse("34970112333"), Err(CodeError::Invalid));
        assert_eq!(SetupCode::parse("3497011233"), Err(CodeError::Invalid));
        assert_eq!(SetupCode::parse("MT:not-a-code"), Err(CodeError::Invalid));
        assert_eq!(SetupCode::parse("letters"), Err(CodeError::Invalid));
        let debug = format!("{:?}", SetupCode::parse("34970112332").unwrap());
        assert!(!debug.contains("20202021"), "{debug}");
    }
}
