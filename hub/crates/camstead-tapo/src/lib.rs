//! TP-Link Tapo (ADR 0059): wired cameras and doorbells, battery cameras,
//! and the cameras behind the H200 and H500 hubs, through Tapo's own local
//! protocols with the owner's TP-Link (cloud) password, which the camera
//! checks on the home network: nothing goes to TP-Link's cloud.
//!
//! - [`client`]: ports, timings, errors and the lockout guard: a refused
//!   password is tried once, then held for half an hour.
//! - [`crypto`]: the password's hashes, the ciphers.
//! - [`api`]: the local API on HTTPS 443 (plain, secure and [`tpap`] logins;
//!   a hub's cameras through `controlChild`), [`tls`]: its certificate,
//!   pinned; [`spake2p`]: TPAP's exchange.
//! - [`stream`]: the encrypted stream on TCP 8800, MPEG-TS inside
//!   ([`ts`]), as a [`camstead_core::frames::FrameSource`] for the media
//!   engine; a picture now, and talk over it.
//! - [`device`]: one device and its cameras; [`ptz`]: steps and presets;
//!   [`events`]: doorbell presses and the checks of cameras with no feed.
//! - [`driver`]: `TapoFactory` and `TapoCamera`.
//!
//! Ported from go2rtc's `pkg/tapo` and `pkg/mpegts` (MIT) and pytapo (MIT,
//! with its TPAP from freeKC's tapo-v4-protocol, MIT), with Tapo Control
//! (Apache-2.0) read for the doorbell's broadcast; see `NOTICE`. No GPL
//! code (python-kasa) was read for this.

pub mod api;
pub mod client;
pub mod crypto;
pub mod device;
pub mod driver;
pub mod events;
pub mod ptz;
pub mod spake2p;
pub mod stream;
pub mod tls;
pub mod tpap;
/// MPEG-TS, shared with Blink's live view and HLS (`camstead-mpegts`).
pub use camstead_mpegts as ts;

pub use client::{Ports, Timing};
pub use driver::{BRAND, TapoCamera, TapoFactory, TapoStreams};
