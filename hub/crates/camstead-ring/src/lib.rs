//! Ring cameras and doorbells for the hub (ADR 0061). Ring has no local
//! video at all (no RTSP, ONVIF, local API, HomeKit or Matter), so
//! everything goes through Ring's cloud, as Ring's own app does:
//!
//! - [`auth`]: Ring's sign-in (OAuth with the two-step code), the refresh
//!   token the hub keeps (the only secret kept; it turns over as it's
//!   used), the account shared by its cameras.
//! - [`api`]: the account's devices, snapshots, the event history, siren
//!   and floodlight.
//! - [`events`]: dings and motion from the event history, as detections.
//! - [`signal`]: Ring's live-view signalling WebSocket.
//! - [`peer`]: the hub as the WebRTC client of Ring's media server (str0m):
//!   H.264 and G.711 or Opus in.
//! - [`live`]: one live session per camera, shared by every viewer and
//!   recording, ended shortly after the last one leaves; handed to the hub
//!   as ADR 0060's frame feed ([`live::RingFeeds`], a
//!   `camstead_cloudkeys::FeedOpener`), which `camstead_cloudkeys::FeedFrames`
//!   gives the media engine as the camera's own frame source (ADR 0059).
//! - [`talk`]: two-way talk, the phone's voice into the same session (Opus
//!   or G.711, as Ring's answer has it) and Ring's speaker switched on and
//!   off with `camera_options`.
//! - [`driver`]: `RingFactory` and `RingCamera`.
//! - `fake` (feature `fake`): a fake Ring cloud for tests and QA.
//!
//! **No video is fetched until the owner turns it on for the camera**
//! (`CameraDriver::set_cloud_video`): the live session refuses to start
//! while it's off, whoever asks, and so does talk.
//!
//! Facts (endpoints, headers, the token's wrapping, the signalling
//! messages, device kinds) come from ring-client-api (dgreif/ring, MIT)
//! and go2rtc's `ring` source (MIT); see NOTICE. Not yet run against
//! Ring's real cloud: every reply here is checked against the fake.

pub mod api;
pub mod auth;
pub mod driver;
pub mod events;
pub mod live;
pub mod peer;
pub mod signal;
pub mod talk;

#[cfg(feature = "fake")]
pub mod fake;

pub use auth::{Endpoints, Login};
pub use driver::{BRAND, RingCamera, RingFactory};
pub use live::{LiveVideo, RingFeeds, Sample, Subscription};
pub use talk::RingTalk;

use sha2::{Digest, Sha256};

/// The host the hub keeps for the cameras of the Ring account `email`
/// signs in to: `ring-` and 12 hex digits of the lowercased email's
/// SHA-256. The same every time, so one account's cameras are told from
/// another's, and no email in logs or the camera list.
pub fn account_host(email: &str) -> String {
    let digest = Sha256::digest(email.trim().to_lowercase().as_bytes());
    format!("ring-{}", &hex::encode(digest)[..12])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_accounts_host_is_stable_and_hides_the_email() {
        let a = account_host("Owner@Example.com ");
        assert_eq!(a, account_host("owner@example.com"));
        assert!(a.starts_with("ring-") && a.len() == 17, "{a}");
        assert!(!a.contains("owner"));
        assert_ne!(a, account_host("someone@example.com"));
    }
}
