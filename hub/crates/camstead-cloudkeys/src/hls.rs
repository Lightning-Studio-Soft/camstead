//! A live HLS stream (RFC 8216) as a feed's units, for makers whose video
//! comes as HLS (Verkada's Streaming API, ADR 0073).
//!
//! - The playlist: a master playlist's variant is chosen (the highest or
//!   the lowest bandwidth), then its media playlist is followed: read again
//!   each target duration, or half of it when nothing was added (RFC 8216
//!   §6.3.4), from a few segments behind the live edge.
//! - Segments: MPEG-TS, read with [`crate::ts::TsUnits`], or fMP4 after its
//!   `#EXT-X-MAP` init segment, read with [`crate::fmp4::Fmp4Units`]: H.264
//!   or H.265 access units and AAC-LC. Segments under `#EXT-X-KEY`'s
//!   `AES-128` are decrypted (CBC, PKCS#7, the tag's IV or the media
//!   sequence number). A discontinuity starts the clock over where the last
//!   unit left it, so stamps only go forward. A segment the maker hasn't
//!   finished (`408`, `425`) is read at the next poll.
//! - Pacing: a segment arrives whole, seconds of video at once; its units
//!   leave at their own time, as a camera would send them (the media
//!   engine's viewers and recordings take them live). A stream that fell
//!   behind catches up rather than waiting.
//!
//! The driver ([`HlsFetch`]) says where the playlist is (its address may
//! carry a token that lapses: asked again after a refusal) and fetches each
//! address with its own client, so its secrets stay in the driver.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use aes::Aes128;
use aes::cipher::{BlockModeDecrypt, KeyIvInit, block_padding::Pkcs7};
use async_trait::async_trait;
use bytes::Bytes;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tracing::debug;
use url::Url;

use crate::feed::{FeedError, Unit, UnitSource};
use crate::fmp4::{Fmp4Units, parse_init};
use crate::ts::TsUnits;

/// Why a fetch failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FetchError {
    /// The address's token lapsed or was refused (`401`, `403`): the
    /// playlist's address is asked for again, once.
    #[error("refused")]
    Expired,
    /// Not there (`404`): a segment that left the playlist already.
    #[error("not found")]
    Gone,
    /// Not finished yet (`408`, `425`): read again at the next poll.
    #[error("not ready")]
    NotYet,
    #[error("{0}")]
    Failed(FeedError),
}

/// How the stream reaches the maker.
#[async_trait]
pub trait HlsFetch: Send + Sync {
    /// The playlist's address now (master or media). `refresh`: the last
    /// one was refused, so a new token is wanted.
    async fn playlist(&self, refresh: bool) -> Result<Url, FeedError>;

    /// The body at `url` (a playlist, an init segment, a segment, a key),
    /// resolved against the playlist's address.
    async fn get(&self, url: &Url) -> Result<Bytes, FetchError>;
}

/// Which variant of a master playlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variant {
    Highest,
    Lowest,
}

#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// Segments behind the live edge to start from (each starts at a
    /// keyframe, so the first picture comes at once).
    pub behind: usize,
    /// No new segment for this many target durations (at least
    /// `min_stall`): the stream ended.
    pub stall_targets: u32,
    pub min_stall: Duration,
    /// Never read the playlist more often than this.
    pub poll_floor: Duration,
    /// Behind by more than this: the units go at once, and the pacing
    /// starts over from the next.
    pub max_lag: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            behind: 2,
            stall_targets: 3,
            min_stall: Duration::from_secs(10),
            poll_floor: Duration::from_millis(500),
            max_lag: Duration::from_secs(4),
        }
    }
}

/// `#EXT-X-KEY` with `METHOD=AES-128`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    pub uri: String,
    /// The tag's IV; none: the media sequence number.
    pub iv: Option<[u8; 16]>,
}

/// One segment of a media playlist.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub sequence: u64,
    pub uri: String,
    pub duration: f64,
    pub discontinuity: bool,
    pub key: Option<Key>,
    /// Its init segment (`#EXT-X-MAP`): fMP4.
    pub map: Option<Map>,
}

