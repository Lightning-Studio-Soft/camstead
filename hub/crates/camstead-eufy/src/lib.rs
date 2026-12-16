//! eufy's P2P cameras (ADR 0060): they stream on the home network over
//! eufy's P2P, but with keys eufy's account API hands out. An opt-in
//! exception to rules 1 and 2: off by default per camera, the account's
//! login only to eufy's own login and key endpoints, video and sound only
//! from the station's LAN address (never eufy's lookup or relay servers).
//!
//! - [`crypto`]: the account API's `algo_ecdh`, P2P levels 1 and 2, the
//!   ECIES envelopes, the RSA-wrapped media key.
//! - [`cloud`]: the login (with its code check), the account's devices, a
//!   station cipher's key.
//! - [`devices`]: the station at the owner's address and its cameras.
//! - [`p2p`], [`session`]: the P2P framing and one LAN session (lookup,
//!   handshake, acks, order, reassembly, the live start).
//! - [`media`], [`live`]: video frames to access units, sound to AAC-LC
//!   or G.711.
//! - [`driver`]: `EufyFactory` and `EufyCamera`.
//! - `fake` (the `fake` feature): a fake eufy cloud and station for tests
//!   and QA.
//!
//! Ported from eufy-sdk (<https://github.com/mega-yfue/eufy-sdk>, Apache
//! License 2.0, Copyright 2026 mega-yfue) and rewritten in Rust (see
//! `NOTICE`).

pub mod cloud;
pub mod crypto;
pub mod devices;
pub mod driver;
#[cfg(feature = "fake")]
pub mod fake;
pub mod live;
pub mod media;
pub mod p2p;
pub mod session;

pub use cloud::Endpoints;
pub use driver::{BRAND, EufyCamera, EufyFactory, MAKER};
