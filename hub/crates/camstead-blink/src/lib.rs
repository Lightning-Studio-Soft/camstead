//! Blink cameras, Minis and doorbells for the hub (ADR 0066). Blink's
//! cameras have no local video for anyone but Blink's apps, so this goes
//! through Blink's cloud, as Blink's app does:
//!
//! - [`auth`]: Blink's sign-in (OAuth 2.0 with PKCE and the PIN Blink
//!   sends), the refresh token the hub keeps (the only secret kept; it
//!   turns over as it's used), the account's region (`tier`).
//! - [`api`]: the homescreen (networks, Sync Modules, cameras, Minis,
//!   doorbells), thumbnails, clips, the live-view command.
//! - [`events`]: motion and doorbell clips from the account's media,
//!   polled (Blink pushes nothing to third parties).
//! - [`immis`]: Blink's live-view protocol: TLS, a login header, framed
//!   MPEG-TS with H.264 and AAC, keepalives, the command kept alive and
//!   marked done.
//! - [`driver`]: `BlinkFactory` and `BlinkCamera`.
//! - `fake` (feature `fake`): a fake Blink cloud and live-view server.
//!
//! **No video is fetched until the owner turns it on for the camera**
//! (`CameraDriver::set_cloud_video`): no live-view command is sent while
//! it's off, whoever asks.
//!
//! Facts (the OAuth steps, hosts, paths, fields, the live-view header and
//! framing) come from blinkpy (MIT); Home Assistant's `blink` (Apache-2.0)
//! was read for the same. No AGPL code (blink-liveview-middleware) was
//! read or copied. See NOTICE. Not yet run against Blink's real cloud:
//! every reply here is checked against the fake.

pub mod api;
pub mod auth;
pub mod driver;
pub mod events;
pub mod immis;

#[cfg(feature = "fake")]
pub mod fake;

pub use auth::{Endpoints, Login};
pub use driver::{BRAND, BlinkCamera, BlinkFactory};

use sha2::{Digest, Sha256};

/// The host the hub keeps for the cameras of the Blink account `email`
/// signs in to: `blink-` and 12 hex digits of the lowercased email's
/// SHA-256.
pub fn account_host(email: &str) -> String {
    let digest = Sha256::digest(email.trim().to_lowercase().as_bytes());
    format!("blink-{}", &hex::encode(digest)[..12])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_accounts_host_is_stable_and_hides_the_email() {
        let a = account_host("Owner@Example.com ");
        assert_eq!(a, account_host("owner@example.com"));
        assert!(a.starts_with("blink-") && a.len() == 18, "{a}");
        assert!(!a.contains("owner"));
    }
}