/// `#EXT-X-MAP`: an fMP4 init segment, and the key it's under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Map {
    pub uri: String,
    pub key: Option<Key>,
}

/// A media playlist, as read.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MediaPlaylist {
    pub target: f64,
    pub segments: Vec<Segment>,
    /// `#EXT-X-ENDLIST`: no more segments will come.
    pub ended: bool,
    /// What the hub can't read: `SAMPLE-AES`, byte ranges.
    pub unsupported: Option<String>,
}

impl MediaPlaylist {
    /// Its segments are fMP4.
    pub fn fmp4(&self) -> bool {
        self.segments.iter().any(|s| s.map.is_some())
    }
}

/// A master playlist's variant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamInf {
    pub bandwidth: u64,
    pub resolution: Option<(u32, u32)>,
    pub uri: String,
}

/// What a playlist is.
#[derive(Debug, Clone, PartialEq)]
pub enum Playlist {
    Master(Vec<StreamInf>),
    Media(MediaPlaylist),
}

/// An attribute list's value (`BANDWIDTH=…`, `URI="…"`).
fn attribute(list: &str, name: &str) -> Option<String> {
    let mut rest = list;
    while !rest.is_empty() {
        let (key, after) = rest.split_once('=')?;
        let (value, next) = if let Some(quoted) = after.strip_prefix('"') {
            let end = quoted.find('"')?;
            (&quoted[..end], quoted[end + 1..].trim_start_matches(','))
        } else {
            match after.split_once(',') {
                Some((v, n)) => (v, n),
                None => (after, ""),
            }
        };
        if key.trim().eq_ignore_ascii_case(name) {
            return Some(value.to_string());
        }
        rest = next;
    }
    None
}

/// A hex IV (`0x…`, 32 digits).
fn iv_of(hex: &str) -> Option<[u8; 16]> {
    let h = hex.trim().strip_prefix("0x").or_else(|| hex.trim().strip_prefix("0X"))?;
    let bytes = (0..16)
        .map(|i| u8::from_str_radix(h.get(i * 2..i * 2 + 2)?, 16).ok())
        .collect::<Option<Vec<u8>>>()?;
    bytes.try_into().ok()
}

/// Reads a playlist (`#EXTM3U` first).
pub fn parse(text: &str) -> Result<Playlist, FeedError> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    if lines.next() != Some("#EXTM3U") {
        return Err(FeedError::Camera("the maker's HLS playlist didn't read".into()));
    }
    let mut variants = Vec::new();
    let mut media = MediaPlaylist::default();
    let mut sequence = 0u64;
    let mut duration: Option<f64> = None;
    let mut discontinuity = false;
    let mut key: Option<Key> = None;
    let mut map: Option<Map> = None;
    let mut pending_inf: Option<(u64, Option<(u32, u32)>)> = None;
    for line in lines {
        if let Some(rest) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            let bandwidth = attribute(rest, "BANDWIDTH").and_then(|b| b.parse().ok()).unwrap_or(0);
            let resolution = attribute(rest, "RESOLUTION").and_then(|r| {
                let (w, h) = r.split_once(['x', 'X'])?;
                Some((w.parse().ok()?, h.parse().ok()?))
            });
            pending_inf = Some((bandwidth, resolution));
        } else if let Some(rest) = line.strip_prefix("#EXT-X-TARGETDURATION:") {
            media.target = rest.trim().parse().unwrap_or(0.0);
        } else if let Some(rest) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            sequence = rest.trim().parse().unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("#EXTINF:") {
            duration = rest.split(',').next().and_then(|d| d.trim().parse().ok());
        } else if line == "#EXT-X-DISCONTINUITY" {
            discontinuity = true;
        } else if line == "#EXT-X-ENDLIST" {
            media.ended = true;
        } else if let Some(rest) = line.strip_prefix("#EXT-X-KEY:") {
            key = match attribute(rest, "METHOD").as_deref() {
                Some("NONE") | None => None,
                Some("AES-128") => attribute(rest, "URI").map(|uri| Key {
                    uri,
                    iv: attribute(rest, "IV").as_deref().and_then(iv_of),
                }),
                Some(other) => {
                    media.unsupported = Some(format!("the maker's HLS is encrypted with {other}"));
                    None
                }
            };
        } else if let Some(rest) = line.strip_prefix("#EXT-X-MAP:") {
            if attribute(rest, "BYTERANGE").is_some() {
                media.unsupported = Some("the maker's HLS init segment is a byte range".into());
            }
            map = attribute(rest, "URI").map(|uri| Map { uri, key: key.clone() });
        } else if line.starts_with("#EXT-X-BYTERANGE") {
            media.unsupported = Some("the maker's HLS segments are byte ranges".into());
        } else if line.starts_with('#') {
            // Tags the hub doesn't need (#EXT-X-VERSION, #EXT-X-PROGRAM-DATE-TIME…).
        } else if let Some((bandwidth, resolution)) = pending_inf.take() {
            variants.push(StreamInf {
                bandwidth,
                resolution,
                uri: line.to_string(),
            });
        } else {
            media.segments.push(Segment {
                sequence,
                uri: line.to_string(),
                duration: duration.take().unwrap_or(media.target),
                discontinuity: std::mem::take(&mut discontinuity),
                key: key.clone(),
                map: map.clone(),
            });
            sequence += 1;
        }
    }
    if !variants.is_empty() {
        return Ok(Playlist::Master(variants));
    }
    Ok(Playlist::Media(media))
}

