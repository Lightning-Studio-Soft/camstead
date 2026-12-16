//! Google Nest cameras and doorbells for the hub (ADR 0064), through
//! Google's official Smart Device Management (SDM) API. Nest cameras have
//! no local video Camstead can reach, so everything goes through Google's
//! cloud, with the owner's own Device Access project, OAuth client and
//! Pub/Sub subscription (as Home Assistant's Nest integration has it):
//!
//! - [`auth`]: Google's consent page (the Partner Connections Manager),
//!   the code back from it, the refresh token the hub keeps with the
//!   client's id and secret (the only secrets kept), the account shared
//!   by its cameras.
//! - [`api`]: the devices the owner shared, live stream commands, event
//!   pictures.
//! - [`events`]: motion, people and doorbell presses from the owner's
//!   Pub/Sub subscription.
//! - [`webrtc`]: the hub as WebRTC client of Google's media servers
//!   (str0m), for the newer cameras: H.264 and Opus in.
//! - [`rtsp`]: the older cameras' `rtsps://` streams, Google's
//!   certificate checked with web PKI (`camstead_rtsps::open_verified`),
//!   read with retina: H.264 and AAC in.
//! - [`live`]: one stream per camera, shared by every viewer and
//!   recording, stopped shortly after the last one leaves; handed to the
//!   hub as ADR 0060's frame feed ([`live::NestFeeds`]), which
//!   `camstead_cloudkeys::FeedFrames` gives the media engine as the
//!   camera's own frame source (ADR 0059).
//! - [`driver`]: `NestFactory` and `NestCamera`.
//! - `fake` (feature `fake`): a fake Google (OAuth, the consent page, the
//!   SDM API, Pub/Sub, WebRTC and RTSPS test patterns) for tests and QA.
//!
//! **No video is fetched until the owner turns it on for the camera**
//! (`CameraDriver::set_cloud_video`): the live stream refuses to start
//! while it's off, whoever asks. The SDM API has no talk-back.
//!
//! Facts (endpoints, commands, traits, event payloads) come from Google's
//! Device Access documentation, with python-google-nest-sdm (Apache-2.0)
//! for reference; see NOTICE. Not yet run against Google's real cloud:
//! every reply here is checked against the fake.

pub mod api;
pub mod auth;
pub mod driver;
pub mod events;
pub mod live;
pub mod rtsp;
pub mod webrtc;

#[cfg(feature = "fake")]
pub mod fake;

pub use auth::{Client, Endpoints, Login};
pub use driver::{BRAND, NestCamera, NestFactory};
pub use live::{LiveVideo, NestFeeds, Sample};

use sha2::{Digest, Sha256};

/// The host the hub keeps for the cameras of the Device Access project
/// `project`: `nest-` and 12 hex digits of the lowercased id's SHA-256.
/// The same every time, so one project's cameras are told from another's.
pub fn account_host(project: &str) -> String {
    let digest = Sha256::digest(project.trim().to_lowercase().as_bytes());
    format!("nest-{}", &hex::encode(digest)[..12])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_accounts_host_is_stable() {
        let a = account_host(" A1B2C3D4-0000-4000-8000-000000000001");
        assert_eq!(a, account_host("a1b2c3d4-0000-4000-8000-000000000001"));
        assert!(a.starts_with("nest-") && a.len() == 17, "{a}");
        assert_ne!(a, account_host("a1b2c3d4-0000-4000-8000-000000000002"));
    }
}
