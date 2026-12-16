//! Dahua cameras, recorders and doorbells through Dahua's HTTP API (the CGI
//! under `/cgi-bin/`, "API of HTTP Protocol Specification" V3.26, public
//! through Amcrest), ADR 0054. The same firmware runs Amcrest, Dahua-made
//! Lorex (2018–2025), EmpireTech / Loryta, IC Realtime's Dahua-made lines and
//! the Imou models that kept their CGI.
//!
//! - [`client`]: HTTP Digest (MD5, SHA-256; Basic only when asked), one
//!   request at a time per device, and the lockout guard: a refused login is
//!   tried once, then held for half an hour (Dahua locks the address out).
//! - [`device`]: who the device is, its channels, one event stream shared by
//!   a recorder's cameras.
//! - [`encode`]: streams, codecs and the codec switch.
//! - [`events`]: the multipart event stream and what each code means.
//! - [`ptz`], [`snapshot`], [`talk`]: moves and presets, JPEG repairs, the
//!   speaker (G.711 A-law over `audio.cgi`).
//! - [`driver`]: `DahuaFactory` and `DahuaCamera`.
//!
//! Ported in part from rroller/dahua (MIT, see `NOTICE`); never from
//! python-amcrest (GPL-2.0).

pub mod client;
pub mod device;
pub mod digest;
pub mod driver;
pub mod encode;
pub mod events;
pub mod kv;
pub mod ptz;
pub mod snapshot;
pub mod talk;

pub use client::Timing;
pub use driver::{BRAND, DISCOVERY_PORT, DahuaCamera, DahuaFactory};
