//! A Wyze camera's live view: Wyze's cloud names a Kinesis Video Streams
//! signalling channel, signed for a viewer (`get-streams`,
//! [`crate::api::signalling`]), and the hub joins it as a viewer
//! (`camstead_cloudkeys::webrtc::kvs`, which SimpliSafe's newer cameras
//! use too): the camera is the channel's master, the hub offers H.264 and
//! sound to receive, with a data channel. One session per camera, shared
//! by its viewers and recordings (`camstead_cloudkeys::session`), opened
//! only once the owner said yes and someone watches, ended a few seconds
//! after the last leaves: closing the signalling and the peer is all Wyze's
//! clients do to stop a stream.

use std::time::Duration;

use camstead_cloudkeys::FeedError;
use camstead_cloudkeys::webrtc::kvs;
use camstead_cloudkeys::webrtc::rtc::RtcStream;
use tracing::debug;

use crate::api::{self, ApiError, Camera};
use crate::auth::{Account, AuthError};

/// What a failed call means for the live view.
pub fn feed_error(e: ApiError) -> FeedError {
    match e {
        ApiError::Auth(AuthError::Revoked | AuthError::Refused | AuthError::KeyRefused) => FeedError::Refused,
        ApiError::Auth(AuthError::RateLimited(_)) => FeedError::CloudDown("Wyze holds requests back for a while".into()),
        ApiError::Auth(e) => FeedError::CloudDown(e.to_string()),
        ApiError::Offline(m) => FeedError::CloudDown(m),
        ApiError::CameraOffline => FeedError::Camera("Wyze says the camera is offline".into()),
        ApiError::TurnedOff => FeedError::Camera("the camera is turned off in Wyze's app".into()),
        ApiError::Status(s) => FeedError::CloudDown(format!("Wyze answered {s}")),
        ApiError::Other(m) => FeedError::Camera(m),
    }
}

/// The first eight characters of a camera's id, for the log.
pub fn short(mac: &str) -> &str {
    &mac[..mac.len().min(8)]
}

/// Starts `camera`'s live view.
pub async fn start(account: &Account, camera: &Camera, first_frame: Duration, label: String) -> Result<RtcStream, FeedError> {
    if !camera.webrtc {
        return Err(FeedError::Unsupported(format!(
            "Wyze gives the {} no live view the hub can play",
            camera.model()
        )));
    }
    let s = api::signalling(account, camera).await.map_err(feed_error)?;
    debug!(camera = %label, ice = s.ice.len(), "Wyze named the camera's Kinesis channel");
    kvs::start(&s.url, s.ice, first_frame, label).await
}
