//! DoorBird video door stations for the hub (ADR 0080), through their own
//! LAN API: DoorBird's "LAN-2-LAN API" document (read for facts) and
//! doorbirdpy (MIT) for how it's called, go2rtc's DoorBird back-channel
//! (MIT) for talk. Nothing goes to DoorBird's cloud.
//!
//! - [`api`]: the API's calls with the DoorBird user, one a second.
//! - [`events`]: `monitor.cgi`'s presses and motion.
//! - [`live`]: RTSP's video and the API's sound as one feed.
//! - [`talk`]: the speaker, through `audio-transmit.cgi`.
//! - [`driver`]: `DoorbirdFactory` and `DoorbirdCamera`.
//!
//! The door's relays are never called. See NOTICE. Not yet run against a
//! real DoorBird: checked against `fake`.

pub mod api;
pub mod driver;
pub mod events;
#[cfg(feature = "fake")]
pub mod fake;
pub mod live;
pub mod talk;

pub use api::Timing;
pub use driver::{BRAND, DoorbirdCamera, DoorbirdFactory, Options, Ports};
