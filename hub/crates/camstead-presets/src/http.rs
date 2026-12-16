//! A device's web server, as it introduces itself: the `Server:` header and
//! the realm of its login prompt (Hikvision's `Hikvision-Webs`, Xiongmai's
//! `uc-httpd`, a Hi3510 board's realm). One plain `GET /` without a login.

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// The `Server:` value and the login realm of a response head, joined by a
/// space; None when it has neither.
pub fn banner(head: &str) -> Option<String> {
    let mut parts = Vec::new();
    for line in head.lines().skip(1) {
        let Some((name, value)) = line.split_once(':') else { continue };
        let value = value.trim();
        if name.eq_ignore_ascii_case("server") && !value.is_empty() {
            parts.push(value.to_string());
        } else if name.eq_ignore_ascii_case("www-authenticate")
            && let Some(realm) = realm(value)
        {
            parts.push(realm);
        }
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

fn realm(challenge: &str) -> Option<String> {
    let at = challenge.to_ascii_lowercase().find("realm=")? + "realm=".len();
    let rest = challenge[at..].trim_start_matches('"');
    let end = rest.find(['"', ',']).unwrap_or(rest.len());
    Some(rest[..end].to_string()).filter(|r| !r.is_empty())
}

/// Asks `ip:port` for `/` and reads the head (at most 8 KiB, `timeout` in
/// all).
pub async fn fetch(ip: IpAddr, port: u16, timeout: Duration) -> Option<String> {
    let work = async {
        let mut sock = tokio::net::TcpStream::connect(SocketAddr::new(ip, port)).await.ok()?;
        let req = format!("GET / HTTP/1.0\r\nHost: {ip}\r\nUser-Agent: camstead-hub\r\nConnection: close\r\n\r\n");
        sock.write_all(req.as_bytes()).await.ok()?;
        let mut buf = Vec::new();
        let mut chunk = [0u8; 2048];
        while buf.len() < 8192 {
            let n = sock.read(&mut chunk).await.ok()?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                break;
            }
        }
        let text = String::from_utf8_lossy(&buf);
        let head = text.split("\r\n\r\n").next().unwrap_or_default();
        head.starts_with("HTTP/").then(|| banner(head)).flatten()
    };
    tokio::time::timeout(timeout, work).await.ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_and_realm() {
        let head = "HTTP/1.1 401 Unauthorized\r\nDate: Sat, 18 Oct 2026 10:00:00 GMT\r\nServer: Hikvision-Webs\r\n\
                    WWW-Authenticate: Digest qop=\"auth\", realm=\"IP Camera(C2342)\", nonce=\"x\"";
        assert_eq!(banner(head).as_deref(), Some("Hikvision-Webs IP Camera(C2342)"));
        assert_eq!(
            banner("HTTP/1.0 200 OK\r\nServer: uc-httpd 1.0.0").as_deref(),
            Some("uc-httpd 1.0.0")
        );
        assert_eq!(
            banner("HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"hi3510\"").as_deref(),
            Some("hi3510")
        );
        assert_eq!(banner("HTTP/1.1 200 OK\r\nContent-Length: 0"), None);
    }

    #[tokio::test]
    async fn a_web_server_is_asked_once_without_a_login() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let n = s.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).into_owned();
            s.write_all(b"HTTP/1.1 401 Unauthorized\r\nServer: DNVRS-Webs\r\nContent-Length: 0\r\n\r\n")
                .await
                .unwrap();
            req
        });
        let got = fetch("127.0.0.1".parse().unwrap(), port, Duration::from_secs(2)).await;
        assert_eq!(got.as_deref(), Some("DNVRS-Webs"));
        let req = server.await.unwrap();
        assert!(req.starts_with("GET / HTTP/1.0") && !req.to_ascii_lowercase().contains("authorization"));
        // Nothing listening: nothing, quickly.
        assert_eq!(fetch("127.0.0.1".parse().unwrap(), 9, Duration::from_millis(300)).await, None);
    }
}
