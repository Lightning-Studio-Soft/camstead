//! The media engine's public face: sources keyed by (camera, stream), and
//! WebRTC viewers attached to them.

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use camstead_core::api::StreamId;
use camstead_core::frames::FrameSource;
use tokio::sync::{mpsc, oneshot, watch};
use tracing::info;

use crate::frame::VideoCodec;
use crate::source::{Source, SourceConfig, SourceState};
use crate::webrtc::{self, Command, TunnelEvent, WebRtcError};

/// How long an on-demand stream stays connected after its last viewer leaves.
const IDLE_STOP_AFTER: Duration = Duration::from_secs(60);
/// The same for a camera whose every minute costs (its video comes through
/// its maker's cloud, ADR 0061: a Ring session drains a battery camera).
const QUICK_STOP_AFTER: Duration = Duration::from_secs(5);
/// How often the idle loop looks at the sources.
const IDLE_TICK: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SourceKey {
    pub camera_id: String,
    pub stream: StreamId,
}

impl SourceKey {
    pub fn new(camera_id: impl Into<String>, stream: StreamId) -> Self {
        Self {
            camera_id: camera_id.into(),
            stream,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct EngineConfig {
    /// LAN addresses to offer as WebRTC host candidates.
    pub host_ips: Vec<IpAddr>,
    /// UDP port for WebRTC on every address (falls back to random if taken).
    pub udp_port: u16,
    /// STUN servers (`host:port`) for learning the public address; empty = LAN only.
    pub stun_servers: Vec<String>,
    /// Where remote sessions' API requests go.
    pub tunnel: Option<mpsc::Sender<TunnelEvent>>,
}

struct Entry {
    source: Source,
    keep_warm: bool,
}

pub struct MediaEngine {
    udp_port: u16,
    /// Addresses with a WebRTC socket.
    bound: Mutex<HashSet<IpAddr>>,
    worker: mpsc::Sender<Command>,
    stun: watch::Sender<Vec<String>>,
    sources: Arc<Mutex<HashMap<SourceKey, Entry>>>,
    /// Cameras that serve one stream at a time (`set_single_stream`).
    single: Arc<Mutex<HashSet<String>>>,
    /// Cameras whose unwatched streams stop within seconds (`set_quick_stop`).
    quick: Arc<Mutex<HashSet<String>>>,
    /// Remote sessions whose phone reaches the hub through a TURN relay.
    relayed: Arc<Mutex<HashSet<String>>>,
    /// Protocols other than RTSP, by link scheme (ADR 0059).
    frame_sources: Mutex<HashMap<String, Arc<dyn FrameSource>>>,
}

impl MediaEngine {
    pub async fn start(cfg: EngineConfig) -> std::io::Result<Self> {
        let sockets = webrtc::bind_sockets(&cfg.host_ips, cfg.udp_port).await?;
        let bound: HashSet<IpAddr> = sockets.iter().map(|(a, _)| a.ip()).collect();
        let relayed: Arc<Mutex<HashSet<String>>> = Arc::default();
        let worker = webrtc::spawn(sockets, cfg.tunnel.clone(), Arc::clone(&relayed));
        // Public addresses change (DHCP, ISP): ask again every few minutes,
        // and at once when the servers change (none = home only, no STUN).
        let (stun, mut stun_rx) = watch::channel(cfg.stun_servers.clone());
        let tx = worker.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(300));
            loop {
                tokio::select! {
                    _ = tick.tick() => {}
                    changed = stun_rx.changed() => if changed.is_err() { break },
                }
                let servers = stun_rx.borrow_and_update().clone();
                let mut addrs = Vec::new();
                for s in &servers {
                    if let Ok(found) = tokio::net::lookup_host(s.as_str()).await {
                        addrs.extend(found.filter(|a| a.is_ipv4()).take(1));
                    }
                }
                if !addrs.is_empty() && tx.send(Command::Stun { servers: addrs }).await.is_err() {
                    break;
                }
            }
        });
        let sources: Arc<Mutex<HashMap<SourceKey, Entry>>> = Arc::new(Mutex::new(HashMap::new()));
        let single: Arc<Mutex<HashSet<String>>> = Arc::default();
        let quick: Arc<Mutex<HashSet<String>>> = Arc::default();

        // Stop on-demand streams nobody has watched for a while, and give
        // single-stream cameras one stream at a time.
        let weak = Arc::downgrade(&sources);
        let single_weak = Arc::downgrade(&single);
        let quick_weak = Arc::downgrade(&quick);
        tokio::spawn(async move {
            let mut idle_since: HashMap<SourceKey, tokio::time::Instant> = HashMap::new();
            let mut tick = tokio::time::interval(IDLE_TICK);
            loop {
                tick.tick().await;
                let (Some(sources), Some(single), Some(quick)) = (weak.upgrade(), single_weak.upgrade(), quick_weak.upgrade()) else {
                    break;
                };
                let now = tokio::time::Instant::now();
                let map = sources.lock().expect("poisoned");
                let single = single.lock().expect("poisoned").clone();
                let quick = quick.lock().expect("poisoned").clone();
                for camera_id in &single {
                    one_stream_at_a_time(&map, camera_id);
                }
                idle_since.retain(|k, _| map.contains_key(k));
                // Every camera's, single-stream ones too: their warm sub is
                // `keep_warm` and their watched-then-left main is already
                // stopped above, but an on-demand camera's sub (a battery
                // camera, a maker's session) and a lone stream have only
                // this rule to stop them.
                for (key, e) in map.iter() {
                    if e.keep_warm || e.source.users() > 0 || !e.source.is_running() {
                        idle_since.remove(key);
                        continue;
                    }
                    let since = *idle_since.entry(key.clone()).or_insert(now);
                    // A stream that isn't delivering and that nobody watches
                    // (HD fell back to Standard when the camera choked) stops
                    // now: redialling it only adds to the camera's load.
                    let failing = !matches!(*e.source.state().borrow(), SourceState::Streaming);
                    let after = if quick.contains(&key.camera_id) {
                        QUICK_STOP_AFTER
                    } else {
                        IDLE_STOP_AFTER
                    };
                    if failing || now.duration_since(since) >= after {
                        info!(source = %e.source.label(), "no viewers; disconnecting");
                        e.source.stop();
                        idle_since.remove(key);
                    }
                }
            }
        });

        Ok(Self {
            udp_port: cfg.udp_port,
            bound: Mutex::new(bound),
            worker,
            stun,
            sources,
            single,
            quick,
            relayed,
            frame_sources: Mutex::new(HashMap::new()),
        })
    }

