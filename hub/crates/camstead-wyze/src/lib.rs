//! Wyze cameras and video doorbells for the hub (ADR 0070), through Wyze's
//! cloud, as Wyze's own app and web view reach them:
//!
//! - [`auth`]: Wyze's sign-in with the account's email and password and
//!   the developer API key and its id the owner made on Wyze's console
//!   (developer-api-console.wyze.com), then Wyze's two-step code; the
//!   refresh token the hub keeps (with the user id and the phone id the
//!   hub signs in as), the access token in memory.
//! - [`api`]: the account's cameras and doorbells, what each can do, their
//!   thumbnails, the event list, and a camera's Kinesis signalling channel.
//! - [`events`]: motion, people and doorbell presses from Wyze's event
//!   list, one poll per account.
//! - [`live`]: the live view, as a viewer of the Amazon Kinesis Video
//!   Streams channel Wyze signs for the camera
//!   (`camstead_cloudkeys::webrtc`, shared with SimpliSafe).
//! - [`local`]: the camera at home over TUTK with DTLS (ADR 0082, from
//!   go2rtc's `pkg/wyze`, MIT): its keys from the device list, video,
//!   sound and talk on the home network; tried first, the cloud's live view
//!   only when it doesn't answer and the owner allowed that.
//! - [`driver`]: `WyzeFactory` and `WyzeCamera`.
//! - `fake` (feature `fake`): a fake Wyze cloud.
//!
//! **No video is fetched until the owner turns it on for the camera**
//! (`CameraDriver::set_cloud_video`), and a battery camera is never woken
//! while nobody watches: its picture is Wyze's last thumbnail.
//!
//! Facts (hosts, paths, fields, the codes, the signalling call) come from
//! Wyze's developer documents and the open-source clients read for them
//! (see NOTICE); no code is copied. Not yet run against Wyze's real cloud:
//! every reply here is checked against the fake.

pub mod api;
pub mod auth;
pub mod driver;
pub mod events;
pub mod live;
pub mod local;

#[cfg(feature = "fake")]
pub mod fake;

pub use auth::{Endpoints, Login};
pub use driver::{BRAND, WyzeCamera, WyzeFactory};

use sha2::{Digest, Sha256};

/// The host the hub keeps for the cameras of the Wyze account `email`
/// signs in to: `wyze-` and 12 hex digits of the lowercased email's
/// SHA-256.
pub fn account_host(email: &str) -> String {
    let digest = Sha256::digest(email.trim().to_lowercase().as_bytes());
    format!("wyze-{}", &hex::encode(digest)[..12])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_accounts_host_is_stable_and_hides_the_email() {
        let a = account_host("Owner@Example.com ");
        assert_eq!(a, account_host("owner@example.com"));
        assert!(a.starts_with("wyze-") && a.len() == 17, "{a}");
        assert!(!a.contains("owner"));
    }
}
