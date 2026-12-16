//! Dependencies every Camstead cloud service shares, built once per process.

use std::sync::Arc;

use camstead_platform::clock::{Clock, SystemClock};
use camstead_platform::config::Env;
use camstead_platform::error::ApiError;
use camstead_platform::jwt::{KeyMaterial, KeySet, TokenSettings};

use crate::config::{Ssm, Tables, ssm_prefix};

#[derive(Clone)]
pub struct Shared {
    pub env: Env,
    pub ddb: aws_sdk_dynamodb::Client,
    pub tables: Tables,
    pub keys: Arc<KeySet>,
    pub clock: Arc<dyn Clock>,
    /// SSM reader (AWS only; `None` locally).
    pub ssm: Option<Ssm>,
    pub aws: Option<aws_config::SdkConfig>,
}

impl Shared {
    /// For Lambda: tables from env, signing keys from SSM
    /// `/camstead/{env}/auth/signing_keys` (or `SIGNING_KEYS_JSON` if set),
    /// issuer/audience from `JWT_ISSUER` / `JWT_AUDIENCE`.
    pub async fn from_aws() -> Result<Self, ApiError> {
        let env = Env::from_env();
        let aws = crate::config::aws_config().await;
        let ssm = Ssm::new(&aws);
        let material: Vec<KeyMaterial> = match std::env::var("SIGNING_KEYS_JSON") {
            Ok(raw) if !raw.is_empty() => serde_json::from_str(&raw).map_err(ApiError::internal)?,
            _ => {
                ssm.json(&format!("{}/auth/signing_keys", ssm_prefix(env)))
                    .await?
            }
        };
        let endpoint = std::env::var("DYNAMODB_ENDPOINT")
            .ok()
            .filter(|s| !s.is_empty());
        Ok(Self {
            env,
            ddb: crate::ddb::client(endpoint.as_deref()).await,
            tables: Tables::from_env(env),
            keys: Arc::new(KeySet::with_settings(&material, TokenSettings::from_env())?),
            clock: Arc::new(SystemClock),
            ssm: Some(ssm),
            aws: Some(aws),
        })
    }

    /// For the local server and tests: DynamoDB Local, given keys.
    pub fn local(
        ddb: aws_sdk_dynamodb::Client,
        tables: Tables,
        keys: Arc<KeySet>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            env: Env::Local,
            ddb,
            tables,
            keys,
            clock,
            ssm: None,
            aws: None,
        }
    }

    /// An SSM parameter under this environment's prefix (`None` locally).
    pub async fn param(&self, name: &str) -> Result<Option<String>, ApiError> {
        match &self.ssm {
            Some(ssm) => ssm.get(&format!("{}/{name}", ssm_prefix(self.env))).await,
            None => Ok(None),
        }
    }
}
