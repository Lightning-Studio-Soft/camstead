//! The stream check: an RTSP DESCRIBE with the camera's login, through
//! retina (the hub's RTSP client) with the hub's session options and time
//! limit, then the hub's codec rule (H.264 or H.265 video). It mirrors
//! `camstead_rtsp::describe` and `check_codec`: the kit links no hub crate,
//! so its tree stays permissive (`tests/licences.rs`). `rtsps://` isn't
//! checked (the TLS bridge is the hub's own).

use std::sync::Arc;
use std::time::Duration;

use camstead_driver_sdk::DriverError;
use retina::client::{Credentials, Session, SessionGroup, SessionOptions};
use retina::codec::ParametersRef;

/// How long the hub waits for a DESCRIBE.
const TIMEOUT: Duration = Duration::from_secs(8);

/// What a stream sends.
pub struct Probed {
    /// `H.264` or `H.265`.
    pub label: &'static str,
    /// 0 × 0 when the SDP doesn't say.
    pub width: u32,
    pub height: u32,
}

/// DESCRIBE an `rtsp://` address with one login (retina answers the
/// camera's challenge once): the login works and the video is H.264 or
/// H.265, with its size when the SDP says.
pub async fn probe(url: &url::Url, username: &str, password: &str) -> Result<Probed, DriverError> {
    let opts = SessionOptions::default()
        .creds(Some(Credentials {
            username: username.into(),
            password: password.into(),
        }))
        // As the hub introduces itself: a camera answers the kit as it
        // answers the hub.
        .user_agent("camstead-hub".into())
        .session_group(Arc::new(SessionGroup::default()));
    let session = tokio::time::timeout(TIMEOUT, Session::describe(url.clone(), opts))
        .await
        .map_err(|_| DriverError::Offline("no answer from the RTSP server".into()))?
        .map_err(|e| match e.status_code() {
            Some(401) => DriverError::AuthFailed,
            Some(status @ (400 | 404 | 454)) => DriverError::Offline(format!("no stream at that path ({status})")),
            Some(status) => DriverError::Offline(format!("the RTSP server answered {status}")),
            None => {
                let msg = e.to_string();
                if msg.contains("Unable to connect") {
                    DriverError::Offline("the RTSP port didn't take the connection".into())
                } else {
                    // The first line names the problem; the rest is retina's
                    // connection context (addresses, never the link).
                    DriverError::Offline(msg.lines().next().unwrap_or_default().to_string())
                }
            }
        })?;
    let video = session.streams().iter().find(|s| s.media() == "video");
    let label = match video.map(|v| v.encoding_name()) {
        Some("h264") => "H.264",
        Some("h265") => "H.265",
        Some(other) => {
            return Err(DriverError::Unsupported(format!(
                "{other} video isn't supported (H.264 or H.265 only)"
            )));
        }
        None => return Err(DriverError::Unsupported("the stream has no video".into())),
    };
    let (width, height) = match video.and_then(|v| v.parameters()) {
        Some(ParametersRef::Video(v)) => v.pixel_dimensions(),
        _ => (0, 0),
    };
    Ok(Probed { label, width, height })
}
