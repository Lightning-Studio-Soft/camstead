//! Camstead cloud as the server's [`Accounts`] and [`Sink`] (ADR 0034).
//!
//! Each login is checked with the cloud (`POST /v1/recording/ftps/auth`,
//! the server's token): it answers the camera's plan stream and credentials
//! for that stream's prefix only, so this server never holds the bucket's
//! key, and a lapsed plan refuses uploads at the camera's next login.
//! Cameras log in for every upload, which also renews the credentials.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use camstead_core::clock::Clock;
use camstead_core::recording::{CloudClipKind, FtpsAuth, FtpsAuthRequest, RecordWhat, RecordingCredentials, RecordingStorage};
use chrono::{DateTime, Duration, Utc};
use object_store::aws::AmazonS3Builder;
use object_store::path::Path as Key;
use object_store::{ObjectStore, ObjectStoreExt, PutPayload};

use crate::bucket::clip_key;
use crate::{Accounts, IngestCamera, Sink, Upload, UploadKind, names};

pub const AUTH_PATH: &str = "/v1/recording/ftps/auth";
/// A login's answer is used this long at most (less when its credentials
/// end sooner).
const SESSION: Duration = Duration::minutes(30);
/// Credentials this close to their end aren't used.
const MARGIN: Duration = Duration::minutes(2);

/// Where a camera's uploads go: the store, the clip kind, and the account's
/// public key when its clips are sealed with it (ADR 0035).
type Target = (Arc<dyn ObjectStore>, CloudClipKind, Option<[u8; 32]>);

/// A camera logged in, and where its uploads go.
struct Session {
    camera: IngestCamera,
    target: Option<Target>,
    until: DateTime<Utc>,
}

pub struct Cloud {
    http: reqwest::Client,
    auth_url: String,
    token: String,
    clock: Arc<dyn Clock>,
    sessions: Mutex<HashMap<String, Session>>,
}

impl std::fmt::Debug for Cloud {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cloud").field("auth_url", &self.auth_url).finish_non_exhaustive()
    }
}

impl Cloud {
    /// `cloud_url`: the API's base (`https://api.mycamstead.com`).
    pub fn new(cloud_url: &str, token: impl Into<String>, clock: Arc<dyn Clock>) -> Result<Self, String> {
        let http = camstead_core::tls::http_client_builder()
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            http,
            auth_url: format!("{}{AUTH_PATH}", cloud_url.trim_end_matches('/')),
            token: token.into(),
            clock,
            sessions: Mutex::new(HashMap::new()),
        })
    }

    /// The cloud's answer for a login; `Ok(None)`: not a login.
    async fn ask(&self, user: &str, password: &str) -> Result<Option<FtpsAuth>, String> {
        let body = FtpsAuthRequest {
            user: user.to_string(),
            password: password.to_string(),
        };
        let resp = self
            .http
            .post(&self.auth_url)
            .bearer_auth(&self.token)
            .json(&body)
            .send()
            .await
            .map_err(|e| e.without_url().to_string())?;
        match resp.status() {
            s if s.is_success() => resp.json().await.map(Some).map_err(|e| e.without_url().to_string()),
            reqwest::StatusCode::UNAUTHORIZED => Ok(None),
            s => Err(format!("cloud answered {s}")),
        }
    }

    fn sessions(&self) -> std::sync::MutexGuard<'_, HashMap<String, Session>> {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// What a login's answer allows: its camera, and the store and clip kind its
