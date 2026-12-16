//! Camstead cloud's AWS configuration: table names, the shared SDK config
//! and SSM Parameter Store reads (cached for the life of the process).
//! Moved from `camstead_platform::config` (ADR 0025).

use std::collections::HashMap;
use std::sync::Arc;

use camstead_platform::config::Env;
use camstead_platform::error::ApiError;
use serde::de::DeserializeOwned;
use tokio::sync::RwLock;

/// SSM prefix for an environment, e.g. `/camstead/dev` (`SSM_PREFIX`
/// overrides it).
pub fn ssm_prefix(env: Env) -> String {
    std::env::var("SSM_PREFIX").unwrap_or_else(|_| format!("/camstead/{}", env.as_str()))
}

/// DynamoDB table names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tables {
    /// Users, identities, sessions, email codes, auth rate limits.
    pub identity: String,
    /// `hubId → publicKey` (rendezvous registers, the push relay reads),
    /// push rate limits and replay records.
    pub hubs: String,
    /// Rendezvous connections and session routes (AWS adapter only; the
    /// local binary keeps them in memory).
    pub connections: String,
    /// Purchases: entitlement rows, purchase owners, top-ups, the Founder
    /// counter (`camstead-commerce`).
    pub commerce: String,
}

impl Tables {
    /// `camstead-{name}-{suffix}` for every table.
    pub fn with_suffix(suffix: &str) -> Self {
        let t = |n: &str| format!("camstead-{n}-{suffix}");
        Self {
            identity: t("identity"),
            hubs: t("hubs"),
            connections: t("connections"),
            commerce: t("commerce"),
        }
    }

    /// From `*_TABLE` env vars, defaulting to `camstead-{name}-{env}`.
    pub fn from_env(env: Env) -> Self {
        let d = Self::with_suffix(env.as_str());
        let v = |k: &str, def: String| {
            std::env::var(k)
                .ok()
                .filter(|s| !s.is_empty())
                .unwrap_or(def)
        };
        Self {
            identity: v("IDENTITY_TABLE", d.identity),
            hubs: v("HUBS_TABLE", d.hubs),
            connections: v("CONNECTIONS_TABLE", d.connections),
            commerce: v("COMMERCE_TABLE", d.commerce),
        }
    }

    pub fn all(&self) -> [&str; 4] {
        [
            &self.identity,
            &self.hubs,
            &self.connections,
            &self.commerce,
        ]
    }
}

/// Loads the shared AWS config (region from env, default `us-east-1`).
pub async fn aws_config() -> aws_config::SdkConfig {
    aws_config::defaults(aws_config::BehaviorVersion::latest())
        .region(aws_config::Region::new(
            std::env::var("AWS_REGION").unwrap_or_else(|_| "us-east-1".into()),
        ))
        .load()
        .await
}

/// Reads SSM parameters with decryption and caches them.
#[derive(Clone)]
pub struct Ssm {
    client: aws_sdk_ssm::Client,
    cache: Arc<RwLock<HashMap<String, Option<String>>>>,
}

impl Ssm {
    pub fn new(config: &aws_config::SdkConfig) -> Self {
        Self {
            client: aws_sdk_ssm::Client::new(config),
            cache: Arc::default(),
        }
    }

    /// A parameter's value, `None` if it doesn't exist.
    pub async fn get(&self, name: &str) -> Result<Option<String>, ApiError> {
        if let Some(v) = self.cache.read().await.get(name) {
            return Ok(v.clone());
        }
        let result = self
            .client
            .get_parameter()
            .name(name)
            .with_decryption(true)
            .send()
            .await;
        let value = match result {
            Ok(out) => out.parameter.and_then(|p| p.value),
            Err(err) => {
                let not_found = err
                    .as_service_error()
                    .is_some_and(|e| e.is_parameter_not_found());
                if not_found {
                    None
                } else {
                    return Err(ApiError::internal(format!("ssm get {name}: {err}")));
                }
            }
        };
        self.cache
            .write()
            .await
            .insert(name.to_string(), value.clone());
        Ok(value)
    }

    /// A required JSON parameter.
    pub async fn json<T: DeserializeOwned>(&self, name: &str) -> Result<T, ApiError> {
        let raw = self
            .get(name)
            .await?
            .ok_or_else(|| ApiError::internal(format!("missing SSM parameter {name}")))?;
        serde_json::from_str(&raw)
            .map_err(|e| ApiError::internal(format!("bad JSON in {name}: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_names_are_prefixed() {
        let t = Tables::with_suffix("dev");
        assert_eq!(t.identity, "camstead-identity-dev");
        assert_eq!(t.hubs, "camstead-hubs-dev");
        assert_eq!(t.connections, "camstead-connections-dev");
        assert_eq!(t.commerce, "camstead-commerce-dev");
    }
}
