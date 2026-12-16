//! A Tuya camera's live view as the shared session's maker stream
//! (`camstead_cloudkeys::session`, ADR 0061's rule): the stream allocation
//! (only once the owner said yes, which the session checks first), its
//! RTSPS link read ([`crate::rtsps`]), and the connection closed when the
//! session ends: Tuya's links are for one view and have no stop call. A
//! second viewer joins the same stream; a battery camera wakes for the
//! allocation and sleeps again after.

use std::sync::Arc;

use async_trait::async_trait;
use camstead_cloudkeys::session::MakerStream;
use camstead_cloudkeys::{FeedError, Unit};
use tracing::{debug, info};

use crate::api::{self, short};
use crate::auth::{Account, ApiError, AuthError};
use crate::rtsps::{Link, RtspsStream};

/// A playing view.
pub struct TuyaStream {
    stream: Option<RtspsStream>,
    device: String,
}

pub(crate) fn feed_error(e: ApiError) -> FeedError {
    match e {
        ApiError::Auth(AuthError::Refused) => FeedError::Refused,
        ApiError::Auth(AuthError::Offline(m)) | ApiError::Offline(m) => FeedError::CloudDown(m),
        // The project lacks the live stream service: the same refusal
        // every time until the owner adds it, held as long as a refused login.
        e @ ApiError::NotSubscribed(_) => FeedError::Unsupported(e.to_string()),
        e => FeedError::Camera(e.to_string()),
    }
}

/// Asks Tuya for a view of `device` and opens it. The project's device
/// list (shared, a few seconds old) says first whether it's online.
pub async fn start(account: Arc<Account>, device: String, tls: Arc<rustls::ClientConfig>) -> Result<Box<dyn MakerStream>, FeedError> {
    let all = api::devices(&account).await.map_err(feed_error)?;
    let d = all
        .iter()
        .find(|d| d.id == device)
        .ok_or_else(|| FeedError::Camera("the Tuya project no longer has this camera".into()))?;
    if !d.online {
        return Err(FeedError::Camera(format!("Tuya says {} is offline", d.display_name())));
    }
    let raw = api::allocate_rtsp(&account, &device).await.map_err(feed_error)?;
    let link = Link::parse(&raw)?;
    info!(device = %short(&device), "Tuya gave a view");
    let stream = RtspsStream::open(&link, tls).await?;
    Ok(Box::new(TuyaStream {
        stream: Some(stream),
        device,
    }))
}

#[async_trait]
impl MakerStream for TuyaStream {
    async fn next(&mut self) -> Result<Unit, FeedError> {
        match &mut self.stream {
            Some(s) => s.next().await,
            None => Err(FeedError::Camera("the stream ended".into())),
        }
    }

    async fn end(mut self: Box<Self>) {
        // retina sends its TEARDOWN as the session drops; the link was for
        // this view only.
        self.stream = None;
        debug!(device = %short(&self.device), "Tuya's view closed");
    }
}