    /// A camera whose unwatched streams stop within seconds rather than a
    /// minute (its video comes through its maker's cloud, ADR 0061).
    pub fn set_quick_stop(&self, camera_id: &str, quick: bool) {
        let mut set = self.quick.lock().expect("poisoned");
        if quick {
            set.insert(camera_id.to_string());
        } else {
            set.remove(camera_id);
        }
    }

    /// Streams whose links have `source`'s scheme go through it instead of
    /// RTSP (ADR 0059): a driver's own protocol. Registered before the
    /// cameras start; a later one takes effect at their next connection.
    pub fn add_frame_source(&self, source: Arc<dyn FrameSource>) {
        let scheme = source.scheme().to_ascii_lowercase();
        info!(scheme = %scheme, "stream protocol added");
        self.frame_sources.lock().expect("poisoned").insert(scheme, source);
    }

    /// The frame source for `url`'s scheme, if one serves it.
    fn frame_source_for(&self, url: &str) -> Option<Arc<dyn FrameSource>> {
        let scheme = camstead_core::frames::scheme_of(url)?;
        self.frame_sources.lock().expect("poisoned").get(&scheme).cloned()
    }

    /// STUN servers for public-address candidates; empty when the hub is home
    /// only (nothing asked outside the home).
    pub fn set_stun_servers(&self, servers: Vec<String>) {
        self.stun.send_if_modified(|cur| {
            let changed = *cur != servers;
            *cur = servers;
            changed
        });
    }

    /// Offers these addresses as host candidates too (a VPN that came up after
    /// the hub, a new DHCP lease). Addresses already bound are skipped; returns
    /// how many were added.
    pub async fn add_host_ips(&self, ips: &[IpAddr]) -> std::io::Result<usize> {
        let new: Vec<IpAddr> = {
            let bound = self.bound.lock().expect("poisoned");
            ips.iter().filter(|ip| !bound.contains(ip)).copied().collect()
        };
        if new.is_empty() {
            return Ok(0);
        }
        let sockets = webrtc::bind_sockets(&new, self.udp_port).await?;
        let n = sockets.len();
        self.bound.lock().expect("poisoned").extend(sockets.iter().map(|(a, _)| a.ip()));
        let _ = self.worker.send(Command::AddSockets { sockets }).await;
        Ok(n)
    }

