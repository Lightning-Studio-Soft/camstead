//! A camera's live view as `camstead_cloudkeys::session`'s stream (one per
//! camera for every viewer and recording, refused while video through
//! SimpliSafe is off, ended a short while after the last one leaves).
//!
//! - [`FlvStream`]: the older cameras (SimpliCam, Video Doorbell Pro): an
//!   HTTPS `GET` of `…/v1/{uuid}/flv` on SimpliSafe's media servers with
//!   the account's token (homebridge-simplisafe3's address, MIT, see
//!   NOTICE), H.264 and AAC in FLV ([`crate::flv`]). Closing the
//!   connection ends it.
//! - [`crate::kvs::KvsStream`]: the newer ones, over WebRTC.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_cloudkeys::session::MakerStream;
use camstead_cloudkeys::{FeedError, Unit};
use futures::StreamExt;
use futures::stream::BoxStream;
use tracing::{debug, info};

use crate::api::Camera;
use crate::auth::{Account, ApiError, AuthError, without_url};
use crate::flv::Demuxer;

/// The width asked for: SimpliSafe scales the picture to it (its app's
/// largest; the cameras' sensors are 1080p).
pub const WIDTH: u32 = 1280;
/// Nothing from SimpliSafe for this long: the stream is gone.
const SILENCE: Duration = Duration::from_secs(15);
const CONNECT_WAIT: Duration = Duration::from_secs(8);

/// A client for the media servers' long responses: no limit on the whole
/// response, only on connecting and on silence (the hub's roots:
/// `camstead_core::tls`).
pub fn stream_client() -> reqwest::Client {
    camstead_core::tls::http_client(|b| {
        b.connect_timeout(CONNECT_WAIT)
            .read_timeout(SILENCE)
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("camstead-hub")
    })
}

pub(crate) fn feed_error(e: ApiError) -> FeedError {
    match e {
        ApiError::Auth(AuthError::Revoked) => FeedError::Refused,
        ApiError::Auth(AuthError::Offline(m)) | ApiError::Offline(m) => FeedError::CloudDown(m),
        ApiError::Slow => FeedError::CloudDown("SimpliSafe turned the hub away for now".into()),
        e => FeedError::Camera(e.to_string()),
    }
}

/// The first JPEG of the media server's MJPEG of `camera`
/// (`…/v1/{uuid}/mjpg?x=<width>&fr=1`, homebridge-simplisafe3's): only for
/// the older, wired cameras, and only while their shutter is open (the
/// caller checks: asking opens it).
pub async fn mjpeg_picture(account: &Account, http: &reqwest::Client, camera: &Camera, width: u32) -> Result<Bytes, FeedError> {
    let mut url = account
        .endpoints()
        .media
        .join(&format!("{}/mjpg", camera.uuid))
        .map_err(|_| FeedError::Camera("the camera's picture address".into()))?;
    url.query_pairs_mut().append_pair("x", &width.to_string()).append_pair("fr", "1");
    let access = account.access_token().await.map_err(|e| feed_error(ApiError::Auth(e)))?;
    let r = http
        .get(url)
        .bearer_auth(&access)
        .send()
        .await
        .map_err(|e| FeedError::CloudDown(format!("SimpliSafe's media server: {}", without_url(e))))?;
    if !r.status().is_success() {
        if r.status().as_u16() == 401 {
            account.forget(&access);
        }
        return Err(FeedError::Camera(format!(
            "SimpliSafe's media server answered {}",
            r.status().as_u16()
        )));
    }
    let mut body = r.bytes_stream();
    let mut buf: Vec<u8> = Vec::new();
    let read = async {
        while let Some(chunk) = body.next().await {
            let chunk = chunk.map_err(|e| FeedError::Camera(without_url(e)))?;
            buf.extend_from_slice(&chunk);
            if let Some(start) = buf.windows(2).position(|w| w == [0xff, 0xd8])
                && let Some(end) = buf[start + 2..].windows(2).position(|w| w == [0xff, 0xd9])
            {
                return Ok(Bytes::copy_from_slice(&buf[start..start + 2 + end + 2]));
            }
            if buf.len() > 4 << 20 {
                break;
            }
        }
        Err(FeedError::Camera("SimpliSafe's picture didn't come".into()))
    };
    tokio::time::timeout(Duration::from_secs(10), read)
        .await
        .map_err(|_| FeedError::Camera("SimpliSafe's picture didn't come in time".into()))?
}

