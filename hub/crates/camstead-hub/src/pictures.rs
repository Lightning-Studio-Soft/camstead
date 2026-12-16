//! Pictures from a camera's own video (ADR 0106), for cameras whose driver
//! has no picture of its own: the RTSP presets without a picture address,
//! ONVIF cameras whose `GetSnapshotUri` gives nothing, plain RTSP. One
//! H.264 keyframe becomes a JPEG (`camstead-picture`, OpenH264), only when
//! a picture is asked for: never the stream, never encoding video.
//!
//! - **Which cameras** (`cameras.rs`, `Runtime::keyframe_streams`): an
//!   H.264 stream the hub has registered, video on the LAN (no
//!   `capabilities.cloud_video`), not a battery camera nor one whose driver
//!   opens its streams on demand (a stream would wake it, or hold one of
//!   the few sessions it serves). The camera then reports
//!   `capabilities.snapshot`: the hub works it out each time it shows the
//!   camera, from what it stored, so restored cameras get it too.
//! - **Which keyframe:** the one that starts the asked stream's cached
//!   group of pictures (sub by default; as old as the camera's keyframe
//!   interval, 1–4 s on most). None cached: the stream is held open
//!   (acquire, start) until its next one, at most [`KEYFRAME_WAIT`], then
//!   let go; none then, the other stream's cached one. An event's picture
//!   wants a keyframe from after the event began, for up to
//!   [`EVENT_KEYFRAME_WAIT`], else the newest there is.
//! - **One stream at a time** (ADR 0039, as time lapse): a camera that
//!   can't serve both streams is held to nothing. A picture takes a
//!   keyframe from whichever stream flows (sub, or main while someone
//!   watches HD), so a picture never pauses a viewer's HD, never opens a
//!   second stream and never swaps them.
//! - **Privacy mode** refuses, before and after the wait: a private
//!   source has dropped its frames and doesn't start.

use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use camstead_core::api::StreamId;
use camstead_media::{MediaEngine, Source, SourceKey, VideoCodec, VideoFrame};
use tokio::sync::broadcast;
use tracing::debug;

use crate::error::ApiError;

/// Whether this build decodes keyframes (the `keyframe-pictures` feature,
/// on unless a phone build leaves it out).
pub const BUILT_IN: bool = cfg!(feature = "keyframe-pictures");

/// How long a picture waits for a keyframe when none is cached: a stream's
/// connection and then its next keyframe (every 1–4 s on most cameras).
pub const KEYFRAME_WAIT: Duration = Duration::from_secs(8);
/// How long an event's picture waits for a keyframe from after the event
/// began (alerts wait 10 s for their picture).
pub const EVENT_KEYFRAME_WAIT: Duration = Duration::from_secs(4);
/// A keyframe this long before a detection was reported counts as after
/// it: the camera reports a moment after it sees.
pub const EVENT_LOOKBACK: Duration = Duration::from_secs(1);

#[derive(Debug, thiserror::Error)]
pub enum Failed {
    #[error("camera is in privacy mode")]
    Private,
    #[error("no H.264 stream to take a picture from")]
    NoStream,
    #[error("no keyframe from the camera's video within {0:?}")]
    NoKeyframe(Duration),
    #[error("the camera's keyframe gave no picture: {0}")]
    Picture(String),
}

impl From<Failed> for ApiError {
    fn from(e: Failed) -> Self {
        match e {
            Failed::Private => ApiError::conflict("privacy", "camera is in privacy mode"),
            Failed::NoStream => ApiError::conflict("unsupported", e.to_string()),
            Failed::NoKeyframe(_) | Failed::Picture(_) => ApiError::conflict("camera_offline", e.to_string()),
        }
    }
}