    /// Add or update a stream. `keep_warm` streams connect now and stay up
    /// (instant live view, event snapshots); others connect on first viewer.
    pub fn set_source(&self, key: SourceKey, cfg: SourceConfig, keep_warm: bool) {
        self.set_source_pinned(key, cfg, keep_warm, None);
    }

    /// [`Self::set_source`] with the certificate an `rtsps://` stream's
    /// camera must show (ADR 0055), set before it connects.
    pub fn set_source_pinned(&self, key: SourceKey, cfg: SourceConfig, keep_warm: bool, tls_pin: Option<Arc<camstead_rtsps::Pin>>) {
        self.set_source_with(key, cfg, keep_warm, tls_pin, None);
    }

    /// [`Self::set_source_pinned`] with the camera's own frame source
    /// (`CameraDriver::frame_source`, ADR 0059): its streams go through it
    /// whatever their links say. `None`: the link's scheme picks, RTSP or a
    /// source added with [`Self::add_frame_source`].
    pub fn set_source_with(
        &self,
        key: SourceKey,
        cfg: SourceConfig,
        keep_warm: bool,
        tls_pin: Option<Arc<camstead_rtsps::Pin>>,
        frames: Option<Arc<dyn FrameSource>>,
    ) {
        let frames = frames.or_else(|| self.frame_source_for(&cfg.url));
        let stream = key.stream;
        let mut map = self.sources.lock().expect("poisoned");
        match map.get_mut(&key) {
            Some(e) => {
                e.keep_warm = keep_warm;
                e.source.set_tls_pin(tls_pin);
                e.source.set_frame_source(stream, frames);
                e.source.reconfigure(cfg);
                if keep_warm {
                    e.source.start();
                }
            }
            None => {
                let source = Source::new(cfg);
                source.set_tls_pin(tls_pin);
                source.set_frame_source(stream, frames);
                if keep_warm {
                    source.start();
                }
                map.insert(key, Entry { source, keep_warm });
            }
        }
    }

    /// A camera that can't serve its main and sub streams at once (with both
    /// open, the E1 Pro now and then stops them, its SD recorder and PTZ for
    /// 5–25 s when it pans or starts a recording). While main has viewers
    /// and sub has none, sub is paused; main disconnects as soon as its last
    /// viewer leaves, and a warm sub comes back a second later. Its other
    /// unwatched streams (an on-demand sub, a lone stream) stop as any
    /// camera's do.
    pub fn set_single_stream(&self, camera_id: &str, single: bool) {
        let mut set = self.single.lock().expect("poisoned");
        if single {
            set.insert(camera_id.to_string());
        } else {
            set.remove(camera_id);
        }
    }

    /// Whether the camera serves one stream at a time.
    pub fn is_single_stream(&self, camera_id: &str) -> bool {
        self.single.lock().expect("poisoned").contains(camera_id)
    }

    pub fn remove_camera(&self, camera_id: &str) {
        self.single.lock().expect("poisoned").remove(camera_id);
        self.quick.lock().expect("poisoned").remove(camera_id);
        let mut map = self.sources.lock().expect("poisoned");
        map.retain(|k, e| {
            if k.camera_id == camera_id {
                e.source.stop();
                false
            } else {
                true
            }
        });
    }

    /// Privacy mode for every stream of a camera: on disconnects them, drops
    /// cached frames and closes their viewers; off reconnects the warm ones.
    /// Returns how many viewers were closed.
    pub async fn set_camera_private(&self, camera_id: &str, private: bool) -> usize {
        let sources: Vec<(Source, bool)> = {
            let map = self.sources.lock().expect("poisoned");
            map.iter()
                .filter(|(k, _)| k.camera_id == camera_id)
                .map(|(_, e)| (e.source.clone(), e.keep_warm))
                .collect()
        };
        let mut closed = 0;
        for (source, keep_warm) in sources {
            source.set_private(private);
            if !private {
                if keep_warm {
                    source.start();
                }
                continue;
            }
            let (reply, rx) = oneshot::channel();
            if self.worker.send(Command::CloseSource { source, reply }).await.is_ok() {
                closed += rx.await.unwrap_or(0);
            }
        }
        closed
    }

    /// The network changed (ADR 0048): every stream that is trying to
    /// connect tries again now ([`Source::retry_now`]). How many were.
    pub fn retry_now(&self) -> usize {
        let map = self.sources.lock().expect("poisoned");
        map.values().filter(|e| e.source.retry_now()).count()
    }

