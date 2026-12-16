//! HTTPS to the maker's servers, on the hub's roots
//! (`camstead_core::tls`: the system's, or Mozilla's where there are none,
//! and always on Android), as the hub's own calls out.
//! Redirects are never followed by themselves: a maker's login answers
//! with cookies along its redirects, and the drivers read each one.

use std::time::Duration;

/// A client for one maker's servers: `timeout` per request (ADR 0060 §5:
/// a stored camera's connection fails within 10 s when they're down).
pub fn client(timeout: Duration) -> reqwest::Client {
    camstead_core::tls::http_client(|b| {
        b.timeout(timeout)
            .connect_timeout(timeout.min(Duration::from_secs(5)))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("camstead-hub")
    })
}
