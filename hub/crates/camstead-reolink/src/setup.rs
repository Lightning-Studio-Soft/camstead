//! New-camera setup without the Reolink app.
//!
//! A factory-reset Reolink Wi-Fi camera reads its Wi-Fi from a QR code shown
//! to its lens, as it powers on:
//!
//! ```text
//! <QR><S>ssid</S><P>password</P><C>code</C></QR>
//! ```
//!
//! in ISO-8859-1 (byte mode), where `code` is the last 4 characters of the
//! UID printed on the camera's sticker. The sticker's own QR holds just the
//! UID. The format is the one Home Assistant's Reolink documentation gives
//! for a self-made QR code (read 2026-10-13); nothing here comes from
//! Reolink's app.

use thiserror::Error;

/// Why a Wi-Fi QR can't be made from what the person typed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum WifiQrError {
    #[error("the Wi-Fi name is empty")]
    EmptySsid,
    #[error("the Wi-Fi name is longer than 32 bytes")]
    SsidTooLong,
    #[error("the Wi-Fi password is longer than 64 characters")]
    PasswordTooLong,
    /// The camera reads ISO-8859-1 only.
    #[error("{0:?} can't be written in ISO-8859-1")]
    NotLatin1(char),
    /// `<` and `>` would end the tags early.
    #[error("{0:?} can't be in a Wi-Fi name or password for the camera")]
    Unsupported(char),
    #[error("the camera code is the last 4 letters or digits on its sticker")]
    BadCode,
}

impl WifiQrError {
    /// A stable name for the app's message.
    pub fn code(&self) -> &'static str {
        match self {
            Self::EmptySsid => "emptySsid",
            Self::SsidTooLong => "ssidTooLong",
            Self::PasswordTooLong => "passwordTooLong",
            Self::NotLatin1(_) => "notLatin1",
            Self::Unsupported(_) => "unsupported",
            Self::BadCode => "badCode",
        }
    }
}

/// The UID in what a scan of a Reolink sticker's QR returned (it holds the
/// UID alone, 16 letters and digits): trimmed and upper-cased. None when it
/// isn't one.
pub fn sticker_uid(scanned: &str) -> Option<String> {
    let uid = scanned.trim().to_ascii_uppercase();
    let ok = (8..=32).contains(&uid.len()) && uid.bytes().all(|b| b.is_ascii_alphanumeric());
    ok.then_some(uid)
}

/// The camera code for the Wi-Fi QR: the UID's last 4 characters, or the 4
/// typed from the sticker.
pub fn camera_code(uid_or_code: &str) -> Option<String> {
    let s = uid_or_code.trim().to_ascii_uppercase();
    if s.len() < 4 || !s.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    Some(s[s.len() - 4..].to_string())
}

/// The bytes to put in the QR code (byte mode). `password` may be empty for
/// an open network. `code` is [`camera_code`]'s, or a UID.
pub fn wifi_qr(ssid: &str, password: &str, code: &str) -> Result<Vec<u8>, WifiQrError> {
    if ssid.is_empty() {
        return Err(WifiQrError::EmptySsid);
    }
    let code = camera_code(code).ok_or(WifiQrError::BadCode)?;
    let ssid = latin1(ssid)?;
    if ssid.len() > 32 {
        return Err(WifiQrError::SsidTooLong);
    }
    let password = latin1(password)?;
    if password.len() > 64 {
        return Err(WifiQrError::PasswordTooLong);
    }
    let mut out = Vec::with_capacity(40 + ssid.len() + password.len());
    out.extend_from_slice(b"<QR><S>");
    out.extend_from_slice(&ssid);
    out.extend_from_slice(b"</S><P>");
    out.extend_from_slice(&password);
    out.extend_from_slice(b"</P><C>");
    out.extend_from_slice(code.as_bytes());
    out.extend_from_slice(b"</C></QR>");
    Ok(out)
}

fn latin1(s: &str) -> Result<Vec<u8>, WifiQrError> {
    s.chars()
        .map(|c| match c {
            '<' | '>' => Err(WifiQrError::Unsupported(c)),
            c if (c as u32) <= 0xFF => Ok(c as u8),
            c => Err(WifiQrError::NotLatin1(c)),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Made up: never a real camera's UID.
    const UID: &str = "0000000TESTUID42";

    #[test]
    fn the_payload_is_the_documented_tags() {
        let qr = wifi_qr("HomeWiFi", "test-pass-123", UID).unwrap();
        assert_eq!(qr, b"<QR><S>HomeWiFi</S><P>test-pass-123</P><C>ID42</C></QR>".to_vec());
    }

    #[test]
    fn latin1_not_utf8() {
        let qr = wifi_qr("Café", "pässword", "id42").unwrap();
        assert!(qr.windows(5).any(|w| w == [b'C', b'a', b'f', 0xE9, b'<']), "é is one byte, 0xE9");
        assert!(qr.windows(3).any(|w| w == [b'p', 0xE4, b's']), "ä is one byte, 0xE4");
        // ó is in Latin-1 (0xF3); Ł isn't.
        assert!(wifi_qr("Kraków", "x", UID).unwrap().contains(&0xF3));
        assert_eq!(wifi_qr("Łódź", "x", UID), Err(WifiQrError::NotLatin1('Ł')));
        assert_eq!(wifi_qr("Home", "pass🙂", UID), Err(WifiQrError::NotLatin1('🙂')));
    }

    #[test]
    fn what_the_camera_couldnt_read() {
        assert_eq!(wifi_qr("", "x", UID), Err(WifiQrError::EmptySsid));
        assert_eq!(wifi_qr(&"a".repeat(33), "x", UID), Err(WifiQrError::SsidTooLong));
        assert!(wifi_qr(&"a".repeat(32), "x", UID).is_ok());
        // A 32-character name of Latin-1 letters is 32 bytes, not 64.
        assert!(wifi_qr(&"é".repeat(32), "x", UID).is_ok());
        assert_eq!(wifi_qr("Home", &"p".repeat(65), UID), Err(WifiQrError::PasswordTooLong));
        assert!(wifi_qr("Home", &"p".repeat(64), UID).is_ok());
        assert_eq!(wifi_qr("Home<", "x", UID), Err(WifiQrError::Unsupported('<')));
        assert_eq!(wifi_qr("Home", "a>b", UID), Err(WifiQrError::Unsupported('>')));
        assert_eq!(wifi_qr("Home", "x", "ID4"), Err(WifiQrError::BadCode));
        assert_eq!(wifi_qr("Home", "x", "ID-4"), Err(WifiQrError::BadCode));
    }

    #[test]
    fn an_open_network_has_no_password() {
        assert_eq!(
            wifi_qr("Cafe", "", "id42").unwrap(),
            b"<QR><S>Cafe</S><P></P><C>ID42</C></QR>".to_vec()
        );
    }

    #[test]
    fn sticker_scans() {
        assert_eq!(sticker_uid(" 0000000testuid42\n").as_deref(), Some(UID));
        assert_eq!(sticker_uid("https://example.com/x"), None);
        assert_eq!(sticker_uid("ABC"), None);
        assert_eq!(camera_code(UID).as_deref(), Some("ID42"));
        assert_eq!(camera_code("id42").as_deref(), Some("ID42"));
        assert_eq!(camera_code("i4"), None);
    }
}
