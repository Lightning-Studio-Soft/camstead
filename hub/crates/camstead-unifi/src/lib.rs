//! UniFi Protect cameras for the hub (ADR 0056), through the console that
//! adopted them (UDM, UCG, UNVR, Cloud Key): UniFi cameras have no ONVIF,
//! and current models have no standalone mode. Everything goes through
//! Ubiquiti's official **Protect Integration API** on the console
//! (`https://<console>/proxy/protect/integration/v1/…`, OpenAPI 7.3.70) with
//! a local API key in `X-API-KEY`; the private API (a UniFi OS user and
//! cookies) isn't used at all. Nothing reaches Ubiquiti's cloud.
//!
//! - [`tls`]: the console's self-signed certificate, pinned when a camera
//!   is added.
//! - [`client`]: the API with the key, requests spaced out, and the guard:
//!   a refused key is sent once, then held for half an hour.
//! - [`protect`]: the API's cameras, links and sessions, and what the hub
//!   makes of them (capabilities, kinds, the plain RTSP link on 7447).
//! - [`events`]: the event and device WebSockets' frames, and one camera's
//!   detections from them.
//! - [`console`]: one console's streams and the feed its cameras share.
//! - [`talk`]: talk-back as Opus over RTP.
//! - [`driver`]: `UnifiFactory` and `UnifiCamera`.
//!
//! Facts (paths, fields, the frames' shapes, the rate limit, the WebSocket
//! keepalive, the links' host) come from Ubiquiti's OpenAPI document and
//! from uiprotect (MIT) and hjdhjd/unifi-protect (ISC); see NOTICE. None of
//! their code is copied. Not yet run against a real console: every reply
//! here is checked against the fake console in `tests/fake`.

pub mod client;
pub mod console;
pub mod driver;
pub mod events;
pub mod protect;
pub mod talk;
pub mod tls;

pub use client::Timing;
pub use driver::{BRAND, RTSP_PORT, UnifiCamera, UnifiFactory};
