//! One Flussonic Media Server's HTTP API (`/streamer/api/v3`, Basic auth
//! with a login from its config: `view_auth` reads, `edit_auth` writes;
//! the hub only reads): its streams, a page at a time; its episodes (motion
//! and the detectors' events), long-polled; a stream's preview picture.
//!
//! **A refused login is sent once**, then held 30 minutes for that server
//! and user (`camstead_bridge::Guard`). The probe asks the streams without
//! a login: Flussonic answers `401` there (or `200` with auth off).
//!
//! Facts from Flussonic's API reference (its OpenAPI documents).

use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use bytes::Bytes;
use camstead_bridge::{Endpoint, Guard, Trust, login_key};
use camstead_core::api::Detection;
use camstead_core::driver::DriverError;
use reqwest::StatusCode;
use reqwest::header::AUTHORIZATION;
use serde_json::Value;
use tracing::{debug, info};

/// How long things take; tests shorten them.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub request: Duration,
    pub hold: Duration,
    /// An episode's long poll (Flussonic's `poll_timeout`).
    pub poll: Duration,
    /// How long the stream list answers for.
    pub streams_fresh: Duration,
    pub pulse: Duration,
    pub event_ttl: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            request: Duration::from_secs(10),
            hold: camstead_bridge::guard::HOLD,
            poll: Duration::from_secs(25),
            streams_fresh: Duration::from_secs(30),
            pulse: Duration::from_secs(5),
            event_ttl: Duration::from_secs(10 * 60),
        }
    }
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("Flussonic refused the login")]
    Refused,
    #[error("Flussonic refused this login; {0}")]
    Held(String),
    #[error("Flussonic's certificate changed since its streams were added; add them again")]
    CertChanged,
    #[error("nothing answers at that address")]
    Unreachable,
    #[error("Flussonic unreachable: {0}")]
    Offline(String),
    #[error("Flussonic doesn't have that ({0})")]
    NotFound(String),
    #[error("Flussonic answered {0}")]
    Status(u16),
    #[error("unexpected answer: {0}")]
    Bad(String),
}

impl Error {
    pub fn is_auth(&self) -> bool {
        matches!(self, Error::Refused | Error::Held(_))
    }
}

impl From<Error> for DriverError {
    fn from(e: Error) -> Self {
        match e {
            Error::Refused | Error::Held(_) => DriverError::AuthFailed,
            e @ (Error::CertChanged | Error::Unreachable | Error::Offline(_) | Error::NotFound(_) | Error::Status(_)) => {
                DriverError::Offline(e.to_string())
            }
            e @ Error::Bad(_) => DriverError::Other(e.to_string()),
        }
    }
}

/// One of the server's streams.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stream {
    /// Its name: the playback path.
    pub name: String,
    pub title: Option<String>,
    pub disabled: bool,
    /// `stats.alive`: frames came lately.
    pub alive: bool,
    /// `stats.media_info.tracks`: the first video's codec and size, whether
    /// a sound track is there.
    pub video: Option<(String, u32, u32)>,
    pub audio: Option<String>,
}

impl Stream {
    /// The name the owner sees: its title, else its name.
    pub fn label(&self) -> String {
        self.title
            .clone()
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| self.name.clone())
    }
}

/// A stream from the API's JSON.
pub fn stream_of(v: &Value) -> Option<Stream> {
    let name = v["name"].as_str().filter(|n| !n.is_empty())?.to_string();
    let tracks = v["stats"]["media_info"]["tracks"].as_array().cloned().unwrap_or_default();
    let video = tracks.iter().find(|t| t["content"] == "video").map(|t| {
        (
            t["codec"].as_str().unwrap_or("h264").to_ascii_lowercase(),
            t["width"].as_u64().and_then(|w| u32::try_from(w).ok()).unwrap_or(0),
            t["height"].as_u64().and_then(|h| u32::try_from(h).ok()).unwrap_or(0),
        )
    });
    let audio = tracks
        .iter()
        .find(|t| t["content"] == "audio")
        .map(|t| t["codec"].as_str().unwrap_or("aac").to_ascii_lowercase());
    Some(Stream {
        name,
        title: v["title"].as_str().map(str::to_string),
        disabled: v["disabled"].as_bool().unwrap_or(false),
        alive: v["stats"]["alive"].as_bool().unwrap_or(false),
        video,
        audio,
    })
}

/// One of the server's episodes: motion, a face, a vehicle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Episode {
    pub id: String,
    pub media: String,
    pub kinds: Vec<Detection>,
    pub open: bool,
    /// `updated_at`, milliseconds.
    pub updated_at: i64,
}