/// The variant to follow.
pub fn choose(variants: &[StreamInf], which: Variant) -> Option<&StreamInf> {
    match which {
        Variant::Highest => variants.iter().max_by_key(|v| v.bandwidth),
        Variant::Lowest => variants.iter().min_by_key(|v| v.bandwidth),
    }
}

/// AES-128-CBC with PKCS#7: `None` when it doesn't decrypt.
pub fn decrypt(data: &[u8], key: &[u8; 16], iv: &[u8; 16]) -> Option<Vec<u8>> {
    if data.is_empty() || !data.len().is_multiple_of(16) {
        return None;
    }
    cbc::Decryptor::<Aes128>::new(key.into(), iv.into())
        .decrypt_padded_vec::<Pkcs7>(data)
        .ok()
}

/// RFC 8216's IV for a key without one: the media sequence number.
fn sequence_iv(sequence: u64) -> [u8; 16] {
    let mut iv = [0u8; 16];
    iv[8..].copy_from_slice(&sequence.to_be_bytes());
    iv
}

/// A playing HLS stream; dropping it stops the reading.
pub struct HlsStream {
    rx: mpsc::Receiver<Result<Unit, FeedError>>,
    task: JoinHandle<()>,
    max_lag: Duration,
    /// Wall time and stamp the pacing counts from.
    anchor: Option<(Instant, u64)>,
}

impl Drop for HlsStream {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// How segments come apart.
enum Demux {
    Ts(TsUnits),
    /// The init segment's address and its reader.
    Fmp4(Option<(String, Fmp4Units)>),
}

/// The reader's state: where it is in the media playlist.
struct Reader {
    fetch: Arc<dyn HlsFetch>,
    which: Variant,
    timing: Timing,
    media: Url,
    next: Option<u64>,
    demux: Demux,
    keys: HashMap<String, [u8; 16]>,
    /// Added to every stamp after a discontinuity.
    offset_ms: u64,
    last_ms: u64,
}

/// What reading one segment came to.
enum Read {
    Done,
    /// Gone already, or its address lapsed: on to the next.
    Skipped,
    /// Not finished: this one again at the next poll.
    Later,
}

impl Reader {
    /// The media playlist's address from the maker's playlist (a master
    /// one names its variants).
    async fn resolve(fetch: &dyn HlsFetch, which: Variant, refresh: bool) -> Result<(Url, MediaPlaylist), FeedError> {
        let mut url = fetch.playlist(refresh).await?;
        for _ in 0..2 {
            let body = match fetch.get(&url).await {
                Ok(b) => b,
                Err(FetchError::Expired) => return Err(FeedError::Refused),
                Err(FetchError::Gone | FetchError::NotYet) => {
                    return Err(FeedError::Camera("the maker has no stream for this camera now".into()));
                }
                Err(FetchError::Failed(e)) => return Err(e),
            };
            match parse(&String::from_utf8_lossy(&body))? {
                Playlist::Media(m) => return Ok((url, m)),
                Playlist::Master(v) => {
                    let pick = choose(&v, which).ok_or_else(|| FeedError::Camera("the HLS playlist names no stream".into()))?;
                    url = url
                        .join(&pick.uri)
                        .map_err(|_| FeedError::Camera("the HLS playlist's address didn't read".into()))?;
                }
            }
        }
        Err(FeedError::Camera("the HLS playlists don't end in a media playlist".into()))
    }

