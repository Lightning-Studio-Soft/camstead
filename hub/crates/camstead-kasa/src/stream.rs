//! A Kasa camera's local stream, as go2rtc's `kasa` source reads it (MIT):
//! HTTPS on port 19443, `GET /https/stream/mixed` with Basic auth (the
//! TP-Link account's email, and its password in base64), answered with
//! `multipart/x-mixed-replace` parts: `video/x-h264` (one H.264 access unit
//! in Annex B) and `audio/g711u` (µ-law at 8 kHz), each with its
//! `Content-Length` and an `X-Timestamp` in seconds.
//!
//! Some models answer HTTP/1.0 with `Transfer-Encoding: chunked` (out of
//! spec) and a `Content-Length` that isn't one: the body is de-chunked
//! only when it doesn't start with `--`, and the response's own length is
//! ignored. The delimiter line is `--data-boundary--`, which a strict
//! multipart parser takes for the end: parts are read line by line here.
//!
//! The camera's certificate is its own: pinned on first use
//! (`camstead_bridge::Trust`). Models that only offer RSA key exchange
//! (an EC71 was reported) can't be reached with rustls.

use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use bytes::{Bytes, BytesMut};
use camstead_bridge::Trust;
use camstead_cloudkeys::{AudioCodec, AudioFormat, FeedError, Unit, UnitSource, VideoCodec};
use rustls::pki_types::ServerName;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

pub const PATH: &str = "/https/stream/mixed";
pub const VIDEO: &str = "video/x-h264";
pub const AUDIO: &str = "audio/g711u";
/// A part bigger than this is a broken stream.
const MAX_PART: usize = 4 << 20;
/// No part for this long: the stream is gone.
const STALL: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StreamError {
    /// `401`: the TP-Link login was refused.
    #[error("the camera refused the TP-Link login")]
    Refused,
    /// `503`: another client holds its one stream.
    #[error("the camera is busy (another app holds its stream)")]
    Busy,
    #[error("TLS: {0}")]
    Tls(String),
    #[error("{0}")]
    Failed(String),
}

impl From<StreamError> for FeedError {
    fn from(e: StreamError) -> Self {
        match e {
            StreamError::Refused => FeedError::Refused,
            e => FeedError::Camera(e.to_string()),
        }
    }
}

/// The `Authorization` header's value: Basic with the email and the
/// password in base64 (go2rtc's form).
pub fn authorization(user: &str, password: &str) -> String {
    let inner = B64.encode(password.as_bytes());
    format!("Basic {}", B64.encode(format!("{user}:{inner}").as_bytes()))
}

/// One part of the stream.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub content_type: String,
    pub timestamp: Option<f64>,
    pub body: Bytes,
}

/// The response body, de-chunked when it's chunked.
struct Body {
    src: BufReader<TlsStream<TcpStream>>,
    chunked: bool,
    /// Bytes left in the current chunk.
    left: usize,
    buf: BytesMut,
}

impl Body {
    /// More bytes into `buf`; `false` at the end.
    async fn more(&mut self) -> Result<bool, StreamError> {
        let io = |e: std::io::Error| StreamError::Failed(format!("the stream: {}", e.kind()));
        if !self.chunked {
            let mut chunk = [0u8; 16 * 1024];
            let n = self.src.read(&mut chunk).await.map_err(io)?;
            self.buf.extend_from_slice(&chunk[..n]);
            return Ok(n > 0);
        }
        if self.left == 0 {
            let mut line = String::new();
            // The CRLF after the last chunk, then the size line.
            loop {
                line.clear();
                if self.src.read_line(&mut line).await.map_err(io)? == 0 {
                    return Ok(false);
                }
                if !line.trim().is_empty() {
                    break;
                }
            }
            let size = line.trim().split(';').next().unwrap_or_default();
            let size = usize::from_str_radix(size, 16).map_err(|_| StreamError::Failed("a bad chunk size".into()))?;
            if size == 0 {
                return Ok(false);
            }
            self.left = size;
        }
        let want = self.left.min(16 * 1024);
        let mut chunk = vec![0u8; want];
        let n = self.src.read(&mut chunk).await.map_err(io)?;
        if n == 0 {
            return Ok(false);
        }
        self.left -= n;
        self.buf.extend_from_slice(&chunk[..n]);
        Ok(true)
    }

