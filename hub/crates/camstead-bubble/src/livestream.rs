//! ESeeCloud's newer stream (go2rtc's `eseecloud` source, MIT, rewritten;
//! ADR 0090): `GET /livestream/<n>` over HTTP with the device's login as
//! Basic auth (`11` the main stream, `12` the sub), then a description of
//! the tracks ending in an empty line (`m=video 96 H265/90000`,
//! `m=audio 97 G711/8000`), then packets: `$`, three bytes, a 32-bit size,
//! and an RTP packet whose payload is a whole Annex B frame or G.711
//! A-law, stamped in microseconds.
//!
//! The same devices answer `/snapshot?auth=<base64 of user:password>` with
//! a JPEG (their own web page's form, reported in go2rtc's issue 1690).
//!
//! The login goes as the device takes it, on the home network only; never
//! to a log.

use std::time::Duration;

use base64::Engine as _;
use bytes::{Buf, Bytes, BytesMut};
use camstead_cloudkeys::{AudioCodec, AudioFormat, FeedError, Unit, UnitSource, VideoCodec};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tracing::debug;

use crate::client::{Error, STEP};

/// The stream numbers: the first input's main and sub.
pub const MAIN: u32 = 11;
pub const SUB: u32 = 12;

/// The largest packet taken (a 4K keyframe fits).
pub const MAX_PACKET: usize = 4 * 1024 * 1024;

/// What the description says about a track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tracks {
    /// The video's payload type and codec.
    pub video: Option<(u8, VideoCodec)>,
    /// G.711's payload type (A-law, as go2rtc reads it).
    pub audio: Option<u8>,
}

/// Reads the `m=` lines of the description.
pub fn describe(text: &str) -> Tracks {
    let mut t = Tracks { video: None, audio: None };
    for line in text.lines() {
        let Some(rest) = line.trim().strip_prefix("m=") else { continue };
        let mut f = rest.split_whitespace();
        let (Some(kind), Some(pt), Some(codec)) = (f.next(), f.next(), f.next()) else {
            continue;
        };
        let Ok(pt) = pt.parse::<u8>() else { continue };
        let name = codec.split('/').next().unwrap_or_default().to_ascii_uppercase();
        match (kind, name.as_str()) {
            ("video", "H264") if t.video.is_none() => t.video = Some((pt, VideoCodec::H264)),
            ("video", "H265" | "HEVC") if t.video.is_none() => t.video = Some((pt, VideoCodec::H265)),
            ("audio", "G711" | "PCMA" | "G711A") if t.audio.is_none() => t.audio = Some(pt),
            _ => {}
        }
    }
    t
}

/// One RTP packet out of a `$` packet's body: payload type, timestamp and
/// payload (RFC 3550: CSRCs and an extension skipped, padding removed).
pub fn rtp(body: &[u8]) -> Option<(u8, u32, &[u8])> {
    if body.len() < 12 || body[0] >> 6 != 2 {
        return None;
    }
    let cc = usize::from(body[0] & 0x0f);
    let mut off = 12usize.checked_add(cc.checked_mul(4)?)?;
    if body[0] & 0x10 != 0 {
        let ext = body.get(off..off + 4)?;
        let words = usize::from(u16::from_be_bytes([ext[2], ext[3]]));
        off = off.checked_add(4)?.checked_add(words.checked_mul(4)?)?;
    }
    let mut end = body.len();
    if body[0] & 0x20 != 0 {
        let pad = usize::from(*body.last()?);
        end = end.checked_sub(pad)?;
    }
    let payload = body.get(off..end)?;
    let ts = u32::from_be_bytes([body[4], body[5], body[6], body[7]]);
    Some((body[1] & 0x7f, ts, payload))
}

/// A `$` packet as the device writes it, around an RTP packet (the fake's).
pub fn packet(pt: u8, seq: u16, ts_us: u32, payload: &[u8]) -> Vec<u8> {
    let size = u32::try_from(12 + payload.len()).unwrap_or(u32::MAX);
    let mut out = Vec::with_capacity(8 + 12 + payload.len());
    out.extend_from_slice(&[b'$', 0, 0, 0]);
    out.extend_from_slice(&size.to_be_bytes());
    out.extend_from_slice(&[0x80, pt & 0x7f]);
    out.extend_from_slice(&seq.to_be_bytes());
    out.extend_from_slice(&ts_us.to_be_bytes());
    out.extend_from_slice(&0x1234_5678u32.to_be_bytes());
    out.extend_from_slice(payload);
    out
}

