//! Time zones by IANA name, for every schedule and camera clock the hub
//! keeps. Every lookup goes through [`get`], never `TimeZone::get`.
//!
//! On macOS the hub uses the database compiled into it (jiff's bundled
//! copy), as it does on Windows and in the Docker image, which have none of
//! their own. macOS's own lags behind: 2025b on macOS 26.6 in October 2026,
//! without Morocco's change of 2026-09-20. On Linux jiff reads the system's
//! zoneinfo first, as it always has.

use jiff::tz::TimeZone;

/// The zone named `name` (`Europe/Paris`, `UTC`).
pub fn get(name: &str) -> Result<TimeZone, jiff::Error> {
    #[cfg(target_os = "macos")]
    {
        use std::sync::LazyLock;
        static BUNDLED: LazyLock<jiff::tz::TimeZoneDatabase> = LazyLock::new(jiff::tz::TimeZoneDatabase::bundled);
        BUNDLED.get(name)
    }
    #[cfg(not(target_os = "macos"))]
    TimeZone::get(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones_are_found_by_name() {
        let utc = get("UTC").unwrap();
        assert_eq!(utc.to_offset(jiff::Timestamp::UNIX_EPOCH), jiff::tz::Offset::UTC);
        assert!(get("Europe/Paris").is_ok());
        assert!(get("Mars/Olympus").is_err());
    }
}
