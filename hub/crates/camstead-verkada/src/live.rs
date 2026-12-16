//! A camera's live video through Verkada's Streaming API (ADR 0073):
//!
//! - the organization's streaming token ([`Account::streaming_token`]);
//! - `GET /stream/cameras/v1/footage/stream/stream.m3u8` with `org_id`,
//!   `camera_id`, `jwt`, `start_time=0&end_time=0` (live), `resolution`
//!   (`high_res` for the main stream, `low_res` for the sub) and `codec`:
//!   `h264` asked first (every viewer plays it), then Verkada's own `hevc`
//!   when that fails;
//! - the playlist's init segment and segments (fMP4), and keys if any,
//!   fetched from the same address with what Verkada pre-loads in their
//!   links, the organization, camera and token added when a link leaves
//!   them out (as Verkada's examples rewrite them).
//!
//! The token goes only to Verkada's API address (`Cloud::base`); a link to
//! another of Verkada's hosts is fetched without it, and a link anywhere
//! else is refused. Verkada answers its stream's errors with `500` and a
//! message: one that names authentication is a lapsed token (a new one is
//! asked, once), the others the stream's end. Nothing is sent to Verkada
//! when the stream ends: an HLS reader just stops.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use bytes::Bytes;
use camstead_cloudkeys::FeedError;
use camstead_cloudkeys::feed::{Unit, UnitSource};
use camstead_cloudkeys::hls::{FetchError, HlsFetch, HlsStream, Timing, Variant};
use camstead_cloudkeys::session::MakerStream;
use tracing::{debug, info};
use url::Url;

use crate::auth::{Account, ApiError, without_url};

/// The playlist's path under the API.
pub const STREAM_PATH: &str = "stream/cameras/v1/footage/stream/stream.m3u8";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    High,
    Low,
}

impl Resolution {
    fn as_str(self) -> &'static str {
        match self {
            Self::High => "high_res",
            Self::Low => "low_res",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    H264,
    Hevc,
}

impl Codec {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::H264 => "h264",
            Self::Hevc => "hevc",
        }
    }
}

/// What Verkada's errors mean to a feed.
pub fn feed_error(e: ApiError) -> FeedError {
    match e {
        ApiError::Auth(_) => FeedError::Refused,
        ApiError::Offline(m) => FeedError::CloudDown(m),
        ApiError::Slow => FeedError::CloudDown("Verkada asks the hub to slow down".into()),
        e @ ApiError::Permission(_) => FeedError::Unsupported(e.to_string()),
        ApiError::NotFound => FeedError::Camera("Verkada has no stream for this camera".into()),
        e => FeedError::Camera(e.to_string()),
    }
}

/// Hosts of Verkada's own a playlist may name (fetched without the token).
fn verkadas(url: &Url) -> bool {
    url.scheme() == "https"
        && url.host_str().is_some_and(|h| {
            let h = h.to_ascii_lowercase();
            ["verkada.com", "verkadagov.com"]
                .iter()
                .any(|d| h == *d || h.ends_with(&format!(".{d}")))
        })
}

/// How one camera's stream reaches Verkada.
pub struct Fetch {
    account: Arc<Account>,
    camera: String,
    resolution: Resolution,
    codec: Codec,
    /// Links to other hosts than the API's: only Verkada's real ones.
    others: bool,
    /// The streaming token this stream's playlist was last asked with.
    jwt: Mutex<Option<String>>,
}

impl Fetch {
    pub fn new(account: Arc<Account>, camera: &str, resolution: Resolution, codec: Codec, others: bool) -> Self {
        Self {
            account,
            camera: camera.to_string(),
            resolution,
            codec,
            others,
            jwt: Mutex::new(None),
        }
    }

    fn same_origin(&self, url: &Url) -> bool {
        let base = self.account.base();
        url.scheme() == base.scheme() && url.host_str() == base.host_str() && url.port_or_known_default() == base.port_or_known_default()
    }

    /// The playlist's address with `jwt`.
    pub fn stream_url(&self, jwt: &str) -> Result<Url, FeedError> {
        let mut url = self
            .account
            .url(STREAM_PATH)
            .map_err(|_| FeedError::Camera("Verkada's stream address didn't read".into()))?;
        url.query_pairs_mut()
            .append_pair("org_id", self.account.org())
            .append_pair("camera_id", &self.camera)
            .append_pair("start_time", "0")
            .append_pair("end_time", "0")
            .append_pair("resolution", self.resolution.as_str())
            .append_pair("type", "stream")
            .append_pair("codec", self.codec.as_str())
            .append_pair("jwt", jwt);
        Ok(url)
    }

