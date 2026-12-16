//! A bubble session (go2rtc's `bubble` client, MIT, rewritten): the HTTP
//! request, the XML, the login, one stream opened, its frames as units.
//!
//! The login goes as the protocol has it, in plain text on the home
//! network (there's no other way to these devices); never to a log.

use std::time::Duration;

use bytes::{Buf, Bytes, BytesMut};
use camstead_cloudkeys::{AudioFormat, FeedError, Unit, UnitSource, VideoCodec};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::Instant;
use tracing::debug;

use crate::proto::{self, Layout, Media};

/// Each read and write: the device sends something at least this often.
pub const STEP: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("the device refused the login")]
    Refused,
    #[error("the device has all the viewers it takes")]
    Busy,
    /// Something answered, but not a bubble device.
    #[error("not a bubble device: {0}")]
    NotBubble(String),
    #[error("{0}")]
    Failed(String),
}

impl From<Error> for FeedError {
    fn from(e: Error) -> Self {
        match e {
            Error::Refused => FeedError::Refused,
            other => FeedError::Camera(other.to_string()),
        }
    }
}

/// A connection's bytes, read as needed.
struct Conn {
    tcp: TcpStream,
    buf: BytesMut,
}

impl Conn {
    async fn fill(&mut self) -> Result<(), Error> {
        let mut chunk = [0u8; 16 * 1024];
        let n = tokio::time::timeout(STEP, self.tcp.read(&mut chunk))
            .await
            .map_err(|_| Error::Failed(format!("nothing for {} s", STEP.as_secs())))?
            .map_err(|e| Error::Failed(format!("the connection: {}", e.kind())))?;
        if n == 0 {
            return Err(Error::Failed("the device closed the connection".into()));
        }
        self.buf.extend_from_slice(&chunk[..n]);
        Ok(())
    }

    async fn write(&mut self, b: &[u8]) -> Result<(), Error> {
        tokio::time::timeout(STEP, self.tcp.write_all(b))
            .await
            .map_err(|_| Error::Failed("the device stopped reading".into()))?
            .map_err(|e| Error::Failed(format!("the connection: {}", e.kind())))
    }

    /// The HTTP answer's head: its status code.
    async fn head(&mut self) -> Result<u16, Error> {
        loop {
            if let Some(end) = self.buf.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = self.buf.split_to(end + 4);
                let text = String::from_utf8_lossy(&head);
                let status = text.lines().next().unwrap_or_default().to_string();
                let code = status
                    .split_whitespace()
                    .nth(1)
                    .and_then(|c| c.parse::<u16>().ok())
                    .filter(|_| status.starts_with("HTTP/"))
                    .ok_or_else(|| Error::NotBubble("no HTTP answer".into()))?;
                return Ok(code);
            }
            if self.buf.len() > 8192 {
                return Err(Error::NotBubble("no HTTP answer".into()));
            }
            self.fill().await?;
        }
    }

    /// The XML, up to its end.
    async fn xml(&mut self) -> Result<String, Error> {
        loop {
            let text = String::from_utf8_lossy(&self.buf).into_owned();
            if let Some(end) = text.find("</bubble>") {
                if !text.contains("<bubble") {
                    return Err(Error::NotBubble("no bubble description".into()));
                }
                let end = end + "</bubble>".len();
                self.buf.advance(end.min(self.buf.len()));
                return Ok(text[..end].to_string());
            }
            if self.buf.len() > 4096 {
                return Err(Error::NotBubble("no bubble description".into()));
            }
            self.fill().await?;
        }
    }

    /// The next frame: its kind, ticket and payload. Anything before its
    /// sync byte (the XML's padding) is skipped.
    async fn frame(&mut self) -> Result<(u8, u32, Bytes), Error> {
        loop {
            if let Some(i) = self.buf.iter().position(|b| *b == proto::SYNC) {
                self.buf.advance(i);
            } else {
                self.buf.clear();
            }
            if self.buf.len() >= 10 {
                let len = u32::from_be_bytes([self.buf[1], self.buf[2], self.buf[3], self.buf[4]]) as usize;
                if !(5..=proto::MAX_FRAME).contains(&len) {
                    return Err(Error::Failed(format!("a frame of {len} bytes")));
                }
                if self.buf.len() >= 5 + len {
                    let kind = self.buf[5];
                    let ticket = u32::from_be_bytes([self.buf[6], self.buf[7], self.buf[8], self.buf[9]]);
                    let mut f = self.buf.split_to(5 + len);
                    f.advance(10);
                    return Ok((kind, ticket, f.freeze()));
                }
            }
            self.fill().await?;
        }
    }
}

/// One stream of one input, playing.
pub struct Session {
    conn: Conn,
    layout: Layout,
    channel: u32,
    codec: VideoCodec,
    start: Instant,
    audio_base: Option<u64>,
    samples: u64,
    /// The media that showed the stream plays, not yet handed on.
    first: Option<Bytes>,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session").field("channel", &self.channel).finish_non_exhaustive()
    }
}

