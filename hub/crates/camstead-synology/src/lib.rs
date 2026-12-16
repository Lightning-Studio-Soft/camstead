//! A Synology NAS's Surveillance Station cameras for the hub (ADR 0076):
//! every camera it records, whatever its brand, through Synology's official
//! Surveillance Station Web API with a DSM account, on the home network.
//!
//! - [`api`]: the Web API (`SYNO.API.Info`, the login, `_sid` calls, the
//!   cameras, live view paths, snapshots, recordings); a refused password
//!   sent once, then held.
//! - [`driver`]: `SynologyFactory` and `SynologyCamera`: the cameras as
//!   channels, live video from Surveillance Station's RTSP at a fresh live
//!   view path on each connect, events from its motion recordings.
//!
//! Facts (paths, versions, error codes, the live view path's form) come
//! from Synology's "Surveillance Station Web API" (v3.11) and "DSM Login
//! Web API Guide", read for facts only, and py-synologydsm-api (MIT) and
//! Home Assistant's synology_dsm (Apache-2.0) for how they call it; see
//! NOTICE. Not yet run against a real NAS: checked against `fake`.

pub mod api;
pub mod driver;
#[cfg(feature = "fake")]
pub mod fake;

pub use api::Timing;
pub use driver::{BRAND, Options, SynologyCamera, SynologyFactory};