    /// A link of the playlist on the API's address, with the organization,
    /// camera and token it leaves out.
    async fn completed(&self, url: &Url) -> Result<Url, FetchError> {
        let has = |name: &str| url.query_pairs().any(|(k, v)| k == name && !v.is_empty());
        let mut out = url.clone();
        let missing: Vec<&str> = ["org_id", "camera_id", "jwt"].into_iter().filter(|n| !has(n)).collect();
        if missing.is_empty() {
            return Ok(out);
        }
        let jwt = if missing.contains(&"jwt") {
            Some(
                self.account
                    .streaming_token(None)
                    .await
                    .map_err(|e| FetchError::Failed(feed_error(e)))?,
            )
        } else {
            None
        };
        {
            let mut q = out.query_pairs_mut();
            for name in missing {
                match name {
                    "org_id" => q.append_pair("org_id", self.account.org()),
                    "camera_id" => q.append_pair("camera_id", &self.camera),
                    _ => q.append_pair("jwt", jwt.as_deref().unwrap_or_default()),
                };
            }
        }
        Ok(out)
    }
}

#[async_trait]
impl HlsFetch for Fetch {
    async fn playlist(&self, refresh: bool) -> Result<Url, FeedError> {
        let used = if refresh {
            self.jwt.lock().expect("poisoned").clone()
        } else {
            None
        };
        let jwt = self.account.streaming_token(used.as_deref()).await.map_err(feed_error)?;
        *self.jwt.lock().expect("poisoned") = Some(jwt.clone());
        self.stream_url(&jwt)
    }

    async fn get(&self, url: &Url) -> Result<Bytes, FetchError> {
        let target = if self.same_origin(url) {
            self.completed(url).await?
        } else if self.others && verkadas(url) {
            url.clone()
        } else {
            return Err(FetchError::Failed(FeedError::Unsupported(
                "Verkada's playlist names an address outside Verkada".into(),
            )));
        };
        self.account.slow_now().map_err(|e| FetchError::Failed(feed_error(e)))?;
        let r = self
            .account
            .http()
            .get(target)
            .send()
            .await
            .map_err(|e| FetchError::Failed(FeedError::CloudDown(without_url(e))))?;
        let status = r.status().as_u16();
        match status {
            200..=299 => r
                .bytes()
                .await
                .map_err(|e| FetchError::Failed(FeedError::CloudDown(without_url(e)))),
            401 | 403 => Err(FetchError::Expired),
            404 | 410 => Err(FetchError::Gone),
            408 | 425 => Err(FetchError::NotYet),
            429 => {
                self.account.held_back();
                Err(FetchError::Failed(FeedError::CloudDown("Verkada asks the hub to slow down".into())))
            }
            _ => {
                // Verkada's stream answers its errors with 500 and a message.
                let body = r.text().await.unwrap_or_default().to_ascii_lowercase();
                if body.contains("authentication") || body.contains("token") || body.contains("jwt") {
                    Err(FetchError::Expired)
                } else if body.contains("m4s") || body.contains("segment") {
                    // A segment Verkada can't hand out yet.
                    Err(FetchError::NotYet)
                } else {
                    Err(FetchError::Failed(FeedError::Camera(format!("Verkada's stream answered {status}"))))
                }
            }
        }
    }
}

/// A camera's live HLS as a maker session's stream.
pub struct Live {
    hls: HlsStream,
}

#[async_trait]
impl MakerStream for Live {
    async fn next(&mut self) -> Result<Unit, FeedError> {
        self.hls.next().await
    }

    /// An HLS stream ends when the hub stops reading: Verkada is told
    /// nothing.
    async fn end(self: Box<Self>) {}
}

/// The codec that worked last for each camera and resolution, tried first.
#[derive(Default)]
pub struct Codecs(Mutex<std::collections::HashMap<(String, bool), Codec>>);

impl Codecs {
    fn get(&self, camera: &str, res: Resolution) -> Option<Codec> {
        self.0
            .lock()
            .expect("poisoned")
            .get(&(camera.to_string(), res == Resolution::High))
            .copied()
    }

    fn set(&self, camera: &str, res: Resolution, codec: Codec) {
        self.0
            .lock()
            .expect("poisoned")
            .insert((camera.to_string(), res == Resolution::High), codec);
    }
}

