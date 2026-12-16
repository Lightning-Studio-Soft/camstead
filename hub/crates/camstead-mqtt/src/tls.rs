//! TLS for `mqtts://`: the hub's roots (`camstead_core::tls`: the
//! system's, or Mozilla's where there are none, as on Android or a bare
//! container). aws-lc-rs as everywhere in the hub.

use std::sync::Arc;

use rustls::ClientConfig;

use crate::ConfigError;

pub fn client_config() -> Result<Arc<ClientConfig>, ConfigError> {
    camstead_core::tls::client_config().map_err(|e| ConfigError::Tls(e.to_string()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn builds_a_client_config() {
        assert!(super::client_config().is_ok());
    }
}
