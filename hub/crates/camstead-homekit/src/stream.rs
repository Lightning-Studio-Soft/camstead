//! One live stream from a HomeKit camera, as the media engine's frame
//! source takes it (ADR 0059 through ADR 0060's frame feed):
//!
//! 1. a free Camera RTP Stream Management service (its streaming status);
//! 2. `SetupEndpoints`: the hub's address, two UDP ports (video, sound) and
//!    fresh SRTP keys; the camera answers with its own ports, keys and
//!    SSRCs;
//! 3. `SelectedRTPStreamConfiguration`: H.264 at the size the stream wants
//!    (`main`: the largest up to 1080p; `sub`: up to 640 wide), and sound
//!    the hub plays (G.711, or Opus made G.711) when the camera offers it;
//! 4. SRTP in, depacketized (RFC 6184) into access units; receiver reports
//!    back (cameras stop streaming without them), and a picture loss
//!    indication until the first keyframe;
//! 5. dropped: `SelectedRTPStreamConfiguration` with "end".

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_cloudkeys::sound::OpusToAlaw;
use camstead_cloudkeys::{AudioCodec as FeedAudio, AudioFormat, FeedError, Unit, UnitSource, VideoCodec};
use camstead_core::api::StreamId;
use camstead_media::h264::Depacketizer;
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tracing::{debug, info, warn};

use crate::crypto;
use crate::rtp::{self, Packet};
use crate::session::{ConnError, Connection};
use crate::srtp::{self, Context};
use crate::stream_config::{
    AudioCodec, AudioOffer, COMMAND_START, Endpoints, SRTP_AES_CM_128_HMAC_SHA1_80, SRTP_AES_CM_256_HMAC_SHA1_80, SRTP_NONE, Selected,
    SelectedAudio, SelectedVideo, SrtpParams, VideoOffer, VideoSize, streaming_status,
};

const VIDEO_PT: u8 = 99;
const AUDIO_PT: u8 = 110;
/// Kilobits a second asked for: main, sub.
const MAIN_KBPS: u16 = 2000;
const SUB_KBPS: u16 = 500;
const MTU: u16 = 1378;

/// One Camera RTP Stream Management service's characteristics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamService {
    pub status: u64,
    pub setup: u64,
    pub selected: u64,
}

/// What a camera streams, read once when it connects.
#[derive(Debug, Clone)]
pub struct Streams {
    pub aid: u64,
    pub services: Vec<StreamService>,
    pub video: VideoOffer,
    pub audio: AudioOffer,
    /// The SRTP suites it offers.
    pub suites: Vec<u8>,
    /// It has a Speaker service: sound sent into a stream session plays.
    pub speaker: bool,
}

impl Streams {
    /// The picture size `stream` asks for.
    pub fn size(&self, stream: StreamId) -> VideoSize {
        match stream {
            StreamId::Main => self.video.main(),
            StreamId::Sub => self.video.sub(),
        }
    }

    pub fn kbps(stream: StreamId) -> u16 {
        match stream {
            StreamId::Main => MAIN_KBPS,
            StreamId::Sub => SUB_KBPS,
        }
    }

    /// The suite to ask for: AES-128 when offered (every HAP camera does),
    /// else what it has.
    fn suite(&self) -> u8 {
        if self.suites.is_empty() || self.suites.contains(&SRTP_AES_CM_128_HMAC_SHA1_80) {
            SRTP_AES_CM_128_HMAC_SHA1_80
        } else if self.suites.contains(&SRTP_AES_CM_256_HMAC_SHA1_80) {
            SRTP_AES_CM_256_HMAC_SHA1_80
        } else {
            SRTP_NONE
        }
    }
}

fn camera_error(e: ConnError) -> FeedError {
    FeedError::Camera(e.to_string())
}

fn keys(suite: u8) -> SrtpParams {
    let (k, s) = match suite {
        SRTP_AES_CM_256_HMAC_SHA1_80 => (32, 14),
        SRTP_NONE => (0, 0),
        _ => (16, 14),
    };
    let mut key = vec![0u8; k];
    let mut salt = vec![0u8; s];
    crypto::random(&mut key);
    crypto::random(&mut salt);
    SrtpParams { suite, key, salt }
}

fn random_u32() -> u32 {
    let mut b = [0u8; 4];
    crypto::random(&mut b);
    u32::from_be_bytes(b)
}

