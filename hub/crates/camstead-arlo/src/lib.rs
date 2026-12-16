//! Arlo cameras and doorbells for the hub (ADR 0065). Arlo's cameras have
//! no local video for anyone but Arlo's own apps (except through a base
//! station's HomeKit, which `camstead-homekit` already pairs, ADR 0062), so
//! this goes through Arlo's cloud, as Arlo's app does:
//!
//! - [`auth`]: Arlo's sign-in (the password, then the code Arlo sends, then
//!   the trusted browser that skips the code next time) and the account its
//!   cameras share. Arlo's tokens last two hours and Arlo gives no refresh
//!   token, so the hub keeps the account's password (sealed, as a camera's
//!   password is) to sign in again by itself; ADR 0065 says why.
//! - [`api`]: the account's devices (base stations, cameras, doorbells),
//!   the commands sent to them, the stream's start and stop, the last
//!   picture.
//! - [`mqtt`]: the MQTT 3.1.1 that Arlo's event broker speaks, over a
//!   WebSocket or TLS.
//! - [`events`]: motion, doorbell presses and what Arlo's vision saw, from
//!   the broker; base stations told to publish (their subscription renewed
//!   every minute; battery cameras never pinged).
//! - [`rtsps`]: the live stream from Arlo's media server, RTSP over TLS
//!   checked against the web's roots and Arlo's domains.
//! - [`live`]: one Arlo stream per camera, shared by every viewer and
//!   recording, stopped shortly after the last one leaves
//!   (`camstead_cloudkeys::session`).
//! - [`driver`]: `ArloFactory` and `ArloCamera`.
//! - `fake` (feature `fake`): a fake Arlo cloud for tests and QA.
//!
//! **No video is fetched until the owner turns it on for the camera**
//! (`CameraDriver::set_cloud_video`): no stream is started while it's off,
//! whoever asks.
//!
//! Facts (hosts, headers, the sign-in's steps, the device list, the
//! broker's topics, the stream commands) come from ha-eisenberg (MIT),
//! go-arlo (MIT) and arlo-rs (MIT); pyaarlo (LGPL-3.0) was read only as a
//! reference, never copied. See NOTICE. Not yet run against Arlo's real
//! cloud: every reply here is checked against the fake.

pub mod api;
pub mod auth;
pub mod driver;
pub mod events;
pub mod live;
pub mod mqtt;
pub mod rtsps;

#[cfg(feature = "fake")]
pub mod fake;

pub use auth::{Endpoints, Login};
pub use driver::{ArloCamera, ArloFactory, BRAND};

use sha2::{Digest, Sha256};

/// The host the hub keeps for the cameras of the Arlo account `email`
/// signs in to: `arlo-` and 12 hex digits of the lowercased email's
/// SHA-256. The same every time, so one account's cameras are told from
/// another's, and no email in logs or the camera list.
pub fn account_host(email: &str) -> String {
    let digest = Sha256::digest(email.trim().to_lowercase().as_bytes());
    format!("arlo-{}", &hex::encode(digest)[..12])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_accounts_host_is_stable_and_hides_the_email() {
        let a = account_host("Owner@Example.com ");
        assert_eq!(a, account_host("owner@example.com"));
        assert!(a.starts_with("arlo-") && a.len() == 17, "{a}");
        assert!(!a.contains("owner"));
        assert_ne!(a, account_host("someone@example.com"));
    }
}
