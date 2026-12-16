//! Home Assistant's cameras for the hub (ADR 0075): every camera the
//! owner's Home Assistant has, whatever its brand, through Home Assistant's
//! official APIs with a long-lived access token. Home Assistant is the
//! owner's own server, so nothing here is a maker-cloud exception (rule
//! 2): a camera Home Assistant itself reaches through its maker's cloud
//! reaches Camstead the same way.
//!
//! - [`client`]: one server, its REST API (`Authorization: Bearer`) and
//!   the WebSocket its cameras share; the token sent once, then held.
//! - [`ws`]: the WebSocket API: the handshake, commands by id, and
//!   subscriptions.
//! - [`entities`]: its cameras, and each one's sensors (binary sensors and
//!   event entities of its device).
//! - [`events`]: a camera's detections from `subscribe_entities`.
//! - [`webrtc`]: live video over `camera/webrtc/offer` (str0m).
//! - [`live`]: one stream per camera, shared, as the media engine's frame
//!   source.
//! - [`driver`]: `HaFactory` and `HaCamera`.
//!
//! Facts (the WebSocket's messages, the WebRTC signalling, the entity
//! formats, bans) come from Home Assistant's own code and developer docs
//! (Apache-2.0); the handshake and the complete offer follow go2rtc's
//! `pkg/hass` (MIT; its `camera/web_rtc_offer` is gone from Home Assistant
//! since 2024.11). See NOTICE. Not yet run against the owner's Home
//! Assistant: checked against `fake` and a Home Assistant of nixpkgs in a
//! private network namespace.

pub mod client;
pub mod driver;
pub mod entities;
pub mod events;
#[cfg(feature = "fake")]
pub mod fake;
pub mod live;
pub mod webrtc;
pub mod ws;

pub use client::Timing;
pub use driver::{BRAND, HaCamera, HaFactory, Options};
