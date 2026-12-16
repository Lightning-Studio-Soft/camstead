//! ONVIF cameras (Profile S) for the hub: any brand that speaks ONVIF works
//! without code of its own (ADR 0020, `contracts/hub-api.md` → brands).
//!
//! - [`soap`]: SOAP 1.2 with WS-Security's PasswordDigest, signed with the
//!   camera's own clock; WS-Addressing where a service routes by it.
//! - [`device`], [`media`], [`ptz`], [`events`]: the services the hub uses.
//! - [`snapshot`]: JPEGs through HTTP Digest or Basic.
//! - [`discovery`] finds cameras with WS-Discovery.
//! - [`driver`]: `OnvifFactory` and `OnvifCamera`.
//!
//! Checked against the test Reolink E1 Pro (fw 3.1.0.4417) through ONVIF
//! alone, port 8000.

pub mod device;
pub mod discovery;
pub mod driver;
pub mod events;
pub mod media;
pub mod ptz;
// The snapshot fetch lives with the RTSP driver, which a brand preset's
// picture address needs too (ADR 0052); its paths stay `crate::snapshot`.
pub use camstead_rtsp::snapshot;
pub mod soap;

pub use driver::{BRAND, OnvifCamera, OnvifFactory};
