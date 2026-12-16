//! HAP's HTTP/1.1: requests and responses, and `EVENT/1.0` notifications
//! the accessory sends on its own between them. Bodies by
//! `Content-Length` or chunked. Shared by the controller and the fake
//! accessory.

use bytes::{Buf, BytesMut};
use thiserror::Error;

pub const TLV8: &str = "application/pairing+tlv8";
pub const JSON: &str = "application/hap+json";

/// A message bigger than this is refused (a snapshot fits easily).
const MAX_BODY: usize = 16 * 1024 * 1024;
const MAX_HEAD: usize = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("HTTP: {0}")]
pub struct HttpError(pub String);

/// A response, or an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    /// `EVENT/1.0` rather than `HTTP/1.1`.
    pub event: bool,
    pub status: u16,
    pub content_type: Option<String>,
    pub body: Vec<u8>,
}

/// A request (the fake accessory reads them).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    /// The path with its query.
    pub target: String,
    pub content_type: Option<String>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn path(&self) -> &str {
        self.target.split('?').next().unwrap_or("")
    }

    pub fn query(&self, key: &str) -> Option<&str> {
        let (_, q) = self.target.split_once('?')?;
        q.split('&').find_map(|kv| kv.strip_prefix(key)?.strip_prefix('='))
    }
}

/// A request's bytes.
pub fn request(method: &str, target: &str, host: &str, content_type: Option<&str>, body: &[u8]) -> Vec<u8> {
    let mut head = format!("{method} {target} HTTP/1.1\r\nHost: {host}\r\n");
    if let Some(ct) = content_type {
        head.push_str(&format!("Content-Type: {ct}\r\n"));
    }
    if !body.is_empty() || method != "GET" {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    let mut out = head.into_bytes();
    out.extend_from_slice(body);
    out
}

/// A response's (or an event's) bytes.
pub fn response(event: bool, status: u16, content_type: Option<&str>, body: &[u8]) -> Vec<u8> {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        207 => "Multi-Status",
        400 => "Bad Request",
        404 => "Not Found",
        422 => "Unprocessable Entity",
        470 => "Connection Authorization Required",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Status",
    };
    let proto = if event { "EVENT/1.0" } else { "HTTP/1.1" };
    let mut head = format!("{proto} {status} {reason}\r\n");
    if let Some(ct) = content_type {
        head.push_str(&format!("Content-Type: {ct}\r\n"));
    }
    head.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
    let mut out = head.into_bytes();
    out.extend_from_slice(body);
    out
}

struct Head {
    first: String,
    content_type: Option<String>,
    length: Option<usize>,
    chunked: bool,
    end: usize,
}

fn head(buf: &[u8]) -> Result<Option<Head>, HttpError> {
    let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
        if buf.len() > MAX_HEAD {
            return Err(HttpError("a head that never ends".into()));
        }
        return Ok(None);
    };
    let text = std::str::from_utf8(&buf[..end]).map_err(|_| HttpError("a head that isn't text".into()))?;
    let mut lines = text.split("\r\n");
    let first = lines.next().unwrap_or("").to_string();
    let mut h = Head {
        first,
        content_type: None,
        length: None,
        chunked: false,
        end: end + 4,
    };
    for line in lines {
        let Some((k, v)) = line.split_once(':') else { continue };
        let v = v.trim();
        match k.trim().to_ascii_lowercase().as_str() {
            "content-type" => h.content_type = Some(v.to_string()),
            "content-length" => {
                let n: usize = v.parse().map_err(|_| HttpError(format!("Content-Length {v:?}")))?;
                if n > MAX_BODY {
                    return Err(HttpError(format!("a {n}-byte body")));
                }
                h.length = Some(n);
            }
            "transfer-encoding" => h.chunked = v.eq_ignore_ascii_case("chunked"),
            _ => {}
        }
    }
    Ok(Some(h))
}

/// A chunked body from `buf[at..]`: the body and where it ended, or `None`
/// until all of it is there.
fn chunked(buf: &[u8], mut at: usize) -> Result<Option<(Vec<u8>, usize)>, HttpError> {
    let mut body = Vec::new();
    loop {
        let Some(eol) = buf[at..].windows(2).position(|w| w == b"\r\n") else {
            return Ok(None);
        };
        let line = std::str::from_utf8(&buf[at..at + eol]).map_err(|_| HttpError("a chunk size".into()))?;
        let size = usize::from_str_radix(line.split(';').next().unwrap_or("").trim(), 16)
            .map_err(|_| HttpError(format!("a chunk size {line:?}")))?;
        at += eol + 2;
        if size == 0 {
            // Trailers end with an empty line.
            let Some(end) = buf[at..].windows(2).position(|w| w == b"\r\n") else {
                return Ok(None);
            };
            if end == 0 {
                return Ok(Some((body, at + 2)));
            }
            let Some(t) = buf[at..].windows(4).position(|w| w == b"\r\n\r\n") else {
                return Ok(None);
            };
            return Ok(Some((body, at + t + 4)));
        }
        if body.len() + size > MAX_BODY {
            return Err(HttpError("a chunked body too big".into()));
        }
        if buf.len() < at + size + 2 {
            return Ok(None);
        }
        body.extend_from_slice(&buf[at..at + size]);
        at += size + 2;
    }
}

