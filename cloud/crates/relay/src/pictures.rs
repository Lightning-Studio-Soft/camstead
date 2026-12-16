//! Alert pictures (`contracts/push.md` → Pictures, ADR 0019). A hub leaves
//! an event's snapshot here, sealed with a key that only its push carries
//! (end-to-end encrypted to each phone); the phone fetches it by id. The
//! helper holds bytes it can't open, for an hour.
//!
//! - `PUT /v1/relay/pictures/{id}`: hub-signed ([`hub_auth::verify_with`],
//!   `camstead_alerts::picture::signing_input`), `{"picture": "<base64url>"}`.
//!   Once per id: another hub gets `409`, the same hub's retry `204`.
//! - `GET /v1/relay/pictures/{id}`: `{"picture": "<base64url>"}`, or `404`
//!   until it's there and after it expires. No auth: the id is 128 random
//!   bits and the bytes are sealed.
//!
//! Stores: a folder for the self-hosted helper, memory for tests; Camstead
//! cloud keeps them in DynamoDB (`camstead_aws::DdbPictures`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
/// How long a picture is kept (seconds); every store expires it then.
pub use camstead_alerts::picture::TTL_SECS;
use camstead_alerts::picture::{MAX_SEALED, signing_input, valid_id};
use camstead_platform::body::json;
use camstead_platform::clock::Clock;
use camstead_platform::error::ApiError;
use camstead_platform::rate_limit::RateLimiter;
use camstead_platform::router::no_content;
use camstead_platform::{Ctx, Response, Router};
use camstead_rendezvous::HubKeys;
use serde::{Deserialize, Serialize};

use crate::hub_auth;

/// A sealed picture, as stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredPicture {
    pub hub_id: String,
    /// base64url of the sealed bytes.
    pub picture: String,
    /// Unix seconds.
    pub expires_at: i64,
}

/// What `put` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Put {
    Stored,
    /// This hub already left it (a retry).
    Again,
    /// Another hub's.
    Taken,
}

#[async_trait]
pub trait PictureStore: Send + Sync {
    async fn put(&self, id: &str, picture: &StoredPicture) -> Result<Put, ApiError>;
    /// Only while it hasn't expired at `now`.
    async fn get(&self, id: &str, now: i64) -> Result<Option<StoredPicture>, ApiError>;
}

fn put_over(old: Option<&StoredPicture>, new: &StoredPicture, now: i64) -> Put {
    match old {
        Some(o) if o.expires_at > now && o.hub_id != new.hub_id => Put::Taken,
        Some(o) if o.expires_at > now => Put::Again,
        _ => Put::Stored,
    }
}

#[derive(Default)]
pub struct MemoryPictures {
    pictures: Mutex<HashMap<String, StoredPicture>>,
}

impl MemoryPictures {
    pub fn new() -> Self {
        Self::default()
    }
}

fn poisoned<T>(_: T) -> ApiError {
    ApiError::internal("pictures lock")
}

#[async_trait]
impl PictureStore for MemoryPictures {
    async fn put(&self, id: &str, picture: &StoredPicture) -> Result<Put, ApiError> {
        let mut all = self.pictures.lock().map_err(poisoned)?;
        let now = picture.expires_at - TTL_SECS;
        all.retain(|_, p| p.expires_at > now);
        let done = put_over(all.get(id), picture, now);
        if done == Put::Stored {
            all.insert(id.to_string(), picture.clone());
        }
        Ok(done)
    }

    async fn get(&self, id: &str, now: i64) -> Result<Option<StoredPicture>, ApiError> {
        let all = self.pictures.lock().map_err(poisoned)?;
        Ok(all.get(id).filter(|p| p.expires_at > now).cloned())
    }
}

/// The self-hosted helper: one JSON file per picture in `dir`; expired ones
/// go when the next picture comes.
pub struct FilePictures {
    dir: PathBuf,
    turn: Mutex<()>,
}

impl FilePictures {
    pub fn new(dir: impl Into<PathBuf>) -> std::io::Result<Self> {
        let dir = dir.into();
        std::fs::create_dir_all(&dir)?;
        Ok(Self {
            dir,
            turn: Mutex::new(()),
        })
    }

    fn path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    fn read(&self, id: &str) -> Option<StoredPicture> {
        let raw = std::fs::read(self.path(id)).ok()?;
        serde_json::from_slice(&raw).ok()
    }

