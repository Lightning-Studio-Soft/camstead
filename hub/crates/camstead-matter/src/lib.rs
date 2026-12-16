//! Matter cameras for the hub (ADR 0063): the hub joins a Matter 1.5 camera
//! (device type Camera, 0x0142, or Video Doorbell, 0x0143) as one more
//! admin, so the owner keeps Apple Home, Google Home or SmartThings, and
//! takes its video over the WebRTC Transport Provider cluster, on the home
//! network, into the media engine.
//!
//! - [`code`]: the setup code the other app shows when it shares the
//!   camera (11 digits or the `MT:` QR text).
//! - [`fabric`]: the hub's own fabric (its root key, NOC, IPK), kept by each
//!   camera as its password.
//! - [`node`]: rs-matter on its own thread, the hub's Matter node: the
//!   controller, and the Camera Controller endpoint where cameras send
//!   their WebRTC answers.
//! - [`ops`]: commissioning (PASE, the NOC chain, CASE), the camera's
//!   description, `ProvideOffer` and its kin, snapshots, events,
//!   `RemoveFabric`.
//! - [`discover`]: mDNS for commissionable and operational nodes.
//! - [`peer`]: the hub's WebRTC peer (str0m), H.264 and Opus in.
//! - [`live`]: one session per camera, shared, as the engine's frame source.
//! - [`events`]: zones, the doorbell's button and occupancy as detections.
//! - [`driver`]: `MatterFactory` and `MatterCamera`.
//! - `fake` (feature `fake`): a virtual Matter camera.
//!
//! Built on rs-matter 0.4.1 (Apache-2.0); facts from connectedhomeip
//! (Apache-2.0). Checked against rs-matter's own camera example and the
//! fake; no real Matter camera has been tried yet.

pub mod code;
pub mod discover;
pub mod driver;
pub mod events;
pub mod fabric;
pub mod live;
pub mod node;
pub mod ops;
pub mod peer;

#[cfg(feature = "fake")]
pub mod fake;

pub use driver::{BRAND, MatterCamera, MatterFactory, Options};
