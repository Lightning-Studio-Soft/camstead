//! The driver boundary's plain types (research §5): where a stream is,
//! what a driver says went wrong, and what discovery finds. The traits
//! (`CameraDriver`, `DriverFactory`) stay in `camstead_core::driver`, which
//! re-exports these.

use std::fmt;

use crate::api::DeviceChannels;

/// Where the media engine pulls a stream from.
#[derive(Clone, PartialEq, Eq)]
pub struct StreamSource {
    /// `rtsp://host[:port]/path`, without credentials.
    pub url: String,
    pub username: String,
    pub password: String,
}

impl fmt::Debug for StreamSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StreamSource")
            .field("url", &self.url)
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum DriverError {
    #[error("camera rejected the username or password")]
    AuthFailed,
    /// The camera refuses every login from the hub's address for a while
    /// after wrong passwords (Hikvision's "Illegal Login Lock": five, then
    /// 30 minutes): the seconds left when it said (ADR 0053). Nothing is
    /// tried before then.
    #[error("camera locked out the hub's address after wrong passwords{}", locked_for(*.0))]
    LockedOut(Option<u32>),
    #[error("camera unreachable: {0}")]
    Offline(String),
    #[error("not supported: {0}")]
    Unsupported(String),
    #[error("invalid camera setting: {0}")]
    InvalidSetting(String),
    #[error("camera setting changed")]
    SettingChanged,
    /// The address is a device with several cameras (an NVR, a Reolink Home
    /// Hub): add them one channel at a time (`options.channel` in
    /// `camstead_core::driver::ConnectRequest`).
    #[error("{} has {} channels; choose which to add", .0.name, .0.channels.len())]
    ChooseChannel(Box<DeviceChannels>),
    /// A camera whose keys come from its maker's cloud (ADR 0060): the
    /// opt-in is off, the maker's servers didn't answer, or its login
    /// wants another step.
    #[error("{maker}: {error}")]
    MakerCloud { maker: String, error: MakerCloudError },
    /// The camera already has a controller and takes no other (a HomeKit
    /// accessory paired with Apple Home, ADR 0062): remove it from there,
    /// or reset it, first.
    #[error("the camera is paired with another controller (Apple Home): remove it there first")]
    PairedElsewhere,
    #[error("camera error: {0}")]
    Other(String),
}

/// What a maker's cloud said, for cameras that need it to connect (ADR 0060).
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum MakerCloudError {
    /// The camera's "Uses the maker's servers" switch is off: nothing was sent.
    #[error("connecting needs the maker's servers, and that is off for this camera")]
    Off,
    /// The maker's servers didn't answer, or not as expected.
    #[error("the maker's servers didn't answer: {0}")]
    Unreachable(String),
    /// The maker sent a code (to this masked address or phone): add the
    /// camera again with it.
    #[error("enter the code sent to {0}")]
    CodeNeeded(String),
    /// The maker wants a captcha solved, which Camstead can't show.
    #[error("the maker wants a captcha solved; try again later")]
    Captcha,
    /// The account has no camera at that address.
    #[error("this account has no camera at that address")]
    NotInAccount,
    /// The maker refused the code the owner typed (Ring's sign-in, ADR
    /// 0061): ask for it again.
    #[error("the maker refused that code")]
    CodeWrong,
    /// The owner must allow the hub on the maker's own consent page, at
    /// this address (Google Nest's, ADR 0064), and send back the address
    /// the browser ends on.
    #[error("allow the hub on the maker's page")]
    ConsentNeeded(String),
}

impl DriverError {
    /// [`DriverError::MakerCloud`] for `maker`.
    pub fn maker(maker: &str, error: MakerCloudError) -> Self {
        Self::MakerCloud {
            maker: maker.to_string(),
            error,
        }
    }
}

fn locked_for(secs: Option<u32>) -> String {
    match secs {
        Some(s) => format!(" (about {} min left)", s.div_ceil(60).max(1)),
        None => String::new(),
    }
}

/// A camera found on the home network (`GET /v1/discovery`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Discovered {
    pub host: String,
    pub name: Option<String>,
    pub model: Option<String>,
    /// The device's own id, when its discovery says one (a HomeKit
    /// accessory's pairing id, ADR 0062): the app sends it back as the
    /// login's user name.
    pub id: Option<String>,
    /// It has a controller already and must leave it first (a HomeKit
    /// accessory in Apple Home); `None` when discovery doesn't tell.
    pub paired: Option<bool>,
}