/// uploads go to (none without an active plan).
fn session(user: &str, auth: FtpsAuth, now: DateTime<Utc>) -> Session {
    let target = match (&auth.stream, &auth.storage, &auth.upload) {
        (Some(stream), Some(storage), Some(creds)) if creds.expires_at - MARGIN > now => s3(storage, creds)
            .map_err(|why| tracing::warn!(camera = %auth.camera_id, "ftps ingest: bad storage: {why}"))
            .ok()
            .map(|store| {
                let kind = match stream.plan.record {
                    RecordWhat::Events => CloudClipKind::Event,
                    RecordWhat::Continuous | RecordWhat::Schedule => CloudClipKind::Continuous,
                };
                (store, kind)
            })
            .and_then(|(store, kind)| match &auth.seal_to {
                None => Some((store, kind, None)),
                // An account that asked for its key gets nothing stored plain.
                Some(to) => match camstead_clipseal::decode_key(&to.public_key) {
                    Ok(public) => Some((store, kind, Some(public))),
                    Err(_) => {
                        tracing::warn!(camera = %auth.camera_id, "ftps ingest: the account's clip key isn't a key");
                        None
                    }
                },
            }),
        _ => None,
    };
    let until = auth
        .upload
        .as_ref()
        .map_or(now + SESSION, |c| (c.expires_at - MARGIN).min(now + SESSION));
    Session {
        camera: IngestCamera {
            user: user.to_string(),
            hub_id: auth.hub_id,
            camera_id: auth.camera_id,
            prefix: target.as_ref().and(auth.stream.map(|s| s.prefix)),
        },
        target,
        until,
    }
}

/// The bucket through the cloud's short-lived credentials, under the cloud's
/// folder (`root`).
fn s3(storage: &RecordingStorage, creds: &RecordingCredentials) -> Result<Arc<dyn ObjectStore>, String> {
    let mut b = AmazonS3Builder::new()
        .with_region(&storage.region)
        .with_bucket_name(&storage.bucket)
        .with_access_key_id(&creds.access_key_id)
        .with_secret_access_key(&creds.secret_access_key)
        .with_virtual_hosted_style_request(false)
        .with_endpoint(&storage.endpoint)
        .with_allow_http(storage.endpoint.starts_with("http://"));
    if let Some(token) = &creds.session_token {
        b = b.with_token(token);
    }
    let store: Arc<dyn ObjectStore> = Arc::new(b.build().map_err(|e| e.to_string())?);
    let root = storage.root.trim_matches('/');
    Ok(if root.is_empty() {
        store
    } else {
        Arc::new(object_store::prefix::PrefixStore::new(store, root))
    })
}

#[async_trait]
impl Accounts for Cloud {
    async fn login(&self, user: &str, password: &str) -> Option<IngestCamera> {
        let auth = match self.ask(user, password).await {
            Ok(Some(auth)) => auth,
            Ok(None) => return None,
            Err(why) => {
                // The camera tries again later.
                tracing::warn!(user = %user, "ftps ingest: the cloud didn't answer: {why}");
                return None;
            }
        };
        let session = session(user, auth, self.clock.now());
        let camera = session.camera.clone();
        let mut sessions = self.sessions();
        let now = self.clock.now();
        sessions.retain(|_, s| s.until > now);
        sessions.insert(user.to_string(), session);
        Some(camera)
    }

    async fn camera(&self, user: &str) -> Option<IngestCamera> {
        self.sessions().get(user).map(|s| s.camera.clone())
    }
}