    async fn line(&mut self) -> Result<String, StreamError> {
        loop {
            if let Some(i) = self.buf.iter().position(|b| *b == b'\n') {
                let line = self.buf.split_to(i + 1);
                return Ok(String::from_utf8_lossy(&line).trim_end_matches(['\r', '\n']).to_string());
            }
            if self.buf.len() > 8 * 1024 {
                return Err(StreamError::Failed("a header line too long".into()));
            }
            if !self.more().await? {
                return Err(StreamError::Failed("the stream ended".into()));
            }
        }
    }

    async fn exact(&mut self, n: usize) -> Result<Bytes, StreamError> {
        while self.buf.len() < n {
            if !self.more().await? {
                return Err(StreamError::Failed("the stream ended inside a part".into()));
            }
        }
        Ok(self.buf.split_to(n).freeze())
    }

    /// The next part: its delimiter line, its headers, its body.
    async fn part(&mut self) -> Result<Part, StreamError> {
        loop {
            let line = self.line().await?;
            if line.is_empty() {
                continue;
            }
            if !line.starts_with("--") {
                return Err(StreamError::Failed("not a multipart delimiter".into()));
            }
            break;
        }
        let mut content_type = String::new();
        let mut length = None;
        let mut timestamp = None;
        loop {
            let line = self.line().await?;
            if line.is_empty() {
                break;
            }
            let Some((k, v)) = line.split_once(':') else { continue };
            let v = v.trim();
            match k.trim().to_ascii_lowercase().as_str() {
                "content-type" => content_type = v.to_ascii_lowercase(),
                "content-length" => length = v.parse::<usize>().ok(),
                "x-timestamp" => timestamp = v.parse::<f64>().ok().filter(|t| *t > 0.0),
                _ => {}
            }
        }
        let n = length.ok_or_else(|| StreamError::Failed("a part without its length".into()))?;
        if n > MAX_PART {
            return Err(StreamError::Failed("a part too big".into()));
        }
        Ok(Part {
            content_type,
            timestamp,
            body: self.exact(n).await?,
        })
    }
}

/// An open stream: its parts as units.
pub struct KasaStream {
    body: Body,
    first: Option<f64>,
    started: Instant,
}

