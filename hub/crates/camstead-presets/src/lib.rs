//! Brand presets (ADR 0052): what the hub knows about adding a camera of a
//! given maker, and how it recognises one on the home network.
//!
//! - [`catalog`]: `catalog.json`, compiled in. Brand, product line, RTSP
//!   ports and address templates, ONVIF's state, codecs, the default user,
//!   the lockout, one or two setup lines for the owner, match rules, how
//!   well it's verified and where it comes from.
//! - [`template`]: a preset's addresses filled for one camera.
//! - [`scan`]: SADP and DHIP probes, RTSP ports across the hub's /24s, each
//!   device's ports, web server name and MAC; [`fingerprint`] turns that
//!   into a suggested preset.
//!
//! No login is ever sent from here: the hub adds a camera with a preset
//! through its drivers (`camstead-hub`'s `presets.rs`).

pub mod catalog;
pub mod dhip;
pub mod fingerprint;
pub mod http;
pub mod neighbours;
pub mod sadp;
pub mod scan;
pub mod template;

pub use catalog::{Catalog, OnvifState, Preset, catalog};
pub use fingerprint::{Fingerprint, Suggestion, suggest};
