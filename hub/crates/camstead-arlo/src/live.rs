//! A camera's Arlo stream as the shared session's maker stream
//! (`camstead_cloudkeys::session`): `startStream` (only once the owner said
//! yes, which the session checks first), the RTSPS link read
//! ([`crate::rtsps`]), and `activityState: idle` when it ends. A second
//! viewer joins the same stream (the session is shared); Arlo puts the
//! camera back to sleep about a second after the stream stops.

use std::sync::Arc;

use async_trait::async_trait;
use camstead_cloudkeys::session::MakerStream;
use camstead_cloudkeys::{FeedError, Unit};
use tracing::{debug, info};

use crate::api::{self, Device};
use crate::auth::{Account, ApiError, AuthError};
use crate::rtsps::RtspsStream;

/// A playing stream and how to stop it.
pub struct ArloStream {
    stream: Option<RtspsStream>,
    account: Arc<Account>,
    device: Device,
    user_id: String,
}

pub(crate) fn feed_error(e: ApiError) -> FeedError {
    match e {
        ApiError::Auth(AuthError::Refused | AuthError::Untrusted) => FeedError::Refused,
        ApiError::Auth(AuthError::Offline(m)) | ApiError::Offline(m) => FeedError::CloudDown(m),
        e => FeedError::Camera(e.to_string()),
    }
}

/// Starts the camera's stream with Arlo and opens it.
pub async fn start(account: Arc<Account>, device_id: String, tls: Arc<rustls::ClientConfig>) -> Result<Box<dyn MakerStream>, FeedError> {
    let all = api::all_devices(&account).await.map_err(feed_error)?;
    let device = all
        .into_iter()
        .find(|d| d.device_id == device_id)
        .ok_or_else(|| FeedError::Camera("the Arlo account no longer has this camera".into()))?;
    if !device.online() {
        return Err(FeedError::Camera(format!("Arlo says {} is offline", device.name())));
    }
    let session = account.session().await.map_err(|e| feed_error(ApiError::Auth(e)))?;
    let url = api::start_stream(&account, &device, &session.user_id).await.map_err(feed_error)?;
    info!(device = %short(&device.device_id), "Arlo started the stream");
    match RtspsStream::open(&url, tls).await {
        Ok(stream) => Ok(Box::new(ArloStream {
            stream: Some(stream),
            account,
            device,
            user_id: session.user_id,
        })),
        Err(e) => {
            let _ = api::stop_stream(&account, &device, &session.user_id).await;
            Err(e)
        }
    }
}

fn short(id: &str) -> &str {
    &id[..id.len().min(6)]
}

#[async_trait]
impl MakerStream for ArloStream {
    async fn next(&mut self) -> Result<Unit, FeedError> {
        match &mut self.stream {
            Some(s) => s.next().await,
            None => Err(FeedError::Camera("the stream ended".into())),
        }
    }

    async fn end(mut self: Box<Self>) {
        // Close the connection first, then tell Arlo.
        self.stream = None;
        match api::stop_stream(&self.account, &self.device, &self.user_id).await {
            Ok(()) => debug!(device = %short(&self.device.device_id), "Arlo's stream stopped"),
            Err(e) => debug!("Arlo's stream stop: {e}"),
        }
    }
}
