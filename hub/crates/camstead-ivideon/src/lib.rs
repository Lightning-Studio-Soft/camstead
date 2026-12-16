//! Ivideon's cameras for the hub (ADR 0101), through Ivideon's cloud, as
//! Ivideon's own web app reaches them:
//!
//! - [`auth`]: Ivideon's sign-in with the account's email and password
//!   (OAuth 2.0's password grant, the web app's own client), the refresh
//!   token the hub keeps (with the owner id and the API's host), the access
//!   token in memory.
//! - [`api`]: the account's servers and their cameras, a camera's live
//!   preview (a JPEG) and its live stream's address.
//! - [`live`]: the live view, fMP4 over Ivideon's live-stream WebSocket
//!   (`camstead_cloudkeys::fmp4`), paced in real time.
//! - [`driver`]: `IvideonFactory` and `IvideonCamera`.
//! - `fake` (feature `fake`): a fake Ivideon.
//!
//! **No video is fetched until the owner turns it on for the camera**
//! (`CameraDriver::set_cloud_video`, ADR 0061).
//!
//! Facts (hosts, paths, fields, the flow) come from alexanderznamensky's
//! Ivideon integration (MIT: the sign-in and the camera list), go2rtc's
//! `pkg/ivideon` (MIT: the live stream as fMP4 over a WebSocket) and
//! SergGT's 2mozg-oss (Apache-2.0: the live preview); ivideon-php
//! (GPL-3.0) was read for facts only. No code is copied (see NOTICE). Not
//! yet run against Ivideon's real cloud: every reply here is checked
//! against the fake, and the owner's token on the live stream (rather than
//! go2rtc's `public`) is seen in no open-source client.

pub mod api;
pub mod auth;
pub mod driver;
pub mod live;

#[cfg(feature = "fake")]
pub mod fake;

pub use auth::{Endpoints, Login};
pub use driver::{BRAND, IvideonCamera, IvideonFactory};

use sha2::{Digest, Sha256};

/// The host the hub keeps for the cameras of the Ivideon account `email`
/// signs in to: `ivideon-` and 12 hex digits of the lowercased email's
/// SHA-256.
pub fn account_host(email: &str) -> String {
    let digest = Sha256::digest(email.trim().to_lowercase().as_bytes());
    format!("ivideon-{}", &hex::encode(digest)[..12])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_accounts_host_is_stable_and_hides_the_email() {
        let a = account_host("Owner@Example.com ");
        assert_eq!(a, account_host("owner@example.com"));
        assert_eq!(a, "ivideon-c8cd3c642730", "the contract's fixture");
        assert!(!a.contains("owner"));
    }
}
