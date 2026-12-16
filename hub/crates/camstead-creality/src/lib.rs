//! Creality 3D printers' cameras for the hub (ADR 0093): the K2 series
//! serves its camera over WebRTC from `webrtc_local` on port 8000, a
//! complete offer and answer exchanged once, each JSON in base64, as
//! go2rtc's `creality` source does (MIT). Video only, on the home network,
//! no login. Other Creality printers stream MJPEG, which the hub doesn't
//! take.
//!
//! - [`api`]: the page's check and the offer's exchange.
//! - [`live`]: one WebRTC session as units.
//! - [`driver`]: `CrealityFactory` and `CrealityCamera`.
//!
//! See NOTICE. Not yet run against a real printer: checked against `fake`.

pub mod api;
pub mod driver;
#[cfg(feature = "fake")]
pub mod fake;
pub mod live;

pub use driver::{BRAND, CrealityCamera, CrealityFactory, Options};
