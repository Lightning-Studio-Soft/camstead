//! Reolink driver for the Camstead hub.
//!
//! - [`baichuan`]: port 9000 (login, port switches, event pushes, siren).
//! - [`http`]: the HTTPS CGI API (device info, abilities, encoders, PTZ, snapshots).
//! - [`device`]: one device (a camera, an NVR, a Home Hub) and the session
//!   its channels share.
//! - [`camera`]: one channel of a device, as the hub needs it.
//! - [`setup`]: a new camera's Wi-Fi QR code (no Reolink app).

// Camera administration and advanced network (2026-10-17, ADR 0041).
pub mod admin;
pub mod baichuan;
pub mod camera;
// The camera's card and sounds (2026-10-17).
pub mod card;
pub mod detection;
pub mod device;
pub mod driver;
pub mod error;
pub mod ftp;
pub mod http;
pub mod mail;
pub mod network;
// PTZ presets, guard, patrol; siren and light settings (2026-10-17).
pub mod light;
pub mod ptz;
// The camera's own rules, listed and switched (ADR 0042).
pub mod rules;
pub mod sd;
pub mod sd_schedule;
pub mod settings;
pub mod setup;
pub mod siren;
pub mod sounds;
pub mod webhook;
// The camera's Wi-Fi: its network, signal, a switch (ADR 0045).
mod weeks;
pub mod wifi;

pub use camera::{CameraInfo, ReolinkCamera};
pub use device::{Devices, ReolinkDevice};
pub use driver::ReolinkFactory;

pub use error::{Error, Result};