/// Starts the camera's live HLS: H.264 asked first, Verkada's HEVC if that
/// fails (a refusal or Verkada's cloud down isn't tried twice).
pub async fn start(
    account: Arc<Account>,
    camera: &str,
    resolution: Resolution,
    timing: Timing,
    others: bool,
    codecs: &Codecs,
) -> Result<Live, FeedError> {
    let order = match codecs.get(camera, resolution) {
        Some(Codec::Hevc) => [Codec::Hevc, Codec::H264],
        _ => [Codec::H264, Codec::Hevc],
    };
    let mut last = None;
    for codec in order {
        let fetch = Arc::new(Fetch::new(Arc::clone(&account), camera, resolution, codec, others));
        match HlsStream::open(fetch as Arc<dyn HlsFetch>, Variant::Highest, timing).await {
            Ok(hls) => {
                info!(
                    resolution = resolution.as_str(),
                    codec = codec.as_str(),
                    "a Verkada camera's live video comes through Verkada's cloud"
                );
                codecs.set(camera, resolution, codec);
                return Ok(Live { hls });
            }
            Err(e @ (FeedError::Refused | FeedError::CloudDown(_))) => return Err(e),
            Err(e) => {
                debug!(codec = codec.as_str(), "Verkada's {} stream didn't open: {e}", codec.as_str());
                last = Some(e);
            }
        }
    }
    Err(last.unwrap_or_else(|| FeedError::Camera("Verkada has no stream for this camera".into())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Region;

    fn fetch(base: &str) -> Fetch {
        let a = Account::new(reqwest::Client::new(), Url::parse(base).unwrap(), "org-1", Region::Us, "key", None);
        Fetch::new(a, "cam-1", Resolution::High, Codec::H264, true)
    }

    #[test]
    fn the_stream_address() {
        let f = fetch("https://api.verkada.com/");
        let u = f.stream_url("j.w.t").unwrap();
        assert_eq!(u.path(), "/stream/cameras/v1/footage/stream/stream.m3u8");
        let q: Vec<(String, String)> = u.query_pairs().map(|(k, v)| (k.into(), v.into())).collect();
        for (k, v) in [
            ("org_id", "org-1"),
            ("camera_id", "cam-1"),
            ("start_time", "0"),
            ("end_time", "0"),
            ("resolution", "high_res"),
            ("type", "stream"),
            ("codec", "h264"),
            ("jwt", "j.w.t"),
        ] {
            assert!(q.contains(&(k.into(), v.into())), "{k}");
        }
        assert!(f.same_origin(&Url::parse("https://api.verkada.com/stream/x?file=a.m4s").unwrap()));
        assert!(!f.same_origin(&Url::parse("https://api.eu.verkada.com/stream/x").unwrap()));
        assert!(!f.same_origin(&Url::parse("http://api.verkada.com/stream/x").unwrap()));
        assert!(verkadas(&Url::parse("https://vstream.command.verkada.com/a.m4s").unwrap()));
        assert!(!verkadas(&Url::parse("https://verkada.com.evil.test/a.m4s").unwrap()));
        assert!(!verkadas(&Url::parse("http://x.verkada.com/a.m4s").unwrap()));
    }

    #[tokio::test]
    async fn a_link_gets_what_it_leaves_out_and_keeps_what_it_has() {
        let f = fetch("https://api.verkada.com/");
        let u = Url::parse(
            "https://api.verkada.com/stream/cameras/v1/footage/stream/stream.m3u8?file=seg1.m4s&jwt=given&org_id=org-1&camera_id=cam-1",
        )
        .unwrap();
        assert_eq!(f.completed(&u).await.unwrap(), u, "nothing to add, nothing asked of Verkada");
        let u = Url::parse("https://api.verkada.com/stream/cameras/v1/footage/stream/stream.m3u8?file=seg1.m4s&jwt=given").unwrap();
        let c = f.completed(&u).await.unwrap();
        let q: Vec<(String, String)> = c.query_pairs().map(|(k, v)| (k.into(), v.into())).collect();
        assert!(q.contains(&("org_id".into(), "org-1".into())) && q.contains(&("camera_id".into(), "cam-1".into())));
        assert_eq!(q.iter().filter(|(k, _)| k == "jwt").count(), 1);
    }

    #[tokio::test]
    async fn a_link_elsewhere_is_refused() {
        let f = fetch("http://127.0.0.1:9/");
        let e = f.get(&Url::parse("https://cdn.example.test/seg.m4s").unwrap()).await.unwrap_err();
        assert!(matches!(e, FetchError::Failed(FeedError::Unsupported(_))));
    }
}
