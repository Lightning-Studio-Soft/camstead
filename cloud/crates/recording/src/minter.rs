//! Short-lived bucket credentials for a hub, scoped to its prefixes.
//!
//! Hosted: Cloudflare R2 temporary access credentials (checked against
//! developers.cloudflare.com on 2026-10-12):
//! `POST https://api.cloudflare.com/client/v4/accounts/{accountId}/r2/temp-access-credentials`,
//! `Authorization: Bearer <API token>`, body `{bucket, parentAccessKeyId,
//! permission, ttlSeconds, prefixes}` (`permission` `object-read-write` or
//! `object-read-only`, at most 7 days) → `{success, result: {accessKeyId,
//! secretAccessKey, sessionToken}}`. The credentials can't do more than the
//! parent key, and only under `prefixes`: a hub can't write anywhere else.
//!
//! Locally, [`StaticMinter`] hands out the local S3 server's own key (no
//! scoping: never in a deployed environment).
//!
//! No secret or token ever reaches a log line.

use std::time::Duration;

use async_trait::async_trait;
use camstead_domain::Timestamp;
use camstead_domain::recording::{RecordingCredentials, RecordingStorage};
use camstead_platform::error::ApiError;
use serde::Deserialize;
use serde_json::json;

pub const CLOUDFLARE_API_BASE: &str = "https://api.cloudflare.com/client/v4";
/// How long credentials last.
pub const TTL_SECS: u32 = 3600;

/// What the credentials may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Put (and read back) objects under the prefixes.
    Upload,
    /// List and get objects under the prefixes.
    Read,
}

#[async_trait]
pub trait Minter: Send + Sync {
    /// The bucket the credentials are for.
    fn storage(&self) -> RecordingStorage;

    async fn mint(
        &self,
        access: Access,
        prefixes: &[String],
        now: Timestamp,
    ) -> Result<RecordingCredentials, ApiError>;
}

/// SSM `/camstead/<env>/cloudflare/r2`.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct R2Config {
    pub account_id: String,
    pub bucket: String,
    /// The parent R2 API token's S3 key (Object Read & Write on the bucket);
    /// the sweep deletes with it.
    pub access_key_id: String,
    pub secret_access_key: String,
    /// A Cloudflare API token allowed to create temporary credentials.
    pub api_token: String,
    /// The folder this cloud's keys live under when it shares the bucket
    /// (`"dev/"`); empty for the bucket's top (prod). Lowercase letters,
    /// digits and `-`, ending in `/`.
    #[serde(default)]
    pub root: String,
}

impl std::fmt::Debug for R2Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("R2Config")
            .field("account_id", &self.account_id)
            .field("bucket", &self.bucket)
            .field("access_key_id", &self.access_key_id)
            .field("secret_access_key", &"<redacted>")
            .field("api_token", &"<redacted>")
            .field("root", &self.root)
            .finish()
    }
}

impl R2Config {
    /// Parses the SSM value; the error names the problem, never a secret.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let cfg: Self = serde_json::from_str(raw).map_err(|_| {
            "not the expected JSON {accountId, bucket, accessKeyId, secretAccessKey, apiToken}"
                .to_string()
        })?;
        let plain = |s: &str| {
            !s.is_empty()
                && s.len() <= 256
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        };
        let token =
            |t: &str| !t.is_empty() && t.len() <= 1024 && t.chars().all(|c| c.is_ascii_graphic());
        for (name, ok) in [
            ("accountId", plain(&cfg.account_id)),
            ("bucket", plain(&cfg.bucket)),
            ("accessKeyId", plain(&cfg.access_key_id)),
            ("secretAccessKey", token(&cfg.secret_access_key)),
            ("apiToken", token(&cfg.api_token)),
        ] {
            if !ok {
                return Err(format!("{name} is missing or malformed"));
            }
        }
        let folder = cfg.root.strip_suffix('/').is_some_and(|f| {
            !f.is_empty()
                && f.len() <= 64
                && f.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        });
        if !cfg.root.is_empty() && !folder {
            return Err("root must be empty or a folder like \"dev/\"".into());
        }
        Ok(cfg)
    }

    pub fn endpoint(&self) -> String {
        format!("https://{}.r2.cloudflarestorage.com", self.account_id)
    }

    pub fn storage(&self) -> RecordingStorage {
        RecordingStorage {
            endpoint: self.endpoint(),
            region: "auto".into(),
            bucket: self.bucket.clone(),
            root: self.root.clone(),
        }
    }
}

pub struct R2Minter {
    http: reqwest::Client,
    base: String,
    cfg: R2Config,
}

impl R2Minter {
    pub fn new(cfg: R2Config) -> Result<Self, ApiError> {
        Self::with_base(cfg, CLOUDFLARE_API_BASE)
    }