    /// The media playlist again; a refusal asks for a new address once.
    async fn reread(&mut self) -> Result<MediaPlaylist, FeedError> {
        match self.fetch.get(&self.media).await {
            Ok(body) => match parse(&String::from_utf8_lossy(&body))? {
                Playlist::Media(m) => Ok(m),
                Playlist::Master(_) => Err(FeedError::Camera("the media playlist turned into a master one".into())),
            },
            Err(FetchError::Expired) => {
                let (url, m) = Self::resolve(self.fetch.as_ref(), self.which, true).await?;
                self.media = url;
                Ok(m)
            }
            Err(FetchError::Gone) => Err(FeedError::Camera("the maker's stream ended".into())),
            Err(FetchError::NotYet) => Ok(MediaPlaylist::default()),
            Err(FetchError::Failed(e)) => Err(e),
        }
    }

    fn url(&self, uri: &str) -> Result<Url, FeedError> {
        self.media
            .join(uri)
            .map_err(|_| FeedError::Camera("an HLS address didn't read".into()))
    }

    /// The bytes at `uri`, decrypted under `key` (`sequence`: its IV when
    /// the key gives none).
    async fn fetch(&mut self, uri: &str, key: Option<&Key>, sequence: u64) -> Result<Result<Bytes, FetchError>, FeedError> {
        let url = self.url(uri)?;
        let body = match self.fetch.get(&url).await {
            Ok(b) => b,
            Err(e) => return Ok(Err(e)),
        };
        let Some(key) = key else { return Ok(Ok(body)) };
        let secret = match self.keys.get(&key.uri) {
            Some(k) => *k,
            None => {
                let kurl = self.url(&key.uri)?;
                let raw = match self.fetch.get(&kurl).await {
                    Ok(b) => b,
                    Err(e) => return Ok(Err(e)),
                };
                let k: [u8; 16] = raw
                    .as_ref()
                    .try_into()
                    .map_err(|_| FeedError::Camera("the maker's HLS key isn't 16 bytes".into()))?;
                self.keys.insert(key.uri.clone(), k);
                k
            }
        };
        let iv = key.iv.unwrap_or_else(|| sequence_iv(sequence));
        decrypt(&body, &secret, &iv)
            .map(|plain| Ok(Bytes::from(plain)))
            .ok_or_else(|| FeedError::Camera("an HLS segment didn't decrypt".into()))
    }