    pub fn source(&self, key: &SourceKey) -> Option<Source> {
        self.sources.lock().expect("poisoned").get(key).map(|e| e.source.clone())
    }

    pub fn state(&self, key: &SourceKey) -> Option<SourceState> {
        self.source(key).map(|s| s.state().borrow().clone())
    }

    /// The codec a stream sends: what its last connection had, else
    /// `said` (what the camera's capabilities say), else H.264 (ADR 0049).
    pub fn stream_codec(&self, key: &SourceKey, said: Option<VideoCodec>) -> VideoCodec {
        self.source(key).and_then(|s| s.codec()).or(said).unwrap_or_default()
    }

    /// Accept a viewer's SDP offer for a stream of `codec`
    /// ([`Self::stream_codec`]); returns the answer. The viewer starts
    /// receiving the cached GOP as soon as DTLS connects. An offer without
    /// that codec is [`WebRtcError::Codec`].
    pub async fn open_viewer(&self, session_id: &str, key: &SourceKey, offer_sdp: &str, codec: VideoCodec) -> Result<String, WebRtcError> {
        let source = self.source(key).ok_or_else(|| WebRtcError::Rtc("unknown stream".into()))?;
        let (reply, rx) = oneshot::channel();
        self.worker
            .send(Command::Open {
                id: session_id.to_string(),
                source,
                codec,
                offer: offer_sdp.to_string(),
                reply,
            })
            .await
            .map_err(|_| WebRtcError::Stopped)?;
        rx.await.map_err(|_| WebRtcError::Stopped)?
    }

    /// Accept a remote session (API over the `api` data channel) for a paired device.
    pub async fn open_remote(&self, session_id: &str, device_id: &str, offer_sdp: &str) -> Result<String, WebRtcError> {
        let (reply, rx) = oneshot::channel();
        self.worker
            .send(Command::OpenRemote {
                id: session_id.to_string(),
                device_id: device_id.to_string(),
                offer: offer_sdp.to_string(),
                reply,
            })
            .await
            .map_err(|_| WebRtcError::Stopped)?;
        rx.await.map_err(|_| WebRtcError::Stopped)?
    }

    /// Whether a remote session's phone reaches the hub through a TURN relay
    /// right now: the hub's DTLS goes to one of its offer's `typ relay`
    /// candidates. False for unknown or ended sessions.
    pub fn remote_relayed(&self, session_id: &str) -> bool {
        self.relayed.lock().expect("poisoned").contains(session_id)
    }

    /// Send a text frame on a remote session's `api` channel.
    pub async fn send_channel(&self, session_id: &str, text: String) {
        let _ = self
            .worker
            .send(Command::ChannelSend {
                id: session_id.to_string(),
                text,
            })
            .await;
    }

    pub async fn close_viewer(&self, session_id: &str) {
        let _ = self
            .worker
            .send(Command::Close {
                id: session_id.to_string(),
            })
            .await;
    }

    pub async fn attach_talk(&self, session_id: &str) -> Result<tokio::sync::mpsc::Receiver<crate::webrtc::TalkFrame>, WebRtcError> {
        let (tx, rx) = tokio::sync::mpsc::channel(16);
        let (reply, ready) = oneshot::channel();
        self.worker
            .send(Command::TalkAttach {
                id: session_id.into(),
                tx,
                reply,
            })
            .await
            .map_err(|_| WebRtcError::Stopped)?;
        if !ready.await.map_err(|_| WebRtcError::Stopped)? {
            return Err(WebRtcError::Rtc("audio session not ready".into()));
        }
        Ok(rx)
    }

    pub async fn detach_talk(&self, session_id: &str) {
        let _ = self.worker.send(Command::TalkDetach { id: session_id.into() }).await;
    }

    pub async fn viewer_count(&self) -> usize {
        let (reply, rx) = oneshot::channel();
        if self.worker.send(Command::Count { reply }).await.is_err() {
            return 0;
        }
        rx.await.unwrap_or(0)
    }
}

/// What a single-stream camera's two streams should do now.
#[derive(Debug, PartialEq, Eq)]
enum OneStream {
    Nothing,
    /// HD is watched and Standard isn't: free the camera from the sub stream.
    PauseSub,
    /// Nobody watches HD any more: drop main at once (sub resumes next tick).
    StopMain,
    /// Main is gone: bring the warm sub stream back.
    ResumeSub,
}

