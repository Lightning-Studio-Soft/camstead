//! Xiaomi's Mi Home cameras (ADR 0060): they stream on the home network
//! ("miss" over CS2) but only with a key Xiaomi's cloud signs for each
//! connection. An opt-in exception to rules 1 and 2: off by default per
//! camera, the Mi account's login only to Xiaomi's account server, video
//! and sound only from the camera's LAN address.
//!
//! - [`crypto`]: the API's RC4 and SHA-1 signatures; miss's box key and
//!   ChaCha20.
//! - [`cloud`]: the account's login (with its code check), the device list
//!   and `miss_get_vendor`.
//! - [`cs2`]: the P2P transport, its LAN path only.
//! - [`miss`]: the login with the cloud's signature, the stream's start, its
//!   media (H.265/H.264, G.711, Opus as G.711), over CS2 or, when Xiaomi's
//!   cloud names TUTK, `camstead-tutk`'s older sessions (ADR 0082).
//! - [`driver`]: `XiaomiFactory` and `XiaomiCamera`.
//! - `fake` (the `fake` feature): a fake Xiaomi cloud and camera for tests
//!   and QA.
//!
//! Ported from go2rtc's `pkg/xiaomi` (and its `internal/xiaomi`), MIT,
//! Copyright (c) 2022 Alexey Khit (see `NOTICE`), rewritten in Rust.
//! Xiaomi's own `ha_xiaomi_home` is under a non-commercial licence and
//! was not used.

pub mod cloud;
pub mod crypto;
pub mod cs2;
pub mod driver;
#[cfg(feature = "fake")]
pub mod fake;
pub mod miss;

pub use cloud::Endpoints;
pub use driver::{BRAND, MAKER, XiaomiCamera, XiaomiFactory};