    /// Reads one segment into units.
    async fn segment(&mut self, seg: &Segment, tx: &mpsc::Sender<Result<Unit, FeedError>>) -> Result<Read, FeedError> {
        // An fMP4 segment's init segment, read once (and again when it changes).
        if let Some(map) = &seg.map {
            let current = matches!(&self.demux, Demux::Fmp4(Some((uri, _))) if *uri == map.uri);
            if !current {
                let init = match self.fetch(&map.uri, map.key.as_ref(), seg.sequence).await? {
                    Ok(b) => b,
                    Err(FetchError::Expired) => return self.lapsed().await,
                    Err(FetchError::NotYet) => return Ok(Read::Later),
                    Err(FetchError::Gone) => return Ok(Read::Skipped),
                    Err(FetchError::Failed(e)) => return Err(e),
                };
                let parsed = parse_init(&init)?;
                // A new init after units went out: the clock goes on.
                if matches!(self.demux, Demux::Fmp4(Some(_))) || self.last_ms > 0 {
                    self.offset_ms = self.last_ms + 40;
                }
                self.demux = Demux::Fmp4(Some((map.uri.clone(), Fmp4Units::new(parsed))));
            }
        } else if !matches!(self.demux, Demux::Ts(_)) {
            self.demux = Demux::Ts(TsUnits::new());
        }
        let body = match self.fetch(&seg.uri, seg.key.as_ref(), seg.sequence).await? {
            Ok(b) => b,
            Err(FetchError::Gone) => return Ok(Read::Skipped),
            Err(FetchError::NotYet) => return Ok(Read::Later),
            // The token in the segment's address lapsed: the playlist
            // again, with a new one, names it anew.
            Err(FetchError::Expired) => return self.lapsed().await,
            Err(FetchError::Failed(e)) => return Err(e),
        };
        if seg.discontinuity && self.next.is_some() {
            self.offset_ms = self.last_ms + 40;
            match &mut self.demux {
                Demux::Ts(t) => *t = TsUnits::new(),
                Demux::Fmp4(Some((_, f))) => *f = Fmp4Units::new(f.init().clone()),
                Demux::Fmp4(None) => {}
            }
        }
        let mut units = Vec::new();
        match &mut self.demux {
            Demux::Ts(t) => {
                t.push(&body);
                t.flush();
                if t.skipped() > 0 && t.is_empty() {
                    return Err(FeedError::Unsupported("the maker's HLS segments aren't MPEG-TS".into()));
                }
                while let Some(u) = t.pop() {
                    units.push(u);
                }
            }
            Demux::Fmp4(Some((_, f))) => {
                f.push(&body);
                while let Some(u) = f.pop() {
                    units.push(u);
                }
            }
            Demux::Fmp4(None) => {}
        }
        for mut unit in units {
            match &mut unit {
                Unit::Video { ts_ms, .. } | Unit::Audio { ts_ms, .. } => {
                    *ts_ms += self.offset_ms;
                    self.last_ms = self.last_ms.max(*ts_ms);
                }
            }
            if tx.send(Ok(unit)).await.is_err() {
                return Ok(Read::Done);
            }
        }
        Ok(Read::Done)
    }

    /// An address's token lapsed: the playlist's address anew.
    async fn lapsed(&mut self) -> Result<Read, FeedError> {
        let (url, _) = Self::resolve(self.fetch.as_ref(), self.which, true).await?;
        self.media = url;
        Ok(Read::Skipped)
    }

