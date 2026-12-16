//! Hikvision cameras and recorders for the hub, through ISAPI (ADR 0053):
//! Hikvision's own and the OEM lines that run its firmware (HiWatch,
//! HiLook, Annke's Hikvision-made models, LTS Platinum, Prama). Ezviz
//! models are cloud-first: one that answers ISAPI on the LAN works here,
//! the others are an RTSP preset.
//!
//! - [`auth`]: HTTP Digest (MD5, SHA-256) or Basic, as the device asks;
//!   its lock state read from a refusal.
//! - [`tls`]: the device's self-signed certificate, pinned.
//! - [`client`]: one device's ISAPI; a refused login is tried again only
//!   after half an hour (its `Guard`, shared by the factory).
//! - [`device`], [`streams`], [`events`], [`ptz`], [`talk`], [`light`],
//!   [`privacy`], [`triggers`]: what the hub reads and writes, each from
//!   the device's XML (parsed by local names, changed by splicing in
//!   [`xml`]).
//! - [`driver`]: `HikvisionFactory` and `HikvisionCamera`.
//!
//! Ported from MIT projects (see NOTICE): the alert stream's handling from
//! pyHik, the two-way audio sequence from go2rtc. Facts (paths, field
//! names) also come from Hikvision's ISAPI documentation, Scrypted's and
//! hikvision_next's code and Home Assistant's docs; none of their code is
//! copied. Not yet run against real Hikvision hardware: every reply here is
//! checked against the fake device in `tests/fake`.

pub mod auth;
pub mod client;
pub mod device;
pub mod driver;
pub mod events;
pub mod light;
pub mod privacy;
pub mod ptz;
pub mod streams;
pub mod talk;
pub mod tls;
pub mod triggers;
pub mod xml;

pub use driver::{BRAND, HikvisionCamera, HikvisionFactory};