/// The stream services this hub's own streams of a camera use, so two
/// opened together never take the same one (the camera's status may not
/// say so yet).
pub type Held = Arc<std::sync::Mutex<std::collections::HashSet<u64>>>;

/// What talking to a camera needs from one of its running stream sessions
/// (HAP takes the controller's sound only inside one): the session's sound
/// socket, the camera's sound port, the hub's own sound keys and SSRC, and
/// the codec the session agreed.
#[derive(Clone)]
pub struct TalkPath {
    pub(crate) sock: Arc<UdpSocket>,
    pub(crate) to: SocketAddr,
    pub(crate) srtp: Arc<std::sync::Mutex<Option<Context>>>,
    pub(crate) ssrc: u32,
    pub(crate) choice: crate::stream_config::AudioChoice,
    generation: u32,
}

/// A camera's current talk path, set by its newest stream session.
pub type TalkSlot = Arc<std::sync::Mutex<Option<TalkPath>>>;

/// One service held until dropped.
struct Hold {
    held: Held,
    service: u64,
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.held.lock().expect("poisoned").remove(&self.service);
    }
}

/// Opens a stream of `stream` on `conn`. The caller opens one stream of a
/// camera at a time; `held` are its other streams' services.
pub async fn open(
    conn: Connection,
    streams: &Streams,
    stream: StreamId,
    label: &str,
    held: &Held,
    talk: &TalkSlot,
) -> Result<LiveStream, FeedError> {
    // 1. A free service.
    let ids: Vec<(u64, u64)> = streams.services.iter().map(|s| (streams.aid, s.status)).collect();
    let statuses = conn.read(&ids).await.map_err(camera_error)?;
    let service = {
        let mut taken = held.lock().expect("poisoned");
        let service = streams
            .services
            .iter()
            .filter(|s| !taken.contains(&s.selected))
            .find(|s| {
                statuses
                    .iter()
                    .find(|v| v.aid == streams.aid && v.iid == s.status)
                    .and_then(|v| v.value.as_ref())
                    .and_then(crate::accessories::tlv_value)
                    .and_then(|t| streaming_status(&t))
                    == Some(0)
            })
            .copied()
            .ok_or_else(|| FeedError::Camera("the camera is streaming to as many viewers as it can".into()))?;
        taken.insert(service.selected);
        service
    };
    let hold = Hold {
        held: Arc::clone(held),
        service: service.selected,
    };

    // 2. Endpoints.
    let local = match conn.local_ip() {
        IpAddr::V4(_) => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        IpAddr::V6(_) => IpAddr::V6(Ipv6Addr::UNSPECIFIED),
    };
    let video_sock = camstead_udp::bind(SocketAddr::new(local, 0))
        .await
        .map_err(|e| FeedError::Camera(e.to_string()))?;
    let audio_sock = camstead_udp::bind(SocketAddr::new(local, 0))
        .await
        .map_err(|e| FeedError::Camera(e.to_string()))?;
    let mut session = [0u8; 16];
    crypto::random(&mut session);
    let suite = streams.suite();
    let ours = Endpoints {
        session,
        status: 0,
        address: conn.local_ip(),
        video_port: video_sock.local_addr().map_err(|e| FeedError::Camera(e.to_string()))?.port(),
        audio_port: audio_sock.local_addr().map_err(|e| FeedError::Camera(e.to_string()))?.port(),
        video_srtp: keys(suite),
        audio_srtp: keys(suite),
        video_ssrc: None,
        audio_ssrc: None,
    };
    conn.write_tlv(streams.aid, service.setup, &ours.request())
        .await
        .map_err(camera_error)?;
    let raw = conn.read_tlv(streams.aid, service.setup).await.map_err(camera_error)?;
    let theirs = Endpoints::parse(&raw).map_err(|e| FeedError::Camera(format!("the camera's endpoints: {e}")))?;
    if theirs.session != session {
        return Err(FeedError::Camera("the camera answered for another stream".into()));
    }
    match theirs.status {
        0 => {}
        1 => return Err(FeedError::Camera("the camera is busy".into())),
        s => return Err(FeedError::Camera(format!("the camera couldn't set the stream up ({s})"))),
    }
    let srtp_ctx = |p: &SrtpParams| -> Result<Option<Context>, FeedError> {
        if p.suite == SRTP_NONE {
            return Ok(None);
        }
        Context::new(&p.key, &p.salt)
            .map(Some)
            .ok_or_else(|| FeedError::Unsupported("the camera's SRTP keys".into()))
    };
    let video_in = srtp_ctx(&theirs.video_srtp)?;
    let audio_in = srtp_ctx(&theirs.audio_srtp)?;
    let video_out = srtp_ctx(&ours.video_srtp)?;
    // Shared by the reports and talk.
    let audio_out = Arc::new(std::sync::Mutex::new(srtp_ctx(&ours.audio_srtp)?));

    // 3. The configuration.
    let size = streams.size(stream);
    let video_ssrc = random_u32();
    let audio_ssrc = random_u32();
    let sound = streams.audio.pick();
    let selected = Selected {
        session,
        command: COMMAND_START,
        video: Some(SelectedVideo {
            profile: streams.video.profile(),
            level: streams.video.level(),
            size,
            payload_type: VIDEO_PT,
            ssrc: video_ssrc,
            max_kbps: Streams::kbps(stream),
            rtcp_interval: 0.5,
            mtu: MTU,
        }),
        audio: sound.map(|(choice, _)| SelectedAudio {
            choice,
            packet_ms: 20,
            payload_type: AUDIO_PT,
            ssrc: audio_ssrc,
            max_kbps: 24,
            rtcp_interval: 5.0,
            comfort_noise_payload_type: 13,
        }),
    };
    conn.write_tlv(streams.aid, service.selected, &selected.encode())
        .await
        .map_err(camera_error)?;
    let plays = sound.filter(|(_, plays)| *plays).map(|(c, _)| c);
    match sound {
        Some((c, true)) => info!(
            camera = label,
            "{}×{} at {} fps, sound {} {} Hz",
            size.width,
            size.height,
            size.fps,
            c.codec.name(),
            c.hz()
        ),
        Some((c, false)) => info!(
            camera = label,
            "{}×{} at {} fps; its sound is {}, which the hub doesn't play: video only",
            size.width,
            size.height,
            size.fps,
            c.codec.name()
        ),
        None => info!(
            camera = label,
            "{}×{} at {} fps, no sound offered", size.width, size.height, size.fps
        ),
    }

    // 4. Packets in, reports out.
    let camera_ip = if theirs.address.is_unspecified() {
        conn.peer().ip()
    } else {
        theirs.address
    };
    let video_to = SocketAddr::new(camera_ip, theirs.video_port);
    let audio_to = SocketAddr::new(camera_ip, theirs.audio_port);
    let (tx, rx) = mpsc::channel(256);
    let started = Instant::now();
    let keyframe_seen = Arc::new(AtomicBool::new(false));
    let video_sock = Arc::new(video_sock);
    let audio_sock = Arc::new(audio_sock);
    let mut tasks = Vec::new();
    tasks.push(tokio::spawn(video_in_task(
        Arc::clone(&video_sock),
        camera_ip,
        video_in,
        tx.clone(),
        started,
        Arc::clone(&keyframe_seen),
    )));
    tasks.push(tokio::spawn(audio_in_task(
        Arc::clone(&audio_sock),
        camera_ip,
        audio_in,
        plays,
        tx.clone(),
        started,
    )));
    tasks.push(tokio::spawn(reports(
        video_sock,
        Arc::clone(&audio_sock),
        (video_to, audio_to),
        (video_out, Arc::clone(&audio_out)),
        (video_ssrc, audio_ssrc),
        theirs.video_ssrc.unwrap_or(0),
        keyframe_seen,
    )));
    {
        let closed = conn.on_close();
        let tx = tx.clone();
        tasks.push(tokio::spawn(async move {
            let why = closed.await;
            let _ = tx
                .send(Err(FeedError::Camera(format!("the camera's connection closed: {why}"))))
                .await;
        }));
    }
    // Sound sent into this session plays on the camera's speaker (talk),
    // in the codec the session agreed, when the hub can make it.
    let talks = streams.speaker && sound.is_some_and(|(c, _)| matches!(c.codec, AudioCodec::Opus | AudioCodec::Pcma | AudioCodec::Pcmu));
    let offered = match sound {
        Some((choice, _)) if talks => {
            let generation = random_u32();
            *talk.lock().expect("poisoned") = Some(TalkPath {
                sock: Arc::clone(&audio_sock),
                to: audio_to,
                srtp: Arc::clone(&audio_out),
                ssrc: audio_ssrc,
                choice,
                generation,
            });
            Some((Arc::clone(talk), generation))
        }
        _ => None,
    };
    Ok(LiveStream {
        rx,
        tasks,
        talk: offered,
        end: Some((conn, streams.aid, service.selected, session)),
        _hold: hold,
    })
}

