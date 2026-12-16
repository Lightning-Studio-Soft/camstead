//! ESeeCloud and dvr163 devices for the hub (ADR 0081): recorders and
//! cameras whose apps watch through their "bubble" stream over HTTP,
//! ported from go2rtc's `bubble` source (MIT) and rewritten in Rust.
//!
//! - [`proto`]: the frames, the XML, the login, media.
//! - [`client`]: one session: the login, a stream, its units.
//! - [`livestream`]: ESeeCloud's newer `/livestream/<n>` stream, from
//!   go2rtc's `eseecloud` source (MIT; ADR 0090), and its `/snapshot`.
//! - [`driver`]: `BubbleFactory` and `BubbleCamera`.
//!
//! See NOTICE. Not yet run against a real device: checked against `fake`.

pub mod client;
pub mod driver;
#[cfg(feature = "fake")]
pub mod fake;
pub mod livestream;
pub mod proto;

pub use driver::{BRAND, BubbleCamera, BubbleFactory, Options};
