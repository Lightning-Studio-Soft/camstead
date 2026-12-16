//! The push relay (`contracts/push.md`) and ICE servers for remote WebRTC.
//!
//! - `POST /v1/relay/push`: a hub, signing with the key it registered
//!   through the rendezvous, asks for end-to-end encrypted pushes to its
//!   paired phones; sent through FCM HTTP v1 (Android, and iOS via APNs).
//! - [`hub_auth`]: the hub signature check every hub-signed route shares
//!   (the push relay here, `POST /v1/relay/ice` in `camstead-metering`).
//! - [`pictures`]: alert pictures, sealed, left by hubs for their phones
//!   (ADR 0019).
//! - [`alerts`]: alerts cameras post by themselves when no hub runs
//!   (`contracts/alerts.md`), pushed to the phones the same way.
//! - `GET /v1/turn`: STUN servers from config, plus TURN credentials from a
//!   [`turn::TurnProvider`] ([`turn::CoturnRest`] for coturn).
//!
//! Open source with the self-hosted helper (ADR 0017): stores here are files
//! and memory; Camstead cloud's DynamoDB stores are in the closed
//! `camstead-aws` crate (ADR 0025).

pub mod alert_store;
pub mod alerts;
pub mod fcm;
pub mod helper;
pub mod hub_auth;
pub mod pictures;
pub mod push;
pub mod turn;

pub use alert_store::{AlertChannels, FileAlertChannels, MemoryAlertChannels};
pub use alerts::{AlertLimits, AlertsState};
pub use fcm::{DisabledFcm, FakeFcm, FcmSender, HttpFcm, SendOutcome, ServiceAccount};
pub use helper::HelperState;
pub use pictures::{FilePictures, MemoryPictures, PictureLimits, PictureStore, PicturesState};
pub use push::{PushLimits, PushState};
pub use turn::{CoturnRest, DEFAULT_STUN_URLS, NoTurn, TurnProvider, TurnState};
