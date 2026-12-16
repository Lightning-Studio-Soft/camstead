//! Verkada's cameras for the hub (ADR 0073), through Verkada's official,
//! documented API (apidocs.verkada.com) with an API key the organization's
//! admin makes in Verkada Command. Verkada's cameras keep their video in
//! Verkada's cloud; live video comes as HLS from Verkada's Streaming API, so
//! it's ADR 0061's opt-in, asked per camera at its first live view.
//!
//! - [`auth`]: the regions, the API key (kept, sealed; never logged) and the
//!   tokens it gives: the API's (30 minutes) and the streaming one, one
//!   refresh at a time for the organization's cameras; Verkada's rate limit
//!   honoured.
//! - [`api`]: the organization's cameras a page at a time, the latest
//!   thumbnail, events.
//! - [`events`]: motion, people and vehicles from Verkada's events, polled
//!   (its webhooks need an address on the internet), one poll per
//!   organization.
//! - [`live`]: the camera's live HLS (fMP4, H.264 asked) through
//!   `camstead_cloudkeys::hls`, as the shared session's maker stream.
//! - [`driver`]: `VerkadaFactory` and `VerkadaCamera`.
//! - `fake` (feature `fake`): a fake Verkada API for tests and QA.
//!
//! **No video is fetched until the owner turns it on for the camera.**
//! Written from Verkada's API documentation (facts only); nothing here has
//! run against Verkada's real API.

pub mod api;
pub mod auth;
pub mod driver;
pub mod events;
pub mod live;

#[cfg(feature = "fake")]
pub mod fake;

pub use auth::{Cloud, MAKER, Region};
pub use driver::{BRAND, Options, VerkadaCamera, VerkadaFactory};

use sha2::{Digest, Sha256};

/// The host the hub keeps for the cameras of the organization `org`:
/// `verkada-` and 12 hex digits of the lowercased id's SHA-256.
pub fn account_host(org: &str) -> String {
    let digest = Sha256::digest(org.trim().to_lowercase().as_bytes());
    format!("verkada-{}", &hex::encode(digest)[..12])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_organizations_host_is_stable() {
        let a = account_host(" 1F2E3D4C-0000-4000-8000-00000000FA4E");
        assert_eq!(a, account_host("1f2e3d4c-0000-4000-8000-00000000fa4e"));
        assert!(a.starts_with("verkada-") && a.len() == 20, "{a}");
    }
}
