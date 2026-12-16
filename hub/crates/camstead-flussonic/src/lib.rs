//! Flussonic Media Server for the hub (ADR 0092): a media server of the
//! owner's on the home network (a bridge, ADR 0074) whose streams are its
//! channels. Its HTTP API (`/streamer/api/v3`) with the login its config
//! names (`view_auth` is enough), live video and sound over MSE-LD (fMP4
//! fragments over a WebSocket), as go2rtc's `flussonic` source reads it
//! (MIT), its previews, and motion from its episodes. The API's fields and
//! MSE-LD's messages are read from Flussonic's documentation and
//! flussonic-mse-player (MIT) for facts.
//!
//! - [`api`]: the server: the login's one try, streams, episodes, previews.
//! - [`live`]: one MSE-LD session as units.
//! - [`driver`]: `FlussonicFactory` and `FlussonicCamera`.
//!
//! See NOTICE. Not yet run against a real Flussonic: checked against `fake`.

pub mod api;
pub mod driver;
#[cfg(feature = "fake")]
pub mod fake;
pub mod live;

pub use driver::{BRAND, FlussonicCamera, FlussonicFactory, Options};
