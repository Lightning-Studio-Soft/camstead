//! Live video from Nest cameras that stream over RTSP (the older ones:
//! Nest Cam IQ, Nest Cam Indoor and Outdoor, Nest Hello, Nest Hub Max).
//!
//! `GenerateRtspStream` hands out an `rtsps://` link on Google's servers
//! with its own token (`?auth=`), valid for five minutes and extended with
//! `ExtendRtspStream` before that (the link stays the same), and
//! `StopRtspStream` ends it. The hub connects over TLS with Google's
//! certificate checked against the web's authorities (ADR 0055's bridge in
//! its web PKI mode, `camstead_rtsps::open_verified`: never pinned, never
//! skipped), then reads it with retina: H.264 in Annex B with its
//! parameter sets before each keyframe, and AAC-LC as it came.
//!
//! The link carries a token: it's never logged, and it reaches retina only
//! through the loopback bridge.

use std::sync::Arc;
use std::time::Duration;

use camstead_core::driver::DriverError;
use futures::StreamExt;
use retina::client::{PlayOptions, SessionGroup, SessionOptions, SetupOptions, TcpTransportOptions, Transport};
use retina::codec::{CodecItem, FrameFormat, ParameterSetInsertion, ParametersRef};
use rustls::RootCertStore;
use tokio::sync::{mpsc, oneshot, watch};
use tracing::{debug, info, warn};

use crate::api::{self, Lease};
use crate::auth::Account;
use crate::live::{Call, Sample, Sound};

/// The longest a describe, setup or play may take.
const STEP_WAIT: Duration = Duration::from_secs(10);
/// No picture for this long: the stream is gone.
const STALL: Duration = Duration::from_secs(10);

/// Starts an RTSP stream from Google for `device` (`enterprises/…/devices/…`).
pub async fn start(account: Arc<Account>, device: String, roots: Arc<RootCertStore>) -> Result<Call, DriverError> {
    let lease = api::generate_rtsp(&account, &device).await?;
    match open(&lease, roots).await {
        Ok((session, video, audio)) => {
            let (tx, rx) = mpsc::channel(256);
            let (ended_tx, ended_rx) = watch::channel(None);
            let (stop_tx, stop_rx) = oneshot::channel();
            info!(device = %api::short(&device), "live view through Google's cloud: RTSP");
            tokio::spawn(async move {
                let reason = run(session, video, audio, &tx, stop_rx, &account, &device, lease).await;
                info!(device = %api::short(&device), %reason, "live view through Google's cloud ended");
                let _ = ended_tx.send(Some(reason));
            });
            Ok(Call {
                samples: rx,
                ended: ended_rx,
                stop: stop_tx,
            })
        }
        Err(e) => {
            // Google's stream was made: give it back.
            let _ = api::stop(&account, &device, &lease).await;
            Err(e)
        }
    }
}

type Playing = retina::client::Demuxed;

/// The bridge, then retina: describe, the video track (and AAC sound when
/// there is some), play.
async fn open(lease: &Lease, roots: Arc<RootCertStore>) -> Result<(Playing, usize, Option<(usize, Sound)>), DriverError> {
    let url = url::Url::parse(&lease.url).map_err(|_| DriverError::Other("Google's stream link didn't read".into()))?;
    let bridge = camstead_rtsps::open_verified(&url, roots).await.map_err(|e| match e {
        camstead_rtsps::Error::Tls(m) => DriverError::Other(format!("Google's stream server's certificate: {m}")),
        e => DriverError::Offline(format!("Google's stream server: {e}")),
    })?;
    let opts = SessionOptions::default()
        .user_agent("camstead-hub".to_string())
        .session_group(Arc::new(SessionGroup::default()));
    let mut session = tokio::time::timeout(STEP_WAIT, retina::client::Session::describe(bridge.url().clone(), opts))
        .await
        .map_err(|_| DriverError::Offline("Google's stream didn't describe itself in time".into()))?
        .map_err(|e| DriverError::Offline(format!("Google's stream: {}", step_error(&e))))?;
    let video = session
        .streams()
        .iter()
        .position(|s| s.media() == "video" && s.encoding_name().eq_ignore_ascii_case("h264"))
        .ok_or_else(|| DriverError::Unsupported("Google's stream has no H.264 video".into()))?;
    let audio = session.streams().iter().enumerate().find_map(|(i, s)| {
        if s.media() != "audio" || !s.encoding_name().eq_ignore_ascii_case("mpeg4-generic") {
            return None;
        }
        let ParametersRef::Audio(a) = s.parameters()? else { return None };
        let asc: Arc<[u8]> = a.extra_data().to_vec().into();
        let channels = s.channels().map_or(1, |c| u8::try_from(c.get()).unwrap_or(1));
        Some((
            i,
            Sound::Aac {
                rate: s.clock_rate_hz(),
                channels,
                asc,
            },
        ))
    });
    let format = FrameFormat {
        h26x_framing: retina::codec::h26x::Framing::AnnexB,
        parameter_set_insertion: ParameterSetInsertion::EachKeyFrame,
        aac_framing: retina::codec::aac::Framing::Raw,
    };
    let setup = || {
        SetupOptions::default()
            .transport(Transport::Tcp(TcpTransportOptions::default()))
            .frame_format(format)
    };
    tokio::time::timeout(STEP_WAIT, session.setup(video, setup()))
        .await
        .map_err(|_| DriverError::Offline("Google's stream: setup timed out".into()))?
        .map_err(|e| DriverError::Offline(format!("Google's stream: {}", step_error(&e))))?;
    let audio = match audio {
        Some((i, sound)) => match tokio::time::timeout(STEP_WAIT, session.setup(i, setup())).await {
            Ok(Ok(())) => Some((i, sound)),
            _ => {
                warn!("Google's stream: its sound wouldn't set up; video goes on");
                None
            }
        },
        None => None,
    };
    let playing = tokio::time::timeout(STEP_WAIT, session.play(PlayOptions::default()))
        .await
        .map_err(|_| DriverError::Offline("Google's stream: play timed out".into()))?
        .map_err(|e| DriverError::Offline(format!("Google's stream: {}", step_error(&e))))?;
    let demuxed = playing
        .demuxed()
        .map_err(|e| DriverError::Other(format!("Google's stream: {}", step_error(&e))))?;
    // The bridge lives in its own task until either side closes.
    drop(bridge);
    Ok((demuxed, video, audio))
}