/// Unwraps 32-bit RTP timestamps.
#[derive(Default)]
struct Unwrap {
    last: Option<u32>,
    high: u64,
}

impl Unwrap {
    fn next(&mut self, ts: u32) -> u64 {
        if let Some(last) = self.last {
            if ts < last && last - ts > 1 << 31 {
                self.high += 1 << 32;
            } else if ts > last && ts - last > 1 << 31 {
                // A late packet from before the wrap.
                return (self.high.saturating_sub(1 << 32)) | u64::from(ts);
            }
        }
        self.last = Some(ts);
        self.high | u64::from(ts)
    }
}

async fn video_in_task(
    sock: Arc<UdpSocket>,
    camera: IpAddr,
    mut srtp: Option<Context>,
    tx: mpsc::Sender<Result<Unit, FeedError>>,
    started: Instant,
    keyframe_seen: Arc<AtomicBool>,
) {
    let mut buf = vec![0u8; 4096];
    let mut depack = Depacketizer::new();
    let mut unwrap = Unwrap::default();
    let mut base: Option<(u64, u64)> = None;
    let mut last_seq: Option<u16> = None;
    let mut refused = 0u32;
    loop {
        let Ok((n, from)) = sock.recv_from(&mut buf).await else { return };
        // SRTP's tag says a packet is the camera's, whatever address it
        // comes from (a camera may send from another of its addresses); a
        // stream without SRTP is taken from the camera's address only.
        if srtp.is_none() && from.ip() != camera {
            continue;
        }
        let datagram = &buf[..n];
        if srtp::is_rtcp(datagram) {
            continue;
        }
        let plain = match srtp.as_mut() {
            Some(c) => match c.unprotect_rtp(datagram) {
                Ok(p) => p,
                Err(e) => {
                    refused += 1;
                    if refused == 1 || refused.is_multiple_of(500) {
                        warn!("HomeKit video: a packet refused ({e}), {refused} so far");
                    }
                    continue;
                }
            },
            None => datagram.to_vec(),
        };
        let Some(p) = Packet::parse(&plain) else { continue };
        if p.payload_type != VIDEO_PT {
            continue;
        }
        let loss = last_seq.is_some_and(|l| p.seq != l.wrapping_add(1));
        last_seq = Some(p.seq);
        for au in depack.push(p.payload, p.timestamp, p.marker, loss) {
            let ts = unwrap.next(au.rtp_ts);
            let (base_rtp, base_ms) = *base.get_or_insert((ts, started.elapsed().as_millis() as u64));
            let ts_ms = base_ms + ts.saturating_sub(base_rtp) / 90;
            if au.keyframe {
                keyframe_seen.store(true, Ordering::Relaxed);
            }
            let unit = Unit::Video {
                codec: VideoCodec::H264,
                data: Bytes::from(au.data),
                keyframe: au.keyframe,
                ts_ms,
            };
            if tx.send(Ok(unit)).await.is_err() {
                return;
            }
        }
    }
}

