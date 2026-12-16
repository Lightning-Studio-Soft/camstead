//! Environment configuration: which environment we're in, and list-valued
//! env vars. Table names and SSM reads are Camstead cloud's
//! (`camstead_aws::config`).

/// Deployment environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Env {
    Local,
    Dev,
    Prod,
}

impl Env {
    /// From `ENVIRONMENT` (`local` when unset outside Lambda; any unknown
    /// value or unset `ENVIRONMENT` on Lambda fails closed to `Prod`).
    pub fn from_env() -> Self {
        match std::env::var("ENVIRONMENT").unwrap_or_default().trim() {
            "prod" => Env::Prod,
            "dev" => Env::Dev,
            "local" => Env::Local,
            "" if std::env::var_os("AWS_LAMBDA_FUNCTION_NAME").is_none() => Env::Local,
            _ => Env::Prod,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Env::Local => "local",
            Env::Dev => "dev",
            Env::Prod => "prod",
        }
    }

    /// Dev-only conveniences (fixed e2e email code, …) are allowed.
    pub fn is_non_prod(self) -> bool {
        self != Env::Prod
    }
}

/// Comma-separated env var as a list (empty entries dropped).
pub fn env_list(key: &str) -> Vec<String> {
    std::env::var(key)
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}
