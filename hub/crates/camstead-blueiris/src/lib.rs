//! Blue Iris's cameras for the hub (ADR 0078): every camera the owner's
//! Blue Iris records, through its JSON interface and its own RTSP server,
//! on the home network.
//!
//! - [`api`]: the JSON interface (the two-step login, `camlist`,
//!   `alertlist`, pictures); a refused password sent once, then held.
//! - [`driver`]: `BlueIrisFactory` and `BlueIrisCamera`.
//!
//! Facts (the login's answer, the lists' fields, alert flags, the RTSP
//! server, bans) come from Blue Iris's help, read for facts only, and
//! ha-blueiris (Apache-2.0); see NOTICE. Not yet run against a real Blue
//! Iris: checked against `fake`.

pub mod api;
pub mod driver;
#[cfg(feature = "fake")]
pub mod fake;

pub use api::Timing;
pub use driver::{BRAND, BlueIrisCamera, BlueIrisFactory, Options};