async fn audio_in_task(
    sock: Arc<UdpSocket>,
    camera: IpAddr,
    mut srtp: Option<Context>,
    plays: Option<crate::stream_config::AudioChoice>,
    tx: mpsc::Sender<Result<Unit, FeedError>>,
    started: Instant,
) {
    let mut buf = vec![0u8; 4096];
    let Some(choice) = plays else {
        // Sound the hub doesn't play: its packets are read and dropped.
        while sock.recv_from(&mut buf).await.is_ok() {}
        return;
    };
    let mut opus = match choice.codec {
        AudioCodec::Opus => match OpusToAlaw::new(choice.channels) {
            Ok(o) => Some(o),
            Err(e) => {
                warn!("HomeKit sound: {e}; video only");
                return;
            }
        },
        _ => None,
    };
    let format = match choice.codec {
        AudioCodec::Pcma => AudioFormat::g711(FeedAudio::Pcma, choice.hz(), 1),
        AudioCodec::Pcmu => AudioFormat::g711(FeedAudio::Pcmu, choice.hz(), 1),
        _ => OpusToAlaw::format(),
    };
    let mut next_ms: Option<u64> = None;
    loop {
        let Ok((n, from)) = sock.recv_from(&mut buf).await else { return };
        if (srtp.is_none() && from.ip() != camera) || srtp::is_rtcp(&buf[..n]) {
            continue;
        }
        let plain = match srtp.as_mut() {
            Some(c) => match c.unprotect_rtp(&buf[..n]) {
                Ok(p) => p,
                Err(_) => continue,
            },
            None => buf[..n].to_vec(),
        };
        let Some(p) = Packet::parse(&plain) else { continue };
        if p.payload_type != AUDIO_PT || p.payload.is_empty() {
            continue;
        }
        let data = match opus.as_mut() {
            Some(o) => match o.convert(p.payload) {
                Some(d) => d,
                None => continue,
            },
            None => Bytes::copy_from_slice(p.payload),
        };
        // On the video's clock: where the last packet ended, unless the
        // packet came more than a quarter second off that (a gap).
        let arrival = started.elapsed().as_millis() as u64;
        let ts_ms = match next_ms {
            Some(n) if n.abs_diff(arrival) <= 250 => n,
            _ => arrival,
        };
        next_ms = Some(ts_ms + data.len() as u64 * 1000 / u64::from(format.sample_rate.max(1)));
        if tx
            .send(Ok(Unit::Audio {
                format: format.clone(),
                data,
                ts_ms,
            }))
            .await
            .is_err()
        {
            return;
        }
    }
}

