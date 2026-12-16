//! Xiongmai's DVRIP ("Sofia", NETSurveillance; TCP 34567), ADR 0057: the
//! white-label cameras and DVR/NVR kits behind the XMEye, iCSee and
//! NETSurveillance apps (Besder, Jooan, Hiseeu kits, Sricam, Floureon,
//! Anran, some Zosi and a hundred more). ONVIF on 8899 gives most of them
//! live view; DVRIP adds who the device is, PTZ and presets, alarms, the
//! codec setting and a kit's channels.
//!
//! - [`frame`]: the 20-byte header, message ids, return codes, JSON bodies.
//! - [`sofia`]: the password hash the login sends.
//! - [`client`]: addresses, timings, errors and the lockout guard: a
//!   refused login is sent once, then held for half an hour.
//! - [`session`]: one logged-in connection: requests, keepalives, alarms.
//! - [`device`]: what a device's channels share; who it is.
//! - [`encode`], [`ptz`], [`events`], [`snapshot`]: streams and the codec
//!   switch, moves and presets, alarms to detections, `OPSNAP`.
//! - [`driver`]: `DvripFactory` and `DvripCamera`.
//!
//! The framing, message ids, Sofia hash and payload shapes are ported from
//! python-dvr (OpenIPC, MIT; see `NOTICE`), cross-read with go2rtc's
//! `pkg/dvrip` (MIT). No GPL code (the DVRIP Wireshark dissector,
//! nyxnyx/xmeye) was read for this.

pub mod client;
pub mod device;
pub mod driver;
pub mod encode;
pub mod events;
pub mod frame;
pub mod ptz;
pub mod session;
pub mod snapshot;
pub mod sofia;

pub use client::Timing;
pub use driver::{BRAND, DISCOVERY_PORT, DvripCamera, DvripFactory};
