//! SimpliSafe cameras and video doorbells for the hub (ADR 0068).
//! SimpliSafe's cameras have no local video for anyone but SimpliSafe's
//! apps, so this goes through SimpliSafe's cloud, as its app does:
//!
//! - [`auth`]: SimpliSafe's sign-in (Auth0 with PKCE on SimpliSafe's own
//!   page, in a computer's browser; the owner pastes back the address it
//!   ends on), the refresh token the hub keeps (the only secret kept; it
//!   may turn over as it's used), the user id.
//! - [`api`]: the account's subscriptions, their systems' cameras and
//!   doorbells, what each can do.
//! - [`events`]: motion, people and doorbell presses from SimpliSafe's
//!   event socket.
//! - [`flv`], [`live`]: the older cameras' live view, FLV over HTTPS from
//!   SimpliSafe's media servers, and their picture.
//! - [`livekit`], [`kvs`]: the newer cameras' live view over WebRTC
//!   ([`rtc`], str0m), signalled through SimpliSafe's LiveKit servers
//!   ([`proto`]) or Amazon Kinesis Video Streams; [`stun`] and [`turn`]
//!   for the relay a server may be reached through.
//! - [`driver`]: `SimplisafeFactory` and `SimplisafeCamera`.
//! - `fake` (feature `fake`): a fake SimpliSafe cloud.
//!
//! **No video is fetched until the owner turns it on for the camera**
//! (`CameraDriver::set_cloud_video`). **Nothing here arms or disarms the
//! alarm**, reads its PIN or changes a system's state: SimpliSafe is a
//! security system, and the hub only watches its cameras.
//!
//! Facts (the sign-in's client, redirect and scopes, hosts, paths, fields,
//! the socket's messages and event codes, the live views) come from
//! simplisafe-python, homebridge-simplisafe3 and scrypted-simplisafe (all
//! MIT) and livekit/protocol (Apache-2.0); see NOTICE. Not yet run against
//! SimpliSafe's real cloud: every reply here is checked against the fake.

pub mod api;
pub mod auth;
pub mod driver;
pub mod events;
pub mod flv;
pub mod live;
pub mod livekit;
pub mod proto;

// The WebRTC viewer, shared with Wyze (ADR 0070) since it moved to
// camstead-cloudkeys: its old paths still name it.
pub use camstead_cloudkeys::webrtc::{kvs, rtc, stun, turn};

#[cfg(feature = "fake")]
pub mod fake;

pub use auth::{Endpoints, Login};
pub use driver::{BRAND, SimplisafeCamera, SimplisafeFactory};

use sha2::{Digest, Sha256};

/// The host the hub keeps for the cameras of the SimpliSafe account
/// `email` signs in to: `simplisafe-` and 12 hex digits of the lowercased
/// email's SHA-256.
pub fn account_host(email: &str) -> String {
    let digest = Sha256::digest(email.trim().to_lowercase().as_bytes());
    format!("simplisafe-{}", &hex::encode(digest)[..12])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_accounts_host_is_stable_and_hides_the_email() {
        let a = account_host("Owner@Example.com ");
        assert_eq!(a, account_host("owner@example.com"));
        assert!(a.starts_with("simplisafe-") && a.len() == 23, "{a}");
        assert!(!a.contains("owner"));
    }
}
