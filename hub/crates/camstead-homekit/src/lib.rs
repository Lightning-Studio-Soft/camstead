//! HomeKit cameras for the hub (ADR 0062): cameras and doorbells that
//! speak Apple's HomeKit Accessory Protocol (HAP) on the home network (Eve
//! Cam, Logitech Circle View, Netatmo, ecobee, Aqara G2H/G3/G4, Arlo
//! through its base station), paired by the hub itself. Everything stays
//! on the LAN: no Apple or maker server is involved.
//!
//! - [`mdns`]: finding accessories (`_hap._tcp`).
//! - [`setup`]: the setup code, typed or from the label's QR payload.
//! - [`srp`], [`crypto`], [`pairing`]: pair-setup with the code (SRP-6a,
//!   Ed25519 long-term keys, ChaCha20-Poly1305), pair-verify on every
//!   connection (X25519), remove-pairing; [`guard`] holds a refused code.
//! - [`secure`], [`http`], [`session`]: the encrypted HAP session, HTTP
//!   over it, and the accessory's events.
//! - [`accessories`]: the accessory database.
//! - [`stream_config`], [`srtp`], [`rtp`], [`stream`]: a camera's streams,
//!   negotiated through its Camera RTP Stream Management service and
//!   received as SRTP, into ADR 0060's frame feed (the media engine's frame
//!   source, ADR 0059).
//! - [`talk`]: the hub's sound into a stream session, for the speaker.
//! - [`driver`]: `HomekitFactory` and `HomekitCamera`.
//! - `fake` (feature `fake`): a fake HAP camera for the tests and QA.
//!
//! Facts from Apple's HAP specification (non-commercial version), go2rtc's
//! `pkg/hap` and `pkg/homekit` (MIT), HAP-python and HAP-NodeJS (Apache
//! 2.0) and HomeKitADK (Apache 2.0); see NOTICE. Not yet run against a real
//! HomeKit camera: every exchange here is checked against the fake and
//! HAP-python.

pub mod accessories;
pub mod crypto;
pub mod driver;
pub mod guard;
pub mod http;
pub mod mdns;
pub mod pairing;
pub mod rtp;
pub mod secure;
pub mod session;
pub mod setup;
pub mod srp;
pub mod srtp;
pub mod stream;
pub mod stream_config;
pub mod talk;
pub mod tlv8;

#[cfg(feature = "fake")]
pub mod fake;

pub use driver::{BRAND, HomekitCamera, HomekitFactory, Options};
pub use pairing::Pairing;
