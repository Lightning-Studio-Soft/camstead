//! Camstead hub domain types.
//!
//! [`api`] mirrors `contracts/hub-api.md` field for field; every type there has
//! a fixture in `contracts/fixtures/hub/` that `tests/fixtures.rs` round-trips.

pub mod access;
// Camera administration: users, time, firmware, restart and reset;
// advanced network (2026-10-17, ADR 0041).
pub mod admin;
pub mod api;
// Automations: "when this, do that" (ADR 0038).
pub mod automation;
// The camera's own rules, listed and switched (ADR 0042).
pub mod camera_rules;
// The camera's card, its sounds (2026-10-17: Storage, Sounds).
pub mod card;
// The brand catalog's wire format (ADR 0052).
pub mod catalog;
pub mod clock;
// The camera's video codec, and a switch to H.264 (ADR 0051).
pub mod codec;
// Email alerts and FTP uploads (the camera's own and the hub's mail).
pub mod delivery;
pub mod detection;
pub mod driver;
// Streams that aren't RTSP: a driver's own protocol (ADR 0059).
pub mod frames;
// Camera time from the hub: zones, summer time and clocks (ADR 0043).
pub mod hub_time;
// Motion zones, sensitivity and privacy zones the hub applies (ADR 0112).
pub mod hub_zones;
pub mod ids;
pub mod local_ai;
// PTZ presets, guard and patrol; siren and light settings (2026-10-17).
pub mod light;
pub mod modes;
// The hub's own motion detection on decoded pictures (ADR 0112).
pub mod motion;
pub mod network;
pub mod notify;
pub mod ptz;
pub mod random;
pub mod recording;
pub mod recordings;
pub mod ring;
pub mod settings;
pub mod siren;
pub mod sounds;
// Sound alerts the hub hears itself: loud sound and crying (ADR 0117).
pub mod scenery;
pub mod sound_detection;
pub mod time;
// Time lapse from keyframes (ADR 0039).
pub mod timelapse;
pub mod timeline;
// The roots every TLS client trusts, and the clients on them.
pub mod tls;
// The camera's Wi-Fi: its network, signal, and a switch (ADR 0045).
pub mod wifi;
// Time zones by name: the one place the hub looks them up.
pub mod zones;