#[derive(Debug, Clone, Copy, Default)]
struct Streams {
    main_users: usize,
    main_running: bool,
    sub_users: usize,
    sub_running: bool,
    sub_warm: bool,
    sub_private: bool,
}

fn one_stream(s: Streams) -> OneStream {
    if s.main_users > 0 {
        if s.sub_users == 0 && s.sub_running {
            OneStream::PauseSub
        } else {
            // Someone watches Standard too (two phones): both stay up.
            OneStream::Nothing
        }
    } else if s.main_running {
        OneStream::StopMain
    } else if s.sub_warm && !s.sub_running && !s.sub_private {
        OneStream::ResumeSub
    } else {
        OneStream::Nothing
    }
}

fn one_stream_at_a_time(map: &HashMap<SourceKey, Entry>, camera_id: &str) {
    let (Some(main), Some(sub)) = (
        map.get(&SourceKey::new(camera_id, StreamId::Main)),
        map.get(&SourceKey::new(camera_id, StreamId::Sub)),
    ) else {
        return;
    };
    let streams = Streams {
        main_users: main.source.users(),
        main_running: main.source.is_running(),
        sub_users: sub.source.users(),
        sub_running: sub.source.is_running(),
        sub_warm: sub.keep_warm,
        sub_private: sub.source.is_private(),
    };
    match one_stream(streams) {
        OneStream::PauseSub => {
            info!(source = %sub.source.label(), "HD is on; pausing this stream (the camera serves one at a time)");
            sub.source.stop();
        }
        OneStream::StopMain => {
            info!(source = %main.source.label(), "no viewers; disconnecting");
            main.source.stop();
        }
        OneStream::ResumeSub => {
            info!(source = %sub.source.label(), "HD is off; resuming");
            sub.source.start();
        }
        OneStream::Nothing => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_stream_cameras_get_one_stream_at_a_time() {
        let warm = Streams {
            sub_warm: true,
            sub_running: true,
            ..Default::default()
        };
        // Standard only: nothing to do.
        assert_eq!(one_stream(warm), OneStream::Nothing);
        // HD opens and Standard's viewer has left: pause sub.
        let hd = Streams {
            main_users: 1,
            main_running: true,
            ..warm
        };
        assert_eq!(one_stream(hd), OneStream::PauseSub);
        // Standard still watched (a second phone, or the swap isn't done).
        assert_eq!(one_stream(Streams { sub_users: 1, ..hd }), OneStream::Nothing);
        // HD left: main goes first, then sub comes back.
        let after = Streams {
            main_users: 0,
            sub_running: false,
            ..hd
        };
        assert_eq!(one_stream(after), OneStream::StopMain);
        assert_eq!(
            one_stream(Streams {
                main_running: false,
                ..after
            }),
            OneStream::ResumeSub
        );
        // Never while private.
        assert_eq!(
            one_stream(Streams {
                main_running: false,
                sub_private: true,
                ..after
            }),
            OneStream::Nothing
        );
    }

    fn entry(label: &str, keep_warm: bool) -> Entry {
        // Nothing listens there: the source keeps retrying, which is all
        // `is_running` needs.
        let source = Source::new(SourceConfig {
            label: label.into(),
            url: "rtsp://127.0.0.1:9/x".into(),
            username: String::new(),
            password: String::new(),
        });
        if keep_warm {
            source.start();
        }
        Entry { source, keep_warm }
    }

    #[tokio::test]
    async fn hd_pauses_the_sub_stream_and_brings_it_back() {
        let mut map = HashMap::new();
        map.insert(SourceKey::new("cam", StreamId::Sub), entry("cam/sub", true));
        map.insert(SourceKey::new("cam", StreamId::Main), entry("cam/main", false));
        let sub = map[&SourceKey::new("cam", StreamId::Sub)].source.clone();
        let main = map[&SourceKey::new("cam", StreamId::Main)].source.clone();

        // An HD viewer opens (as `webrtc` does: acquire, then start).
        main.acquire();
        main.start();
        one_stream_at_a_time(&map, "cam");
        assert!(main.is_running());
        assert!(!sub.is_running());

        // It leaves: main stops at once, sub is back on the next tick.
        main.release();
        one_stream_at_a_time(&map, "cam");
        assert!(!main.is_running());
        assert!(!sub.is_running());
        one_stream_at_a_time(&map, "cam");
        assert!(sub.is_running());
        sub.stop();
    }
}