/// The `Authorization` header's value and the snapshot's `auth`.
pub fn basic(user: &str, password: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(format!("{user}:{password}"))
}

/// The answer's body, de-chunked when it's sent in chunks.
struct Body {
    tcp: TcpStream,
    raw: BytesMut,
    chunked: bool,
    /// Bytes left in the current chunk.
    left: usize,
    out: BytesMut,
}

impl Body {
    async fn fill_raw(&mut self) -> Result<(), Error> {
        let mut chunk = [0u8; 16 * 1024];
        let n = tokio::time::timeout(STEP, self.tcp.read(&mut chunk))
            .await
            .map_err(|_| Error::Failed(format!("nothing for {} s", STEP.as_secs())))?
            .map_err(|e| Error::Failed(format!("the connection: {}", e.kind())))?;
        if n == 0 {
            return Err(Error::Failed("the device closed the connection".into()));
        }
        self.raw.extend_from_slice(&chunk[..n]);
        Ok(())
    }

    /// At least one more byte of the body in `out`.
    async fn more(&mut self) -> Result<(), Error> {
        if !self.chunked {
            if self.raw.is_empty() {
                self.fill_raw().await?;
            }
            let all = self.raw.split();
            self.out.extend_from_slice(&all);
            return Ok(());
        }
        loop {
            if self.left > 0 {
                if self.raw.is_empty() {
                    self.fill_raw().await?;
                }
                let n = self.left.min(self.raw.len());
                let part = self.raw.split_to(n);
                self.out.extend_from_slice(&part);
                // At a chunk's end its CRLF is read with the next size line.
                self.left -= n;
                return Ok(());
            }
            // A size line (after the last chunk's CRLF).
            loop {
                while self.raw.starts_with(b"\r\n") {
                    self.raw.advance(2);
                }
                if let Some(end) = self.raw.windows(2).position(|w| w == b"\r\n") {
                    let line = String::from_utf8_lossy(&self.raw[..end]).into_owned();
                    self.raw.advance(end + 2);
                    let size = usize::from_str_radix(line.split(';').next().unwrap_or_default().trim(), 16)
                        .map_err(|_| Error::Failed("a chunk that doesn't read".into()))?;
                    if size == 0 {
                        return Err(Error::Failed("the device ended the stream".into()));
                    }
                    self.left = size;
                    break;
                }
                if self.raw.len() > 64 {
                    return Err(Error::Failed("a chunk that doesn't read".into()));
                }
                self.fill_raw().await?;
            }
        }
    }
}

/// One stream, playing.
pub struct Live {
    body: Body,
    tracks: Tracks,
    /// The first stamp seen, and the stamps unwrapped past 2³² µs.
    base: Option<u64>,
    last: u32,
    wraps: u64,
}

impl std::fmt::Debug for Live {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Live").field("tracks", &self.tracks).finish_non_exhaustive()
    }
}

async fn connect(host: &str, port: u16) -> Result<TcpStream, Error> {
    let addr = format!("{}:{port}", camstead_bridge::endpoint::url_host(host));
    let tcp = tokio::time::timeout(STEP, TcpStream::connect(&addr))
        .await
        .map_err(|_| Error::Failed(format!("{addr} didn't answer")))?
        .map_err(|e| Error::Failed(format!("{addr}: {}", e.kind())))?;
    let _ = tcp.set_nodelay(true);
    Ok(tcp)
}

