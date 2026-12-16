//! API errors: `{"error":{"code","message"}}` with the right HTTP status.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use camstead_core::api::{ClaimDetail, DeviceChannels, ErrorBody, ErrorDetail};
use tracing::error;

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
    /// `choose_channel`: the device's cameras (`error.device`).
    pub device: Option<Box<DeviceChannels>>,
    /// `claimed`: the ticket to ask the camera's owner to join (`error.claim`).
    pub claim: Option<ClaimDetail>,
    /// What other codes carry (`error.details`).
    pub details: Option<serde_json::Value>,
}

impl ApiError {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            device: None,
            claim: None,
            details: None,
        }
    }
    /// Another home claims the camera (`contracts/homes.md` §3): nothing
    /// was added; `ask` lets the person ask its owner to join.
    pub fn claimed(ask: String) -> Self {
        Self {
            claim: Some(ClaimDetail { ask }),
            ..Self::new(StatusCode::CONFLICT, "claimed", "this camera belongs to another home")
        }
    }
    /// Camstead cloud didn't answer (account link, join approval).
    pub fn cloud_unreachable() -> Self {
        Self::new(
            StatusCode::BAD_GATEWAY,
            "cloud_unreachable",
            "Camstead cloud didn't answer; try again",
        )
    }
    /// The address is an NVR or Home Hub: the app chooses its cameras and
    /// adds each with `channel`.
    pub fn choose_channel(device: Box<DeviceChannels>) -> Self {
        let message = format!("{} has {} channels; choose which to add", device.name, device.channels.len());
        Self {
            device: Some(device),
            ..Self::new(StatusCode::CONFLICT, "choose_channel", message)
        }
    }
    /// `429 rate_limited`: this device asked too often.
    pub fn rate_limited(message: impl Into<String>) -> Self {
        Self::new(StatusCode::TOO_MANY_REQUESTS, "rate_limited", message)
    }

    /// `429 busy`: the hub is doing as much of this as it can; try again
    /// in a moment (an app that doesn't know the code reads it as
    /// `rate_limited`).
    pub fn busy() -> Self {
        Self::new(StatusCode::TOO_MANY_REQUESTS, "busy", "the hub is busy; try again in a moment")
    }

    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_request", message)
    }
    pub fn unauthorized() -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "unauthorized", "missing or unknown device token")
    }
    pub fn forbidden() -> Self {
        Self::new(StatusCode::FORBIDDEN, "forbidden", "this device's role can't do this")
    }
    /// A guest outside their set hours; `from` is when they next start.
    pub fn outside_hours(from: Option<chrono::DateTime<chrono::Utc>>) -> Self {
        let message = match from {
            Some(t) => format!("guest access starts at {}", camstead_core::time::format(&t)),
            None => "outside guest hours".to_string(),
        };
        Self::new(StatusCode::FORBIDDEN, "outside_hours", message)
    }
    /// This device's live view is off (ADR 0042, `fixtures/hub/error_live_off.json`).
    pub fn live_off() -> Self {
        Self::new(StatusCode::FORBIDDEN, "live_off", "live view is off for this phone")
    }
    /// This device's history is off (ADR 0042, `fixtures/hub/error_history_off.json`).
    pub fn history_off() -> Self {
        Self::new(StatusCode::FORBIDDEN, "history_off", "history is off for this phone")
    }
    /// Video through Camstead's relay waits: the home's free allowance is
    /// used up (`limited`) or free relay is paused, until `resetsAt`.
    pub fn relay_limit(status: &camstead_core::api::RelayStatus) -> Self {
        use camstead_core::api::RelayState;
        let until = match status.resets_at {
            Some(t) => format!("until {}", camstead_core::time::format(&t)),
            None => "for this month".to_string(),
        };
        let message = match status.state {
            RelayState::Paused => format!("free relay is paused {until}"),
            _ => format!("the free relay allowance is used up {until}"),
        };
        Self::new(StatusCode::CONFLICT, "relay_limit", message)
    }
    pub fn not_found(what: &str) -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", format!("{what} not found"))
    }
    pub fn conflict(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, code, message)
    }
    /// A camera whose video comes through its maker's cloud, which the
    /// owner hasn't turned on (ADR 0061, `fixtures/hub/error_cloud_video_off.json`).
    pub fn cloud_video_off() -> Self {
        Self::conflict(
            "cloud_video_off",
            "this camera's video comes through its maker's cloud, which the owner hasn't turned on",
        )
    }
    /// Logs the detail; the client gets a generic message.
    pub fn internal(detail: impl std::fmt::Display) -> Self {
        error!("internal error: {detail}");
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", "something went wrong on the hub")
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = ErrorBody {
            error: ErrorDetail {
                code: self.code.to_string(),
                message: self.message,
                device: self.device,
                claim: self.claim,
                details: self.details,
            },
        };
        (self.status, Json(body)).into_response()
    }
}

impl From<camstead_store::StoreError> for ApiError {
    fn from(e: camstead_store::StoreError) -> Self {
        ApiError::internal(e)
    }
}

impl From<camstead_core::driver::DriverError> for ApiError {
    fn from(e: camstead_core::driver::DriverError) -> Self {
        use camstead_core::driver::DriverError as E;
        match e {
            E::AuthFailed => ApiError::conflict("camera_auth_failed", "camera rejected the password"),
            // Hikvision's 30-minute lock after wrong passwords (ADR 0053):
            // the app's "Too many tries" until it lifts.
            e @ E::LockedOut(_) => ApiError::new(StatusCode::TOO_MANY_REQUESTS, "rate_limited", e.to_string()),
            E::Offline(m) => ApiError::conflict("camera_offline", m),
            E::Unsupported(m) => ApiError::conflict("unsupported", m),
            E::InvalidSetting(m) => ApiError::bad_request(m),
            E::SettingChanged => ApiError::conflict("setting_changed", "setting changed; reload before saving"),
            E::ChooseChannel(device) => ApiError::choose_channel(device),
            // ADR 0060: the opt-in, the maker's servers, its login's steps.
            E::MakerCloud { maker, error } => {
                use camstead_core::driver::MakerCloudError as M;
                let code = match &error {
                    M::Off => "maker_cloud_off",
                    M::Unreachable(_) => "maker_cloud_down",
                    M::CodeNeeded(_) => "maker_code_needed",
                    M::Captcha => "maker_captcha",
                    M::NotInAccount => "not_in_account",
                    // Ring's sign-in (ADR 0061): ask for the code again.
                    M::CodeWrong => "maker_code_wrong",
                    // Google Nest's consent page (ADR 0064).
                    M::ConsentNeeded(_) => "maker_consent_needed",
                };
                let mut e = ApiError::conflict(code, format!("{maker}: {error}"));
                // Where the code went (masked by the maker), for the form.
                if let M::CodeNeeded(to) = &error {
                    e.details = Some(serde_json::json!({ "sentTo": to }));
                }
                // The page the app opens in the phone's browser.
                if let M::ConsentNeeded(url) = &error {
                    e.details = Some(serde_json::json!({ "url": url }));
                }
                e
            }
            // A HomeKit accessory in Apple Home (ADR 0062): the app says
            // to remove it there first.
            e @ E::PairedElsewhere => ApiError::conflict("already_paired", e.to_string()),
            E::Other(m) => ApiError::conflict("camera_offline", m),
        }
    }
}

pub type ApiResult<T> = Result<T, ApiError>;
