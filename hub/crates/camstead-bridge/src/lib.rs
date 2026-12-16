//! What the hub's bridges share (ADR 0074). A bridge is a server of the
//! owner's on the home network that already holds cameras (a Home
//! Assistant, a Synology's Surveillance Station, Frigate, Blue Iris): the
//! hub adds its cameras as channels, one at a time, the way it adds an
//! NVR's.
//!
//! - [`endpoint`]: the address the owner typed, and which of HTTPS and
//!   HTTP to use (plain HTTP only on the home network).
//! - [`tls`]: a server's certificate: one the web's roots vouch for
//!   (Nabu Casa, Let's Encrypt), else its own self-signed one, pinned the
//!   first time (the same as the UniFi and Hikvision drivers).
//! - [`guard`]: a refused login is sent once, then held half an hour.
//! - [`shared`]: one server per address and login, shared by its cameras.
//! - [`tracker`]: a server's events as the detections active now.
//! - [`redact`]: secrets out of anything logged.

pub mod endpoint;
pub mod guard;
pub mod redact;
pub mod rtsp;
pub mod shared;
#[cfg(feature = "testing")]
pub mod testing;
pub mod tls;
pub mod tracker;

pub use endpoint::{Endpoint, Scheme};
pub use guard::{Guard, Held, login_key};
pub use shared::Shared;
pub use tls::{Pin, Trust};
pub use tracker::Tracker;

use std::time::Duration;

/// A `reqwest` client for one server: its [`Trust`] for HTTPS, a connect
/// timeout, `timeout` for a whole request, and no redirects (a server's
/// login page never gets the token or password on).
pub fn http_client(trust: &Trust, timeout: Duration) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .tls_backend_preconfigured(trust.client_config()?)
        .connect_timeout(Duration::from_secs(5))
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| format!("http client: {e}"))
}

/// A `reqwest` failure without anything it carried (no URL, no query).
pub fn transport_error(e: &reqwest::Error) -> String {
    if e.is_connect() {
        "nothing answers there".into()
    } else if e.is_timeout() {
        "it didn't answer in time".into()
    } else if e.is_decode() {
        "its answer didn't read".into()
    } else {
        "the connection failed".into()
    }
}