    fn sweep(&self, now: i64) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return;
        };
        for e in entries.flatten() {
            let path = e.path();
            let id = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            if self.read(id).is_none_or(|p| p.expires_at <= now) {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
}

#[async_trait]
impl PictureStore for FilePictures {
    async fn put(&self, id: &str, picture: &StoredPicture) -> Result<Put, ApiError> {
        // Ids are checked by the route; this is a second guard for the path.
        if !valid_id(id) {
            return Err(ApiError::bad_request("Invalid picture id"));
        }
        let _turn = self.turn.lock().map_err(poisoned)?;
        let now = picture.expires_at - TTL_SECS;
        self.sweep(now);
        let done = put_over(self.read(id).as_ref(), picture, now);
        if done == Put::Stored {
            let raw = serde_json::to_vec(picture).map_err(ApiError::internal)?;
            let tmp = self.dir.join(format!("{id}.tmp"));
            std::fs::write(&tmp, raw)
                .and_then(|()| std::fs::rename(&tmp, self.path(id)))
                .map_err(|e| ApiError::internal(format!("picture: {e}")))?;
        }
        Ok(done)
    }

    async fn get(&self, id: &str, now: i64) -> Result<Option<StoredPicture>, ApiError> {
        if !valid_id(id) {
            return Ok(None);
        }
        Ok(self.read(id).filter(|p| p.expires_at > now))
    }
}

pub struct PictureLimits {
    /// Pictures a hub leaves (one per alert, like pushes).
    pub per_minute: u32,
    pub per_day: u32,
    /// With the owner's higher alert limits (Plus, like pushes).
    pub plus_per_minute: u32,
    pub plus_per_day: u32,
    /// Fetches per source address.
    pub get_per_ip_minute: u32,
    pub timestamp_window_secs: i64,
}

impl Default for PictureLimits {
    fn default() -> Self {
        Self {
            per_minute: 20,
            per_day: 500,
            plus_per_minute: 60,
            plus_per_day: 5000,
            get_per_ip_minute: 300,
            timestamp_window_secs: hub_auth::DEFAULT_WINDOW_SECS,
        }
    }
}

pub struct PicturesState {
    pub pictures: Arc<dyn PictureStore>,
    pub hub_keys: Arc<dyn HubKeys>,
    pub rate: RateLimiter,
    pub clock: Arc<dyn Clock>,
    pub limits: PictureLimits,
    /// Higher limits for Plus owners; `None` on the self-hosted helper.
    pub plans: Option<Arc<camstead_plans::HubPlans>>,
}

type C = Ctx<PicturesState>;

/// The body both ways.
#[derive(Debug, Serialize, Deserialize)]
pub struct PictureBody {
    pub picture: String,
}

pub fn router(state: Arc<PicturesState>) -> Router<PicturesState> {
    Router::new(state)
        // base64url of the largest sealed picture, and the JSON around it.
        .put("/v1/relay/pictures/{id}", leave)
        .limit(MAX_SEALED * 4 / 3 + 1024)
        .get("/v1/relay/pictures/{id}", fetch)
}

async fn leave(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let now = st.clock.now_secs();
    let id = ctx.param("id")?.to_string();
    if !valid_id(&id) {
        return Err(ApiError::bad_request("Invalid picture id"));
    }
    let body = ctx.req.body();
    let hub_id = hub_auth::verify_with(
        st.hub_keys.as_ref(),
        ctx.headers(),
        now,
        st.limits.timestamp_window_secs,
        |ts| signing_input(ts, &id, body),
    )
    .await?;
    let req: PictureBody = ctx.json()?;
    let sealed = camstead_platform::ed25519::decode_b64url(&req.picture)
        .ok_or_else(|| ApiError::bad_request("Invalid picture"))?;
    if sealed.len() < 12 + 16 || sealed.len() > MAX_SEALED {
        return Err(ApiError::bad_request("Invalid picture"));
    }
    let (per_minute, per_day) = if crate::push::higher_limits(st.plans.as_deref(), &hub_id).await {
        (st.limits.plus_per_minute, st.limits.plus_per_day)
    } else {
        (st.limits.per_minute, st.limits.per_day)
    };
    st.rate
        .hit("pictures_minute", &hub_id, per_minute, 60, now)
        .await?;
    st.rate
        .hit("pictures_day", &hub_id, per_day, 86_400, now)
        .await?;
    let stored = StoredPicture {
        hub_id: hub_id.clone(),
        picture: req.picture,
        expires_at: now + TTL_SECS,
    };
    match st.pictures.put(&id, &stored).await? {
        Put::Stored | Put::Again => {
            tracing::info!(hub = %hub_id, bytes = sealed.len(), "picture left");
            no_content()
        }
        Put::Taken => Err(ApiError::conflict()),
    }
}

async fn fetch(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let now = st.clock.now_secs();
    st.rate
        .hit(
            "pictures_get_ip",
            ctx.source_ip(),
            st.limits.get_per_ip_minute,
            60,
            now,
        )
        .await?;
    let id = ctx.param("id")?;
    if !valid_id(id) {
        return Err(ApiError::not_found());
    }
    let p = st
        .pictures
        .get(id, now)
        .await?
        .ok_or_else(ApiError::not_found)?;
    json(&PictureBody { picture: p.picture })
}
