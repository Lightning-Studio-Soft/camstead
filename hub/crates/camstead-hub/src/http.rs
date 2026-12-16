//! HTTPS clients for the hub's own calls out (Camstead cloud, push relays,
//! the rendezvous lookup), and the S3 client's certificates.
//!
//! They trust `camstead_core::tls::roots()`: the system's certificates, or
//! Mozilla's where there are none (a minimal Linux without
//! `ca-certificates`, and the hub inside the Android app, which has no Java
//! context for the platform's verifier).

pub fn client_builder() -> reqwest::ClientBuilder {
    camstead_core::tls::http_client_builder()
}

/// A response's body, refused past `max` bytes (a helper or server that
/// answers more than it should doesn't fill the hub's memory).
pub async fn read_capped(mut resp: reqwest::Response, max: usize) -> anyhow::Result<Vec<u8>> {
    if resp.content_length().is_some_and(|n| n > max as u64) {
        anyhow::bail!("answer over {max} bytes");
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        if body.len().saturating_add(chunk.len()) > max {
            anyhow::bail!("answer over {max} bytes");
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// object_store's options for S3: on Linux and Android its own verifier
/// fails without system certificates (an error for every bucket), so it
/// gets the hub's roots instead. macOS, iOS and Windows keep the system's.
/// Set before anything else on the S3 builder (`with_allow_http` writes
/// into these options).
pub fn s3_client_options() -> object_store::ClientOptions {
    let options = object_store::ClientOptions::new();
    #[cfg(not(any(target_vendor = "apple", windows)))]
    let options = camstead_core::tls::roots()
        .der()
        .iter()
        .filter_map(|c| object_store::Certificate::from_der(c).ok())
        .fold(options.with_no_system_certificates(true), |o, c| o.with_root_certificate(c));
    options
}

#[cfg(test)]
mod tests {
    #[test]
    fn s3_options_build_a_store() {
        let store = object_store::aws::AmazonS3Builder::new()
            .with_client_options(super::s3_client_options())
            .with_region("us-east-1")
            .with_bucket_name("b")
            .with_access_key_id("k")
            .with_secret_access_key("s")
            .with_endpoint("https://s3.example.com")
            .build();
        assert!(store.is_ok(), "{:?}", store.err());
    }
}