/// A JPEG of camera `id`'s video, from the first of `streams` that has a
/// keyframe. `after`: only a keyframe received since then, waited for, else
/// the newest one cached (an event's picture).
pub async fn picture(engine: &MediaEngine, id: &str, streams: &[StreamId], after: Option<Instant>) -> Result<Bytes, Failed> {
    let sources: Vec<Source> = streams.iter().filter_map(|s| engine.source(&SourceKey::new(id, *s))).collect();
    if sources.is_empty() || !BUILT_IN {
        return Err(Failed::NoStream);
    }
    let private = || sources.iter().any(Source::is_private);
    if private() {
        return Err(Failed::Private);
    }
    let usable = |f: &VideoFrame| f.keyframe && f.codec == VideoCodec::H264;
    let recent = |f: &VideoFrame| usable(f) && after.is_none_or(|t| f.received >= t);
    let cached = |among: &[Source], ok: &(dyn Fn(&VideoFrame) -> bool + Sync)| {
        among.iter().find_map(|s| s.gop().into_iter().next().filter(|f| ok(f)))
    };
    // The asked stream; on a camera that serves one at a time, whichever
    // flows (nothing is opened for it).
    let single = engine.is_single_stream(id);
    let first = if single { &sources[..] } else { &sources[..1] };
    let started = Instant::now();
    let key = match cached(first, &recent) {
        Some(k) => k,
        None => {
            let wait = if after.is_some() { EVENT_KEYFRAME_WAIT } else { KEYFRAME_WAIT };
            match next_keyframe(first, !single, &recent, wait).await {
                Some(k) => k,
                // None came: the newest any stream has (another stream's,
                // or an event's from before it began).
                None => cached(&sources, &usable).ok_or(Failed::NoKeyframe(wait))?,
            }
        }
    };
    if private() {
        return Err(Failed::Private);
    }
    let jpeg = decode(&key).await?;
    debug!(
        camera = %id,
        width = jpeg.1,
        height = jpeg.2,
        bytes = jpeg.0.len(),
        ms = started.elapsed().as_millis() as u64,
        "picture from a keyframe"
    );
    Ok(jpeg.0)
}

/// The next keyframe of `sources` that's `wanted`, within `wait`. `hold`:
/// the stream is held open (acquire, start) until then, else it comes only
/// from a stream that flows anyway.
async fn next_keyframe(
    sources: &[Source],
    hold: bool,
    wanted: &(dyn Fn(&VideoFrame) -> bool + Sync),
    wait: Duration,
) -> Option<Arc<VideoFrame>> {
    let mut rxs: Vec<broadcast::Receiver<Arc<VideoFrame>>> = sources.iter().map(|s| s.subscribe().1).collect();
    if rxs.is_empty() {
        return None;
    }
    // Let go when this ends or is dropped (a request whose phone went away).
    let _held = hold.then(|| Held::new(sources));
    let next = async {
        loop {
            let (got, _, _) = futures::future::select_all(rxs.iter_mut().map(|rx| Box::pin(rx.recv()))).await;
            match got {
                Ok(f) if wanted(&f) => return Some(f),
                Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    };
    tokio::time::timeout(wait, next).await.ok().flatten()
}

/// Streams held open for a picture: acquired and started, released when
/// dropped. Unwatched then, they stop as any idle stream does (a warm sub
/// stays).
struct Held<'a>(&'a [Source]);

impl<'a> Held<'a> {
    fn new(sources: &'a [Source]) -> Self {
        for s in sources {
            s.acquire();
            s.start();
        }
        Self(sources)
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        for s in self.0 {
            s.release();
        }
    }
}

#[cfg(feature = "keyframe-pictures")]
async fn decode(key: &VideoFrame) -> Result<(Bytes, u32, u32), Failed> {
    let j = camstead_picture::from_frame(key)
        .await
        .map_err(|e| Failed::Picture(e.to_string()))?;
    Ok((Bytes::from(j.bytes), j.width, j.height))
}

#[cfg(not(feature = "keyframe-pictures"))]
async fn decode(_key: &VideoFrame) -> Result<(Bytes, u32, u32), Failed> {
    Err(Failed::NoStream)
}