    /// With another API host (tests point it at a mock server).
    pub fn with_base(cfg: R2Config, base: &str) -> Result<Self, ApiError> {
        Ok(Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .build()
                .map_err(ApiError::internal)?,
            base: base.trim_end_matches('/').to_string(),
            cfg,
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TempCredentials {
    access_key_id: String,
    secret_access_key: String,
    session_token: String,
}

#[derive(Deserialize)]
struct Envelope {
    success: bool,
    result: Option<TempCredentials>,
    #[serde(default)]
    errors: Vec<serde_json::Value>,
}

#[async_trait]
impl Minter for R2Minter {
    fn storage(&self) -> RecordingStorage {
        self.cfg.storage()
    }

    async fn mint(
        &self,
        access: Access,
        prefixes: &[String],
        now: Timestamp,
    ) -> Result<RecordingCredentials, ApiError> {
        if prefixes.is_empty() {
            return Err(ApiError::internal("credentials for no prefix"));
        }
        let url = format!(
            "{}/accounts/{}/r2/temp-access-credentials",
            self.base, self.cfg.account_id
        );
        let body = json!({
            "bucket": self.cfg.bucket,
            "parentAccessKeyId": self.cfg.access_key_id,
            "permission": match access {
                Access::Upload => "object-read-write",
                Access::Read => "object-read-only",
            },
            "ttlSeconds": TTL_SECS,
            // The hub's keys sit under this cloud's folder in the bucket.
            "prefixes": prefixes.iter().map(|p| format!("{}{p}", self.cfg.root)).collect::<Vec<_>>(),
        });
        let resp = self
            .http
            .post(&url)
            .bearer_auth(&self.cfg.api_token)
            .json(&body)
            .send()
            .await
            .map_err(|e| ApiError::provider(format!("r2 credentials: {}", e.without_url())))?;
        let status = resp.status();
        let env: Envelope = resp.json().await.map_err(|e| {
            ApiError::provider(format!("r2 credentials ({status}): {}", e.without_url()))
        })?;
        match (env.success, env.result) {
            (true, Some(c)) => Ok(RecordingCredentials {
                access_key_id: c.access_key_id,
                secret_access_key: c.secret_access_key,
                session_token: Some(c.session_token),
                expires_at: now + chrono::Duration::seconds(i64::from(TTL_SECS)),
            }),
            _ => Err(ApiError::provider(format!(
                "r2 credentials refused ({status}): {} error(s)",
                env.errors.len()
            ))),
        }
    }
}

/// No bucket here (the entitlements view, which never mints).
pub struct Unavailable;

#[async_trait]
impl Minter for Unavailable {
    fn storage(&self) -> RecordingStorage {
        RecordingStorage {
            endpoint: String::new(),
            region: String::new(),
            bucket: String::new(),
            root: String::new(),
        }
    }

    async fn mint(
        &self,
        _access: Access,
        _prefixes: &[String],
        _now: Timestamp,
    ) -> Result<RecordingCredentials, ApiError> {
        Err(ApiError::new(
            camstead_platform::error::ErrorCode::RecordingUnavailable,
        ))
    }
}

/// The local S3 server's own key for every hub (local QA only: nothing is
/// scoped).
pub struct StaticMinter {
    pub storage: RecordingStorage,
    pub access_key_id: String,
    pub secret_access_key: String,
}

impl std::fmt::Debug for StaticMinter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StaticMinter")
            .field("storage", &self.storage)
            .field("access_key_id", &self.access_key_id)
            .finish_non_exhaustive()
    }
}

#[async_trait]
impl Minter for StaticMinter {
    fn storage(&self) -> RecordingStorage {
        self.storage.clone()
    }

    async fn mint(
        &self,
        _access: Access,
        _prefixes: &[String],
        now: Timestamp,
    ) -> Result<RecordingCredentials, ApiError> {
        Ok(RecordingCredentials {
            access_key_id: self.access_key_id.clone(),
            secret_access_key: self.secret_access_key.clone(),
            session_token: None,
            expires_at: now + chrono::Duration::seconds(i64::from(TTL_SECS)),
        })
    }
}

/// Records what was asked (tests).
#[derive(Default)]
pub struct FakeMinter {
    pub calls: std::sync::Mutex<Vec<(Access, Vec<String>)>>,
}

#[async_trait]
impl Minter for FakeMinter {
    fn storage(&self) -> RecordingStorage {
        RecordingStorage {
            endpoint: "https://fake.r2.example".into(),
            region: "auto".into(),
            bucket: "camstead-recordings-test".into(),
            root: String::new(),
        }
    }

