//! Frigate's cameras for the hub (ADR 0077): every camera the owner's
//! Frigate NVR watches, through its own HTTP API, its go2rtc restream and
//! its WebSocket, on the home network.
//!
//! - [`api`]: the server (`/api/version`, the login and its JWT, the
//!   config, pictures); a refused password sent once, then held.
//! - [`feed`]: Frigate's WebSocket, shared by its cameras.
//! - [`driver`]: `FrigateFactory` and `FrigateCamera`.
//!
//! Facts (ports, the login, the config's shape, the restream, the
//! WebSocket's messages) come from Frigate's code and documentation (MIT);
//! see NOTICE. Not yet run against a real Frigate: checked against `fake`.

pub mod api;
pub mod driver;
#[cfg(feature = "fake")]
pub mod fake;
pub mod feed;

pub use api::Timing;
pub use driver::{BRAND, FrigateCamera, FrigateFactory, Options};
