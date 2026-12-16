//! Reolink's proprietary "Baichuan" protocol on TCP port 9000 — the same
//! channel the Reolink app uses. The hub uses it to log in on a fresh camera,
//! switch on HTTPS/RTSP/ONVIF, receive event pushes, switch privacy mode and
//! sound the siren (which wedges the camera's HTTP API on some firmware).

pub mod client;
pub mod codec;
pub mod crypto;
pub mod events;
pub mod xml;

pub use client::{BaichuanClient, Credentials, DEFAULT_PORT, LoginInfo, PortState, Ports, Push};
pub use events::{AlarmState, PrivacyState};