/// The body after `h`, and where the message ends; `None` until it's all
/// there. `no_length_means_empty`: a message without a length has no body
/// (requests, and HAP's responses).
fn body(buf: &[u8], h: &Head) -> Result<Option<(Vec<u8>, usize)>, HttpError> {
    if h.chunked {
        return chunked(buf, h.end);
    }
    let n = h.length.unwrap_or(0);
    if buf.len() < h.end + n {
        return Ok(None);
    }
    Ok(Some((buf[h.end..h.end + n].to_vec(), h.end + n)))
}

/// The next response or event in `buf`, taking its bytes; `None` until a
/// whole one is there.
pub fn parse_response(buf: &mut BytesMut) -> Result<Option<Response>, HttpError> {
    let Some(h) = head(buf)? else { return Ok(None) };
    let mut parts = h.first.splitn(3, ' ');
    let proto = parts.next().unwrap_or("");
    let event = match proto {
        "EVENT/1.0" => true,
        p if p.starts_with("HTTP/1.") => false,
        _ => return Err(HttpError(format!("not a response: {:?}", h.first))),
    };
    let status: u16 = parts
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| HttpError(format!("a status line {:?}", h.first)))?;
    let no_body = status == 204 || status == 304 || (100..200).contains(&status);
    let (body, end) = if no_body {
        (Vec::new(), h.end)
    } else {
        match body(buf, &h)? {
            Some(b) => b,
            None => return Ok(None),
        }
    };
    buf.advance(end);
    Ok(Some(Response {
        event,
        status,
        content_type: h.content_type,
        body,
    }))
}

/// The next request in `buf`, taking its bytes.
pub fn parse_request(buf: &mut BytesMut) -> Result<Option<Request>, HttpError> {
    let Some(h) = head(buf)? else { return Ok(None) };
    let mut parts = h.first.split(' ');
    let (Some(method), Some(target)) = (parts.next(), parts.next()) else {
        return Err(HttpError(format!("a request line {:?}", h.first)));
    };
    let (method, target) = (method.to_string(), target.to_string());
    let Some((body, end)) = body(buf, &h)? else {
        return Ok(None);
    };
    buf.advance(end);
    Ok(Some(Request {
        method,
        target,
        content_type: h.content_type,
        body,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_and_responses_round_trip_in_pieces() {
        let r = request("PUT", "/characteristics", "cam.local", Some(JSON), b"{\"a\":1}");
        let mut buf = BytesMut::new();
        for chunk in r.chunks(5) {
            assert!(parse_request(&mut buf).unwrap().is_none());
            buf.extend_from_slice(chunk);
        }
        let req = parse_request(&mut buf).unwrap().unwrap();
        assert_eq!((req.method.as_str(), req.path()), ("PUT", "/characteristics"));
        assert_eq!(req.body, b"{\"a\":1}");
        assert!(buf.is_empty());

        let get = request("GET", "/characteristics?id=1.10,1.11", "h", None, b"");
        assert!(!String::from_utf8_lossy(&get).contains("Content-Length"));
        let mut buf = BytesMut::from(&get[..]);
        let req = parse_request(&mut buf).unwrap().unwrap();
        assert_eq!(req.query("id"), Some("1.10,1.11"));

        let mut buf = BytesMut::new();
        buf.extend_from_slice(&response(false, 204, None, b""));
        buf.extend_from_slice(&response(true, 200, Some(JSON), b"{\"x\":true}"));
        let a = parse_response(&mut buf).unwrap().unwrap();
        assert_eq!((a.event, a.status, a.body.len()), (false, 204, 0));
        let b = parse_response(&mut buf).unwrap().unwrap();
        assert_eq!((b.event, b.status), (true, 200));
        assert_eq!(b.body, b"{\"x\":true}");
        assert!(parse_response(&mut buf).unwrap().is_none());
    }

    #[test]
    fn chunked_bodies() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Type: application/hap+json\r\n\r\n4\r\n{\"a\"\r\n3\r\n:1}\r\n0\r\n\r\n";
        for cut in [10, 60, raw.len() - 1] {
            let mut buf = BytesMut::from(&raw[..cut]);
            assert!(parse_response(&mut buf).unwrap().is_none(), "{cut}");
        }
        let mut buf = BytesMut::from(&raw[..]);
        let r = parse_response(&mut buf).unwrap().unwrap();
        assert_eq!(r.body, b"{\"a\":1}");
        assert!(buf.is_empty());
    }

    #[test]
    fn nonsense_is_an_error() {
        let mut buf = BytesMut::from(&b"SPAM\r\n\r\n"[..]);
        assert!(parse_response(&mut buf).is_err());
        let mut buf = BytesMut::from(&b"HTTP/1.1 200 OK\r\nContent-Length: x\r\n\r\n"[..]);
        assert!(parse_response(&mut buf).is_err());
    }
}