/// Connects to `host:port`, logs in (once) and opens `channel`'s `stream`.
pub async fn open(host: &str, port: u16, user: &str, password: &str, channel: u32, stream: u32) -> Result<Session, Error> {
    let login = proto::login(user, password).map_err(|m| Error::Failed(m.into()))?;
    let addr = format!("{}:{port}", camstead_bridge::endpoint::url_host(host));
    let tcp = tokio::time::timeout(STEP, TcpStream::connect(&addr))
        .await
        .map_err(|_| Error::Failed(format!("{addr} didn't answer")))?
        .map_err(|e| Error::Failed(format!("{addr}: {}", e.kind())))?;
    let _ = tcp.set_nodelay(true);
    let mut conn = Conn {
        tcp,
        buf: BytesMut::with_capacity(64 * 1024),
    };
    conn.write(proto::request(channel, stream).as_bytes()).await?;
    match conn.head().await? {
        200 => {}
        401 | 403 => return Err(Error::Refused),
        code => return Err(Error::NotBubble(format!("HTTP {code}"))),
    }
    let xml = conn.xml().await?;
    let layout = proto::layout(&xml);
    conn.write(&proto::frame(proto::AUTH, proto::LOGIN_TICKET, &login)).await?;
    loop {
        let (kind, _, payload) = conn.frame().await?;
        match kind {
            proto::AUTH => match proto::login_answer(&payload) {
                Some(true) => break,
                Some(false) => return Err(Error::Refused),
                None => return Err(Error::NotBubble("an answer to the login that isn't one".into())),
            },
            proto::TOO_MANY => return Err(Error::Busy),
            proto::HEARTBEAT => {}
            other => return Err(Error::NotBubble(format!("a frame of kind {other} before the login's answer"))),
        }
    }
    conn.write(&proto::frame(proto::OPEN, proto::OPEN_TICKET, &proto::open(channel, stream)))
        .await?;
    let codec = layout
        .inputs
        .get(channel as usize)
        .and_then(|s| s.get(stream as usize))
        .map_or(VideoCodec::H264, |s| s.codec);
    // The stream plays once its first media comes; a device with all the
    // viewers it takes says so instead.
    let first = loop {
        let (kind, _, payload) = conn.frame().await?;
        match kind {
            proto::MEDIA => break payload,
            proto::TOO_MANY => return Err(Error::Busy),
            _ => {}
        }
    };
    debug!(channel, stream, codec = codec.as_str(), "bubble stream open");
    Ok(Session {
        conn,
        layout,
        channel,
        codec,
        start: Instant::now(),
        audio_base: None,
        samples: 0,
        first: Some(first),
    })
}

impl Session {
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    fn now_ms(&self) -> u64 {
        u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// The next picture or piece of sound of the opened channel.
    pub async fn next_unit(&mut self) -> Result<Unit, Error> {
        loop {
            let (kind, payload) = match self.first.take() {
                Some(p) => (proto::MEDIA, p),
                None => {
                    let (kind, _, payload) = self.conn.frame().await?;
                    (kind, payload)
                }
            };
            match kind {
                proto::MEDIA => {}
                proto::TOO_MANY => return Err(Error::Busy),
                _ => continue,
            }
            match proto::media(&payload) {
                Some(Media::Video { keyframe, channel, data }) if u32::from(channel) == self.channel || self.layout.inputs.len() == 1 => {
                    let ts_ms = self.now_ms();
                    return Ok(Unit::Video {
                        codec: self.codec,
                        data,
                        keyframe,
                        ts_ms,
                    });
                }
                Some(Media::Audio {
                    channel,
                    codec: Some(codec),
                    rate,
                    data,
                }) if (u32::from(channel) == self.channel || self.layout.inputs.len() == 1) && !data.is_empty() => {
                    // Timed by its samples from when it began; started again
                    // when it drifts a second from the clock.
                    let now = self.now_ms();
                    let base = *self.audio_base.get_or_insert(now);
                    let mut ts_ms = base + self.samples * 1000 / u64::from(rate.max(1));
                    if ts_ms.abs_diff(now) > 1000 {
                        self.audio_base = Some(now);
                        self.samples = 0;
                        ts_ms = now;
                    }
                    self.samples += data.len() as u64;
                    return Ok(Unit::Audio {
                        format: AudioFormat::g711(codec, rate, 1),
                        data,
                        ts_ms,
                    });
                }
                _ => {}
            }
        }
    }
}

#[async_trait::async_trait]
impl UnitSource for Session {
    async fn next(&mut self) -> Result<Unit, FeedError> {
        self.next_unit().await.map_err(FeedError::from)
    }
}