/// What an episode's type is, for the hub.
pub fn kinds_of(episode_type: &str) -> Vec<Detection> {
    match episode_type.to_ascii_lowercase().as_str() {
        "face" | "person" | "human" => vec![Detection::Person],
        "vehicle" | "car" | "plate" | "license_plate" => vec![Detection::Vehicle],
        _ => vec![Detection::Motion],
    }
}

pub fn episode_of(v: &Value) -> Option<Episode> {
    let id = match &v["episode_id"] {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    Some(Episode {
        id,
        media: v["media"].as_str()?.to_string(),
        kinds: kinds_of(v["episode_type"].as_str().unwrap_or("motion")),
        open: v["closed_at"].is_null(),
        updated_at: v["updated_at"].as_i64().unwrap_or(0),
    })
}

/// One Flussonic, shared by its streams.
pub struct Server {
    endpoint: Endpoint,
    auth: String,
    key: String,
    trust: Trust,
    tls: Arc<rustls::ClientConfig>,
    http: reqwest::Client,
    /// The episodes' long poll waits longer than a request.
    poll_http: reqwest::Client,
    guard: Arc<Guard>,
    timing: Timing,
    streams: tokio::sync::Mutex<Option<(tokio::time::Instant, Vec<Stream>)>>,
}

impl std::fmt::Debug for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Server")
            .field("base", &self.endpoint.base())
            .finish_non_exhaustive()
    }
}

impl Server {
    pub fn new(endpoint: Endpoint, user: &str, password: &str, trust: Trust, guard: Arc<Guard>, timing: Timing) -> Result<Self, Error> {
        let tls = Arc::new(trust.client_config().map_err(Error::Bad)?);
        let http = camstead_bridge::http_client(&trust, timing.request).map_err(Error::Bad)?;
        let poll_http = camstead_bridge::http_client(&trust, timing.poll + timing.request).map_err(Error::Bad)?;
        let auth = format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(format!("{user}:{password}"))
        );
        Ok(Self {
            key: login_key(&format!("{}://{}", endpoint.scheme.as_str(), endpoint.keep()), user, password),
            endpoint,
            auth,
            trust,
            tls,
            http,
            poll_http,
            guard,
            timing,
            streams: tokio::sync::Mutex::new(None),
        })
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    pub fn trust(&self) -> &Trust {
        &self.trust
    }

    pub fn tls(&self) -> Arc<rustls::ClientConfig> {
        Arc::clone(&self.tls)
    }

    pub fn timing(&self) -> Timing {
        self.timing
    }

    /// The login, as a header (the WebSocket and pictures carry it too).
    pub fn authorization(&self) -> &str {
        &self.auth
    }

    fn transport(&self, e: &reqwest::Error) -> Error {
        if self.trust.refused() {
            Error::CertChanged
        } else if e.is_connect() {
            Error::Unreachable
        } else {
            Error::Offline(camstead_bridge::transport_error(e))
        }
    }