/// Receiver reports every half second (sound's every five), with a picture
/// loss indication each second until the first keyframe.
async fn reports(
    video: Arc<UdpSocket>,
    audio: Arc<UdpSocket>,
    to: (SocketAddr, SocketAddr),
    mut srtp: (Option<Context>, Arc<std::sync::Mutex<Option<Context>>>),
    ssrc: (u32, u32),
    camera_video_ssrc: u32,
    keyframe_seen: Arc<AtomicBool>,
) {
    let mut tick = tokio::time::interval(Duration::from_millis(500));
    let mut n = 0u64;
    loop {
        tick.tick().await;
        let packet = if !keyframe_seen.load(Ordering::Relaxed) && n.is_multiple_of(2) {
            rtp::picture_loss(ssrc.0, camera_video_ssrc)
        } else {
            rtp::receiver_report(ssrc.0)
        };
        let wire = match srtp.0.as_mut() {
            Some(c) => c.protect_rtcp(&packet),
            None => packet,
        };
        let _ = video.send_to(&wire, to.0).await;
        if n.is_multiple_of(10) {
            let packet = rtp::receiver_report(ssrc.1);
            let wire = match srtp.1.lock().expect("poisoned").as_mut() {
                Some(c) => c.protect_rtcp(&packet),
                None => packet,
            };
            let _ = audio.send_to(&wire, to.1).await;
        }
        n += 1;
    }
}

/// A running stream; dropping it ends it at the camera.
pub struct LiveStream {
    rx: mpsc::Receiver<Result<Unit, FeedError>>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
    end: Option<(Connection, u64, u64, [u8; 16])>,
    /// The talk path this stream offered, cleared when it ends.
    talk: Option<(TalkSlot, u32)>,
    _hold: Hold,
}

#[async_trait]
impl UnitSource for LiveStream {
    async fn next(&mut self) -> Result<Unit, FeedError> {
        match self.rx.recv().await {
            Some(r) => r,
            None => Err(FeedError::Camera("the stream ended".into())),
        }
    }
}

impl Drop for LiveStream {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
        if let Some((slot, generation)) = self.talk.take() {
            let mut s = slot.lock().expect("poisoned");
            if s.as_ref().is_some_and(|p| p.generation == generation) {
                *s = None;
            }
        }
        if let Some((conn, aid, iid, session)) = self.end.take()
            && let Ok(rt) = tokio::runtime::Handle::try_current()
        {
            rt.spawn(async move {
                if conn.closed().is_none() {
                    match conn.write_tlv(aid, iid, &Selected::end(session).encode()).await {
                        Ok(()) => debug!("HomeKit stream ended"),
                        Err(e) => debug!("HomeKit stream end: {e}"),
                    }
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_unwrap() {
        let mut u = Unwrap::default();
        assert_eq!(u.next(u32::MAX - 10), u64::from(u32::MAX - 10));
        assert_eq!(u.next(5), (1u64 << 32) | 5);
        assert_eq!(u.next(u32::MAX - 2), u64::from(u32::MAX - 2), "late, before the wrap");
        assert_eq!(u.next(100), (1u64 << 32) | 100);
    }
}
