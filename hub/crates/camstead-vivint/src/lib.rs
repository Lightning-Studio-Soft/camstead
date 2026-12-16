//! Vivint's cameras and doorbells for the hub (ADR 0072): ADR 0060's
//! exception, keys from the maker's cloud with video on the LAN. Vivint's
//! cloud hands out each camera's RTSP address and login on the home network
//! (the panel's RTSP proxy, or the camera's own stream); the hub signs in to
//! the Vivint account for them, and the video and sound come from the LAN
//! only, never from Vivint's relay.
//!
//! - [`auth`]: Vivint's sign-in (OAuth 2.0 with PKCE at id.vivint.com, the
//!   account's password and its code: a text or email code, or an
//!   authenticator's), the refresh token kept, sealed; the access token in
//!   memory, one refresh at a time for every camera of the account.
//! - [`api`]: the account's systems and their panels, the cameras as the
//!   account's channels, the panel's RTSP login, the newest thumbnail.
//! - [`rtsp`]: a camera's LAN stream: which address and login (the
//!   camera's own, else the panel's proxy), only private addresses, read
//!   with retina; Opus sound as G.711 (`camstead_cloudkeys::sound`).
//! - [`events`]: motion, a doorbell's press and privacy from Vivint's
//!   PubNub channel (its public REST protocol, no SDK), one subscription
//!   per account.
//! - [`driver`]: `VivintFactory` and `VivintCamera`.
//! - `fake` (feature `fake`): a fake Vivint cloud and RTSP servers for
//!   tests and QA.
//!
//! **Nothing leaves the hub without the owner's opt-in** ("Uses Vivint's
//! servers to connect", `camstead_cloudkeys::policy`), and **nothing here
//! touches the alarm**: no arming, disarming or sounding call exists in this
//! crate or its fake. Ported from vivintpy (MIT, see NOTICE); PubNub's
//! subscribe protocol from its public REST documentation. Nothing has run
//! against Vivint's real cloud.

pub mod api;
pub mod auth;
pub mod driver;
pub mod events;
pub mod rtsp;

#[cfg(feature = "fake")]
pub mod fake;

pub use auth::{Endpoints, Login, MAKER};
pub use driver::{BRAND, Options, VivintCamera, VivintFactory};

use sha2::{Digest, Sha256};

/// The host the hub keeps for the cameras of the Vivint account `email`:
/// `vivint-` and 12 hex digits of the lowercased email's SHA-256.
pub fn account_host(email: &str) -> String {
    let digest = Sha256::digest(email.trim().to_lowercase().as_bytes());
    format!("vivint-{}", &hex::encode(digest)[..12])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_accounts_host_is_stable() {
        let a = account_host(" Owner@Example.com");
        assert_eq!(a, account_host("owner@example.com"));
        assert!(a.starts_with("vivint-") && a.len() == 19, "{a}");
        assert_ne!(a, account_host("other@example.com"));
    }
}
