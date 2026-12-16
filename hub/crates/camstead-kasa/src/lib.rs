//! TP-Link Kasa cameras for the hub (ADR 0079): their local HTTPS stream on
//! port 19443 with the TP-Link account's login, which the camera checks on
//! the home network, ported from go2rtc's `kasa` source (MIT); the model and
//! name from Kasa's local protocol on 9999 (softScheck's description,
//! Apache-2.0). Nothing goes to TP-Link's cloud.
//!
//! - [`stream`]: the stream (Basic auth, HTTP/1.0 with chunks, the
//!   multipart parts) as units.
//! - [`xor`]: `get_sysinfo` over the XOR autokey.
//! - [`driver`]: `KasaFactory` and `KasaCamera`.
//!
//! See NOTICE. Not yet run against a real Kasa camera: checked against
//! `fake`.

pub mod driver;
#[cfg(feature = "fake")]
pub mod fake;
pub mod stream;
pub mod xor;

pub use driver::{BRAND, KasaCamera, KasaFactory, Options, Ports};
