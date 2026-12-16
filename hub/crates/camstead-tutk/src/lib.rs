//! ThroughTek Kalay ("TUTK") on the home network (ADR 0082), the P2P
//! stack inside Wyze's cameras and many Xiaomi ones. Ported from go2rtc's
//! `pkg/tutk` and `pkg/tutk/dtls` (MIT, Copyright (c) 2022 Alexey Khit;
//! see `NOTICE`), rewritten in Rust; pion/dtls (MIT) read for the DTLS
//! side. No C SDK, no decompiled vendor app.
//!
//! - [`transcode`]: the constant obfuscation every IOTC datagram carries.
//! - [`xxtea`]: XXTEA, for Wyze's challenge after the AV login.
//! - [`dtls`]: DTLS 1.2 with the two suites the cameras use.
//! - [`iotc`]: IOTC to a camera's LAN address only: discovery, the
//!   session, the channels DTLS runs in (the plain and CC51 forms).
//! - [`av`]: the AV layer over DTLS: the login, acknowledgements, IOCtrl
//!   commands, frames, the speaker channel.
//! - [`frame`]: frames cut into packets and put back together.
//! - [`legacy`]: the older TUTK without DTLS (sessions 16 and 25) that
//!   Xiaomi's miss cameras speak.
//! - [`units`]: frames as the media engine's units.
//! - `fake` (feature `fake`): fake devices for the drivers' tests and QA.
//!
//! **Only the camera's own address is ever reached.** go2rtc's TUTK can
//! also ask ThroughTek's servers where a camera is (its port 10001 path);
//! that isn't ported: there is no lookup, relay or punch through anyone's
//! server here (rule 2).

pub mod av;
pub mod codec;
pub mod dtls;
pub mod frame;
pub mod hl;
pub mod iotc;
pub mod legacy;
pub mod transcode;
pub mod units;
pub mod xxtea;

#[cfg(feature = "fake")]
pub mod fake;

/// The UDP port a TUTK camera listens on at home.
pub const LAN_PORT: u16 = 32761;