/// The request, its answer's status and headers; the bytes read past them.
async fn request(tcp: &mut TcpStream, host: &str, path: &str, auth: &str) -> Result<(u16, String, BytesMut), Error> {
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {}\r\nAuthorization: Basic {auth}\r\nUser-Agent: Camstead-Hub\r\nAccept: */*\r\nConnection: close\r\n\r\n",
        camstead_bridge::endpoint::url_host(host)
    );
    tokio::time::timeout(STEP, tcp.write_all(req.as_bytes()))
        .await
        .map_err(|_| Error::Failed("the device stopped reading".into()))?
        .map_err(|e| Error::Failed(format!("the connection: {}", e.kind())))?;
    let mut buf = BytesMut::with_capacity(32 * 1024);
    loop {
        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = buf.split_to(end + 4);
            let text = String::from_utf8_lossy(&head).into_owned();
            let status = text.lines().next().unwrap_or_default().to_string();
            let code = status
                .split_whitespace()
                .nth(1)
                .and_then(|c| c.parse::<u16>().ok())
                .filter(|_| status.starts_with("HTTP/"))
                .ok_or_else(|| Error::NotBubble("no HTTP answer".into()))?;
            return Ok((code, text, buf));
        }
        if buf.len() > 8192 {
            return Err(Error::NotBubble("no HTTP answer".into()));
        }
        let mut chunk = [0u8; 8192];
        let n = tokio::time::timeout(STEP, tcp.read(&mut chunk))
            .await
            .map_err(|_| Error::Failed(format!("nothing for {} s", STEP.as_secs())))?
            .map_err(|e| Error::Failed(format!("the connection: {}", e.kind())))?;
        if n == 0 {
            return Err(Error::NotBubble("the device closed the connection".into()));
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().skip(1).find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case(name).then(|| v.trim())
    })
}

/// Opens stream `n` (11 main, 12 sub) of the device at `host:port`.
pub async fn open(host: &str, port: u16, user: &str, password: &str, n: u32) -> Result<Live, Error> {
    let mut tcp = connect(host, port).await?;
    let (code, head, rest) = request(&mut tcp, host, &format!("/livestream/{n}"), &basic(user, password)).await?;
    match code {
        200 => {}
        401 | 403 => return Err(Error::Refused),
        503 => return Err(Error::Busy),
        code => return Err(Error::NotBubble(format!("HTTP {code}"))),
    }
    let chunked = header(&head, "transfer-encoding").is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
    let mut body = Body {
        tcp,
        raw: rest,
        chunked,
        left: 0,
        out: BytesMut::with_capacity(64 * 1024),
    };
    // The description, up to its empty line.
    let tracks = loop {
        if let Some(end) = body.out.windows(4).position(|w| w == b"\r\n\r\n") {
            let text = String::from_utf8_lossy(&body.out[..end]).into_owned();
            body.out.advance(end + 4);
            break describe(&text);
        }
        if body.out.len() > 4096 {
            return Err(Error::NotBubble("no description of the stream".into()));
        }
        body.more().await?;
    };
    if tracks.video.is_none() {
        return Err(Error::NotBubble("a stream without video".into()));
    }
    debug!(stream = n, ?tracks, "ESeeCloud stream open");
    Ok(Live {
        body,
        tracks,
        base: None,
        last: 0,
        wraps: 0,
    })
}

impl Live {
    pub fn tracks(&self) -> Tracks {
        self.tracks
    }

    /// The stamp in milliseconds from the first packet, unwrapped.
    fn ms(&mut self, ts_us: u32) -> u64 {
        if self.base.is_some() && ts_us < self.last && self.last - ts_us > u32::MAX / 2 {
            self.wraps += 1;
        }
        self.last = ts_us;
        let full = (self.wraps << 32) | u64::from(ts_us);
        let base = *self.base.get_or_insert(full);
        full.saturating_sub(base) / 1000
    }

    async fn next_packet(&mut self) -> Result<(u8, u32, Bytes), Error> {
        loop {
            // Anything before a `$` is skipped.
            match self.body.out.iter().position(|b| *b == b'$') {
                Some(i) => self.body.out.advance(i),
                None => self.body.out.clear(),
            }
            if self.body.out.len() >= 8 {
                let size = u32::from_be_bytes([self.body.out[4], self.body.out[5], self.body.out[6], self.body.out[7]]) as usize;
                if !(12..=MAX_PACKET).contains(&size) {
                    return Err(Error::Failed(format!("a packet of {size} bytes")));
                }
                if self.body.out.len() >= 8 + size {
                    let mut p = self.body.out.split_to(8 + size);
                    p.advance(8);
                    let p = p.freeze();
                    let Some((pt, ts, payload)) = rtp(&p) else { continue };
                    let range = payload.as_ptr() as usize - p.as_ptr() as usize;
                    let data = p.slice(range..range + payload.len());
                    return Ok((pt, ts, data));
                }
            }
            self.body.more().await?;
        }
    }

    /// The next picture or piece of sound.
    pub async fn next_unit(&mut self) -> Result<Unit, Error> {
        loop {
            let (pt, ts, data) = self.next_packet().await?;
            if data.is_empty() {
                continue;
            }
            if let Some((vpt, codec)) = self.tracks.video
                && pt == vpt
            {
                let keyframe = camstead_cloudkeys::feed::is_keyframe(codec, &data);
                let ts_ms = self.ms(ts);
                return Ok(Unit::Video {
                    codec,
                    data,
                    keyframe,
                    ts_ms,
                });
            }
            if self.tracks.audio == Some(pt) {
                let ts_ms = self.ms(ts);
                return Ok(Unit::Audio {
                    format: AudioFormat::g711(AudioCodec::Pcma, 8000, 1),
                    data,
                    ts_ms,
                });
            }
        }
    }
}

#[async_trait::async_trait]
impl UnitSource for Live {
    async fn next(&mut self) -> Result<Unit, FeedError> {
        self.next_unit().await.map_err(FeedError::from)
    }
}

/// The device's picture (`/snapshot`), with the login as its own page
/// sends it.
pub async fn snapshot(host: &str, port: u16, user: &str, password: &str, wait: Duration) -> Result<Bytes, Error> {
    let auth = basic(user, password);
    let fetch = async {
        let mut tcp = connect(host, port).await?;
        let path = format!(
            "/snapshot?auth={}",
            percent_encoding::utf8_percent_encode(&auth, percent_encoding::NON_ALPHANUMERIC)
        );
        let (code, head, rest) = request(&mut tcp, host, &path, &auth).await?;
        match code {
            200 => {}
            401 | 403 => return Err(Error::Refused),
            code => return Err(Error::Failed(format!("the picture: HTTP {code}"))),
        }
        let chunked = header(&head, "transfer-encoding").is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
        let length = header(&head, "content-length").and_then(|v| v.parse::<usize>().ok());
        let mut body = Body {
            tcp,
            raw: rest,
            chunked,
            left: 0,
            out: BytesMut::new(),
        };
        loop {
            if length.is_some_and(|n| body.out.len() >= n) || body.out.len() > 4 * 1024 * 1024 {
                break;
            }
            if body.more().await.is_err() {
                break;
            }
        }
        let mut out = body.out.freeze();
        if let Some(n) = length {
            out.truncate(n);
        }
        if !out.starts_with(&[0xff, 0xd8]) {
            return Err(Error::Failed("the picture isn't a JPEG".into()));
        }
        Ok(out)
    };
    tokio::time::timeout(wait, fetch)
        .await
        .map_err(|_| Error::Failed("the picture didn't come".into()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_description_names_the_tracks() {
        let t = describe("v=0\r\nm=video 96 H265/90000\r\na=x\r\nm=audio 97 G711/8000/1\r\n");
        assert_eq!(t.video, Some((96, VideoCodec::H265)));
        assert_eq!(t.audio, Some(97));
        let t = describe("m=video 98 H264/90000");
        assert_eq!((t.video, t.audio), (Some((98, VideoCodec::H264)), None));
        assert_eq!(describe("nothing").video, None);
    }

    #[test]
    fn packets_round_trip() {
        let p = packet(96, 7, 1_000_000, &[0, 0, 0, 1, 0x65, 1, 2]);
        assert_eq!(&p[..1], b"$");
        let size = u32::from_be_bytes([p[4], p[5], p[6], p[7]]) as usize;
        assert_eq!(size, p.len() - 8);
        let (pt, ts, payload) = rtp(&p[8..]).unwrap();
        assert_eq!((pt, ts, payload), (96, 1_000_000, &[0u8, 0, 0, 1, 0x65, 1, 2][..]));
        assert!(rtp(&[0u8; 4]).is_none());
        // Version 1 isn't RTP.
        assert!(rtp(&[0x40; 16]).is_none());
    }

    #[test]
    fn the_login_as_basic() {
        // admin with an empty password, as the device's own page sends it.
        assert_eq!(basic("admin", ""), "YWRtaW46");
    }
}
