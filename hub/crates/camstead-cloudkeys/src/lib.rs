//! What the drivers of cameras whose keys come from the maker's cloud share
//! (ADR 0060: Xiaomi's "miss", eufy's P2P). Those cameras stream on the
//! home network, but only with keys the maker's servers hand out, so they
//! are an opt-in exception to rules 1 and 2:
//!
//! - [`policy`]: the per-camera opt-in (off by default) and what a driver
//!   must check before anything leaves the hub.
//! - [`hold`]: a refused account login is tried once, then held.
//! - [`redact`]: secrets out of every message a driver logs or returns.
//! - [`feed`]: what a camera connection gives: video access units and
//!   sound, with the tracks probed before anyone is told about them.
//! - [`sound`]: Opus (Xiaomi's newer cameras) to G.711, which the media
//!   engine takes.
//! - [`session`]: one maker session per camera, shared by its streams and
//!   ended after the last viewer, never started before the owner's yes
//!   (video through the maker's cloud: Arlo, Blink).
//! - [`tls`]: TLS to a maker's media servers, the web's roots and the
//!   maker's domains, never turned off.
//! - [`frames`]: a driver's [`feed::FeedOpener`] as the media engine's
//!   frame source (ADR 0059), which the driver hands the hub
//!   (`CameraDriver::frame_source`): the engine opens a feed when it starts
//!   a stream.
//! - [`webrtc`] (feature `webrtc`): the camera as a WebRTC peer, signalled
//!   by the maker or through a Kinesis channel it signed (SimpliSafe, Wyze).
//! - [`ts`]: MPEG-TS into units (Blink's live view, HLS segments), with
//!   `camstead-mpegts`'s demuxer; [`fmp4`]: fMP4 segments into units;
//!   [`hls`]: a live HLS playlist followed,
//!   its segments read and paced into units (Verkada, ADR 0073).

pub mod feed;
pub mod fmp4;
pub mod frames;
pub mod hls;
pub mod hold;
pub mod http;
pub mod policy;
pub mod redact;
pub mod session;
pub mod sound;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod tls;
pub mod ts;
#[cfg(feature = "webrtc")]
pub mod webrtc;

pub use feed::{AudioCodec, AudioFormat, Feed, FeedError, FeedOpener, Tracks, Unit, UnitSource, VideoCodec};
pub use frames::FeedFrames;
pub use hold::LoginHold;