#[async_trait]
impl Sink for Cloud {
    async fn store(&self, camera: &IngestCamera, upload: Upload) -> Result<(), String> {
        if upload.name.kind != UploadKind::Clip {
            // Pictures are for alerts (ADR 0019), not kept here.
            return Ok(());
        }
        let now = self.clock.now();
        let (store, kind, seal_to) = {
            let sessions = self.sessions();
            let session = sessions.get(&camera.user).ok_or("not logged in")?;
            if session.until <= now {
                return Err("credentials ended; log in again".into());
            }
            session.target.clone().ok_or("no cloud recording plan for this camera")?
        };
        let prefix = camera.prefix.as_deref().ok_or("no cloud recording plan for this camera")?;
        let key = clip_key(now, prefix, names::mp4_duration_ms(&upload.bytes), kind, seal_to.is_some());
        // Sealed as it arrives: the plain video stays in this process's memory.
        let body = match seal_to {
            Some(public) => bytes::Bytes::from(camstead_clipseal::seal(&public, &key, &upload.bytes).map_err(|e| e.to_string())?),
            None => upload.bytes,
        };
        store
            .put(&Key::from(key.as_str()), PutPayload::from(body))
            .await
            .map(|_| ())
            .map_err(|e| e.to_string().lines().next().unwrap_or_default().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use camstead_core::api::StreamId;
    use camstead_core::recording::{HubStream, StreamPlan};

    fn auth(record: RecordWhat, expires: DateTime<Utc>) -> FtpsAuth {
        FtpsAuth {
            hub_id: "hub".into(),
            camera_id: "cam".into(),
            stream: Some(HubStream {
                plan: StreamPlan {
                    stream: StreamId::Sub,
                    record,
                    retention_days: 7,
                    schedule: None,
                },
                prefix: "r7/hub/cam/sub/".into(),
            }),
            storage: Some(RecordingStorage {
                endpoint: "http://127.0.0.1:9".into(),
                region: "auto".into(),
                bucket: "b".into(),
                root: "dev/".into(),
            }),
            upload: Some(RecordingCredentials {
                access_key_id: "k".into(),
                secret_access_key: "s".into(),
                session_token: None,
                expires_at: expires,
            }),
            seal_to: None,
        }
    }

    #[tokio::test]
    async fn with_the_accounts_key_only_a_sealed_clip_is_stored() {
        use futures::StreamExt as _;
        let seed = [7u8; 32];
        let public = camstead_clipseal::public_key(&seed).unwrap();
        let cloud = Cloud::new("http://127.0.0.1:9", "t".repeat(40), Arc::new(camstead_core::clock::SystemClock)).unwrap();
        let store = Arc::new(object_store::memory::InMemory::new());
        let camera = IngestCamera {
            user: "c1".into(),
            hub_id: "hub".into(),
            camera_id: "cam".into(),
            prefix: Some("r7/hub/cam/sub/".into()),
        };
        cloud.sessions().insert(
            "c1".into(),
            Session {
                camera: camera.clone(),
                target: Some((store.clone(), CloudClipKind::Continuous, Some(public))),
                until: Utc::now() + Duration::minutes(10),
            },
        );
        let video = b"\0\0\0\x18ftypmp42 a camera's own video".to_vec();
        let upload = Upload {
            path: "/E1 Pro_00_20261014042628.mp4".into(),
            name: names::parse("E1 Pro_00_20261014042628.mp4"),
            bytes: bytes::Bytes::from(video.clone()),
        };
        cloud.store(&camera, upload).await.unwrap();
        let listed: Vec<_> = store.list(None).collect().await;
        assert_eq!(listed.len(), 1);
        let location = listed[0].as_ref().unwrap().location.clone();
        let key = location.to_string();
        assert!(
            key.starts_with("r7/hub/cam/sub/") && key.contains("_c_") && key.ends_with(".mp4.sealed"),
            "{key}"
        );
        let stored = store.get(&location).await.unwrap().bytes().await.unwrap();
        assert!(camstead_clipseal::is_sealed(&stored));
        assert!(!stored.windows(10).any(|w| w == b"camera's o"), "no plain video stored");
        assert_eq!(camstead_clipseal::open(&seed, &key, &stored).unwrap(), video);
    }

    #[test]
    fn a_login_uploads_under_its_plan_until_its_credentials_end() {
        let now = DateTime::parse_from_rfc3339("2026-10-14T12:00:00Z").unwrap().to_utc();
        let s = session("c1", auth(RecordWhat::Continuous, now + Duration::hours(1)), now);
        assert_eq!(s.camera.prefix.as_deref(), Some("r7/hub/cam/sub/"));
        assert_eq!(s.target.as_ref().map(|t| t.1), Some(CloudClipKind::Continuous));
        assert_eq!(s.until, now + SESSION);
        let s = session("c1", auth(RecordWhat::Events, now + Duration::minutes(10)), now);
        assert_eq!(s.target.as_ref().map(|t| t.1), Some(CloudClipKind::Event));
        assert_eq!(s.until, now + Duration::minutes(8));
        // Credentials about to end, or no plan: logged in, nothing uploads.
        let s = session("c1", auth(RecordWhat::Events, now + Duration::minutes(1)), now);
        assert!(s.target.is_none() && s.camera.prefix.is_none());
        let none = FtpsAuth {
            stream: None,
            storage: None,
            upload: None,
            ..auth(RecordWhat::Events, now)
        };
        let s = session("c1", none, now);
        assert!(s.target.is_none() && s.camera.prefix.is_none());
        assert_eq!((s.camera.hub_id.as_str(), s.camera.camera_id.as_str()), ("hub", "cam"));
    }
}