    async fn run(mut self, mut playlist: MediaPlaylist, tx: mpsc::Sender<Result<Unit, FeedError>>) {
        let mut last_new = Instant::now();
        loop {
            if let Some(why) = playlist.unsupported.take() {
                let _ = tx.send(Err(FeedError::Unsupported(why))).await;
                return;
            }
            let target = Duration::from_secs_f64(playlist.target.clamp(0.5, 30.0));
            if self.next.is_none() && !playlist.segments.is_empty() {
                let n = playlist.segments.len();
                let from = n.saturating_sub(self.timing.behind.max(1));
                self.next = Some(playlist.segments[from].sequence);
            }
            let mut added = false;
            let segments: Vec<Segment> = playlist
                .segments
                .iter()
                .filter(|s| Some(s.sequence) >= self.next)
                .cloned()
                .collect();
            for seg in segments {
                match self.segment(&seg, &tx).await {
                    Ok(Read::Done | Read::Skipped) => {
                        added = true;
                        self.next = Some(seg.sequence + 1);
                    }
                    Ok(Read::Later) => break,
                    Err(e) => {
                        let _ = tx.send(Err(e)).await;
                        return;
                    }
                }
                if tx.is_closed() {
                    return;
                }
            }
            if added {
                last_new = Instant::now();
            } else if playlist.ended {
                let _ = tx.send(Err(FeedError::Camera("the maker's stream ended".into()))).await;
                return;
            }
            let stall = (target * self.timing.stall_targets).max(self.timing.min_stall);
            if last_new.elapsed() > stall {
                let _ = tx
                    .send(Err(FeedError::Camera(format!(
                        "no new video from the maker for {} s",
                        stall.as_secs()
                    ))))
                    .await;
                return;
            }
            let wait = if added { target } else { target / 2 };
            tokio::time::sleep(wait.max(self.timing.poll_floor)).await;
            playlist = match self.reread().await {
                Ok(p) => p,
                Err(e) => {
                    let _ = tx.send(Err(e)).await;
                    return;
                }
            };
            // The maker restarted its sequence (a new stream): from its edge.
            if let (Some(next), Some(last)) = (self.next, playlist.segments.last())
                && last.sequence + 1 < next
            {
                debug!("the HLS sequence started over; following from its live edge");
                self.next = None;
            }
        }
    }
}

impl HlsStream {
    /// Reads the playlist (an error here is the stream's), then follows it.
    pub async fn open(fetch: Arc<dyn HlsFetch>, which: Variant, timing: Timing) -> Result<Self, FeedError> {
        let (media, playlist) = match Reader::resolve(fetch.as_ref(), which, false).await {
            Err(FeedError::Refused) => Reader::resolve(fetch.as_ref(), which, true).await?,
            r => r?,
        };
        if let Some(why) = &playlist.unsupported {
            return Err(FeedError::Unsupported(why.clone()));
        }
        let (tx, rx) = mpsc::channel(4096);
        let reader = Reader {
            fetch,
            which,
            timing,
            media,
            next: None,
            demux: Demux::Ts(TsUnits::new()),
            keys: HashMap::new(),
            offset_ms: 0,
            last_ms: 0,
        };
        let task = tokio::spawn(reader.run(playlist, tx));
        Ok(Self {
            rx,
            task,
            max_lag: timing.max_lag,
            anchor: None,
        })
    }
}

#[async_trait]
impl UnitSource for HlsStream {
    async fn next(&mut self) -> Result<Unit, FeedError> {
        let unit = match self.rx.recv().await {
            Some(r) => r?,
            None => return Err(FeedError::Camera("the maker's stream ended".into())),
        };
        let ts = match &unit {
            Unit::Video { ts_ms, .. } | Unit::Audio { ts_ms, .. } => *ts_ms,
        };
        let now = Instant::now();
        let (at, from) = *self.anchor.get_or_insert((now, ts));
        let due = at + Duration::from_millis(ts.saturating_sub(from));
        if due > now {
            tokio::time::sleep_until(due).await;
        } else if now - due > self.max_lag {
            // Far behind (a slow segment): from here, as it comes.
            self.anchor = Some((now, ts));
        }
        Ok(unit)
    }
}

/// A sliding window of a live playlist's segments (tests and fakes).
#[derive(Debug, Clone, Default)]
pub struct Window {
    pub first: u64,
    pub segments: std::collections::VecDeque<(u64, f64)>,
}

impl Window {
    /// The media playlist for the window, each segment at `uri(seq)`, after
    /// `head` (`#EXT-X-MAP:…`, `#EXT-X-KEY:…` lines, or nothing).
    pub fn playlist(&self, target: u32, head: &str, uri: impl Fn(u64) -> String) -> String {
        let mut out = format!(
            "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:{target}\n#EXT-X-MEDIA-SEQUENCE:{}\n{head}",
            self.segments.front().map_or(self.first, |s| s.0)
        );
        for (seq, duration) in &self.segments {
            out.push_str(&format!("#EXTINF:{duration:.3},\n{}\n", uri(*seq)));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn master_and_media_playlists_read() {
        let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360,CODECS=\"avc1.4d401e,mp4a.40.2\"\nlow/index.m3u8?jwt=a\n#EXT-X-STREAM-INF:BANDWIDTH=4000000,RESOLUTION=1920x1080\nhigh/index.m3u8?jwt=a\n";
        let Playlist::Master(v) = parse(master).unwrap() else { panic!() };
        assert_eq!(v.len(), 2);
        assert_eq!(choose(&v, Variant::Highest).unwrap().resolution, Some((1920, 1080)));
        assert_eq!(choose(&v, Variant::Lowest).unwrap().uri, "low/index.m3u8?jwt=a");
        let media = "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:41\n#EXTINF:2.000,\nseg41.ts\n#EXT-X-DISCONTINUITY\n#EXTINF:1.5,\nseg42.ts?t=1\n";
        let Playlist::Media(m) = parse(media).unwrap() else { panic!() };
        assert_eq!(m.target, 2.0);
        assert_eq!(m.segments.len(), 2);
        assert_eq!((m.segments[0].sequence, m.segments[0].uri.as_str()), (41, "seg41.ts"));
        assert!(m.segments[1].discontinuity && !m.segments[0].discontinuity);
        assert_eq!(m.segments[1].duration, 1.5);
        assert!(!m.ended && !m.fmp4() && m.unsupported.is_none());
        assert!(parse("not a playlist").is_err());
        let fmp4 = "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"enc1.key?x=1\",IV=0x000102030405060708090a0b0c0d0e0f\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:2,\na.m4s\n#EXT-X-KEY:METHOD=NONE\n#EXTINF:2,\nb.m4s\n#EXT-X-ENDLIST\n";
        let Playlist::Media(m) = parse(fmp4).unwrap() else { panic!() };
        assert!(m.fmp4() && m.ended);
        let key = m.segments[0].key.clone().unwrap();
        assert_eq!(key.uri, "enc1.key?x=1");
        assert_eq!(key.iv.unwrap()[15], 15);
        assert_eq!(
            m.segments[0].map.as_ref().unwrap().key.as_ref(),
            Some(&key),
            "the init under the key"
        );
        assert!(m.segments[1].key.is_none());
        let Playlist::Media(m) = parse("#EXTM3U\n#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"k\"\n#EXTINF:2,\na.ts\n").unwrap() else {
            panic!()
        };
        assert!(m.unsupported.is_some());
        assert_eq!(attribute("A=1,URI=\"x,y\",B=2", "B").as_deref(), Some("2"));
        assert_eq!(attribute("A=1,URI=\"x,y\",B=2", "uri").as_deref(), Some("x,y"));
        assert_eq!(sequence_iv(258)[14..], [1, 2]);
    }

    #[test]
    fn aes_128_round_trips() {
        use aes::cipher::BlockModeEncrypt;
        let key = [7u8; 16];
        let iv = sequence_iv(41);
        let plain = b"a segment's bytes, any length".to_vec();
        let enc = cbc::Encryptor::<Aes128>::new(&key.into(), &iv.into()).encrypt_padded_vec::<Pkcs7>(&plain);
        assert_eq!(decrypt(&enc, &key, &iv), Some(plain));
        assert_eq!(decrypt(&enc, &[8u8; 16], &iv), None);
        assert_eq!(decrypt(b"short", &key, &iv), None);
    }

    /// A playlist that grows by one 1 s segment a second (paused time),
    /// MPEG-TS or fMP4.
    struct Growing {
        start: Instant,
        segments: HashMap<u64, Bytes>,
        init: Option<Bytes>,
        expired_once: Mutex<bool>,
        refreshes: Mutex<u32>,
    }

    impl Growing {
        fn ts() -> Self {
            use camstead_mpegts::{Muxer, stream_type};
            let mut segments = HashMap::new();
            for seq in 0..40u64 {
                let mut mux = Muxer::new(&[stream_type::H264]);
                let mut ts = mux.tables();
                for f in 0..10u64 {
                    let pts = 90_000 + (seq * 10 + f) * 9000;
                    let data: &[u8] = if f == 0 {
                        &[0, 0, 0, 1, 0x67, 1, 0, 0, 0, 1, 0x68, 2, 0, 0, 0, 1, 0x65, 3]
                    } else {
                        &[0, 0, 0, 1, 0x41, 4]
                    };
                    ts.extend(mux.pes(0, pts, None, data, f == 0));
                }
                segments.insert(seq, Bytes::from(ts));
            }
            Self::with(segments, None)
        }

        fn fmp4() -> Self {
            use camstead_media::mp4::{Fmp4Writer, Sample, VideoConfig};
            let aus = crate::testing::pattern(crate::VideoCodec::H264);
            let cfg = VideoConfig::from_keyframe(camstead_media::VideoCodec::H264, &aus[0]).unwrap();
            let mut w = Fmp4Writer::new();
            let init = w.init_segment(&cfg, 320, 180);
            let mut segments = HashMap::new();
            for seq in 0..40u64 {
                let samples: Vec<Sample> = (0..10)
                    .map(|f| Sample {
                        annexb: aus[f % aus.len()].to_vec(),
                        keyframe: f == 0,
                        duration: 9000,
                    })
                    .collect();
                segments.insert(seq, Bytes::from(w.fragment(&samples)));
            }
            Self::with(segments, Some(Bytes::from(init)))
        }

        fn with(segments: HashMap<u64, Bytes>, init: Option<Bytes>) -> Self {
            Self {
                start: Instant::now(),
                segments,
                init,
                expired_once: Mutex::new(false),
                refreshes: Mutex::new(0),
            }
        }

        fn live(&self) -> u64 {
            5 + self.start.elapsed().as_secs()
        }
    }

    #[async_trait]
    impl HlsFetch for Growing {
        async fn playlist(&self, refresh: bool) -> Result<Url, FeedError> {
            if refresh {
                *self.refreshes.lock().unwrap() += 1;
            }
            let token = if refresh { "b" } else { "a" };
            Ok(Url::parse(&format!("https://maker.test/live/master.m3u8?jwt={token}")).unwrap())
        }

        async fn get(&self, url: &Url) -> Result<Bytes, FetchError> {
            let path = url.path();
            if path.ends_with("master.m3u8") {
                return Ok(Bytes::from_static(b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1000\nmedia.m3u8\n"));
            }
            if path.ends_with("init.mp4") {
                return self.init.clone().ok_or(FetchError::Gone);
            }
            if path.ends_with("media.m3u8") {
                let live = self.live();
                // The first token lapses at the 3rd second.
                if self.start.elapsed() >= Duration::from_secs(3) && !std::mem::replace(&mut *self.expired_once.lock().unwrap(), true) {
                    return Err(FetchError::Expired);
                }
                let w = Window {
                    first: 0,
                    segments: (live.saturating_sub(4)..live).map(|s| (s, 1.0)).collect(),
                };
                let head = if self.init.is_some() { "#EXT-X-MAP:URI=\"init.mp4\"\n" } else { "" };
                return Ok(Bytes::from(w.playlist(1, head, |s| format!("seg{s}.ts"))));
            }
            let seq: u64 = path
                .trim_start_matches("/live/seg")
                .trim_end_matches(".ts")
                .parse()
                .map_err(|_| FetchError::Gone)?;
            // The live edge's newest segment isn't finished the first time.
            if seq + 1 == self.live() && self.start.elapsed().subsec_millis() < 100 {
                return Err(FetchError::NotYet);
            }
            self.segments.get(&seq).cloned().ok_or(FetchError::Gone)
        }
    }

    async fn plays(fetch: Arc<Growing>) {
        let mut s = HlsStream::open(Arc::clone(&fetch) as Arc<dyn HlsFetch>, Variant::Highest, Timing::default())
            .await
            .unwrap();
        let t0 = Instant::now();
        let Unit::Video { keyframe, ts_ms, .. } = s.next().await.unwrap() else {
            panic!()
        };
        assert!(keyframe, "a segment starts at a keyframe");
        assert_eq!(ts_ms, 0);
        let mut last = 0;
        let mut frames = 1;
        while t0.elapsed() < Duration::from_secs(8) {
            let Unit::Video { ts_ms, .. } = s.next().await.unwrap() else {
                panic!()
            };
            assert!(ts_ms > last, "{ts_ms} after {last}");
            last = ts_ms;
            frames += 1;
        }
        // Paced: about 10 frames a second, not a burst.
        assert!((70..=95).contains(&frames), "{frames} frames in 8 s");
        assert_eq!(*fetch.refreshes.lock().unwrap(), 1, "a new token after the refusal");
    }

    #[tokio::test(start_paused = true)]
    async fn a_live_ts_playlist_plays_in_time_from_near_its_edge_across_a_lapsed_token() {
        plays(Arc::new(Growing::ts())).await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_live_fmp4_playlist_plays_the_same() {
        plays(Arc::new(Growing::fmp4())).await;
    }
}