/// A playing FLV live view.
pub struct FlvStream {
    body: BoxStream<'static, Result<Bytes, reqwest::Error>>,
    demux: Demuxer,
    queue: VecDeque<Unit>,
    label: String,
}

impl FlvStream {
    /// Asks SimpliSafe's media server for `camera`'s live view.
    pub async fn start(account: Arc<Account>, http: reqwest::Client, camera: &Camera) -> Result<Self, FeedError> {
        let mut url = account
            .endpoints()
            .media
            .join(&format!("{}/flv", camera.uuid))
            .map_err(|_| FeedError::Camera("the camera's live view address".into()))?;
        url.query_pairs_mut()
            .append_pair("x", &WIDTH.to_string())
            .append_pair("audioEncoding", "AAC");
        let mut tried = 0;
        let r = loop {
            let access = account.access_token().await.map_err(|e| feed_error(ApiError::Auth(e)))?;
            let r = http
                .get(url.clone())
                .bearer_auth(&access)
                .send()
                .await
                .map_err(|e| FeedError::CloudDown(format!("SimpliSafe's media server: {}", without_url(e))))?;
            match r.status().as_u16() {
                // An expired token: one refresh, then again.
                401 if tried == 0 => {
                    tried += 1;
                    account.forget(&access);
                }
                401 => return Err(FeedError::Refused),
                // SimpliSafe's gateway turning the hub away for now.
                403 | 429 => return Err(feed_error(ApiError::Slow)),
                404 => return Err(FeedError::Camera("SimpliSafe has no live view of this camera".into())),
                // A battery camera asleep, or the shutter closed: not now.
                409 | 423 => return Err(FeedError::Camera("SimpliSafe says the camera can't stream now".into())),
                s if s >= 500 => return Err(FeedError::CloudDown(format!("SimpliSafe's media server answered {s}"))),
                s if !(200..300).contains(&s) => return Err(FeedError::Camera(format!("SimpliSafe's media server answered {s}"))),
                _ => break r,
            }
        };
        info!(camera = %short(&camera.uuid), "SimpliSafe's live view: FLV");
        Ok(Self {
            body: r.bytes_stream().boxed(),
            demux: Demuxer::new(),
            queue: VecDeque::new(),
            label: short(&camera.uuid).to_string(),
        })
    }
}

/// A camera's uuid, short enough for a log.
pub fn short(uuid: &str) -> &str {
    &uuid[..uuid.len().min(8)]
}

#[async_trait]
impl MakerStream for FlvStream {
    async fn next(&mut self) -> Result<Unit, FeedError> {
        loop {
            if let Some(u) = self.queue.pop_front() {
                return Ok(u);
            }
            match self.body.next().await {
                Some(Ok(chunk)) => {
                    let units = self
                        .demux
                        .push(&chunk)
                        .map_err(|e| FeedError::Camera(format!("SimpliSafe's live view: {e}")))?;
                    self.queue.extend(units);
                }
                Some(Err(e)) => return Err(FeedError::Camera(format!("SimpliSafe's live view: {}", without_url(e)))),
                None => return Err(FeedError::Camera("SimpliSafe ended the live view".into())),
            }
        }
    }

    async fn end(self: Box<Self>) {
        // Dropping the response closes the connection: that ends it.
        debug!(camera = %self.label, skipped = self.demux.skipped, "SimpliSafe's live view closed");
    }
}