/// Connects to `host:port` and opens the stream with the TP-Link login.
pub async fn open(host: &str, port: u16, user: &str, password: &str, trust: &Trust, wait: Duration) -> Result<KasaStream, StreamError> {
    let tcp = tokio::time::timeout(wait, TcpStream::connect((host, port)))
        .await
        .map_err(|_| StreamError::Failed("the camera didn't answer in time".into()))?
        .map_err(|e| StreamError::Failed(format!("nothing answers on {port} ({})", e.kind())))?;
    let config = trust.client_config().map_err(StreamError::Tls)?;
    let name = ServerName::try_from(host.to_string()).map_err(|_| StreamError::Failed("the camera's address".into()))?;
    let tls = tokio::time::timeout(wait, TlsConnector::from(Arc::new(config)).connect(name, tcp))
        .await
        .map_err(|_| StreamError::Tls("no handshake in time".into()))?
        .map_err(|e| {
            if trust.refused() {
                StreamError::Tls("the camera's certificate changed".into())
            } else {
                StreamError::Tls(format!("the handshake failed ({e})"))
            }
        })?;
    let mut src = BufReader::new(tls);
    let request = format!(
        "GET {PATH} HTTP/1.1\r\nHost: {host}:{port}\r\nAuthorization: {}\r\nUser-Agent: Camstead-hub/1\r\nAccept: */*\r\nConnection: keep-alive\r\n\r\n",
        authorization(user, password)
    );
    src.get_mut()
        .write_all(request.as_bytes())
        .await
        .map_err(|e| StreamError::Failed(format!("sending the request: {}", e.kind())))?;
    let head = tokio::time::timeout(wait, async {
        let mut status = String::new();
        src.read_line(&mut status).await?;
        let mut headers = Vec::new();
        loop {
            let mut line = String::new();
            if src.read_line(&mut line).await? == 0 {
                break;
            }
            let line = line.trim_end().to_string();
            if line.is_empty() {
                break;
            }
            headers.push(line);
        }
        Ok::<_, std::io::Error>((status, headers))
    })
    .await
    .map_err(|_| StreamError::Failed("the camera didn't answer the request in time".into()))?
    .map_err(|e| StreamError::Failed(format!("reading the answer: {}", e.kind())))?;
    let (status, _headers) = head;
    let code = status.split_whitespace().nth(1).and_then(|c| c.parse::<u16>().ok()).unwrap_or(0);
    match code {
        200 => {}
        401 | 403 => return Err(StreamError::Refused),
        503 => return Err(StreamError::Busy),
        c => return Err(StreamError::Failed(format!("the camera answered {c}"))),
    }
    // HTTP/1.0 with chunks: the body tells.
    let peek = tokio::time::timeout(wait, src.fill_buf())
        .await
        .map_err(|_| StreamError::Failed("no stream in time".into()))?
        .map_err(|e| StreamError::Failed(format!("the stream: {}", e.kind())))?;
    let chunked = !peek.starts_with(b"--");
    Ok(KasaStream {
        body: Body {
            src,
            chunked,
            left: 0,
            buf: BytesMut::new(),
        },
        first: None,
        started: Instant::now(),
    })
}

impl KasaStream {
    pub async fn next_part(&mut self) -> Result<Part, StreamError> {
        tokio::time::timeout(STALL, self.body.part())
            .await
            .map_err(|_| StreamError::Failed(format!("no picture for {} s", STALL.as_secs())))?
    }

    /// The part's time in milliseconds from the stream's first: its
    /// `X-Timestamp`, else the time it came.
    fn ms(&mut self, ts: Option<f64>) -> u64 {
        match ts {
            Some(t) => {
                let first = *self.first.get_or_insert(t);
                ((t - first).max(0.0) * 1000.0) as u64
            }
            None => u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX),
        }
    }

    pub async fn next_unit(&mut self) -> Result<Unit, StreamError> {
        loop {
            let part = self.next_part().await?;
            let ts_ms = self.ms(part.timestamp);
            match part.content_type.as_str() {
                VIDEO => {
                    let keyframe = camstead_cloudkeys::feed::is_keyframe(VideoCodec::H264, &part.body);
                    return Ok(Unit::Video {
                        codec: VideoCodec::H264,
                        data: part.body,
                        keyframe,
                        ts_ms,
                    });
                }
                AUDIO => {
                    return Ok(Unit::Audio {
                        format: AudioFormat::g711(AudioCodec::Pcmu, 8000, 1),
                        data: part.body,
                        ts_ms,
                    });
                }
                _ => continue,
            }
        }
    }
}

#[async_trait]
impl UnitSource for KasaStream {
    async fn next(&mut self) -> Result<Unit, FeedError> {
        self.next_unit().await.map_err(FeedError::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_login_as_go2rtc_sends_it() {
        // go2rtc's README: `secret1` as `c2VjcmV0MQ==`.
        let h = authorization("alex@gmail.com", "secret1");
        let inner = B64.decode(h.trim_start_matches("Basic ")).unwrap();
        assert_eq!(String::from_utf8(inner).unwrap(), "alex@gmail.com:c2VjcmV0MQ==");
    }
}
