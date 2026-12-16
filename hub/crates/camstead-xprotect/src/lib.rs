//! Milestone XProtect for the hub (ADR 0098): a video management system of
//! the owner's on the home network (a bridge, ADR 0074) whose cameras are
//! its channels, through Milestone's documented API Gateway (the MIP VMS
//! API): OAuth from its identity provider with a basic or Windows user,
//! the configuration API's cameras and streams, live video and sound over
//! its WebRTC with REST signalling, events from its Events and State
//! WebSocket, live JPEGs. Read from Milestone's MIP VMS API reference, its
//! OpenAPI documents and its protocol samples (MIT, facts only), and
//! MS-NLMP for Windows users.
//!
//! - [`api`]: the server: the token's one try, cameras, streams,
//!   pictures, WebRTC sessions.
//! - [`ntlm`]: NTLMv2 for a Windows user's token.
//! - [`live`]: one WebRTC session as units.
//! - [`events`]: what the WebSocket's events mean.
//! - [`driver`]: `XprotectFactory` and `XprotectCamera`.
//!
//! See NOTICE. Not yet run against a real XProtect: checked against `fake`.

pub mod api;
pub mod driver;
pub mod events;
#[cfg(feature = "fake")]
pub mod fake;
pub mod live;
pub mod ntlm;

pub use driver::{BRAND, Options, XprotectCamera, XprotectFactory};
