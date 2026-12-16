//! Roborock vacuums' cameras for the hub (ADR 0094, ADR 0060's opt-in):
//! the account's keys from Roborock's sign-in (its emailed code), the
//! camera's own commands through Roborock's MQTT broker, and its picture
//! and sound over WebRTC on the home network only, never Roborock's relay.
//! Ported from go2rtc's `roborock` source (MIT) and python-roborock
//! (Apache-2.0); see NOTICE.
//!
//! **The hub never moves a vacuum**: only the camera's commands
//! ([`rpc::CAMERA_METHODS`]) are ever sent.
//!
//! - [`cloud`]: the region, the code sign-in, the home's devices, [`cloud::Login`].
//! - [`crypto`]: "1.0" messages, Hawk, the broker's login.
//! - [`mqtt`]: a small MQTT 3.1.1 client.
//! - [`rpc`]: the camera's commands.
//! - [`live`]: the preview and its WebRTC.
//! - [`driver`]: `RoborockFactory` and `RoborockCamera`.
//!
//! Not yet run against a real Roborock account or vacuum: checked against
//! `fake`.

pub mod cloud;
pub mod crypto;
pub mod driver;
#[cfg(feature = "fake")]
pub mod fake;
pub mod live;
pub mod mqtt;
pub mod rpc;

pub use cloud::{Login, MAKER};
pub use driver::{BRAND, Options, RoborockCamera, RoborockFactory};

use sha2::{Digest, Sha256};

/// The host the hub keeps for the cameras of the Roborock account
/// `email`: `roborock-` and 12 hex digits of the lowercased email's SHA-256.
pub fn account_host(email: &str) -> String {
    let digest = Sha256::digest(email.trim().to_lowercase().as_bytes());
    format!("roborock-{}", &hex::encode(digest)[..12])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_accounts_host_is_stable() {
        let a = account_host(" Owner@Example.com");
        assert_eq!(a, account_host("owner@example.com"));
        assert!(a.starts_with("roborock-") && a.len() == 21, "{a}");
    }
}