/// retina's error, without the link (it holds the token).
fn step_error(e: &retina::Error) -> String {
    let s = e.to_string();
    match s.find("rtsp://") {
        Some(i) => format!("{} (link left out)", s[..i].trim_end()),
        None => s,
    }
}

/// Reads the stream until it ends or nobody watches; extends Google's
/// stream before it runs out, and stops it at the end.
#[allow(clippy::too_many_arguments)]
async fn run(
    mut playing: Playing,
    video: usize,
    audio: Option<(usize, Sound)>,
    tx: &mpsc::Sender<Sample>,
    mut stop: oneshot::Receiver<()>,
    account: &Account,
    device: &str,
    mut lease: Lease,
) -> String {
    let mut video_base: Option<i64> = None;
    let mut audio_base: Option<i64> = None;
    let mut waiting_keyframe = true;
    let reason = loop {
        let renew = tokio::time::sleep_until(lease.renew_at);
        tokio::select! {
            _ = &mut stop => break "nobody watches".to_string(),
            () = renew => match api::extend(account, device, &lease).await {
                Ok(next) => {
                    debug!(device = %api::short(device), "Google's stream extended");
                    lease = next;
                }
                // It plays until Google ends it; the next open starts anew.
                Err(e) => {
                    debug!(device = %api::short(device), "Google's stream won't extend ({e}); it plays until it ends");
                    lease.renew_at = tokio::time::Instant::now() + Duration::from_secs(24 * 3600);
                }
            },
            item = tokio::time::timeout(STALL, playing.next()) => match item {
                Err(_) => break "no picture for 10 s".into(),
                Ok(None) => break "Google ended the stream".into(),
                Ok(Some(Err(e))) => break format!("the stream: {}", step_error(&e)),
                Ok(Some(Ok(CodecItem::VideoFrame(f)))) if f.stream_id() == video => {
                    let keyframe = f.is_random_access_point();
                    if waiting_keyframe && !keyframe {
                        continue;
                    }
                    waiting_keyframe = false;
                    let t = f.timestamp().elapsed();
                    let base = *video_base.get_or_insert(t);
                    let ts90k = u64::try_from(t - base).unwrap_or(0);
                    let data: Arc<[u8]> = f.into_data().into();
                    if tx.try_send(Sample::Video { data, keyframe, ts90k }).is_err() && tx.is_closed() {
                        break "nobody watches".into();
                    }
                }
                Ok(Some(Ok(CodecItem::AudioFrame(f)))) => {
                    let Some((i, sound)) = &audio else { continue };
                    if f.stream_id() != *i || video_base.is_none() {
                        continue;
                    }
                    let t = f.timestamp().elapsed();
                    let base = *audio_base.get_or_insert(t);
                    let rate = i64::from(f.timestamp().clock_rate().get());
                    let ts_ms = u64::try_from((t - base) * 1000 / rate.max(1)).unwrap_or(0);
                    let _ = tx.try_send(Sample::Audio { sound: sound.clone(), data: f.data().to_vec().into(), ts_ms });
                }
                Ok(Some(Ok(_))) => {}
            },
        }
        if tx.is_closed() {
            break "nobody watches".into();
        }
    };
    drop(playing);
    if let Err(e) = api::stop(account, device, &lease).await {
        debug!(device = %api::short(device), "Google's stream wasn't stopped: {e}");
    }
    reason
}