    async fn mint(
        &self,
        access: Access,
        prefixes: &[String],
        now: Timestamp,
    ) -> Result<RecordingCredentials, ApiError> {
        self.calls
            .lock()
            .map_err(|_| ApiError::internal("fake minter lock"))?
            .push((access, prefixes.to_vec()));
        Ok(RecordingCredentials {
            access_key_id: format!("fake-{access:?}").to_lowercase(),
            secret_access_key: "fake-secret".into(),
            session_token: Some(format!("scope:{}", prefixes.join(","))),
            expires_at: now + chrono::Duration::seconds(i64::from(TTL_SECS)),
        })
    }
}

#[cfg(test)]
mod tests {
    use wiremock::matchers::{body_json, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    fn cfg() -> R2Config {
        R2Config::parse(
            r#"{"accountId":"acct123","bucket":"camstead-recordings-dev","accessKeyId":"parent","secretAccessKey":"s3cr3t","apiToken":"tok-en"}"#,
        )
        .unwrap()
    }

    #[test]
    fn the_config_is_checked_and_never_printed() {
        let c = cfg();
        assert_eq!(c.endpoint(), "https://acct123.r2.cloudflarestorage.com");
        let dbg = format!("{c:?}");
        assert!(!dbg.contains("s3cr3t") && !dbg.contains("tok-en"), "{dbg}");
        assert!(R2Config::parse("{}").is_err());
        let err = R2Config::parse(
            r#"{"accountId":"a b","bucket":"b","accessKeyId":"k","secretAccessKey":"s","apiToken":"t"}"#,
        )
        .unwrap_err();
        assert!(err.contains("accountId"), "{err}");
    }

    #[tokio::test]
    async fn asks_r2_for_exactly_these_prefixes() {
        let server = MockServer::start().await;
        let prefixes = vec!["r7/hub/cam/sub/".to_string()];
        Mock::given(method("POST"))
            .and(path("/accounts/acct123/r2/temp-access-credentials"))
            .and(header("authorization", "Bearer tok-en"))
            .and(body_json(json!({
                "bucket": "camstead-recordings-dev",
                "parentAccessKeyId": "parent",
                "permission": "object-read-write",
                "ttlSeconds": 3600,
                "prefixes": ["r7/hub/cam/sub/"],
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "success": true, "errors": [], "messages": [],
                "result": {"accessKeyId": "tmp-key", "secretAccessKey": "tmp-secret", "sessionToken": "tmp-token"}
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/accounts/acct123/r2/temp-access-credentials"))
            .and(body_json(json!({
                "bucket": "camstead-recordings-dev",
                "parentAccessKeyId": "parent",
                "permission": "object-read-only",
                "ttlSeconds": 3600,
                "prefixes": ["r7/hub/cam/sub/"],
            })))
            .respond_with(ResponseTemplate::new(403).set_body_json(json!({
                "success": false, "errors": [{"code": 10000, "message": "Authentication error"}], "result": null
            })))
            .mount(&server)
            .await;
        let m = R2Minter::with_base(cfg(), &server.uri()).unwrap();
        let now: Timestamp = "2026-10-12T18:00:00Z".parse().unwrap();
        let c = m.mint(Access::Upload, &prefixes, now).await.unwrap();
        assert_eq!(c.access_key_id, "tmp-key");
        assert_eq!(c.session_token.as_deref(), Some("tmp-token"));
        assert_eq!(c.expires_at, now + chrono::Duration::hours(1));
        assert!(!format!("{c:?}").contains("tmp-secret"));
        let err = m.mint(Access::Read, &prefixes, now).await.unwrap_err();
        assert_eq!(err.code, camstead_platform::error::ErrorCode::ProviderError);
        assert!(
            m.mint(Access::Upload, &[], now).await.is_err(),
            "never unscoped"
        );
        assert_eq!(m.storage().region, "auto");
    }

    #[test]
    fn a_root_is_a_plain_folder() {
        let with = |root: &str| {
            R2Config::parse(&format!(
                r#"{{"accountId":"a","bucket":"b","accessKeyId":"k","secretAccessKey":"s","apiToken":"t","root":"{root}"}}"#
            ))
        };
        assert_eq!(cfg().root, "", "no root: the bucket's top");
        assert_eq!(with("dev/").unwrap().storage().root, "dev/");
        for bad in ["dev", "/dev/", "Dev/", "a/b/", "../", "dev /"] {
            assert!(with(bad).is_err(), "{bad:?}");
        }
    }

    #[tokio::test]
    async fn a_shared_bucket_scopes_credentials_under_the_root() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/accounts/acct123/r2/temp-access-credentials"))
            .and(body_json(json!({
                "bucket": "camstead-recordings-dev",
                "parentAccessKeyId": "parent",
                "permission": "object-read-write",
                "ttlSeconds": 3600,
                "prefixes": ["dev/r7/hub/cam/sub/"],
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "success": true, "errors": [], "messages": [],
                "result": {"accessKeyId": "tmp-key", "secretAccessKey": "tmp-secret", "sessionToken": "tmp-token"}
            })))
            .expect(1)
            .mount(&server)
            .await;
        let mut c = cfg();
        c.root = "dev/".into();
        let m = R2Minter::with_base(c, &server.uri()).unwrap();
        let now: Timestamp = "2026-10-12T18:00:00Z".parse().unwrap();
        m.mint(Access::Upload, &["r7/hub/cam/sub/".to_string()], now)
            .await
            .unwrap();
        // The hub keeps its own keys and puts the root in front.
        assert_eq!(m.storage().root, "dev/");
    }
}
