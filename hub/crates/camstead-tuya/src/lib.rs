//! Tuya and Smart Life cameras and video doorbells for the hub (ADR 0067),
//! through Tuya's official IoT Development Platform. Most of them have no
//! local video Camstead can reach (some do with ONVIF: the catalog's local
//! `tuya` preset), so this goes through Tuya's cloud, with the owner's own
//! cloud project and their app account linked to it:
//!
//! - [`sign`]: Tuya's HMAC-SHA256 request signature, checked against the
//!   example in Tuya's documentation.
//! - [`auth`]: the project's Access ID and Secret (kept, sealed: every
//!   request is signed with the secret), its data center, the token and
//!   its renewal, the account shared by the project's cameras.
//! - [`api`]: the linked accounts' devices, cameras among them, the stream
//!   allocation.
//! - [`mq`] and [`events`]: Tuya's message service (Pulsar over
//!   WebSocket, AES-GCM): motion, a person, a doorbell's press, a camera
//!   offline.
//! - [`rtsps`] and [`live`]: a view's RTSPS link read with retina, one per
//!   camera for every viewer and recording, closed shortly after the last
//!   one leaves; handed to the media engine as the camera's own frame
//!   source (ADR 0059) through `camstead_cloudkeys::FeedFrames`.
//! - [`driver`]: `TuyaFactory` and `TuyaCamera`.
//! - `fake` (feature `fake`): a fake Tuya cloud (the signed API, the
//!   message service, an RTSPS media server) for tests and QA.
//!
//! **No video is fetched until the owner turns it on for the camera**
//! (`CameraDriver::set_cloud_video`, ADR 0061): the allocation isn't asked
//! for while it's off, whoever asks. Nothing here has run against Tuya's
//! real cloud: every reply is checked against the fake, shaped from Tuya's
//! documentation and its MIT-licensed SDKs (see NOTICE).

pub mod api;
pub mod auth;
pub mod driver;
pub mod events;
pub mod live;
pub mod mq;
pub mod rtsps;
pub mod sign;

#[cfg(feature = "fake")]
pub mod fake;

pub use auth::{Cloud, DataCenter, Endpoints, Login};
pub use driver::{BRAND, TuyaCamera, TuyaFactory};

use sha2::{Digest, Sha256};

/// The host the hub keeps for the cameras of the cloud project with the
/// Access ID `access_id`: `tuya-` and 12 hex digits of the lowercased id's
/// SHA-256. The same every time, so one project's cameras are told from
/// another's.
pub fn account_host(access_id: &str) -> String {
    let digest = Sha256::digest(access_id.trim().to_lowercase().as_bytes());
    format!("tuya-{}", &hex::encode(digest)[..12])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_projects_host_is_stable() {
        let a = account_host(" FakeAccessId00000001");
        assert_eq!(a, account_host("fakeaccessid00000001"));
        assert_eq!(a, "tuya-1047dc7f22c2", "contracts/fixtures/hub/camera_tuya.json");
        assert_ne!(a, account_host("fakeaccessid00000002"));
    }
}