    /// A GET with the login; a refusal is held.
    async fn get(&self, http: &reqwest::Client, path: &str, query: &[(&str, String)]) -> Result<Bytes, Error> {
        self.guard.check(&self.key).map_err(|h| Error::Held(h.to_string()))?;
        let resp = http
            .get(format!("{}{path}", self.endpoint.base()))
            .query(query)
            .header(AUTHORIZATION, &self.auth)
            .send()
            .await
            .map_err(|e| self.transport(&e))?;
        let status = resp.status();
        debug!(flussonic = %self.endpoint.base(), path, status = status.as_u16(), "Flussonic API");
        match status {
            s if s.is_success() => {
                self.guard.accepted(&self.key);
                resp.bytes().await.map_err(|e| self.transport(&e))
            }
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                info!(flussonic = %self.endpoint.base(), "Flussonic refused the login; not sending it again for 30 minutes");
                self.guard.refuse(&self.key);
                Err(Error::Refused)
            }
            StatusCode::NOT_FOUND => Err(Error::NotFound(path.to_string())),
            s => Err(Error::Status(s.as_u16())),
        }
    }

    /// Every stream, a page of 100 at a time, sorted by name (cached for
    /// `streams_fresh`). The first call is the login's one try.
    pub async fn streams(&self) -> Result<Vec<Stream>, Error> {
        let mut cached = self.streams.lock().await;
        if let Some((at, s)) = cached.as_ref()
            && at.elapsed() < self.timing.streams_fresh
        {
            return Ok(s.clone());
        }
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..100 {
            let mut q = vec![("select", "name,title,disabled,stats".to_string()), ("limit", "100".to_string())];
            if let Some(c) = &cursor {
                q.push(("cursor", c.clone()));
            }
            let body = self.get(&self.http, "/streamer/api/v3/streams", &q).await?;
            let v: Value = serde_json::from_slice(&body).map_err(|_| Error::Bad("the stream list isn't JSON".into()))?;
            out.extend(v["streams"].as_array().into_iter().flatten().filter_map(stream_of));
            cursor = v["next"].as_str().filter(|n| !n.is_empty()).map(str::to_string);
            if cursor.is_none() {
                break;
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out.dedup_by(|a, b| a.name == b.name);
        *cached = Some((tokio::time::Instant::now(), out.clone()));
        Ok(out)
    }

    /// Episodes of `media` updated after `since` (ms), waiting up to the
    /// long poll for one.
    pub async fn episodes(&self, media: &str, since: i64) -> Result<Vec<Episode>, Error> {
        let q = vec![
            ("media", media.to_string()),
            ("updated_at_gt", since.to_string()),
            ("poll_timeout", self.timing.poll.as_secs().max(1).to_string()),
            ("limit", "50".to_string()),
        ];
        let body = self.get(&self.poll_http, "/streamer/api/v3/episodes", &q).await?;
        let v: Value = serde_json::from_slice(&body).map_err(|_| Error::Bad("the episodes aren't JSON".into()))?;
        Ok(v["episodes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(episode_of)
            .filter(|e| e.media == media)
            .collect())
    }

    /// The stream's preview (thumbnails must be on for it).
    pub async fn preview(&self, name: &str) -> Result<Bytes, Error> {
        let jpeg = self.get(&self.http, &format!("/{}/preview.jpg", path_of(name)), &[]).await?;
        if !jpeg.starts_with(&[0xff, 0xd8]) {
            return Err(Error::Bad("the preview isn't a JPEG".into()));
        }
        Ok(jpeg)
    }
}

/// A stream's name as a path: each part escaped, its slashes kept.
pub fn path_of(name: &str) -> String {
    name.split('/')
        .map(|p| percent_encoding::utf8_percent_encode(p, percent_encoding::NON_ALPHANUMERIC).to_string())
        .collect::<Vec<_>>()
        .join("/")
}

/// Whether a Flussonic answers at `ep` without a login: its stream list
/// answers `401` (or `200` with its auth off), never `404`.
pub async fn hello(ep: &Endpoint, trust: &Trust, timeout: Duration) -> Result<(), String> {
    let http = camstead_bridge::http_client(trust, timeout)?;
    let resp = http
        .get(format!("{}/streamer/api/v3/streams", ep.base()))
        .query(&[("limit", "1")])
        .send()
        .await
        .map_err(|e| camstead_bridge::transport_error(&e))?;
    let flussonic_header = resp
        .headers()
        .get("server")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|s| s.to_ascii_lowercase().contains("flussonic"));
    match resp.status().as_u16() {
        200 | 401 | 403 => Ok(()),
        _ if flussonic_header => Ok(()),
        s => Err(format!("its stream list answered {s}: not a Flussonic")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn streams_and_episodes_as_the_api_has_them() {
        let s = stream_of(&json!({
            "name": "cam/front", "title": "Front door", "disabled": false,
            "stats": { "alive": true, "media_info": { "tracks": [
                { "track_id": "v1", "content": "video", "codec": "h264", "width": 1920, "height": 1080 },
                { "track_id": "a1", "content": "audio", "codec": "aac" }
            ] } }
        }))
        .unwrap();
        assert_eq!(
            (s.label(), s.alive, s.video.clone()),
            ("Front door".into(), true, Some(("h264".into(), 1920, 1080)))
        );
        assert_eq!(s.audio.as_deref(), Some("aac"));
        let bare = stream_of(&json!({ "name": "yard" })).unwrap();
        assert_eq!((bare.label(), bare.alive, bare.video), ("yard".into(), false, None));
        assert!(stream_of(&json!({ "title": "no name" })).is_none());
        let e = episode_of(&json!({ "episode_id": 42, "media": "yard", "episode_type": "face", "updated_at": 1000, "closed_at": null }))
            .unwrap();
        assert_eq!((e.id.as_str(), e.open, e.kinds.clone()), ("42", true, vec![Detection::Person]));
        assert_eq!(kinds_of("motion"), [Detection::Motion]);
        assert_eq!(kinds_of("vehicle"), [Detection::Vehicle]);
        assert_eq!(path_of("cam/front door"), "cam/front%20door");
    }
}
