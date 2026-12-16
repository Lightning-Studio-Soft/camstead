//! GoPro cameras for the hub (ADR 0091): a GoPro plugged into the hub by
//! USB (or the hub on the camera's own Wi-Fi) streams its webcam, or its
//! preview, as MPEG-TS over UDP to whoever asked, as go2rtc's `gopro`
//! source reads it (MIT); the calls and their answers are read from the
//! Open GoPro HTTP specification (facts only). Nothing leaves the hub's
//! link to the camera.
//!
//! - [`api`]: the few HTTP calls made, on port 8080, without a login.
//! - [`stream`]: the stream started, received over UDP, kept awake, and
//!   stopped; MPEG-TS into units.
//! - [`driver`]: `GoproFactory` and `GoproCamera`.
//!
//! See NOTICE. Not yet run against a real GoPro: checked against `fake`.

pub mod api;
pub mod driver;
#[cfg(feature = "fake")]
pub mod fake;
pub mod stream;

pub use driver::{BRAND, GoproCamera, GoproFactory, Options};
