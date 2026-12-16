//! Cameras at runtime: one driver, health, live activity and an event loop
//! per camera; streams registered with the media engine.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use bytes::Bytes;
use camstead_core::api::{
    AddCameraRequest, Camera, CameraStatus, Capabilities, CertificateChange, CloudVideo, Detection, DiscoveredDevice, Event, EventAi,
    PtzCaps, PtzRequest, SirenRequest, StreamId, StreamInfo, WsMessage,
};
use camstead_core::clock::Clock;
use camstead_core::driver::{
    CLOUD_PASSWORD, CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, KEEP_AS_PASSWORD, StreamSource,
    with_cloud_password, without_cloud_password,
};
use camstead_core::hub_zones::{PositionSource, ZonesUnavailable};
use camstead_core::ring::RingGate;
use camstead_media::{MediaEngine, SourceConfig, SourceKey, SourceState};
use camstead_store::{CameraRecord, EventRecord, Store};
use chrono::{DateTime, Utc};
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, watch};
use tokio::task::JoinHandle;
use tracing::{debug, info, warn};

use crate::ai::AiCam;
use crate::error::{ApiError, ApiResult};
use crate::ptz::Ptz;
use crate::recorder::{Feed, Recorder};

/// Brands whose driver takes the owner's cloud password (`cloudPassword`,
/// sealed with the camera, ADR 0059): it's kept for these only.
pub const CLOUD_PASSWORD_BRANDS: &[&str] = &["tapo"];

/// Brands (or presets) added without a user name: Matter cameras take the
/// setup code their other app shares (`matterCode`, ADR 0063); a GoPro
/// and a Creality printer's camera take no login at all (ADR 0091, 0093).
pub const NO_LOGIN_BRANDS: &[&str] = &["matter", "gopro", "creality"];

/// The longest password a request may carry: a typed one, or a cloud login
/// the hub kept, moving from Phone only (Nest's, ADR 0064).
pub const MAX_PASSWORD: usize = 512;

/// Google Nest's sign-in details over their limits (ADR 0064).
pub fn oauth_too_long(o: &camstead_core::api::OAuthSignIn) -> bool {
    o.client_id.as_ref().is_some_and(|c| c.len() > 128)
        || o.subscription.as_ref().is_some_and(|s| s.len() > 300)
        || o.code.as_ref().is_some_and(|c| c.len() > 2048)
}

/// Whether a maker's developer API key (Wyze's, ADR 0070) is too long to
/// be one.
pub fn maker_key_too_long(k: &camstead_core::api::MakerApiKey) -> bool {
    k.key_id.len() > 128 || k.api_key.len() > 256
}

/// Snapshots are served from cache for this long.
const SNAPSHOT_TTL: Duration = Duration::from_secs(2);
/// A battery camera's snapshot is kept longer: each new one wakes the
/// camera for 10–30 s (behind a Reolink Home Hub).
const BATTERY_SNAPSHOT_TTL: Duration = Duration::from_secs(300);
/// How long a call that goes over the camera's HTTPS API may take: a busy
/// E1 Pro needs up to ~10 s for the TLS handshake alone. Under the app's 15 s.
const CAMERA_HTTPS_WAIT: Duration = Duration::from_secs(14);
/// A day's card listing: its turn (a download holds the card), a search
/// that alone can take 20 s on a busy E1 Pro and its retry, and the
/// camera's clock now and then. It was 20 s for all of it, one request's
/// own limit, so the retry never ran and a slow camera's listing failed
/// ("Card not reachable now", 2026-10-17). Under the app's 60 s.
const SD_LISTING_WAIT: Duration = Duration::from_secs(45);
/// A camera's own test mail or upload: its read, then as long as it tries
/// the server (`camstead_reolink::mail`, `ftp`: 45 s).
const CAMERA_TEST_WAIT: Duration = Duration::from_secs(70);
/// A card's format: its read, the format (`camstead_reolink::card`: up to
/// 2 min) and the card mounted again (up to 1 min).
const FORMAT_WAIT: Duration = Duration::from_secs(200);
/// After an encoder change, how long before the camera's encoder is read
/// again (the E1 Pro answers its new values at once; the wait leaves its
/// HTTPS alone while its streams restart).
const ENCODER_SETTLE: Duration = Duration::from_secs(5);
/// With neither events nor video for this long, a camera shows as offline.
const OFFLINE_AFTER: Duration = Duration::from_secs(15);
/// `meta` key: each camera's siren plays (`{"<camera id>": n}`; 2026-10-17).
const SIREN_PLAYS: &str = "siren_plays";
/// `meta` key: the owner's answer for each camera whose video comes through
/// its maker's cloud (`{"<camera id>": true|false}`; none yet: ask; ADR 0061).
const CLOUD_VIDEO: &str = "cloud_video";
/// A cloud camera's snapshot is kept a minute: each comes from the maker's
/// cloud (and a forced one wakes a battery camera).
const CLOUD_SNAPSHOT_TTL: Duration = Duration::from_secs(60);

pub type Notifier = Arc<dyn Fn(&Camera, &Event) + Send + Sync>;

/// What identifies a camera for its claim (`crate::claims`); the serial
/// never leaves the hub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimIdentity {
    pub camera_id: String,
    pub name: String,
    pub brand: String,
    pub serial: String,
}

/// What the driver found when adding a camera, for the claim check
/// (`CameraManager::add_with`).
#[derive(Debug, Clone)]
pub struct Adding {
    pub brand: String,
    pub name: String,
    pub info: DriverInfo,
}

/// How the hub logs in to a camera (`CameraManager::login`; crate::admin).
#[derive(Clone)]
pub struct Login {
    pub brand: String,
    pub host: String,
    pub username: String,
    pub password: String,
    pub extra: serde_json::Value,
    pub serial: Option<String>,
    pub mac: Option<String>,
    /// Which camera of an NVR or Home Hub it is.
    pub channel: Option<u8>,
    /// An `rtsps://` camera's certificate (ADR 0055): a fresh login checks
    /// it before anything is sent.
    pub tls_pin: Option<String>,
    /// The cloud password it's kept with (Tapo's, ADR 0059).
    pub cloud_password: Option<String>,
}

impl std::fmt::Debug for Login {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Login")
            .field("brand", &self.brand)
            .field("host", &self.host)
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}

/// Driver details persisted in `cameras.info_json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredInfo {
    model: Option<String>,
    firmware: Option<String>,
    serial: Option<String>,
    capabilities: Capabilities,
    streams: Vec<StreamInfo>,
    /// Which camera of an NVR or Home Hub (`None`: the device is the camera).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    channel: Option<u8>,
    #[serde(default)]
    extra: serde_json::Value,
    /// The camera's MAC address, once read from its network settings: how
    /// the hub finds it again at another address (crate::admin, ADR 0041).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mac: Option<String>,
    /// An `rtsps://` camera's certificate (its SHA-256, ADR 0055): learnt
    /// when it was added (or at its first connection), changed only by the
    /// owner's accept. The hub's, not the driver's: a driver's re-read
    /// doesn't touch it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tls_pin: Option<String>,
}

/// What we know about whether a camera works.
#[derive(Debug, Clone, Copy)]
struct Health {
    events_ok: bool,
    video_ok: bool,
    auth_failed: bool,
    /// Privacy mode as last reported. Kept while the camera is unreachable,
    /// so video stays off until the camera says otherwise.
    privacy: bool,
    /// When both channels went down (or since start).
    down_since: Option<Instant>,
}

impl Health {
    fn status(&self, now: Instant) -> CameraStatus {
        if self.auth_failed {
            CameraStatus::AuthFailed
        } else if self.privacy && self.events_ok {
            CameraStatus::Privacy
        } else if self.events_ok || self.video_ok {
            CameraStatus::Online
        } else if self.down_since.is_some_and(|t| now.duration_since(t) >= OFFLINE_AFTER) {
            CameraStatus::Offline
        } else {
            CameraStatus::Connecting
        }
    }

    /// The hub tries the camera again now (its network changed, ADR 0048):
    /// one that was down counts as connecting for another
    /// [`OFFLINE_AFTER`], not offline. A refused login stays one.
    fn retry_now(&mut self, now: Instant) {
        if !self.auth_failed && !self.events_ok && !self.video_ok {
            self.down_since = Some(now);
        }
    }
}

struct Runtime {
    record: CameraRecord,
    info: StoredInfo,
    health: Health,
    status: CameraStatus,
    activity: BTreeMap<Detection, bool>,
    last_event_at: Option<DateTime<Utc>>,
    open_events: HashMap<Detection, String>,
    /// Latest snapshot per stream (sub = small, main = full).
    snapshots: HashMap<StreamId, (Instant, Bytes)>,
    /// Dev only ([`CameraManager::simulate`]): the next event's picture,
    /// instead of the camera's.
    simulated_snapshot: Option<Bytes>,
    /// The hub's local AI on this camera (ADR 0113).
    ai: AiCam,
    /// What each stream was registered with in the media engine.
    sources: HashMap<StreamId, StreamSource>,
    /// The camera's own Record audio as last read (None: no such setting,
    /// or not read yet). The hub's clips follow it (2026-10-17).
    record_audio: Option<bool>,
    /// What its `rtsps://` streams accept (ADR 0055), shared by them; `None`
    /// when no stream is RTSPS.
    tls: Option<Arc<camstead_rtsps::Pin>>,
    /// Video through its maker's cloud (`capabilities.cloud_video`, ADR
    /// 0061): the owner's answer. `None` for a camera whose video is local.
    cloud_video: Option<CloudVideo>,
    /// The hub may make its pictures from its video when it has none of
    /// its own (ADR 0106): built with the decoder, and a driver whose
    /// streams don't open only on demand.
    keyframe_pictures: bool,
    /// Motion zones, sensitivity and privacy zones applied by the hub (ADR
    /// 0112), and what they decide from.
    zones: crate::hub_zones::ZoneState,
    /// The hub's motion detector on its video, while one runs.
    detector: Option<crate::hub_zones::DetectorHandle>,
    /// Sound alerts the hub hears itself (ADR 0117): the owner's choices,
    /// and why it can't listen to this camera, if it can't.
    sound: camstead_core::sound_detection::SoundChoices,
    sound_unavailable: Option<&'static str>,
    /// What the hub hears now (ADR 0117). With the camera's word and the AI's
    /// (`ai`), the union is `activity` (none ends another's events).
    heard: BTreeSet<Detection>,
}

impl Runtime {
    /// The certificate its camera shows instead of the pinned one, if any.
    fn certificate_change(&self) -> Option<CertificateChange> {
        let pin = self.tls.as_ref()?;
        Some(CertificateChange {
            pinned: pin.pinned()?,
            offered: pin.offered()?,
        })
    }

    fn view(&self) -> Camera {
        let capabilities = self.capabilities();
        let mut activity = BTreeMap::new();
        for d in &capabilities.detections {
            activity.insert(*d, self.activity.get(d).copied().unwrap_or(false));
        }
        Camera {
            id: self.record.id.clone(),
            name: self.record.name.clone(),
            brand: self.record.brand.clone(),
            model: self.info.model.clone(),
            firmware: self.info.firmware.clone(),
            host: self.record.host.clone(),
            status: self.status,
            capabilities,
            streams: self.info.streams.clone(),
            activity,
            last_event_at: self.last_event_at,
            needs_password: self.record.password_lost,
            certificate_changed: self.certificate_change(),
            cloud_video: self.cloud_video,
            privacy_zones: self.zones.privacy().to_vec(),
        }
    }

    /// What the camera can do, as the apps see it: the driver's, plus
    /// pictures the hub makes from its video when it has none of its own
    /// (ADR 0106). Worked out from what's stored each time, so a restored
    /// camera has it as soon as it starts; `info.capabilities` stays the
    /// driver's own. The kinds the hub hears itself (ADR 0117) are listed
    /// while they're on, so automations, history and Home Assistant offer
    /// them.
    fn capabilities(&self) -> Capabilities {
        let mut caps = self.info.capabilities.clone();
        caps.snapshot = caps.snapshot || !self.keyframe_streams(StreamId::Sub).is_empty();
        // The hub's own motion detection (ADR 0112): a camera with no
        // events of its own (plain RTSP) gets motion.
        if self.zones.detecting() && !caps.detections.contains(&Detection::Motion) {
            caps.detections.insert(0, Detection::Motion);
        }
        if self.sound_unavailable.is_none() {
            let cry = self.sound.cry && crate::sound::cry_unavailable().is_none();
            for (on, kind) in [(self.sound.loud, Detection::Sound), (cry, Detection::Cry)] {
                if on && !caps.detections.contains(&kind) {
                    caps.detections.push(kind);
                }
            }
        }
        caps
    }

    /// The stream the hub's motion detector reads (ADR 0112), or why it
    /// can't: the sub stream (warm on mains cameras), else the only one;
    /// never on battery, on-demand or maker-cloud cameras, nor H.265.
    fn motion_stream(&self) -> Result<StreamId, ZonesUnavailable> {
        let caps = &self.info.capabilities;
        if !crate::pictures::BUILT_IN {
            return Err(ZonesUnavailable::NoDecoder);
        }
        if caps.battery {
            return Err(ZonesUnavailable::Battery);
        }
        if caps.cloud_video.is_some() || !self.keyframe_pictures {
            return Err(ZonesUnavailable::OnDemand);
        }
        let stream = [StreamId::Sub, StreamId::Main]
            .into_iter()
            .find(|s| self.sources.contains_key(s))
            .ok_or(ZonesUnavailable::NoStream)?;
        let codec = self.info.streams.iter().find(|s| s.id == stream).map(|s| s.codec.as_str());
        // An unknown codec: the detector finds out from the frames.
        if codec.and_then(camstead_media::VideoCodec::from_name) == Some(camstead_media::VideoCodec::H265) {
            return Err(ZonesUnavailable::H265);
        }
        Ok(stream)
    }

    /// Why the hub can't listen to this camera (ADR 0117): its video isn't
    /// kept connected, or there's none.
    fn sound_unavailable(info: &StoredInfo, sources: &HashMap<StreamId, StreamSource>, on_demand_driver: bool) -> Option<&'static str> {
        if on_demand(&info.capabilities) || on_demand_driver {
            Some("on_demand")
        } else if sources.is_empty() {
            Some("no_video")
        } else {
            None
        }
    }

    /// The streams the hub takes a camera's pictures from when its driver
    /// has none (ADR 0106), `asked` first: its H.264 streams the hub
    /// registered, on a camera whose video is on the LAN, not on battery
    /// and not on demand (a picture would wake it). Empty when the driver
    /// makes its own pictures, or the hub can't.
    fn keyframe_streams(&self, asked: StreamId) -> Vec<StreamId> {
        let caps = &self.info.capabilities;
        if caps.snapshot || !self.keyframe_pictures || caps.battery || caps.cloud_video.is_some() {
            return Vec::new();
        }
        let other = match asked {
            StreamId::Main => StreamId::Sub,
            StreamId::Sub => StreamId::Main,
        };
        let h264 = |id: StreamId| {
            self.info
                .streams
                .iter()
                .any(|s| s.id == id && camstead_media::VideoCodec::from_name(&s.codec) == Some(camstead_media::VideoCodec::H264))
        };
        [asked, other]
            .into_iter()
            .filter(|s| self.sources.contains_key(s) && h264(*s))
            .collect()
    }

    /// Its video may be fetched: local, or through its maker's cloud with
    /// the owner's yes (ADR 0061).
    fn video_allowed(&self) -> bool {
        // Video at home first (ADR 0082): the yes is only for the maker's
        // cloud, which the driver uses only when it has it.
        self.info.capabilities.local_video || self.cloud_video.is_none_or(CloudVideo::is_on)
    }
}

/// A stream opened only while someone watches or records: a battery
/// camera's, and one that comes through its maker's cloud (ADR 0061).
fn on_demand(caps: &Capabilities) -> bool {
    caps.battery || caps.cloud_video.is_some()
}

fn certificate_changed() -> ApiError {
    ApiError::conflict(
        "certificate_changed",
        "the camera's certificate changed; the owner can accept the new one",
    )
}

/// The `host:port`s of a camera's `rtsps://` streams (port 322 unless named).
fn tls_authorities(rt: &Runtime) -> Vec<String> {
    rt.sources
        .values()
        .filter(|s| camstead_rtsps::is_rtsps(&s.url))
        .filter_map(|s| url::Url::parse(&s.url).ok())
        .filter_map(|u| {
            let host = u.host_str()?.to_ascii_lowercase();
            Some(format!("{host}:{}", u.port().unwrap_or(camstead_rtsps::DEFAULT_PORT)))
        })
        .collect()
}

/// A pin for a camera whose streams include an `rtsps://` one (ADR 0055):
/// the certificate it has, or the first one seen.
fn tls_pin_for<'a>(urls: impl IntoIterator<Item = &'a str>, pinned: Option<&str>) -> Option<Arc<camstead_rtsps::Pin>> {
    urls.into_iter()
        .any(camstead_rtsps::is_rtsps)
        .then(|| Arc::new(camstead_rtsps::Pin::new(pinned)))
}

/// The driver of a camera whose password the hub lost (ADR 0044): it never
/// tries a login (a wrong one counts toward the camera's lockout) and
/// answers that the password is needed, until it's given again.
struct NoPassword {
    host: String,
}

#[async_trait::async_trait]
impl CameraDriver for NoPassword {
    fn host(&self) -> &str {
        &self.host
    }

    fn stream_source(&self, _stream: StreamId) -> StreamSource {
        StreamSource {
            url: String::new(),
            username: String::new(),
            password: String::new(),
        }
    }

    async fn snapshot(&self, _stream: StreamId) -> Result<Bytes, DriverError> {
        Err(DriverError::AuthFailed)
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::AuthFailed)
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::AuthFailed)
    }

    async fn events(&self) -> Result<futures::stream::BoxStream<'static, DriverEvent>, DriverError> {
        Err(DriverError::AuthFailed)
    }

    async fn close(&self) {}
}

struct Entry {
    driver: Arc<dyn CameraDriver>,
    rt: Mutex<Runtime>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
    /// Pan and tilt, one command at a time (`ptz.rs`). Dropping it ends its
    /// task, which stops a camera still turning.
    ptz: Ptz,
    /// Bumped by [`CameraManager::network_changed`]: the event loop stops
    /// waiting and connects again.
    retry: watch::Sender<u64>,
    /// The sound alert choices, for its listening task (ADR 0117).
    sound: watch::Sender<camstead_core::sound_detection::SoundChoices>,
}

impl Drop for Entry {
    fn drop(&mut self) {
        for t in self.tasks.lock().expect("poisoned").drain(..) {
            t.abort();
        }
    }
}

#[derive(Clone)]
struct Ctx {
    store: Arc<Store>,
    engine: Arc<MediaEngine>,
    clock: Arc<dyn Clock>,
    ws: broadcast::Sender<WsMessage>,
    snapshots_dir: PathBuf,
    notifier: Notifier,
    recorder: Arc<Recorder>,
    /// Which doorbell presses ring (ADR 0023).
    rings: Arc<Mutex<RingGate>>,
    /// Who each event alerts (ADR 0019), for its live update, pushes and
    /// mail alike ([`CameraManager::alerting`]).
    alerting: Arc<crate::alerting::Alerting>,
    /// Events that start together on a camera, held a moment for one
    /// alert (ADR 0019, 2026-12-10; `camstead_core::notify::Moments`).
    moments: Arc<Mutex<camstead_core::notify::Moments<(Camera, Event)>>>,
    /// How long a moment stays open, in ms ([`camstead_core::notify::MOMENT_MS`]).
    moment_ms: Arc<std::sync::atomic::AtomicU64>,
    /// The local AI (ADR 0113), set once the hub made it.
    ai: Arc<std::sync::OnceLock<Arc<crate::ai::Ai>>>,
}

/// What the camera manager needs; `factories[0]` is used for new cameras.
pub struct CameraDeps {
    pub store: Arc<Store>,
    pub engine: Arc<MediaEngine>,
    pub clock: Arc<dyn Clock>,
    pub ws: broadcast::Sender<WsMessage>,
    pub snapshots_dir: PathBuf,
    pub notifier: Notifier,
    pub factories: Vec<Arc<dyn DriverFactory>>,
    pub recorder: Arc<Recorder>,
}

pub struct CameraManager {
    ctx: Ctx,
    /// In order of preference: discovery and adding by address try them in
    /// turn.
    factories: Vec<Arc<dyn DriverFactory>>,
    cams: Mutex<HashMap<String, Arc<Entry>>>,
}

impl CameraManager {
    /// Who each event alerts (ADR 0019), shared with the live updates and
    /// the notifier so they agree.
    pub fn alerting(&self) -> Arc<crate::alerting::Alerting> {
        Arc::clone(&self.ctx.alerting)
    }

    /// Camera `id` as alert switches see it: what it reports, and what the
    /// hub's AI may add while it looks at it (ADR 0113).
    pub fn alert_kinds(&self, id: &str) -> camstead_core::notify::CameraKinds {
        let Ok(e) = self.entry(id) else {
            return camstead_core::notify::CameraKinds::new(id, []);
        };
        let rt = e.rt.lock().expect("poisoned");
        let mut kinds = camstead_core::notify::CameraKinds::new(id, rt.capabilities().detections);
        if !rt.ai.off && self.ctx.ai.get().is_some_and(|ai| ai.detects()) {
            kinds.by_hub = crate::ai::KINDS.into_iter().filter(|k| !kinds.own.contains(k)).collect();
        }
        kinds
    }

    /// How long events on a camera are held to become one alert (tests
    /// shorten it; [`camstead_core::notify::MOMENT_MS`] otherwise).
    pub fn set_moment_window(&self, window: Duration) {
        let ms = u64::try_from(window.as_millis()).unwrap_or(u64::MAX);
        self.ctx.moment_ms.store(ms, std::sync::atomic::Ordering::Relaxed);
    }

    /// `factories[0]` is used for cameras added without a brand that no
    /// factory recognises.
    pub fn new(deps: CameraDeps) -> Self {
        let CameraDeps {
            store,
            engine,
            clock,
            ws,
            snapshots_dir,
            notifier,
            factories,
            recorder,
        } = deps;
        Self {
            ctx: Ctx {
                store,
                engine,
                clock,
                ws,
                snapshots_dir,
                notifier,
                recorder,
                rings: Arc::new(Mutex::new(RingGate::default())),
                alerting: Arc::default(),
                moments: Arc::default(),
                moment_ms: Arc::new(std::sync::atomic::AtomicU64::new(camstead_core::notify::MOMENT_MS)),
                ai: Arc::default(),
            },
            factories,
            cams: Mutex::new(HashMap::new()),
        }
    }

    fn factory(&self, brand: &str) -> Option<Arc<dyn DriverFactory>> {
        self.factories.iter().find(|f| f.brand() == brand).cloned()
    }

    /// The brand for an address added without one
    /// (`hub/agent-notes/lan-drivers.md` "Traps: brand presets and
    /// discovery"). Every brand's probe runs at once, so the wait is the
    /// slowest one's (ONVIF's 8 s), not their sum, and the first in the
    /// factories' order that recognises the address wins. Only when none
    /// does are the brands that see no more than an open port asked
    /// (`guess`: Xiongmai's DVRIP), so they never take another brand's port.
    /// Then an address typed with its port is offline; one without goes to
    /// the first factory (Reolink: its own error says why).
    async fn detect_brand(&self, host: &str) -> ApiResult<String> {
        let probes = futures::future::join_all(self.factories.iter().map(|f| f.probe(host))).await;
        if let Some((f, _)) = self.factories.iter().zip(probes).find(|(_, yes)| *yes) {
            return Ok(f.brand().to_string());
        }
        let guesses = futures::future::join_all(self.factories.iter().map(|f| f.guess(host))).await;
        if let Some((f, _)) = self.factories.iter().zip(guesses).find(|(_, yes)| *yes) {
            return Ok(f.brand().to_string());
        }
        if has_port(host) {
            return Err(DriverError::Offline("nothing answers at this address".into()).into());
        }
        self.factories
            .first()
            .map(|f| f.brand().to_string())
            .ok_or_else(|| ApiError::bad_request("no camera drivers"))
    }

    /// Cameras on the home network, from every brand (`GET /v1/discovery`).
    /// The first brand to claim a host wins (Reolink before ONVIF).
    pub async fn discover(&self, lan: &[std::net::IpAddr]) -> Vec<DiscoveredDevice> {
        let searches = self.factories.iter().map(|f| async move {
            let mut found = f.discover(lan).await;
            if let Some(port) = f.discovery_port() {
                let scanned = crate::net::scan(lan, port, Duration::from_millis(600)).await;
                found.extend(scanned.into_iter().map(|ip| camstead_core::driver::Discovered {
                    host: ip.to_string(),
                    name: None,
                    model: None,
                    id: None,
                    paired: None,
                }));
            }
            (f.brand().to_string(), found)
        });
        // An NVR or Home Hub stays addable while some of its channels are:
        // the app then lists them with what's already added.
        let added: Vec<String> = self
            .hosts()
            .into_iter()
            .filter(|(_, channel)| channel.is_none())
            .map(|(host, _)| host)
            .collect();
        let mut devices: Vec<DiscoveredDevice> = Vec::new();
        for (brand, found) in futures::future::join_all(searches).await {
            for d in found {
                if devices.iter().any(|e| e.host == d.host) {
                    continue;
                }
                devices.push(DiscoveredDevice {
                    added: added.contains(&d.host),
                    host: d.host,
                    brand: brand.clone(),
                    name: d.name,
                    model: d.model,
                    preset: None,
                    brand_name: None,
                    device_id: d.id,
                    paired: d.paired,
                });
            }
        }
        devices.sort_by(|a, b| a.host.cmp(&b.host));
        devices
    }

    /// Start every stored camera.
    pub fn load_all(&self) -> anyhow::Result<()> {
        for record in self.ctx.store.cameras()? {
            let info: StoredInfo = serde_json::from_str(&record.info_json)?;
            let Some(factory) = self.factory(&record.brand) else {
                warn!(camera = %record.name, brand = %record.brand, "no driver for this brand; skipping");
                continue;
            };
            let driver: Arc<dyn CameraDriver> = if record.password_lost {
                warn!(camera = %record.name, "the camera's password was lost with the phone's key; waiting for it");
                Arc::new(NoPassword { host: record.host.clone() })
            } else {
                factory
                    .restore(
                        &record.host,
                        &record.username,
                        &record.password,
                        &with_cloud_password(&info.extra, record.cloud_password.as_deref()),
                    )
                    .map_err(|e| anyhow::anyhow!("{e}"))?
            };
            self.start(record, info, driver);
        }
        Ok(())
    }

    fn start(&self, record: CameraRecord, info: StoredInfo, driver: Arc<dyn CameraDriver>) {
        if record.password_lost {
            self.start_without_password(record, info, driver);
            return;
        }
        let id = record.id.clone();
        // Video through the maker's cloud (ADR 0061): none, not even a
        // stream registered, until the owner said yes for this camera.
        let cloud_video = info.capabilities.cloud_video.as_ref().map(|_| self.stored_cloud_video(&id));
        if let Some(state) = cloud_video {
            driver.set_cloud_video(state.is_on());
        }
        let video = info.capabilities.local_video || cloud_video.is_none_or(CloudVideo::is_on);
        let sources = if video {
            self.register_video(&id, &record.name, &info, &driver)
        } else {
            HashMap::new()
        };
        let tls = tls_pin_for(sources.values().map(|s| s.url.as_str()), info.tls_pin.as_deref());
        // Its own TLS connections (talk) check the same certificate.
        driver.tls_pinned(info.tls_pin.as_deref());
        // A driver's own stream protocol (ADR 0059, 0060), else the links'.
        let frames = driver.frame_source();
        for (stream, src) in &sources {
            set_source(
                &self.ctx,
                &id,
                &record.name,
                *stream,
                src,
                on_demand(&info.capabilities) || driver.on_demand(),
                tls.as_ref(),
                frames.clone(),
            );
        }
        self.ctx.engine.set_single_stream(&id, driver.single_stream(info.model.as_deref()));
        self.ctx
            .engine
            .set_quick_stop(&id, info.capabilities.cloud_video.is_some() || driver.on_demand());
        if video {
            self.watch_video(&id, &info);
        }
        let health = Health {
            events_ok: false,
            video_ok: false,
            auth_failed: false,
            privacy: false,
            down_since: Some(Instant::now()),
        };
        let (ptz, _) = Ptz::spawn(Arc::clone(&driver), record.name.clone());
        // Pictures from its video when it has none (ADR 0106): never from a
        // driver whose streams open only on demand.
        let keyframe_pictures = crate::pictures::BUILT_IN && !driver.on_demand();
        // Sound alerts (ADR 0117): from the stream the hub keeps connected,
        // the sub where there is one.
        let sound = self.stored_sound(&id);
        let sound_unavailable = Runtime::sound_unavailable(&info, &sources, driver.on_demand());
        let sound_stream = if sources.contains_key(&StreamId::Sub) {
            StreamId::Sub
        } else {
            StreamId::Main
        };
        let entry = Arc::new(Entry {
            driver,
            rt: Mutex::new(Runtime {
                record,
                info,
                health,
                status: CameraStatus::Connecting,
                activity: BTreeMap::new(),
                last_event_at: None,
                open_events: HashMap::new(),
                snapshots: HashMap::new(),
                simulated_snapshot: None,
                ai: AiCam::off_if(self.ctx.store.camera_ai_off(&id).unwrap_or(false)),
                sources,
                record_audio: None,
                tls,
                cloud_video,
                keyframe_pictures,
                zones: crate::hub_zones::ZoneState::from_json(self.ctx.store.camera_zones(&id).ok().flatten().as_deref()),
                detector: None,
                sound,
                sound_unavailable,
                heard: BTreeSet::new(),
            }),
            tasks: Mutex::new(Vec::new()),
            ptz,
            retry: watch::channel(0).0,
            sound: watch::channel(sound).0,
        });
        let mut tasks = vec![tokio::spawn(event_loop(self.ctx.clone(), Arc::downgrade(&entry)))];
        if sound_unavailable.is_none() {
            let (ctx, weak) = (self.ctx.clone(), Arc::downgrade(&entry));
            tasks.push(tokio::spawn(crate::sound::listen(
                Arc::clone(&self.ctx.engine),
                SourceKey::new(id.clone(), sound_stream),
                entry.sound.subscribe(),
                move |h| apply_heard(&ctx, &weak, h),
            )));
        }
        if let Some(t) = self.video_health_task(&id, &entry) {
            tasks.push(t);
        }
        tasks.push(tokio::spawn(health_tick(self.ctx.clone(), Arc::downgrade(&entry))));
        // A login that turns over by itself (Ring's refresh token): the
        // newest is stored in place of the old, sealed in Phone only.
        if let Some(updates) = entry.driver.login_updates() {
            tasks.push(tokio::spawn(keep_logins(self.ctx.clone(), Arc::downgrade(&entry), updates)));
        }
        if entry.driver.records_audio_setting() {
            tasks.push(tokio::spawn(record_audio_watch(Arc::downgrade(&entry))));
        }
        *entry.tasks.lock().expect("poisoned") = tasks;
        // The hub's motion detector, when its zones are on (ADR 0112).
        sync_detector(&self.ctx, &Arc::downgrade(&entry));
        self.cams.lock().expect("poisoned").insert(id, entry);
    }

    /// The streams a camera's video comes from, by the driver.
    fn register_video(&self, _id: &str, _name: &str, info: &StoredInfo, driver: &Arc<dyn CameraDriver>) -> HashMap<StreamId, StreamSource> {
        let mut sources = HashMap::new();
        for stream in [StreamId::Sub, StreamId::Main] {
            if info.streams.iter().any(|s| s.id == stream) {
                sources.insert(stream, driver.stream_source(stream));
            }
        }
        sources
    }

    /// Event clips come from the always-on sub stream, or from main while
    /// sub is paused for HD (single-stream cameras).
    fn watch_video(&self, id: &str, info: &StoredInfo) {
        let feed = |stream: StreamId| {
            let source = self.ctx.engine.source(&SourceKey::new(id, stream))?;
            let info = info.streams.iter().find(|s| s.id == stream)?;
            Some(Feed {
                source,
                size: (
                    info.width.min(u32::from(u16::MAX)) as u16,
                    info.height.min(u32::from(u16::MAX)) as u16,
                ),
            })
        };
        if let Some(sub) = feed(StreamId::Sub) {
            self.ctx.recorder.watch(id, sub, feed(StreamId::Main));
        }
    }

    fn video_health_task(&self, id: &str, entry: &Arc<Entry>) -> Option<JoinHandle<()>> {
        let source = self.ctx.engine.source(&SourceKey::new(id, StreamId::Sub))?;
        let main = self.ctx.engine.source(&SourceKey::new(id, StreamId::Main));
        Some(tokio::spawn(video_health(self.ctx.clone(), Arc::downgrade(entry), source, main)))
    }

    /// The owner's stored answer for a cloud camera's video (ADR 0061).
    fn stored_cloud_video(&self, id: &str) -> CloudVideo {
        let all: HashMap<String, bool> = self
            .ctx
            .store
            .meta(CLOUD_VIDEO)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        match all.get(id) {
            Some(true) => CloudVideo::On,
            Some(false) => CloudVideo::Off,
            None => CloudVideo::Ask,
        }
    }

    /// Live video of a camera whose video comes through its maker's cloud
    /// waits for the owner's yes (ADR 0061): `409 cloud_video_off`.
    pub fn ensure_cloud_video(&self, id: &str) -> ApiResult<()> {
        if !self.entry(id)?.rt.lock().expect("poisoned").video_allowed() {
            return Err(ApiError::cloud_video_off());
        }
        Ok(())
    }

    /// The owner's answer for a camera whose video comes through its
    /// maker's cloud (ADR 0061), stored and applied at once: on registers
    /// its streams (none were), off closes its viewers and recordings and
    /// removes them, so nothing asks the maker's cloud for video again.
    pub async fn set_cloud_video(&self, id: &str, on: bool) -> ApiResult<Camera> {
        let entry = self.entry(id)?;
        let (name, info) = {
            let rt = entry.rt.lock().expect("poisoned");
            if rt.info.capabilities.cloud_video.is_none() {
                return Err(ApiError::conflict(
                    "unsupported",
                    "this camera's video doesn't come through a cloud",
                ));
            }
            (rt.record.name.clone(), rt.info.clone())
        };
        {
            let raw = self.ctx.store.meta(CLOUD_VIDEO)?;
            let mut all: BTreeMap<String, bool> = raw.and_then(|r| serde_json::from_str(&r).ok()).unwrap_or_default();
            all.insert(id.to_string(), on);
            self.ctx
                .store
                .set_meta(CLOUD_VIDEO, &serde_json::to_string(&all).map_err(ApiError::internal)?)?;
        }
        let was_on = entry.rt.lock().expect("poisoned").video_allowed();
        entry.driver.set_cloud_video(on);
        if on && !was_on {
            let sources = self.register_video(id, &name, &info, &entry.driver);
            let frames = entry.driver.frame_source();
            for (stream, src) in &sources {
                set_source(&self.ctx, id, &name, *stream, src, true, None, frames.clone());
            }
            entry.rt.lock().expect("poisoned").sources = sources;
            self.ctx.engine.set_quick_stop(id, true);
            self.watch_video(id, &info);
            if let Some(t) = self.video_health_task(id, &entry) {
                entry.tasks.lock().expect("poisoned").push(t);
            }
        } else if !on && was_on && !info.capabilities.local_video {
            // (A camera with video at home keeps its streams: the driver
            // stops using the maker's cloud, ADR 0082.)
            self.ctx.recorder.unwatch(id);
            let closed = self.ctx.engine.set_camera_private(id, true).await;
            self.ctx.engine.remove_camera(id);
            entry.rt.lock().expect("poisoned").sources.clear();
            info!(camera = %name, viewers = closed, "video through the maker's cloud turned off");
        }
        let cam = {
            let mut rt = entry.rt.lock().expect("poisoned");
            rt.cloud_video = Some(if on { CloudVideo::On } else { CloudVideo::Off });
            rt.view()
        };
        let _ = self.ctx.ws.send(WsMessage::Camera {
            camera: Box::new(cam.clone()),
        });
        Ok(cam)
    }

    /// A camera whose password was lost: listed (`needsPassword`, status
    /// `auth_failed`) with nothing connecting, no streams, no events, until
    /// [`Self::restart_with`] gets the password.
    fn start_without_password(&self, record: CameraRecord, info: StoredInfo, driver: Arc<dyn CameraDriver>) {
        let id = record.id.clone();
        let (ptz, _) = Ptz::spawn(Arc::clone(&driver), record.name.clone());
        let cloud_video = info.capabilities.cloud_video.as_ref().map(|_| self.stored_cloud_video(&id));
        let entry = Arc::new(Entry {
            driver,
            rt: Mutex::new(Runtime {
                record,
                info,
                health: Health {
                    events_ok: false,
                    video_ok: false,
                    auth_failed: true,
                    privacy: false,
                    down_since: Some(Instant::now()),
                },
                status: CameraStatus::AuthFailed,
                activity: BTreeMap::new(),
                last_event_at: None,
                open_events: HashMap::new(),
                snapshots: HashMap::new(),
                simulated_snapshot: None,
                ai: AiCam::off_if(self.ctx.store.camera_ai_off(&id).unwrap_or(false)),
                sources: HashMap::new(),
                record_audio: None,
                tls: None,
                cloud_video,
                keyframe_pictures: false,
                zones: crate::hub_zones::ZoneState::from_json(self.ctx.store.camera_zones(&id).ok().flatten().as_deref()),
                detector: None,
                sound: self.stored_sound(&id),
                sound_unavailable: Some("no_video"),
                heard: BTreeSet::new(),
            }),
            tasks: Mutex::new(Vec::new()),
            ptz,
            retry: watch::channel(0).0,
            sound: watch::channel(Default::default()).0,
        });
        self.cams.lock().expect("poisoned").insert(id, entry);
    }

    fn entry(&self, id: &str) -> ApiResult<Arc<Entry>> {
        self.cams
            .lock()
            .expect("poisoned")
            .get(id)
            .cloned()
            .ok_or_else(|| ApiError::not_found("camera"))
    }

    pub fn list(&self) -> Vec<Camera> {
        let cams = self.cams.lock().expect("poisoned");
        let mut out: Vec<Camera> = cams.values().map(|e| e.rt.lock().expect("poisoned").view()).collect();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }

    pub fn get(&self, id: &str) -> ApiResult<Camera> {
        Ok(self.entry(id)?.rt.lock().expect("poisoned").view())
    }

    pub fn count(&self) -> u32 {
        self.cams.lock().expect("poisoned").len() as u32
    }

    /// The hub's network changed: the phone it runs on is back on Wi-Fi or
    /// on another network, or the hub's own addresses changed (ADR 0048).
    /// Every camera that isn't online shows as connecting and is tried
    /// again now, its events and its streams, instead of at the end of
    /// their backoff (up to 10 s, plus a try still waiting for its
    /// timeout). Cameras that are online, and their viewers, are left
    /// alone. Returns how many cameras were down.
    pub fn network_changed(&self) -> usize {
        let entries: Vec<Arc<Entry>> = self.cams.lock().expect("poisoned").values().cloned().collect();
        let now = Instant::now();
        let mut down = 0;
        for e in &entries {
            if matches!(
                e.rt.lock().expect("poisoned").status,
                CameraStatus::Offline | CameraStatus::Connecting
            ) {
                down += 1;
            }
            // What the driver remembers first (a failed login), then wake
            // the event loop.
            e.driver.network_changed();
            e.retry.send_modify(|n| *n = n.wrapping_add(1));
            update_health(&self.ctx, &Arc::downgrade(e), |h| h.retry_now(now));
        }
        let streams = self.ctx.engine.retry_now();
        info!(
            cameras = entries.len(),
            down, streams, "network changed: trying the cameras again now"
        );
        down
    }

    /// Each camera that has a serial, for its claim (`crate::claims`): id,
    /// name, brand and serial.
    pub fn serials(&self) -> Vec<ClaimIdentity> {
        let mut out: Vec<ClaimIdentity> = self
            .cams
            .lock()
            .expect("poisoned")
            .values()
            .filter_map(|e| {
                let rt = e.rt.lock().expect("poisoned");
                let serial = rt.info.serial.clone().filter(|s| !s.trim().is_empty())?;
                Some(ClaimIdentity {
                    camera_id: rt.record.id.clone(),
                    name: rt.record.name.clone(),
                    brand: rt.record.brand.clone(),
                    serial,
                })
            })
            .collect();
        out.sort_by(|a, b| a.camera_id.cmp(&b.camera_id));
        out
    }

    pub async fn open_talk(&self, id: &str) -> ApiResult<Box<dyn camstead_core::driver::TalkSink>> {
        let entry = self.entry(id)?;
        // Talk goes through the same maker's session as the video (Ring,
        // ADR 0061): not before the owner's yes.
        self.ensure_cloud_video(id)?;
        entry.driver.open_talk().await.map_err(ApiError::from)
    }

    pub async fn settings(&self, id: &str, section: &str) -> ApiResult<camstead_core::settings::CameraSettings> {
        let entry = self.entry(id)?;
        tokio::time::timeout(CAMERA_HTTPS_WAIT, entry.driver.settings(section))
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "camera settings timed out"))?
            .map_err(ApiError::from)
    }

    pub async fn set_setting(
        &self,
        id: &str,
        section: &str,
        patch: &camstead_core::settings::SettingPatch,
    ) -> ApiResult<camstead_core::settings::CameraSettings> {
        let entry = self.entry(id)?;
        let result = tokio::time::timeout(CAMERA_HTTPS_WAIT, entry.driver.set_setting(section, patch))
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "camera settings timed out; reload to check"))?
            .map_err(ApiError::from)?;
        if patch.field == "recordAudio"
            && let Some(on) = result.fields.iter().find(|f| f.id == "recordAudio").and_then(|f| f.value.as_bool())
        {
            // The hub's clips follow it from now (the stream may keep its sound).
            entry.rt.lock().expect("poisoned").record_audio = Some(on);
        }
        if camstead_core::settings::changes_encoder(&patch.field) {
            // Refresh SDP/audio availability after encoder changes. Existing
            // viewers stay subscribed and resume on the next fresh keyframe
            // (a new resolution's too: its SPS comes with it, and the
            // recorders start new files there).
            for stream in [StreamId::Sub, StreamId::Main] {
                if let Some(source) = self.ctx.engine.source(&SourceKey::new(id, stream))
                    && source.is_running()
                {
                    source.stop();
                    source.start();
                }
            }
            self.follow_encoder(&entry);
        }
        entry.rt.lock().expect("poisoned").snapshots.clear();
        Ok(result)
    }

    /// After an encoder change (2026-10-17): the camera's streams (size,
    /// frame rate, bit rate) are read again a moment later, stored and
    /// sent to the apps (`camera` on the WebSocket).
    fn follow_encoder(&self, entry: &Arc<Entry>) {
        let (ctx, weak, driver) = (self.ctx.clone(), Arc::downgrade(entry), Arc::clone(&entry.driver));
        tokio::spawn(async move {
            // The camera applies the change first (its encoder restarts).
            tokio::time::sleep(ENCODER_SETTLE).await;
            let shown = |streams: &[StreamInfo]| {
                streams
                    .iter()
                    .map(|s| (s.id.as_str(), s.width, s.height, s.fps, s.bitrate_kbps))
                    .collect::<Vec<_>>()
            };
            // Its encoder alone where the driver can (one call to a camera
            // that's busy restarting), else everything again.
            match tokio::time::timeout(CAMERA_HTTPS_WAIT, driver.encoder_streams()).await {
                Ok(Ok(Some(streams))) => {
                    info!(streams = ?shown(&streams), "the camera's encoder changed");
                    apply_streams(&ctx, &weak, streams);
                    return;
                }
                Ok(Ok(None)) => {}
                Ok(Err(e)) => return warn!("reading the camera's encoder after a change: {e}"),
                Err(_) => return warn!("reading the camera's encoder after a change timed out"),
            }
            match tokio::time::timeout(CAMERA_HTTPS_WAIT * 2, driver.refresh_info()).await {
                Ok(Ok(Some(info))) => {
                    info!(streams = ?shown(&info.streams), "the camera's encoder changed");
                    apply_info(&ctx, &weak, info);
                }
                Ok(Ok(None)) => {}
                Ok(Err(e)) => warn!("reading the camera again after an encoder change: {e}"),
                Err(_) => warn!("reading the camera again after an encoder change timed out"),
            }
        });
    }

    // ---- the camera's card and sounds (2026-10-17)

    fn with_capability(&self, id: &str, has: impl Fn(&Capabilities) -> bool, what: &str) -> ApiResult<Arc<dyn CameraDriver>> {
        let entry = self.entry(id)?;
        if !has(&entry.rt.lock().expect("poisoned").info.capabilities) {
            return Err(ApiError::conflict("unsupported", format!("this camera has no {what}")));
        }
        Ok(Arc::clone(&entry.driver))
    }

    pub async fn camera_card(&self, id: &str) -> ApiResult<camstead_core::card::CameraCard> {
        let driver = self.with_capability(id, |c| c.card, "card")?;
        Self::within(CAMERA_HTTPS_WAIT, "the camera's card", driver.camera_card()).await
    }

    pub async fn set_camera_card(&self, id: &str, patch: &camstead_core::card::CardPatch) -> ApiResult<camstead_core::card::CameraCard> {
        let driver = self.with_capability(id, |c| c.card, "card")?;
        Self::within(CAMERA_HTTPS_WAIT * 2, "the camera's card", driver.set_camera_card(patch)).await
    }

    /// Formats the camera's card: every recording on it goes. The driver
    /// checks `req` against a fresh read first.
    pub async fn format_card(&self, id: &str, req: &camstead_core::card::FormatRequest) -> ApiResult<camstead_core::card::CameraCard> {
        let driver = self.with_capability(id, |c| c.card, "card")?;
        let card = Self::within(FORMAT_WAIT, "formatting the card", driver.format_card(req)).await?;
        // A card that came back: recordings again, or none.
        let entry = self.entry(id)?;
        let camera = {
            let mut rt = entry.rt.lock().expect("poisoned");
            rt.info.capabilities.sd_card = card.state == camstead_core::card::CardState::Ready;
            rt.view()
        };
        let _ = self.ctx.ws.send(WsMessage::Camera { camera: Box::new(camera) });
        Ok(card)
    }

    pub async fn sounds(&self, id: &str) -> ApiResult<camstead_core::sounds::CameraSounds> {
        let driver = self.with_capability(id, |c| c.sounds, "sound settings")?;
        Self::within(CAMERA_HTTPS_WAIT, "sound settings", driver.sounds()).await
    }

    /// Never plays a sound: only the settings change.
    pub async fn set_sounds(&self, id: &str, patch: &camstead_core::sounds::SoundsPatch) -> ApiResult<camstead_core::sounds::CameraSounds> {
        let driver = self.with_capability(id, |c| c.sounds, "sound settings")?;
        Self::within(CAMERA_HTTPS_WAIT * 2, "sound settings", driver.set_sounds(patch)).await
    }

    // ---- the camera's video codec (2026-10-18, ADR 0051)

    pub async fn video_codec(&self, id: &str) -> ApiResult<camstead_core::codec::CameraCodec> {
        let driver = self.with_capability(id, |c| c.codec_switch, "codec switch")?;
        Self::within(CAMERA_HTTPS_WAIT * 2, "the camera's codec", driver.video_codec()).await
    }

    /// Switches the camera's H.265 encoders to `codec` (H.264). Its streams
    /// start again, and the camera is read again a moment later (its
    /// streams can come from other profiles now): `camera` on the
    /// WebSocket.
    pub async fn set_video_codec(self: &Arc<Self>, id: &str, codec: &str) -> ApiResult<camstead_core::codec::CameraCodec> {
        let driver = self.with_capability(id, |c| c.codec_switch, "codec switch")?;
        let entry = self.entry(id)?;
        let result = Self::within(CAMERA_HTTPS_WAIT * 4, "switching the codec", driver.set_video_codec(codec)).await?;
        self.restart_sources(id);
        entry.rt.lock().expect("poisoned").snapshots.clear();
        let (manager, weak, id) = (Arc::clone(self), Arc::downgrade(&entry), id.to_string());
        drop(entry);
        tokio::spawn(async move {
            // The camera restarts its encoders first.
            tokio::time::sleep(ENCODER_SETTLE).await;
            let info = match tokio::time::timeout(CAMERA_HTTPS_WAIT * 4, driver.refresh_info()).await {
                Ok(Ok(Some(info))) => info,
                Ok(Ok(None)) => return,
                Ok(Err(e)) => return warn!("reading the camera again after a codec switch: {e}"),
                Err(_) => return warn!("reading the camera again after a codec switch timed out"),
            };
            let ids = |streams: &[StreamInfo]| streams.iter().map(|s| s.id.as_str()).collect::<Vec<_>>();
            let before = weak.upgrade().map(|e| ids(&e.rt.lock().expect("poisoned").info.streams));
            info!(streams = ?info.streams.iter().map(|s| (s.id.as_str(), s.codec.clone(), s.width)).collect::<Vec<_>>(), "the camera's codec changed");
            let after = ids(&info.streams);
            apply_info(&manager.ctx, &weak, info);
            if before.is_some_and(|b| b != after) {
                // A stream came or went (one H.264 profile became two): the
                // camera starts again with them, its clips' feed too.
                if let Err(e) = manager.restart_with(&id, None, None).await {
                    warn!("starting the camera again after a codec switch: {e:?}");
                }
                return;
            }
            refresh_sources(&manager.ctx, &weak);
            manager.restart_sources(&id);
        });
        Ok(result)
    }

    /// The camera's running streams start again (a new SDP after an encoder
    /// change); viewers stay and resume on the next keyframe.
    fn restart_sources(&self, id: &str) {
        for stream in [StreamId::Sub, StreamId::Main] {
            if let Some(source) = self.ctx.engine.source(&SourceKey::new(id, stream))
                && source.is_running()
            {
                source.stop();
                source.start();
            }
        }
    }

    // ------------------------------------------------ sound alerts (ADR 0117)

    /// The camera's sound alert choices as stored: off when never set.
    fn stored_sound(&self, id: &str) -> camstead_core::sound_detection::SoundChoices {
        self.ctx
            .store
            .camera_sound(id)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    pub fn sound_detection(&self, id: &str) -> ApiResult<camstead_core::sound_detection::SoundDetection> {
        let e = self.entry(id)?;
        let rt = e.rt.lock().expect("poisoned");
        Ok(rt.sound.view(rt.sound_unavailable, crate::sound::cry_unavailable()))
    }

    /// New choices: stored, then heard by the camera's listening task.
    /// Crying asked for the first time loads the classifier (once per hub)
    /// before the answer, so it says whether this hub can afford it.
    pub async fn set_sound_detection(
        &self,
        id: &str,
        patch: &camstead_core::sound_detection::SoundDetectionPatch,
    ) -> ApiResult<camstead_core::sound_detection::SoundDetection> {
        let e = self.entry(id)?;
        let current = e.rt.lock().expect("poisoned").sound;
        let next = current.apply(patch).map_err(ApiError::bad_request)?;
        let json = serde_json::to_string(&next).map_err(ApiError::internal)?;
        self.ctx.store.set_camera_sound(id, &json)?;
        if next.cry && crate::sound::CLASSIFIER_BUILT {
            let _ = crate::sound::ears().await;
        }
        let cam = {
            let mut rt = e.rt.lock().expect("poisoned");
            rt.sound = next;
            rt.view()
        };
        e.sound.send_replace(next);
        // Its kinds come and go from `capabilities.detections`.
        let _ = self.ctx.ws.send(WsMessage::Camera { camera: Box::new(cam) });
        self.sound_detection(id)
    }

    // ------------------------------------------------ the local AI per camera (ADR 0113)

    /// Whether the hub's AI looks at this camera.
    pub fn camera_ai(&self, id: &str) -> ApiResult<camstead_core::local_ai::CameraAi> {
        let e = self.entry(id)?;
        let off = e.rt.lock().expect("poisoned").ai.off;
        Ok(camstead_core::local_ai::CameraAi {
            on: !off,
            describe: Some(self.ctx.store.camera_ai_describe(id)?),
        })
    }

    /// Turns the hub's AI on or off for this camera, stored. Off: what it
    /// saw ends now (the camera's own detections stay), no more samples.
    /// Answers whether it changed.
    pub fn set_camera_ai(&self, id: &str, on: bool) -> ApiResult<bool> {
        let e = self.entry(id)?;
        let changed = e.rt.lock().expect("poisoned").ai.off == on;
        self.ctx.store.set_camera_ai_off(id, !on)?;
        {
            let mut rt = e.rt.lock().expect("poisoned");
            rt.ai.off = !on;
            if !on {
                rt.ai.seen.clear();
            }
        }
        if !on {
            apply_merged(&self.ctx, &Arc::downgrade(&e));
        }
        Ok(changed)
    }

    /// Tests and the dev routes: pretend the hub heard this in the camera's
    /// sound, through the real event path.
    pub fn hear(&self, id: &str, sound: bool, cry: bool) -> ApiResult<()> {
        let entry = self.entry(id)?;
        apply_heard(&self.ctx, &Arc::downgrade(&entry), camstead_sound::Heard { sound, cry });
        Ok(())
    }

    // ------------------------------------------------ detection and masks

    pub async fn detection(&self, id: &str) -> ApiResult<camstead_core::detection::DetectionSettings> {
        let entry = self.entry(id)?;
        tokio::time::timeout(CAMERA_HTTPS_WAIT, entry.driver.detection())
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "detection settings timed out"))?
            .map_err(ApiError::from)
    }

    /// A timeout may follow a completed write: the app reloads, never
    /// replays it.
    pub async fn set_detection(
        &self,
        id: &str,
        patch: &camstead_core::detection::DetectionPatch,
    ) -> ApiResult<camstead_core::detection::DetectionSettings> {
        let entry = self.entry(id)?;
        tokio::time::timeout(CAMERA_HTTPS_WAIT * 2, entry.driver.set_detection(patch))
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "detection settings timed out; reload to check"))?
            .map_err(ApiError::from)
    }

    pub async fn privacy_masks(&self, id: &str) -> ApiResult<camstead_core::detection::PrivacyMasks> {
        let entry = self.entry(id)?;
        tokio::time::timeout(CAMERA_HTTPS_WAIT, entry.driver.privacy_masks())
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "privacy masks timed out"))?
            .map_err(ApiError::from)
    }

    pub async fn set_privacy_masks(
        &self,
        id: &str,
        patch: &camstead_core::detection::PrivacyMasksPatch,
    ) -> ApiResult<camstead_core::detection::PrivacyMasks> {
        let entry = self.entry(id)?;
        let result = tokio::time::timeout(CAMERA_HTTPS_WAIT * 2, entry.driver.set_privacy_masks(patch))
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "privacy masks timed out; reload to check"))?;
        // The picture changed (or may have): no cached frame from before.
        entry.rt.lock().expect("poisoned").snapshots.clear();
        result.map_err(ApiError::from)
    }

    /// The hub's own zones for a camera (ADR 0112), on any camera.
    pub fn hub_zones(&self, id: &str) -> ApiResult<camstead_core::hub_zones::HubZones> {
        let entry = self.entry(id)?;
        let rt = entry.rt.lock().expect("poisoned");
        Ok(rt.zones.view())
    }

    /// Changes them (checked against `revision`), keeps them, drops the
    /// cached pictures, and starts or stops the motion detector.
    pub fn set_hub_zones(
        &self,
        id: &str,
        patch: &camstead_core::hub_zones::HubZonesPatch,
    ) -> ApiResult<camstead_core::hub_zones::HubZones> {
        let entry = self.entry(id)?;
        let camera = {
            let mut rt = entry.rt.lock().expect("poisoned");
            let next = rt.zones.config.apply(patch).map_err(ApiError::from)?;
            let json = serde_json::to_string(&next).map_err(ApiError::internal)?;
            self.ctx.store.set_camera_zones(id, &json).map_err(ApiError::internal)?;
            rt.zones.config = next;
            rt.snapshots.clear();
            rt.view()
        };
        let weak = Arc::downgrade(&entry);
        sync_detector(&self.ctx, &weak);
        refilter(&self.ctx, &weak);
        // Its privacy zones go with the camera, for the apps to draw.
        let _ = self.ctx.ws.send(WsMessage::Camera { camera: Box::new(camera) });
        self.hub_zones(id)
    }

    /// Boxes from a source other than the camera's events (ONVIF analytics,
    /// a detector on the hub): every box it sees now, sent again while it
    /// sees them; each counts for `BOX_FRESH_MS`.
    pub fn report_positions(&self, id: &str, source: PositionSource, positions: Vec<camstead_core::hub_zones::Position>) -> ApiResult<()> {
        let entry = self.entry(id)?;
        let weak = Arc::downgrade(&entry);
        let now = crate::hub_zones::mono_ms(Instant::now());
        with_zones(&weak, |z| z.set_positions(source, positions, now));
        refilter(&self.ctx, &weak);
        // Once they're stale, decide again.
        let ctx = self.ctx.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(camstead_core::hub_zones::BOX_FRESH_MS + 50)).await;
            refilter(&ctx, &weak);
        });
        Ok(())
    }

    // ---------------- PTZ presets, guard, patrol, calibration; siren and
    // light settings (2026-10-17). A timeout may follow a completed write:
    // the app reloads, never replays it.

    /// The camera's PTZ abilities, or `409 unsupported` without `what`.
    fn ptz_with(&self, id: &str, what: &str, has: impl Fn(&PtzCaps) -> bool) -> ApiResult<Arc<dyn CameraDriver>> {
        let entry = self.entry(id)?;
        let ok = entry.rt.lock().expect("poisoned").info.capabilities.ptz.as_ref().is_some_and(has);
        if !ok {
            return Err(ApiError::conflict("unsupported", format!("this camera has no {what}")));
        }
        Ok(Arc::clone(&entry.driver))
    }

    async fn within<T>(wait: Duration, what: &str, call: impl std::future::Future<Output = Result<T, DriverError>>) -> ApiResult<T> {
        tokio::time::timeout(wait, call)
            .await
            .map_err(|_| ApiError::conflict("camera_offline", format!("{what} timed out; reload to check")))?
            .map_err(ApiError::from)
    }

    pub async fn ptz_presets(&self, id: &str) -> ApiResult<camstead_core::ptz::PtzPresets> {
        let driver = self.ptz_with(id, "presets", |p| p.presets)?;
        Self::within(CAMERA_HTTPS_WAIT, "PTZ presets", driver.ptz_presets()).await
    }

    /// Saves where the camera points now as a new preset.
    pub async fn save_ptz_preset(&self, id: &str, name: &str) -> ApiResult<camstead_core::ptz::PtzPreset> {
        let driver = self.ptz_with(id, "presets", |p| p.presets)?;
        self.ensure_not_private(id)?;
        Self::within(CAMERA_HTTPS_WAIT * 2, "saving the preset", driver.save_ptz_preset(name)).await
    }

    pub async fn rename_ptz_preset(&self, id: &str, preset: u32, name: &str) -> ApiResult<camstead_core::ptz::PtzPreset> {
        let driver = self.ptz_with(id, "presets", |p| p.presets)?;
        // Reolink turns to the preset first, and renames it once it stopped.
        Self::within(CAMERA_HTTPS_WAIT * 4, "renaming the preset", driver.rename_ptz_preset(preset, name)).await
    }

    pub async fn delete_ptz_preset(&self, id: &str, preset: u32) -> ApiResult<()> {
        let driver = self.ptz_with(id, "presets", |p| p.presets)?;
        Self::within(CAMERA_HTTPS_WAIT * 2, "deleting the preset", driver.delete_ptz_preset(preset)).await
    }

    pub async fn ptz_guard(&self, id: &str) -> ApiResult<camstead_core::ptz::PtzGuard> {
        let driver = self.ptz_with(id, "guard position", |p| p.guard)?;
        Self::within(CAMERA_HTTPS_WAIT, "the guard position", driver.ptz_guard()).await
    }

    pub async fn set_ptz_guard(&self, id: &str, patch: &camstead_core::ptz::GuardPatch) -> ApiResult<camstead_core::ptz::PtzGuard> {
        let driver = self.ptz_with(id, "guard position", |p| p.guard)?;
        if patch.set_here {
            self.ensure_not_private(id)?;
        }
        Self::within(CAMERA_HTTPS_WAIT * 2, "the guard position", driver.set_ptz_guard(patch)).await
    }

    pub async fn ptz_patrol(&self, id: &str) -> ApiResult<camstead_core::ptz::PtzPatrol> {
        let driver = self.ptz_with(id, "patrol", |p| p.patrol)?;
        Self::within(CAMERA_HTTPS_WAIT, "the patrol", driver.ptz_patrol()).await
    }

    pub async fn set_ptz_patrol(&self, id: &str, patch: &camstead_core::ptz::PatrolPatch) -> ApiResult<camstead_core::ptz::PtzPatrol> {
        let driver = self.ptz_with(id, "patrol", |p| p.patrol)?;
        if patch.running == Some(true) {
            self.ensure_not_private(id)?;
        }
        Self::within(CAMERA_HTTPS_WAIT * 3, "the patrol", driver.set_ptz_patrol(patch)).await
    }

    /// The camera turns to its limits and back.
    pub async fn ptz_calibrate(&self, id: &str) -> ApiResult<()> {
        let driver = self.ptz_with(id, "calibration", |p| p.calibrate)?;
        self.ensure_not_private(id)?;
        Self::within(CAMERA_HTTPS_WAIT, "calibration", driver.ptz_calibrate()).await
    }

    /// How many times `id`'s siren plays when nobody says for how long.
    pub fn siren_plays(&self, id: &str) -> i64 {
        self.ctx
            .store
            .meta(SIREN_PLAYS)
            .ok()
            .flatten()
            .and_then(|json| serde_json::from_str::<HashMap<String, i64>>(&json).ok())
            .and_then(|plays| plays.get(id).copied())
            .filter(|n| camstead_core::siren::PLAYS.accepts(*n))
            .unwrap_or(camstead_core::siren::PLAYS.value)
    }

    fn set_siren_plays(&self, id: &str, plays: i64) -> ApiResult<()> {
        let mut all: HashMap<String, i64> = self
            .ctx
            .store
            .meta(SIREN_PLAYS)?
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default();
        all.insert(id.to_string(), plays);
        self.ctx
            .store
            .set_meta(SIREN_PLAYS, &serde_json::to_string(&all).map_err(ApiError::internal)?)?;
        Ok(())
    }
    /// The camera's siren settings with the hub's plays; `camera`: the
    /// camera's own part, when it has one.
    /// the camera's own part, when it has one.
    fn siren_view(camera: Option<camstead_core::siren::SirenSettings>, plays: i64) -> camstead_core::siren::SirenSettings {
        use camstead_core::siren::{PLAYS, SirenSettings};
        match camera {
            Some(c) => SirenSettings {
                plays: camstead_core::detection::Level { value: plays, ..PLAYS },
                ..c
            }
            .sealed(),
            None => SirenSettings::hub_only(plays),
        }
    }

    /// The camera's own part (when `capabilities.siren_settings`) and its
    /// driver.
    async fn siren_parts(&self, id: &str) -> ApiResult<(Arc<dyn CameraDriver>, Option<camstead_core::siren::SirenSettings>)> {
        let entry = self.entry(id)?;
        let caps = entry.rt.lock().expect("poisoned").info.capabilities.clone();
        if !caps.siren {
            return Err(ApiError::conflict("unsupported", "this camera has no siren"));
        }
        let driver = Arc::clone(&entry.driver);
        let camera = if caps.siren_settings {
            Some(Self::within(CAMERA_HTTPS_WAIT, "siren settings", driver.siren_settings()).await?)
        } else {
            None
        };
        Ok((driver, camera))
    }

    pub async fn siren_settings(&self, id: &str) -> ApiResult<camstead_core::siren::SirenSettings> {
        let (_, camera) = self.siren_parts(id).await?;
        Ok(Self::siren_view(camera, self.siren_plays(id)))
    }

    /// Never sounds the siren: only its settings change.
    pub async fn set_siren_settings(
        &self,
        id: &str,
        patch: &camstead_core::siren::SirenPatch,
    ) -> ApiResult<camstead_core::siren::SirenSettings> {
        let (driver, camera) = self.siren_parts(id).await?;
        Self::siren_view(camera.clone(), self.siren_plays(id)).check(patch)?;
        let mut camera_after = camera;
        if patch.touches_camera()
            && let Some(current) = camera_after.take()
        {
            // The camera checks its own revision against a fresh read.
            let camera_patch = camstead_core::siren::SirenPatch {
                revision: current.revision.clone(),
                plays: None,
                ..patch.clone()
            };
            camera_after = Some(Self::within(CAMERA_HTTPS_WAIT * 2, "siren settings", driver.set_siren_settings(&camera_patch)).await?);
        }
        if let Some(plays) = patch.plays {
            self.set_siren_plays(id, plays)?;
        }
        Ok(Self::siren_view(camera_after, self.siren_plays(id)))
    }

    fn light_settings_driver(&self, id: &str) -> ApiResult<Arc<dyn CameraDriver>> {
        let entry = self.entry(id)?;
        if !entry.rt.lock().expect("poisoned").info.capabilities.light_settings {
            return Err(ApiError::conflict("unsupported", "this camera has no floodlight settings"));
        }
        Ok(Arc::clone(&entry.driver))
    }

    pub async fn light_settings(&self, id: &str) -> ApiResult<camstead_core::light::LightSettings> {
        let driver = self.light_settings_driver(id)?;
        Self::within(CAMERA_HTTPS_WAIT, "light settings", driver.light_settings()).await
    }

    pub async fn set_light_settings(
        &self,
        id: &str,
        patch: &camstead_core::light::LightSettingsPatch,
    ) -> ApiResult<camstead_core::light::LightSettings> {
        let driver = self.light_settings_driver(id)?;
        Self::within(CAMERA_HTTPS_WAIT * 2, "light settings", driver.set_light_settings(patch)).await
    }

    // ------------------------------- email alerts and FTP uploads (delivery)
    //
    // The camera's own: read and written over its slow HTTPS API like
    // detection settings; a test waits as long as the camera tries the
    // server.

    pub async fn camera_email(&self, id: &str) -> ApiResult<camstead_core::delivery::CameraEmail> {
        let entry = self.entry(id)?;
        tokio::time::timeout(CAMERA_HTTPS_WAIT, entry.driver.camera_email())
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "the camera's email settings timed out"))?
            .map_err(ApiError::from)
    }

    /// A timeout may follow a completed write: the app reloads, never
    /// replays it.
    pub async fn set_camera_email(
        &self,
        id: &str,
        patch: &camstead_core::delivery::CameraEmailPatch,
    ) -> ApiResult<camstead_core::delivery::CameraEmail> {
        let entry = self.entry(id)?;
        tokio::time::timeout(CAMERA_HTTPS_WAIT * 2, entry.driver.set_camera_email(patch))
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "the camera's email settings timed out; reload to check"))?
            .map_err(ApiError::from)
    }

    pub async fn test_camera_email(&self, id: &str) -> ApiResult<camstead_core::delivery::TestOutcome> {
        let entry = self.entry(id)?;
        tokio::time::timeout(CAMERA_TEST_WAIT, entry.driver.test_camera_email())
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "the camera didn't answer"))?
            .map_err(ApiError::from)
    }

    pub async fn camera_ftp(&self, id: &str) -> ApiResult<camstead_core::delivery::CameraFtp> {
        let entry = self.entry(id)?;
        tokio::time::timeout(CAMERA_HTTPS_WAIT, entry.driver.camera_ftp())
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "the camera's FTP settings timed out"))?
            .map_err(ApiError::from)
    }

    pub async fn set_camera_ftp(
        &self,
        id: &str,
        patch: &camstead_core::delivery::CameraFtpPatch,
    ) -> ApiResult<camstead_core::delivery::CameraFtp> {
        let entry = self.entry(id)?;
        tokio::time::timeout(CAMERA_HTTPS_WAIT * 2, entry.driver.set_camera_ftp(patch))
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "the camera's FTP settings timed out; reload to check"))?
            .map_err(ApiError::from)
    }

    pub async fn test_camera_ftp(&self, id: &str) -> ApiResult<camstead_core::delivery::TestOutcome> {
        let entry = self.entry(id)?;
        tokio::time::timeout(CAMERA_TEST_WAIT, entry.driver.test_camera_ftp())
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "the camera didn't answer"))?
            .map_err(ApiError::from)
    }

    // ---- camera administration and advanced network (2026-10-17, ADR
    // 0041; crate::admin): the driver for what `capabilities.admin` has,
    // the login, and the camera started again on a new address or password.

    /// The camera's driver when it has `what` (`409 unsupported` otherwise).
    pub fn admin_driver(
        &self,
        id: &str,
        what: &str,
        has: impl Fn(&camstead_core::admin::AdminCaps) -> bool,
    ) -> ApiResult<Arc<dyn CameraDriver>> {
        let entry = self.entry(id)?;
        if !has(&entry.rt.lock().expect("poisoned").info.capabilities.admin) {
            return Err(ApiError::conflict("unsupported", format!("this camera has no {what} here")));
        }
        Ok(Arc::clone(&entry.driver))
    }

    /// How the hub logs in to the camera, to check another password or
    /// address with a fresh connection.
    pub fn login(&self, id: &str) -> ApiResult<Login> {
        let entry = self.entry(id)?;
        let rt = entry.rt.lock().expect("poisoned");
        Ok(Login {
            brand: rt.record.brand.clone(),
            host: rt.record.host.clone(),
            username: rt.record.username.clone(),
            password: rt.record.password.clone(),
            extra: rt.info.extra.clone(),
            serial: rt.info.serial.clone().filter(|s| !s.trim().is_empty()),
            mac: rt.info.mac.clone(),
            channel: rt.info.channel,
            tls_pin: rt.info.tls_pin.clone(),
            cloud_password: rt.record.cloud_password.clone(),
        })
    }

    pub fn factory_of(&self, brand: &str) -> Option<Arc<dyn DriverFactory>> {
        self.factory(brand)
    }

    /// Remembers the camera's MAC address (read from its network settings).
    pub fn set_mac(&self, id: &str, mac: &str) {
        let Ok(entry) = self.entry(id) else { return };
        let mut rt = entry.rt.lock().expect("poisoned");
        if rt.info.mac.as_deref() == Some(mac) {
            return;
        }
        rt.info.mac = Some(mac.to_string());
        if let Ok(json) = serde_json::to_string(&rt.info) {
            let _ = self.ctx.store.update_camera_info(&rt.record.id, &json);
        }
    }

    /// Starts the camera again with a new address or password (the store
    /// has them already, or gets the address here): a new driver from its
    /// factory, the same streams in the media engine (viewers and writers
    /// keep their sources), its events and health afresh.
    pub async fn restart_with(&self, id: &str, host: Option<&str>, password: Option<&str>) -> ApiResult<Camera> {
        self.restart_with_login(id, host, password, None).await
    }

    /// [`Self::restart_with`], with the cloud password given again too
    /// (Tapo's TP-Link password, ADR 0059).
    pub async fn restart_with_login(&self, id: &str, host: Option<&str>, password: Option<&str>, cloud: Option<&str>) -> ApiResult<Camera> {
        let old = self
            .cams
            .lock()
            .expect("poisoned")
            .remove(id)
            .ok_or_else(|| ApiError::not_found("camera"))?;
        let (mut record, info) = {
            let rt = old.rt.lock().expect("poisoned");
            (rt.record.clone(), rt.info.clone())
        };
        if let Some(h) = host {
            self.ctx.store.set_camera_host(id, h)?;
            record.host = h.to_string();
        }
        if let Some(p) = password {
            record.password = p.to_string();
            record.password_lost = false;
        }
        if let Some(c) = cloud {
            record.cloud_password = Some(c.to_string());
        }
        for t in old.tasks.lock().expect("poisoned").drain(..) {
            t.abort();
        }
        old.driver.close().await;
        drop(old);
        let factory = self
            .factory(&record.brand)
            .ok_or_else(|| ApiError::internal("no driver for the camera's brand"))?;
        let driver: Arc<dyn CameraDriver> = if record.password_lost {
            Arc::new(NoPassword { host: record.host.clone() })
        } else {
            factory
                .restore(
                    &record.host,
                    &record.username,
                    &record.password,
                    &with_cloud_password(&info.extra, record.cloud_password.as_deref()),
                )
                .map_err(ApiError::from)?
        };
        info!(camera = %record.name, host = %record.host, "camera started again");
        self.start(record, info, driver);
        let cam = self.get(id)?;
        let _ = self.ctx.ws.send(WsMessage::Camera {
            camera: Box::new(cam.clone()),
        });
        Ok(cam)
    }

    /// Each camera's host, and its channel when it's one camera of an NVR or
    /// Home Hub.
    pub fn hosts(&self) -> Vec<(String, Option<u8>)> {
        self.cams
            .lock()
            .expect("poisoned")
            .values()
            .map(|e| {
                let rt = e.rt.lock().expect("poisoned");
                (rt.record.host.clone(), rt.info.channel)
            })
            .collect()
    }

    /// Whether `channel` of the device at `host` is already a camera here.
    /// Without a channel only a camera on its own counts: an NVR's address
    /// answers its listing, which says which channels are here.
    fn has(&self, host: &str, channel: Option<u8>, brand: &str) -> bool {
        self.cams.lock().expect("poisoned").values().any(|e| {
            let rt = e.rt.lock().expect("poisoned");
            rt.record.brand == brand
                && rt.record.host == host
                && match (channel, rt.info.channel) {
                    (None, existing) => existing.is_none(),
                    (Some(n), Some(m)) => n == m,
                    // A camera on its own is its channel 0.
                    (Some(n), None) => n == 0,
                }
        })
    }

    pub async fn add(&self, req: AddCameraRequest) -> ApiResult<Camera> {
        self.add_with(req, |_| async { Ok(()) }).await
    }

    /// The brand's preset that adds its camera with the camera's own login
    /// (Tapo's Camera Account: ONVIF, then RTSP) when the brand's driver
    /// would need a cloud password: the preset named after the brand that
    /// uses that driver.
    fn camera_account_preset(&self, brand: &str, host: &str) -> Option<String> {
        self.factory(brand)?.camera_account_onvif(host)?;
        let preset = camstead_presets::catalog().get(brand)?;
        (preset.native.as_deref() == Some(brand)).then(|| preset.id.clone())
    }

    /// A factory by brand, for the brand presets (`crate::presets`).
    pub(crate) fn factory_for(&self, brand: &str) -> Option<Arc<dyn DriverFactory>> {
        self.factory(brand)
    }

    /// Whether `channel` of `host` is already a camera of `brand` here
    /// ([`Self::has`]'s rule).
    pub(crate) fn has_camera(&self, host: &str, channel: Option<u8>, brand: &str) -> bool {
        self.has(host, channel, brand)
    }

    /// Whether a camera on its own at `host` came through a driver other
    /// than plain RTSP (ONVIF, Reolink, an external driver's).
    pub(crate) fn driver_camera_at(&self, host: &str) -> bool {
        self.cams.lock().expect("poisoned").values().any(|e| {
            let rt = e.rt.lock().expect("poisoned");
            rt.record.host == host && rt.info.channel.is_none() && rt.record.brand != "rtsp"
        })
    }

    /// Whether a camera here streams from `url` (a preset's filled main
    /// address: a recorder's channel is "already added" by it).
    pub(crate) fn has_stream_url(&self, url: &str) -> bool {
        self.cams.lock().expect("poisoned").values().any(|e| {
            let rt = e.rt.lock().expect("poisoned");
            rt.info.extra["mainUrl"].as_str() == Some(url) || rt.info.extra["subUrl"].as_str() == Some(url)
        })
    }

    /// The usual add: the request's brand, or the first that recognises the
    /// address, connects to it.
    async fn connect_new(
        &self,
        req: &AddCameraRequest,
        host: &str,
    ) -> ApiResult<(Arc<dyn DriverFactory>, Arc<dyn CameraDriver>, DriverInfo)> {
        let mut host = host.to_string();
        // Plain RTSP cameras may give only a URL, and several can share a host (NVR channels).
        let rtsp = req.brand.as_deref() == Some("rtsp");
        // A brand added by signing in to the maker's cloud (Ring, ADR 0061)
        // has no address: its account's host stands for one.
        if let Some(account) = req
            .brand
            .as_deref()
            .and_then(|b| self.factory(b))
            .and_then(|f| f.account_host(&req.username))
        {
            host = account;
        }
        if bad_host(&host, rtsp) {
            return Err(ApiError::bad_request("host must be an IP address or hostname"));
        }
        let brand = match req.brand.clone() {
            Some(b) => b,
            None => self.detect_brand(&host).await?,
        };
        let brand = brand.as_str();
        let factory = self
            .factory(brand)
            .ok_or_else(|| ApiError::bad_request(format!("unknown brand {brand}")))?;
        // An NVR's channels share its host: "already added" is per channel.
        if !rtsp && self.has(&host, req.channel, factory.brand()) {
            return Err(ApiError::conflict("already_added", "this camera is already added"));
        }
        let connect = ConnectRequest {
            host: host.clone(),
            username: req.username.clone(),
            password: req.password.clone(),
            // `makerCloud`, `makerCode`: the owner's opt-in to the maker's
            // servers and its login's code (ADR 0060; Ring's two-step code,
            // ADR 0061), for the drivers that need them; Tapo's TP-Link
            // password (ADR 0059).
            options: serde_json::json!({
                "mainUrl": req.main_url,
                "subUrl": req.sub_url,
                "channel": req.channel,
                CLOUD_PASSWORD: req.cloud_password.as_deref().filter(|p| !p.is_empty()),
                "makerCloud": req.maker_cloud,
                "makerCode": req.maker_code,
                "country": req.country,
                // A Matter camera's setup code (ADR 0063): never stored.
                "matterCode": req.matter_code,
                // Google Nest's client and consent (ADR 0064): never stored.
                "oauth": req.oauth,
                // Wyze's developer API key (ADR 0070): never stored.
                "makerKey": req.maker_key,
            }),
        };
        match factory.connect(&connect).await {
            Ok((driver, info)) => Ok((factory, driver, info)),
            // An NVR or Home Hub: say which of its cameras are already here.
            Err(DriverError::ChooseChannel(mut device)) => {
                for c in &mut device.channels {
                    c.added = self.has(&host, Some(c.channel), factory.brand());
                }
                Err(ApiError::choose_channel(device))
            }
            Err(e) => Err(e.into()),
        }
    }

    /// [`Self::add`], with `check` asked once the camera answered and before
    /// it's added (its claim, `crate::claims`): an error closes the driver
    /// and nothing is added. A camera moving from the hub inside the app is
    /// kept from what that hub knew of it, without connecting first
    /// ([`Self::add_moved`], ADR 0018).
    pub async fn add_with<F, Fut>(&self, req: AddCameraRequest, check: F) -> ApiResult<Camera>
    where
        F: FnOnce(Adding) -> Fut,
        Fut: std::future::Future<Output = ApiResult<()>>,
    {
        let mut req = req;
        if req.maker_code.as_ref().is_some_and(|c| c.len() > 16) {
            return Err(ApiError::bad_request("the code is too long"));
        }
        // A login pasted inside a link moves to the login's fields: no
        // stored link keeps a password (ADR 0052).
        split_links(&mut req);
        if req.matter_code.as_ref().is_some_and(|c| c.len() > 64) {
            return Err(ApiError::bad_request("the setup code is too long"));
        }
        // A Matter camera has no login: its setup code (ADR 0063).
        let no_login = [req.brand.as_deref(), req.preset.as_deref()]
            .into_iter()
            .flatten()
            .any(|b| NO_LOGIN_BRANDS.contains(&b));
        // A kept cloud login moves from Phone only as the password (Nest's
        // refresh token with its client, ADR 0064): longer than a typed one.
        if req.password.len() > MAX_PASSWORD
            || (req.username.trim().is_empty() && !no_login)
            || req.username.len() > 64
            || req.cloud_password.as_ref().is_some_and(|c| c.len() > 128)
        {
            return Err(ApiError::bad_request("username or password too long"));
        }
        if req.oauth.as_ref().is_some_and(oauth_too_long) {
            return Err(ApiError::bad_request("the sign-in's details are too long"));
        }
        if req.maker_key.as_ref().is_some_and(maker_key_too_long) {
            return Err(ApiError::bad_request("the API key is too long"));
        }
        // A camera moving from the hub inside the app (ADR 0018): that hub
        // already connected to it and checked its login, so it's kept from
        // what that hub stored and connected afterwards, as after a
        // restart. Details this hub can't read: added the usual way.
        if let Some(moved) = &req.moved {
            match serde_json::from_value::<StoredInfo>(moved.info.clone()) {
                Ok(info) => return self.add_moved(req, info, check).await,
                Err(e) => warn!("a moved camera's details don't read ({e}); adding it the usual way"),
            }
        }
        // A Tapo added by its address or from discovery with no TP-Link
        // password: its Camera Account through ONVIF, then RTSP (the brand's
        // preset, as `docs/cameras.md` says), not Tapo's own login, which
        // needs that password. An address alone is told apart here, once.
        if req.preset.is_none() && req.cloud_password.as_deref().is_none_or(|c| c.trim().is_empty()) {
            let host = req.host.trim().to_string();
            if req.brand.is_none() && !bad_host(&host, false) {
                req.brand = Some(self.detect_brand(&host).await?);
            }
            if let Some(preset) = req.brand.as_deref().and_then(|b| self.camera_account_preset(b, &host)) {
                info!(brand = ?req.brand, "no cloud password: adding through the Camera Account (ONVIF, RTSP)");
                req.preset = Some(preset);
                req.brand = None;
                req.host = bare_host(&host);
            }
        }
        // A brand preset (ADR 0052): the camera answered at the preset's
        // addresses, or the preset says which driver adds it.
        let mut answered = None;
        if req.preset.is_some() {
            match crate::presets::resolve(self, &req).await? {
                crate::presets::Resolved::Request(r) => {
                    req = r;
                    split_links(&mut req);
                }
                crate::presets::Resolved::Connected { factory, driver, info } => answered = Some((factory, driver, info)),
            }
        }
        let host = req.host.trim().to_string();
        let (factory, driver, mut info) = match answered {
            Some(found) => found,
            None => self.connect_new(&req, &host).await?,
        };
        // A login the driver keeps in place of the typed password (Ring's
        // refresh token, never the account's password; ADR 0061).
        let kept_login = info
            .extra
            .as_object_mut()
            .and_then(|o| o.remove(KEEP_AS_PASSWORD))
            .and_then(|v| v.as_str().map(str::to_string));
        let host = driver.host().to_string();
        // The certificate an RTSPS camera showed while it was added (ADR
        // 0055) is the hub's to keep, not the driver's.
        // Never kept in `extra` (a driver doesn't put it there; this makes sure).
        let mut extra = without_cloud_password(info.extra.clone());
        let tls_pin = extra
            .as_object_mut()
            .and_then(|o| o.remove(camstead_rtsp::TLS_PIN))
            .and_then(|v| v.as_str().map(str::to_string));
        let stored = StoredInfo {
            model: info.model.clone(),
            firmware: info.firmware.clone(),
            serial: info.serial.clone(),
            capabilities: info.capabilities.clone(),
            streams: info.streams.clone(),
            channel: info.channel,
            extra,
            mac: None,
            tls_pin,
        };
        let name = req
            .name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(clip_name)
            .unwrap_or_else(|| clip_name(&info.name));
        let adding = Adding {
            brand: factory.brand().to_string(),
            name: name.clone(),
            info: info.clone(),
        };
        if let Err(e) = check(adding).await {
            driver.close().await;
            return Err(e);
        }
        let record = CameraRecord {
            id: camstead_core::ids::new_id(),
            name,
            brand: factory.brand().to_string(),
            host,
            username: req.username,
            password: kept_login.unwrap_or(req.password),
            https_port: info.extra["httpsPort"].as_u64().unwrap_or(0) as u16,
            rtsp_port: info.extra["rtspPort"].as_u64().unwrap_or(0) as u16,
            info_json: serde_json::to_string(&stored).map_err(ApiError::internal)?,
            created_at: self.ctx.clock.now(),
            password_lost: false,
            // Kept only for the drivers that take it (ADR 0059).
            cloud_password: req
                .cloud_password
                .clone()
                .filter(|p| !p.is_empty() && CLOUD_PASSWORD_BRANDS.contains(&factory.brand())),
        };
        self.ctx.store.insert_camera(&record)?;
        info!(camera = %record.name, host = %record.host, "camera added");
        let id = record.id.clone();
        self.start(record, stored, driver);
        let cam = self.get(&id)?;
        let _ = self.ctx.ws.send(WsMessage::Camera {
            camera: Box::new(cam.clone()),
        });
        Ok(cam)
    }

    /// A camera moving from the hub inside the app (ADR 0018): kept from
    /// what that hub stored of it, `info`, and started as [`Self::load_all`]
    /// starts a stored camera, connecting in the background. That hub
    /// connected to it and checked its login when it added it; one that's
    /// turned off shows offline until it answers, a password it no longer
    /// takes shows as refused.
    async fn add_moved<F, Fut>(&self, req: AddCameraRequest, mut info: StoredInfo, check: F) -> ApiResult<Camera>
    where
        F: FnOnce(Adding) -> Fut,
        Fut: std::future::Future<Output = ApiResult<()>>,
    {
        let brand = req.brand.as_deref().unwrap_or_default();
        let factory = self
            .factory(brand)
            .ok_or_else(|| ApiError::bad_request(format!("unknown brand {brand}")))?;
        let rtsp = factory.brand() == "rtsp";
        let host = req.host.trim().to_string();
        if bad_host(&host, rtsp) {
            return Err(ApiError::bad_request("host must be an IP address or hostname"));
        }
        // What the usual add refuses as already here: the device's channel,
        // or an RTSP camera's link.
        let main_url = info.extra["mainUrl"].as_str().map(str::to_string);
        let here = if rtsp {
            main_url.as_deref().is_some_and(|u| self.has_stream_url(u))
        } else {
            self.has(&host, info.channel, factory.brand())
        };
        if here {
            return Err(ApiError::conflict("already_added", "this camera is already added"));
        }
        // Secrets never ride in `extra` (the usual add makes sure too).
        info.extra = without_cloud_password(info.extra);
        if let Some(o) = info.extra.as_object_mut() {
            o.remove(KEEP_AS_PASSWORD);
            o.remove(camstead_rtsp::TLS_PIN);
        }
        let name = req
            .name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(clip_name)
            .or_else(|| info.model.as_deref().map(clip_name))
            .unwrap_or_else(|| clip_name(factory.brand()));
        let adding = Adding {
            brand: factory.brand().to_string(),
            name: name.clone(),
            info: DriverInfo {
                name: name.clone(),
                model: info.model.clone(),
                firmware: info.firmware.clone(),
                serial: info.serial.clone(),
                capabilities: info.capabilities.clone(),
                streams: info.streams.clone(),
                channel: info.channel,
                extra: info.extra.clone(),
                factory_login: false,
            },
        };
        check(adding).await?;
        let cloud_password = req
            .cloud_password
            .clone()
            .filter(|p| !p.is_empty() && CLOUD_PASSWORD_BRANDS.contains(&factory.brand()));
        let driver = factory.restore(
            &host,
            &req.username,
            &req.password,
            &with_cloud_password(&info.extra, cloud_password.as_deref()),
        )?;
        let record = CameraRecord {
            id: camstead_core::ids::new_id(),
            name,
            brand: factory.brand().to_string(),
            host,
            username: req.username,
            password: req.password,
            https_port: info.extra["httpsPort"].as_u64().unwrap_or(0) as u16,
            rtsp_port: info.extra["rtspPort"].as_u64().unwrap_or(0) as u16,
            info_json: serde_json::to_string(&info).map_err(ApiError::internal)?,
            created_at: self.ctx.clock.now(),
            password_lost: false,
            cloud_password,
        };
        self.ctx.store.insert_camera(&record)?;
        info!(camera = %record.name, host = %record.host, "camera moved from the hub inside the app; connecting");
        let id = record.id.clone();
        self.start(record, info, driver);
        let cam = self.get(&id)?;
        let _ = self.ctx.ws.send(WsMessage::Camera {
            camera: Box::new(cam.clone()),
        });
        Ok(cam)
    }

    pub fn rename(&self, id: &str, name: &str) -> ApiResult<Camera> {
        let name = name.trim();
        if name.is_empty() {
            return Err(ApiError::bad_request("name can't be empty"));
        }
        let entry = self.entry(id)?;
        let name = clip_name(name);
        self.ctx.store.rename_camera(id, &name)?;
        let cam = {
            let mut rt = entry.rt.lock().expect("poisoned");
            rt.record.name = name;
            rt.view()
        };
        let _ = self.ctx.ws.send(WsMessage::Camera {
            camera: Box::new(cam.clone()),
        });
        Ok(cam)
    }

    pub async fn remove(&self, id: &str) -> ApiResult<()> {
        let entry = self
            .cams
            .lock()
            .expect("poisoned")
            .remove(id)
            .ok_or_else(|| ApiError::not_found("camera"))?;
        self.ctx.engine.remove_camera(id);
        self.ctx.recorder.unwatch(id);
        // Every event of this camera, page by page, to remove their files too.
        let mut events = Vec::new();
        let mut before: Option<String> = None;
        loop {
            let page = self.ctx.store.events(Some(id), None, before.as_deref(), 200)?;
            let last = page.last().map(|e| e.id.clone());
            let full = page.len() == 200;
            events.extend(page);
            if !full {
                break;
            }
            before = last;
        }
        self.ctx.store.delete_camera(id)?;
        for ev in &events {
            let _ = tokio::fs::remove_file(self.ctx.snapshots_dir.join(format!("{}.jpg", ev.id))).await;
        }
        // Removing a camera removes its history, kept clips included (the app warns first).
        self.ctx.recorder.delete_camera_clips(id);
        // What adding it did on the camera is undone (a Matter camera's hub
        // fabric, ADR 0063).
        entry.driver.forget().await;
        entry.driver.close().await;
        info!(camera = id, "camera removed");
        Ok(())
    }

    /// Refuse anything that would show or move the camera while it is in privacy mode.
    /// Live video of an RTSPS camera whose certificate changed waits for the
    /// owner (ADR 0055): `409 certificate_changed`.
    pub fn ensure_certificate(&self, id: &str) -> ApiResult<()> {
        if self.entry(id)?.rt.lock().expect("poisoned").certificate_change().is_some() {
            return Err(certificate_changed());
        }
        Ok(())
    }

    /// The owner accepts the certificate an RTSPS camera offers now (ADR
    /// 0055): pinned and stored from here on, and its streams try again at
    /// once. Every other camera at the same TLS address refusing the same
    /// certificate (cameras behind one UniFi console) takes it too. The
    /// fingerprint must be the one offered: otherwise `409
    /// certificate_changed` (it changed again; read the camera again), or
    /// `409 certificate_unchanged` when nothing waits.
    pub fn accept_certificate(&self, id: &str, fingerprint: &str) -> ApiResult<Camera> {
        let fingerprint = fingerprint.trim().to_ascii_lowercase();
        if !camstead_rtsps::is_fingerprint(&fingerprint) {
            return Err(ApiError::bad_request("fingerprint: the certificate's SHA-256, in hex"));
        }
        let entry = self.entry(id)?;
        let (offered, authorities) = {
            let rt = entry.rt.lock().expect("poisoned");
            let Some(change) = rt.certificate_change() else {
                return Err(ApiError::conflict(
                    "certificate_unchanged",
                    "the camera shows the certificate the hub trusts",
                ));
            };
            (change.offered, tls_authorities(&rt))
        };
        if offered != fingerprint {
            return Err(certificate_changed());
        }
        let others: Vec<Arc<Entry>> = self
            .cams
            .lock()
            .expect("poisoned")
            .values()
            .filter(|e| {
                let rt = e.rt.lock().expect("poisoned");
                rt.certificate_change().is_some_and(|c| c.offered == fingerprint)
                    && tls_authorities(&rt).iter().any(|a| authorities.contains(a))
            })
            .cloned()
            .collect();
        let mut accepted = Vec::new();
        for e in others {
            let (camera_id, camera) = {
                let mut rt = e.rt.lock().expect("poisoned");
                let Some(pin) = rt.tls.clone() else { continue };
                if !pin.accept(&fingerprint) {
                    continue;
                }
                rt.info.tls_pin = Some(fingerprint.clone());
                e.driver.tls_pinned(Some(&fingerprint));
                if let Ok(json) = serde_json::to_string(&rt.info) {
                    self.ctx.store.update_camera_info(&rt.record.id, &json)?;
                }
                info!(camera = %rt.record.name, "the camera's new certificate was accepted");
                (rt.record.id.clone(), rt.view())
            };
            for stream in [StreamId::Sub, StreamId::Main] {
                if let Some(source) = self.ctx.engine.source(&SourceKey::new(&camera_id, stream)) {
                    source.retry_now();
                }
            }
            let _ = self.ctx.ws.send(WsMessage::Camera {
                camera: Box::new(camera.clone()),
            });
            accepted.push((camera_id, camera));
        }
        accepted
            .into_iter()
            .find(|(c, _)| c == id)
            .map(|(_, camera)| camera)
            .ok_or_else(certificate_changed)
    }

    pub fn ensure_not_private(&self, id: &str) -> ApiResult<()> {
        if self.entry(id)?.rt.lock().expect("poisoned").health.privacy {
            return Err(ApiError::conflict("privacy", "camera is in privacy mode"));
        }
        Ok(())
    }

    /// Switch privacy mode and apply what the camera reports afterwards.
    pub async fn set_privacy(&self, id: &str, on: bool) -> ApiResult<Camera> {
        let entry = self.entry(id)?;
        if !entry.rt.lock().expect("poisoned").info.capabilities.privacy {
            return Err(ApiError::conflict("unsupported", "this camera has no privacy mode"));
        }
        let reported = tokio::time::timeout(Duration::from_secs(8), entry.driver.set_privacy(on))
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "privacy mode timed out; reload to check"))?
            .map_err(ApiError::from)?;
        apply_privacy(&self.ctx, &Arc::downgrade(&entry), reported).await;
        if reported != on {
            return Err(ApiError::conflict("privacy_unchanged", "the camera didn't change privacy mode"));
        }
        self.get(id)
    }

    /// The camera's picture now: its own (the driver's), or, when it has
    /// none, one the hub makes from a keyframe of its video (ADR 0106).
    pub async fn snapshot(&self, id: &str, stream: StreamId) -> ApiResult<Bytes> {
        self.ensure_not_private(id)?;
        let entry = self.entry(id)?;
        let (cached, from_video) = {
            let rt = entry.rt.lock().expect("poisoned");
            let ttl = if rt.info.capabilities.battery {
                BATTERY_SNAPSHOT_TTL
            } else if rt.info.capabilities.cloud_video.is_some() {
                CLOUD_SNAPSHOT_TTL
            } else {
                SNAPSHOT_TTL
            };
            let cached = rt
                .snapshots
                .get(&stream)
                .filter(|(at, _)| at.elapsed() < ttl)
                .map(|(_, jpeg)| jpeg.clone());
            (cached, rt.keyframe_streams(stream))
        };
        if let Some(jpeg) = cached {
            return Ok(jpeg);
        }
        let started = Instant::now();
        let jpeg = if from_video.is_empty() {
            entry.driver.snapshot(stream).await?
        } else {
            crate::pictures::picture(&self.ctx.engine, id, &from_video, None).await?
        };
        debug!(
            stream = stream.as_str(),
            bytes = jpeg.len(),
            ms = started.elapsed().as_millis() as u64,
            from_video = !from_video.is_empty(),
            "camera snapshot"
        );
        // The hub's privacy zones (ADR 0112): painted black before it's kept
        // or served; one that can't be masked isn't served. Masked again if
        // the zones changed meanwhile.
        let raw = jpeg;
        let mut areas = entry.rt.lock().expect("poisoned").zones.privacy().to_vec();
        let jpeg = loop {
            let masked = crate::hub_zones::mask_picture(raw.clone(), areas.clone()).await?;
            let mut rt = entry.rt.lock().expect("poisoned");
            if rt.zones.privacy() == areas.as_slice() {
                rt.snapshots.insert(stream, (Instant::now(), masked.clone()));
                break masked;
            }
            areas = rt.zones.privacy().to_vec();
        };
        Ok(jpeg)
    }

    pub async fn ptz(&self, id: &str, req: PtzRequest) -> ApiResult<()> {
        let entry = self.entry(id)?;
        let caps = entry.rt.lock().expect("poisoned").info.capabilities.ptz.clone();
        let Some(caps) = caps else {
            return Err(ApiError::conflict("unsupported", "this camera can't pan or tilt"));
        };
        if req == PtzRequest::Guard && !caps.guard {
            return Err(ApiError::conflict("unsupported", "this camera has no guard position"));
        }
        // Moving a sleeping camera could turn its lens back out; stopping
        // is always allowed.
        if req != PtzRequest::Stop {
            self.ensure_not_private(id)?;
        }
        entry.ptz.send(req).await?;
        Ok(())
    }

    /// The camera's Wi-Fi signal, when it reports one.
    pub async fn wifi_signal(&self, id: &str) -> ApiResult<Option<i64>> {
        Ok(self.entry(id)?.driver.wifi_signal().await?)
    }

    /// The pan and tilt motor positions, when the camera reports them.
    pub async fn ptz_position(&self, id: &str) -> ApiResult<Option<(i64, i64)>> {
        Ok(self.entry(id)?.driver.ptz_position().await?)
    }

    pub async fn siren(&self, id: &str, req: SirenRequest) -> ApiResult<()> {
        let entry = self.entry(id)?;
        if !entry.rt.lock().expect("poisoned").info.capabilities.siren {
            return Err(ApiError::conflict("unsupported", "this camera has no siren"));
        }
        // Without a duration, the siren settings' plays (about 5 s each).
        let seconds = match req.duration_seconds {
            Some(s) => Some(s),
            None if req.on => u32::try_from(self.siren_plays(id) * 5).ok(),
            None => None,
        };
        entry.driver.siren(req.on, seconds.map(|s| s.clamp(1, 60))).await?;
        Ok(())
    }

    fn light_driver(&self, id: &str) -> ApiResult<Arc<dyn CameraDriver>> {
        let entry = self.entry(id)?;
        if !entry.rt.lock().expect("poisoned").info.capabilities.light {
            return Err(ApiError::conflict("unsupported", "this camera has no floodlight"));
        }
        Ok(Arc::clone(&entry.driver))
    }

    fn webhook_driver(&self, id: &str) -> ApiResult<Arc<dyn CameraDriver>> {
        let entry = self.entry(id)?;
        if !entry.rt.lock().expect("poisoned").info.capabilities.alert_webhook {
            return Err(ApiError::conflict("unsupported", "this camera can't post its own alerts"));
        }
        Ok(Arc::clone(&entry.driver))
    }

    /// The camera posts its own alerts to `url` (`crate::cloud_alerts`):
    /// true when a camera setting had to be turned on for it.
    pub async fn set_alert_webhook(&self, id: &str, url: &str) -> ApiResult<bool> {
        let driver = self.webhook_driver(id)?;
        tokio::time::timeout(CAMERA_HTTPS_WAIT, driver.set_alert_webhook(url))
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "the camera didn't answer"))?
            .map_err(ApiError::from)
    }

    /// The camera stops posting; `restore` turns back off what
    /// [`Self::set_alert_webhook`] turned on.
    pub async fn clear_alert_webhook(&self, id: &str, restore: bool) -> ApiResult<()> {
        let driver = self.webhook_driver(id)?;
        tokio::time::timeout(CAMERA_HTTPS_WAIT, driver.clear_alert_webhook(restore))
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "the camera didn't answer"))?
            .map_err(ApiError::from)
    }

    /// The camera posts its test to `url`: true when the address took it.
    pub async fn test_alert_webhook(&self, id: &str, url: &str) -> ApiResult<bool> {
        let driver = self.webhook_driver(id)?;
        tokio::time::timeout(CAMERA_HTTPS_WAIT * 2, driver.test_alert_webhook(url))
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "the camera didn't answer"))?
            .map_err(ApiError::from)
    }

    fn self_upload_driver(&self, id: &str) -> ApiResult<Arc<dyn CameraDriver>> {
        let entry = self.entry(id)?;
        if !entry.rt.lock().expect("poisoned").info.capabilities.self_upload {
            return Err(ApiError::conflict("unsupported", "this camera can't upload its own video"));
        }
        Ok(Arc::clone(&entry.driver))
    }

    /// The camera uploads its own video (`crate::cloud_recording`, ADR 0034).
    pub async fn set_self_upload(&self, id: &str, upload: &camstead_core::driver::SelfUpload) -> ApiResult<()> {
        let driver = self.self_upload_driver(id)?;
        tokio::time::timeout(CAMERA_HTTPS_WAIT, driver.set_self_upload(upload))
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "the camera didn't answer"))?
            .map_err(ApiError::from)
    }

    /// The camera stops uploading.
    pub async fn clear_self_upload(&self, id: &str) -> ApiResult<()> {
        let driver = self.self_upload_driver(id)?;
        tokio::time::timeout(CAMERA_HTTPS_WAIT, driver.clear_self_upload())
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "the camera didn't answer"))?
            .map_err(ApiError::from)
    }

    /// The camera sends its test file: true when the server took it.
    pub async fn test_self_upload(&self, id: &str, upload: &camstead_core::driver::SelfUpload) -> ApiResult<bool> {
        let driver = self.self_upload_driver(id)?;
        tokio::time::timeout(CAMERA_HTTPS_WAIT * 3, driver.test_self_upload(upload))
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "the camera didn't answer"))?
            .map_err(ApiError::from)
    }

    fn sd_driver(&self, id: &str) -> ApiResult<Arc<dyn CameraDriver>> {
        self.ensure_not_private(id)?;
        let entry = self.entry(id)?;
        if !entry.rt.lock().expect("poisoned").info.capabilities.sd_card {
            return Err(ApiError::conflict("unsupported", "this camera has no SD card"));
        }
        Ok(Arc::clone(&entry.driver))
    }

    /// Days of a month (camera-local) with recordings of `stream` on the SD card.
    pub async fn recording_days(&self, id: &str, year: i32, month: u32, stream: StreamId) -> ApiResult<Vec<u32>> {
        let driver = self.sd_driver(id)?;
        tokio::time::timeout(Duration::from_secs(15), driver.sd_days(year, month, stream))
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "the SD card didn't answer"))?
            .map_err(ApiError::from)
    }

    /// When the camera records to its card (2026-10-17).
    pub async fn sd_schedule(&self, id: &str) -> ApiResult<camstead_core::recordings::SdSchedule> {
        let driver = self.sd_driver(id)?;
        tokio::time::timeout(CAMERA_HTTPS_WAIT, driver.sd_schedule())
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "the card's schedule timed out"))?
            .map_err(ApiError::from)
    }

    /// A timeout may follow a completed write: the app reloads, never
    /// replays it.
    pub async fn set_sd_schedule(
        &self,
        id: &str,
        patch: &camstead_core::recordings::SdSchedulePatch,
    ) -> ApiResult<camstead_core::recordings::SdSchedule> {
        let driver = self.sd_driver(id)?;
        tokio::time::timeout(CAMERA_HTTPS_WAIT * 2, driver.set_sd_schedule(patch))
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "the card's schedule timed out; reload to check"))?
            .map_err(ApiError::from)
    }

    // ---- the camera's own rules (2026-10-17, ADR 0042)

    fn rules_driver(&self, id: &str) -> ApiResult<Arc<dyn CameraDriver>> {
        let entry = self.entry(id)?;
        if !entry.rt.lock().expect("poisoned").info.capabilities.camera_rules {
            return Err(ApiError::conflict("unsupported", "this camera keeps no rules of its own"));
        }
        Ok(Arc::clone(&entry.driver))
    }

    /// The camera's own rules, read fresh.
    pub async fn camera_rules(&self, id: &str) -> ApiResult<camstead_core::camera_rules::CameraRules> {
        let driver = self.rules_driver(id)?;
        tokio::time::timeout(CAMERA_HTTPS_WAIT, driver.camera_rules())
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "the camera's rules timed out"))?
            .map_err(ApiError::from)
    }

    /// Switch one of them (`404` for one it doesn't have); the rules read
    /// back. A timeout may follow a completed write: reload, never replay.
    pub async fn set_camera_rule(&self, id: &str, rule: u32, enabled: bool) -> ApiResult<camstead_core::camera_rules::CameraRules> {
        let driver = self.rules_driver(id)?;
        let current = tokio::time::timeout(CAMERA_HTTPS_WAIT, driver.camera_rules())
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "the camera's rules timed out"))?
            .map_err(ApiError::from)?;
        if !current.rules.iter().any(|r| r.id == rule) {
            return Err(ApiError::not_found("camera rule"));
        }
        tokio::time::timeout(CAMERA_HTTPS_WAIT * 2, driver.set_camera_rule(rule, enabled))
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "the camera's rule timed out; reload to check"))?
            .map_err(ApiError::from)
    }

    /// The camera has its own Record audio setting, which the hub's clips
    /// follow ([`Self::record_audio`]).
    pub fn records_audio_setting(&self, id: &str) -> ApiResult<bool> {
        Ok(self.entry(id)?.driver.records_audio_setting())
    }

    /// The camera's own Record audio as last read: `Some(false)` when it's
    /// off (the hub's clips then leave the sound out), None when the camera
    /// has no such setting or it wasn't read yet.
    pub fn record_audio(&self, id: &str) -> Option<bool> {
        self.entry(id).ok()?.rt.lock().expect("poisoned").record_audio
    }

    /// A day's SD recordings of `stream`, placed on the UTC timeline.
    pub async fn recordings(&self, id: &str, date: chrono::NaiveDate, stream: StreamId) -> ApiResult<Vec<camstead_core::api::Recording>> {
        use base64::Engine;
        let driver = self.sd_driver(id)?;
        let (files, clock) = tokio::time::timeout(SD_LISTING_WAIT, driver.sd_files(date, stream))
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "the SD card didn't answer"))?
            .map_err(ApiError::from)?;
        let now = self.ctx.clock.now();
        Ok(files
            .into_iter()
            .map(|f| camstead_core::api::Recording {
                id: base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&f.name),
                start: camstead_core::recordings::to_utc(f.start, f.dst, &clock, now),
                end: camstead_core::recordings::to_utc(f.end, f.dst, &clock, now),
                size_bytes: f.size_bytes,
                stream: f.stream,
            })
            .collect())
    }

    /// A recording's bytes. `range`: inclusive, `u64::MAX` for an open end.
    pub async fn recording(&self, id: &str, recording: &str, range: Option<(u64, u64)>) -> ApiResult<camstead_core::driver::SdBody> {
        use base64::Engine;
        let driver = self.sd_driver(id)?;
        let name = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(recording)
            .ok()
            .filter(|b| b.len() <= 256)
            .and_then(|b| String::from_utf8(b).ok())
            .ok_or_else(|| ApiError::not_found("recording"))?;
        tokio::time::timeout(Duration::from_secs(20), driver.sd_download(&name, range))
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "the SD card didn't answer"))?
            .map_err(|e| match e {
                DriverError::Other(_) => ApiError::not_found("recording"),
                e => ApiError::from(e),
            })
    }

    pub async fn light(&self, id: &str) -> ApiResult<camstead_core::api::LightState> {
        let driver = self.light_driver(id)?;
        tokio::time::timeout(CAMERA_HTTPS_WAIT, driver.light())
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "the floodlight didn't answer"))?
            .map_err(ApiError::from)
    }

    /// Switch or dim the floodlight; answers with the state the camera reads back.
    pub async fn set_light(&self, id: &str, req: camstead_core::api::LightRequest) -> ApiResult<camstead_core::api::LightState> {
        if req.brightness.is_some_and(|b| b > 100) {
            return Err(ApiError::bad_request("brightness must be 0-100"));
        }
        let driver = self.light_driver(id)?;
        tokio::time::timeout(CAMERA_HTTPS_WAIT, driver.set_light(&req))
            .await
            .map_err(|_| ApiError::conflict("camera_offline", "the floodlight didn't answer; reload to check"))?
            .map_err(ApiError::from)
    }

    /// The camera's streams as the hub knows them (each with the codec its
    /// stream last sent, ADR 0049).
    pub fn streams(&self, id: &str) -> ApiResult<Vec<StreamInfo>> {
        Ok(self.entry(id)?.rt.lock().expect("poisoned").info.streams.clone())
    }

    pub fn has_stream(&self, id: &str, stream: StreamId) -> ApiResult<bool> {
        Ok(self
            .entry(id)?
            .rt
            .lock()
            .expect("poisoned")
            .info
            .streams
            .iter()
            .any(|s| s.id == stream))
    }
}

/// Not an address the hub connects to (`rtsp`: a link may stand for it).
/// Control characters (a CR or LF would reach a raw RTSP request) and
/// whitespace are refused too.
fn bad_host(host: &str, rtsp: bool) -> bool {
    (host.is_empty() && !rtsp)
        || host.len() > 253
        || host.contains(['/', '@', '?', '#', '\\'])
        || host.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// `host` without a typed port (a brand's own port, which its preset
/// doesn't take as the stream's).
fn bare_host(host: &str) -> String {
    match host.rsplit_once(':') {
        Some((h, _)) if has_port(host) && !h.starts_with('[') => h.to_string(),
        _ => host.to_string(),
    }
}

/// The owner typed a port (`host:port`, `[v6]:port`; a bare IPv6 address
/// has none).
fn has_port(host: &str) -> bool {
    host.trim().rsplit_once(':').is_some_and(|(h, port)| {
        port.parse::<u16>().is_ok() && !h.is_empty() && (!h.contains(':') || (h.starts_with('[') && h.ends_with(']')))
    })
}

fn clip_name(name: &str) -> String {
    name.chars().take(48).collect()
}

/// Registers a stream with the media engine. The sub stream stays connected
/// for instant live view; main connects on demand. A battery camera's
/// streams open only while watched: kept open, it would never sleep (and a
/// Home Hub ends its preview after ~5 min anyway).
/// An RTSP camera's links without the login a pasted link may carry
/// (`rtsp://user:pass@…`, or Xiongmai's `user=…&password=…` in the path,
/// which stays `{user}`/`{pass}`): the login moves to the request's fields
/// when they have no password (ADR 0052). Other brands' requests have no links.
fn split_links(req: &mut AddCameraRequest) {
    if req.brand.as_deref() != Some("rtsp") && req.preset.is_none() {
        return;
    }
    let mut found: Option<(Option<String>, Option<String>)> = None;
    for url in [&mut req.main_url, &mut req.sub_url].into_iter().flatten() {
        let split = camstead_rtsp::link::split_login(url);
        if split.username.is_some() || split.password.is_some() {
            found.get_or_insert((split.username.clone(), split.password.clone()));
        }
        *url = split.url;
    }
    if let Some((user, pass)) = found
        && req.password.is_empty()
    {
        if let Some(u) = user {
            req.username = u;
        }
        req.password = pass.unwrap_or_default();
    }
}

#[allow(clippy::too_many_arguments)]
fn set_source(
    ctx: &Ctx,
    id: &str,
    name: &str,
    stream: StreamId,
    src: &StreamSource,
    battery: bool,
    tls: Option<&Arc<camstead_rtsps::Pin>>,
    frames: Option<Arc<dyn camstead_core::frames::FrameSource>>,
) {
    let cfg = SourceConfig {
        label: format!("{name}/{}", stream.as_str()),
        url: src.url.clone(),
        username: src.username.clone(),
        password: src.password.clone(),
    };
    let keep_warm = stream == StreamId::Sub && !battery;
    ctx.engine
        .set_source_with(SourceKey::new(id, stream), cfg, keep_warm, tls.cloned(), frames);
}

/// A driver can learn a stream's address after the camera started (an
/// external driver asks its process, and again after it restarts): apply
/// an address that changed.
fn refresh_sources(ctx: &Ctx, entry: &Weak<Entry>) {
    let Some(e) = entry.upgrade() else { return };
    let (changed, battery, tls): (Vec<(String, String, StreamId, StreamSource)>, bool, _) = {
        let mut rt = e.rt.lock().expect("poisoned");
        let streams: Vec<StreamId> = rt.sources.keys().copied().collect();
        let mut changed = Vec::new();
        for stream in streams {
            let src = e.driver.stream_source(stream);
            if rt.sources.get(&stream) != Some(&src) {
                rt.sources.insert(stream, src.clone());
                changed.push((rt.record.id.clone(), rt.record.name.clone(), stream, src));
            }
        }
        // A driver's address may turn RTSPS now (ADR 0055).
        if !changed.is_empty() && rt.tls.is_none() {
            rt.tls = tls_pin_for(rt.sources.values().map(|s| s.url.as_str()), rt.info.tls_pin.as_deref());
        }
        (changed, on_demand(&rt.info.capabilities) || e.driver.on_demand(), rt.tls.clone())
    };
    for (id, name, stream, src) in changed {
        info!(camera = %name, stream = stream.as_str(), at = %camstead_rtsp::link::origin(&src.url), "stream address changed");
        set_source(ctx, &id, &name, stream, &src, battery, tls.as_ref(), e.driver.frame_source());
    }
}

/// Stores each new login the driver hands over (Ring's refresh token as it
/// turns over, ADR 0061) in place of the camera's password: sealed in
/// Phone only, never logged. A camera whose login was refused takes it at
/// once (the owner signed in again for another camera of the account).
async fn keep_logins(ctx: Ctx, entry: Weak<Entry>, mut updates: futures::stream::BoxStream<'static, String>) {
    while let Some(login) = updates.next().await {
        let Some(e) = entry.upgrade() else { return };
        let (id, refused) = {
            let mut rt = e.rt.lock().expect("poisoned");
            if rt.record.password == login {
                continue;
            }
            rt.record.password = login.clone();
            rt.record.password_lost = false;
            (rt.record.id.clone(), rt.health.auth_failed)
        };
        match ctx.store.set_camera_password(&id, &login) {
            Ok(_) => debug!(camera = %id, "the camera's login turned over; the newest is kept"),
            Err(err) => warn!(camera = %id, "the camera's new login couldn't be stored: {err}"),
        }
        if refused {
            e.retry.send_modify(|n| *n = n.wrapping_add(1));
        }
    }
}

/// Update health and broadcast the camera if its status changed.
fn update_health(ctx: &Ctx, entry: &Weak<Entry>, f: impl FnOnce(&mut Health)) {
    let Some(e) = entry.upgrade() else { return };
    let cam = {
        let mut rt = e.rt.lock().expect("poisoned");
        let was_up = rt.health.events_ok || rt.health.video_ok;
        f(&mut rt.health);
        let is_up = rt.health.events_ok || rt.health.video_ok;
        if was_up && !is_up {
            rt.health.down_since = Some(Instant::now());
        } else if is_up {
            rt.health.down_since = None;
        }
        let status = rt.health.status(Instant::now());
        if status == rt.status {
            return;
        }
        rt.status = status;
        rt.view()
    };
    info!(camera = %cam.name, status = ?cam.status, "camera status");
    let _ = ctx.ws.send(WsMessage::Camera { camera: Box::new(cam) });
}

/// The camera's own Record audio, read a little after it's added and then
/// every 10 minutes (an HTTPS call: the E1 Pro's are slow, so seldom); a
/// change made through the hub is taken from its answer at once
/// (`set_setting`). A failed read keeps the last answer and tries again
/// in a minute.
async fn record_audio_watch(entry: Weak<Entry>) {
    tokio::time::sleep(Duration::from_secs(15)).await;
    loop {
        let Some(e) = entry.upgrade() else { return };
        let driver = Arc::clone(&e.driver);
        drop(e);
        let next = match tokio::time::timeout(CAMERA_HTTPS_WAIT, driver.record_audio()).await {
            Ok(Ok(on)) => {
                if let Some(e) = entry.upgrade() {
                    let mut rt = e.rt.lock().expect("poisoned");
                    if rt.record_audio != Some(on) {
                        info!(camera = %rt.record.name, on, "the camera's Record audio");
                    }
                    rt.record_audio = Some(on);
                }
                Duration::from_secs(600)
            }
            Ok(Err(DriverError::Unsupported(_))) => return,
            _ => Duration::from_secs(60),
        };
        tokio::time::sleep(next).await;
    }
}

/// Re-evaluate status every few seconds (Connecting → Offline needs time to pass).
async fn health_tick(ctx: Ctx, entry: Weak<Entry>) {
    let mut tick = tokio::time::interval(Duration::from_secs(5));
    loop {
        tick.tick().await;
        if entry.upgrade().is_none() {
            return;
        }
        update_health(&ctx, &entry, |_| {});
    }
}

/// Video works while the sub stream delivers, or main while sub is paused
/// for HD (single-stream cameras).
async fn video_health(ctx: Ctx, entry: Weak<Entry>, source: camstead_media::Source, main: Option<camstead_media::Source>) {
    let mut state = source.state();
    let mut main_state = main.as_ref().map(|m| m.state());
    let mut certificate = None;
    loop {
        follow_tls(&ctx, &entry, &mut certificate);
        let sub_ok = matches!(*state.borrow_and_update(), SourceState::Streaming);
        let main_ok = main_state
            .as_mut()
            .is_some_and(|s| matches!(*s.borrow_and_update(), SourceState::Streaming));
        let streaming = sub_ok || main_ok;
        let delivering = match (&main, sub_ok) {
            (Some(m), false) => m,
            _ => &source,
        };
        if streaming && let Some(e) = entry.upgrade() {
            let changed = {
                let mut rt = e.rt.lock().expect("poisoned");
                let audio = delivering.audio_config().is_some();
                let mut changed = false;
                if rt.info.capabilities.audio != audio {
                    rt.info.capabilities.audio = audio;
                    changed = true;
                }
                // Each stream's codec is what it sends (ADR 0049): an ONVIF
                // camera on Media 1.0 can't say H.265, and a camera's own
                // settings can switch it.
                let up = [(StreamId::Sub, Some(&source), sub_ok), (StreamId::Main, main.as_ref(), main_ok)];
                let name = rt.record.name.clone();
                let mut codecs = false;
                for (id, src, ok) in up {
                    if let (true, Some(codec)) = (ok, src.and_then(camstead_media::Source::codec))
                        && let Some(info) = rt.info.streams.iter_mut().find(|s| s.id == id)
                        && camstead_media::VideoCodec::from_name(&info.codec) != Some(codec)
                    {
                        info!(camera = %name, stream = id.as_str(), was = %info.codec, sends = codec.as_str(), "stream codec");
                        info.codec = codec.as_str().to_string();
                        codecs = true;
                    }
                }
                if codecs && let Ok(json) = serde_json::to_string(&rt.info) {
                    let _ = ctx.store.update_camera_info(&rt.record.id, &json);
                }
                (changed || codecs).then(|| rt.view())
            };
            if let Some(camera) = changed {
                let _ = ctx.ws.send(WsMessage::Camera { camera: Box::new(camera) });
            }
        }
        update_health(&ctx, &entry, |h| h.video_ok = streaming);
        let main_gone = tokio::select! {
            r = state.changed() => {
                if r.is_err() {
                    return;
                }
                false
            }
            r = async {
                match main_state.as_mut() {
                    Some(s) => s.changed().await,
                    None => std::future::pending().await,
                }
            } => r.is_err(),
        };
        if main_gone {
            main_state = None;
        }
    }
}

/// An RTSPS camera's certificate after each change of its streams (ADR
/// 0055): one trusted on first use is stored, and a refused one shows on
/// the camera (`certificateChanged`) as soon as it's seen, and goes once
/// the pinned one is back or the owner accepted it. `shown` is what was
/// last sent.
fn follow_tls(ctx: &Ctx, entry: &Weak<Entry>, shown: &mut Option<CertificateChange>) {
    let Some(e) = entry.upgrade() else { return };
    let camera = {
        let mut rt = e.rt.lock().expect("poisoned");
        let Some(pin) = rt.tls.clone() else { return };
        let learnt = pin.pinned();
        if learnt.is_some() && learnt != rt.info.tls_pin {
            e.driver.tls_pinned(learnt.as_deref());
            rt.info.tls_pin = learnt;
            info!(camera = %rt.record.name, "the camera's certificate, trusted on first use");
            if let Ok(json) = serde_json::to_string(&rt.info) {
                let _ = ctx.store.update_camera_info(&rt.record.id, &json);
            }
        }
        let change = rt.certificate_change();
        if change == *shown {
            return;
        }
        if let Some(c) = &change {
            warn!(camera = %rt.record.name, offered = %c.offered, "the camera's certificate changed; its video waits for the owner");
        }
        shown.clone_from(&change);
        rt.view()
    };
    let _ = ctx.ws.send(WsMessage::Camera { camera: Box::new(camera) });
}

/// What the driver read of the camera again (capabilities, streams):
/// stored and sent to the apps.
fn apply_info(ctx: &Ctx, entry: &Weak<Entry>, info: DriverInfo) {
    let Some(e) = entry.upgrade() else { return };
    let id = e.rt.lock().expect("poisoned").record.id.clone();
    let streams = with_seen_codecs(ctx, &id, info.streams);
    let camera = {
        let mut rt = e.rt.lock().expect("poisoned");
        rt.info = StoredInfo {
            model: info.model,
            firmware: info.firmware,
            serial: info.serial,
            capabilities: info.capabilities,
            streams,
            channel: info.channel.or(rt.info.channel),
            extra: info.extra,
            mac: rt.info.mac.clone(),
            tls_pin: rt.info.tls_pin.clone(),
        };
        if let Ok(json) = serde_json::to_string(&rt.info) {
            let _ = ctx.store.update_camera_info(&rt.record.id, &json);
        }
        rt.view()
    };
    let _ = ctx.ws.send(WsMessage::Camera { camera: Box::new(camera) });
    // A codec or stream change may start or stop its motion detector.
    sync_detector(ctx, entry);
}

/// What each stream sends, where the hub has seen it (ADR 0049): a driver
/// reading the camera again doesn't undo the codec its stream showed.
fn with_seen_codecs(ctx: &Ctx, id: &str, mut streams: Vec<StreamInfo>) -> Vec<StreamInfo> {
    for s in &mut streams {
        if let Some(c) = ctx.engine.source(&SourceKey::new(id, s.id)).and_then(|src| src.codec()) {
            s.codec = c.as_str().to_string();
        }
    }
    streams
}

/// The camera's streams as its encoder says now: sizes, frame and bit
/// rates (each keeps the codec it had), stored and sent to the apps.
fn apply_streams(ctx: &Ctx, entry: &Weak<Entry>, streams: Vec<StreamInfo>) {
    let Some(e) = entry.upgrade() else { return };
    let camera = {
        let mut rt = e.rt.lock().expect("poisoned");
        let next: Vec<StreamInfo> = streams
            .into_iter()
            .map(|mut s| {
                if let Some(old) = rt.info.streams.iter().find(|o| o.id == s.id) {
                    s.codec = old.codec.clone();
                }
                s
            })
            .collect();
        if next.is_empty() || next == rt.info.streams {
            return;
        }
        rt.info.streams = next;
        if let Ok(json) = serde_json::to_string(&rt.info) {
            let _ = ctx.store.update_camera_info(&rt.record.id, &json);
        }
        rt.view()
    };
    let _ = ctx.ws.send(WsMessage::Camera { camera: Box::new(camera) });
    // A codec or stream change may start or stop its motion detector.
    sync_detector(ctx, entry);
}

/// Keep an event subscription open; turn detections into events.
async fn event_loop(ctx: Ctx, entry: Weak<Entry>) {
    let mut attempt = 0u32;
    let Some(mut retry) = entry.upgrade().map(|e| e.retry.subscribe()) else {
        return;
    };
    loop {
        let Some(e) = entry.upgrade() else { return };
        let driver = Arc::clone(&e.driver);
        drop(e);
        retry.borrow_and_update();

        let events = driver.events().await;
        refresh_sources(&ctx, &entry);
        match events {
            Ok(mut events) => {
                if let Ok(Some(info)) = driver.refresh_info().await {
                    apply_info(&ctx, &entry, info);
                }
                attempt = 0;
                // Privacy may have changed while disconnected; read it before
                // the camera shows as online. Unknown keeps the last state.
                if let Ok(on) = driver.privacy().await {
                    apply_privacy(&ctx, &entry, on).await;
                }
                update_health(&ctx, &entry, |h| {
                    h.events_ok = true;
                    h.auth_failed = false;
                });
                while let Some(event) = events.next().await {
                    match event {
                        // What the camera says goes through its zones (ADR
                        // 0112): as it is with motion zones off.
                        DriverEvent::Detections(active) => {
                            with_zones(&entry, |z| z.set_raw(active));
                            refilter(&ctx, &entry);
                        }
                        DriverEvent::Privacy(on) => apply_privacy(&ctx, &entry, on).await,
                        DriverEvent::Positions(boxes) => {
                            let now = crate::hub_zones::mono_ms(Instant::now());
                            with_zones(&entry, |z| z.set_positions(PositionSource::Camera, boxes, now));
                            refilter(&ctx, &entry);
                        }
                    }
                }
                // Activity is unknown while disconnected: end open events
                // (the hub's own motion goes on).
                with_zones(&entry, |z| {
                    z.set_raw(BTreeSet::new());
                    z.set_positions(PositionSource::Camera, Vec::new(), 0);
                });
                refilter(&ctx, &entry);
                update_health(&ctx, &entry, |h| h.events_ok = false);
            }
            Err(DriverError::Unsupported(_)) => {
                // This driver has no events (e.g. plain RTSP): health comes from video alone.
                tokio::time::sleep(Duration::from_secs(3600)).await;
                continue;
            }
            // A camera that locked the hub out (ADR 0053) wants its password
            // checked too: the lock comes from wrong ones.
            Err(DriverError::AuthFailed | DriverError::LockedOut(_)) => {
                update_health(&ctx, &entry, |h| {
                    h.events_ok = false;
                    h.auth_failed = true;
                });
                // A new login (another camera of the account was given it,
                // `keep_logins`) or a network change tries again at once.
                tokio::select! {
                    () = tokio::time::sleep(Duration::from_secs(60)) => {}
                    changed = retry.changed() => {
                        if changed.is_err() {
                            tokio::time::sleep(Duration::from_secs(60)).await;
                        }
                    }
                }
                continue;
            }
            Err(err) => {
                attempt += 1;
                if attempt == 3 {
                    warn!("camera events unavailable: {err}");
                }
                update_health(&ctx, &entry, |h| h.events_ok = false);
            }
        }
        let wait = match attempt {
            0 | 1 => 1,
            2 => 2,
            3 => 5,
            _ => 10,
        };
        // The network changed during that try, or does during the wait
        // (ADR 0048): connect now, from the first step again.
        let now = retry.has_changed().unwrap_or(false) || {
            tokio::select! {
                () = tokio::time::sleep(Duration::from_secs(wait)) => false,
                changed = retry.changed() => changed.is_ok(),
            }
        };
        if now {
            attempt = 0;
        }
    }
}

// ------------------------------------------------ hub zones (ADR 0112)

fn with_zones<T>(entry: &Weak<Entry>, f: impl FnOnce(&mut crate::hub_zones::ZoneState) -> T) -> Option<T> {
    let e = entry.upgrade()?;
    let mut rt = e.rt.lock().expect("poisoned");
    Some(f(&mut rt.zones))
}

/// The detections that count now (the camera's through its zones, and the
/// hub's own motion) become events. Nothing while the camera is private:
/// a sleeping camera sees nothing; never record from one.
fn refilter(ctx: &Ctx, entry: &Weak<Entry>) {
    if is_private(entry) {
        return;
    }
    let now = crate::hub_zones::mono_ms(Instant::now());
    if let Some(active) = with_zones(entry, |z| z.decide(now)) {
        apply_detections(ctx, entry, active);
    }
}

/// Starts, restarts or stops the camera's motion detector to match its
/// zones and its streams now.
fn sync_detector(ctx: &Ctx, entry: &Weak<Entry>) {
    let Some(e) = entry.upgrade() else { return };
    let mut rt = e.rt.lock().expect("poisoned");
    let wanted = if rt.zones.config.motion.enabled {
        match rt.motion_stream() {
            Ok(stream) => Some(crate::hub_zones::DetectorSpec::new(&rt.record.id, stream, &rt.zones.config)),
            Err(reason) => {
                rt.detector = None;
                rt.zones.detector_stopped(Some(reason));
                return;
            }
        }
    } else {
        None
    };
    if rt.detector.as_ref().map(|d| &d.spec) == wanted.as_ref() {
        return;
    }
    rt.detector = None;
    rt.zones.detector_stopped(None);
    if let Some(spec) = wanted {
        let (ctx2, weak) = (ctx.clone(), entry.clone());
        let on: crate::hub_zones::OnUpdate = Arc::new(move |u| on_detector(&ctx2, &weak, u));
        rt.zones.detector_started();
        rt.detector = Some(crate::hub_zones::spawn_detector(Arc::clone(&ctx.engine), spec, on));
    }
}

/// What the detector said: motion starting or ending makes events; a
/// change of how it runs is shown with the camera.
fn on_detector(ctx: &Ctx, entry: &Weak<Entry>, update: crate::hub_zones::DetectorUpdate) {
    let Some(e) = entry.upgrade() else { return };
    let (changed, camera) = {
        let mut rt = e.rt.lock().expect("poisoned");
        let detecting = rt.zones.detecting();
        let changed = rt.zones.detector_update(update);
        // Motion appears in (or leaves) its capabilities.
        let camera = (detecting != rt.zones.detecting()).then(|| rt.view());
        (changed, camera)
    };
    drop(e);
    if let Some(camera) = camera {
        let _ = ctx.ws.send(WsMessage::Camera { camera: Box::new(camera) });
    }
    if changed || matches!(update, crate::hub_zones::DetectorUpdate::Unavailable(_)) {
        refilter(ctx, entry);
    }
}

fn is_private(entry: &Weak<Entry>) -> bool {
    entry.upgrade().is_some_and(|e| e.rt.lock().expect("poisoned").health.privacy)
}

/// Privacy mode as the camera reports it. On: refuse video first, end open
/// events, disconnect the streams and their viewers, and drop every cached
/// frame (the recorder notices through its source). Off: reconnect.
async fn apply_privacy(ctx: &Ctx, entry: &Weak<Entry>, on: bool) {
    let Some(e) = entry.upgrade() else { return };
    let (id, changed) = {
        let mut rt = e.rt.lock().expect("poisoned");
        rt.snapshots.clear();
        (rt.record.id.clone(), rt.health.privacy != on)
    };
    drop(e);
    update_health(ctx, entry, |h| h.privacy = on);
    if on {
        with_zones(entry, |z| z.set_raw(BTreeSet::new()));
        if let Some(e) = entry.upgrade() {
            e.rt.lock().expect("poisoned").ai.clear();
        }
        apply_detections(ctx, entry, BTreeSet::new());
    }
    let closed = ctx.engine.set_camera_private(&id, on).await;
    if changed {
        info!(camera = %id, on, viewers_closed = closed, "privacy mode");
    }
}

/// What the camera (or `simulate`) says is active now; the hub's AI adds
/// what it saw and the hub what it hears ([`apply_merged`]).
fn apply_detections(ctx: &Ctx, entry: &Weak<Entry>, active: BTreeSet<Detection>) {
    let Some(e) = entry.upgrade() else { return };
    {
        let mut rt = e.rt.lock().expect("poisoned");
        rt.ai.driver = active;
        // A camera in privacy mode hears nothing either.
        if rt.health.privacy {
            rt.heard.clear();
        }
    }
    drop(e);
    apply_merged(ctx, entry);
}

/// What the hub hears in the camera's sound now (ADR 0117), joined with
/// what the camera says. Nothing from a camera in privacy mode.
fn apply_heard(ctx: &Ctx, entry: &Weak<Entry>, heard: camstead_sound::Heard) {
    let Some(e) = entry.upgrade() else { return };
    {
        let mut rt = e.rt.lock().expect("poisoned");
        let mut now = BTreeSet::new();
        if !rt.health.privacy {
            if heard.sound {
                now.insert(Detection::Sound);
            }
            if heard.cry {
                now.insert(Detection::Cry);
            }
        }
        if now == rt.heard {
            return;
        }
        rt.heard = now;
    }
    drop(e);
    apply_merged(ctx, entry);
}

/// The camera's detections and the kinds the hub's AI saw lately (ADR
/// 0113) and what the hub hears (ADR 0117), as one set: events start and end
/// from it.
fn apply_merged(ctx: &Ctx, entry: &Weak<Entry>) {
    let Some(e) = entry.upgrade() else { return };
    let (mut active, by_hub) = {
        let mut rt = e.rt.lock().expect("poisoned");
        // With the hub's motion zones on, what the AI saw counts as any
        // other source's boxes do (ADR 0112): in the zone, not under a
        // privacy zone.
        let motion = rt.zones.config.motion.clone();
        let privacy = rt.zones.privacy().to_vec();
        let (mut active, by_hub) = rt.ai.merged(Instant::now(), |p| !motion.enabled || motion.counts(p, &privacy));
        active.extend(rt.heard.iter().copied());
        (active, by_hub)
    };
    start_sampler(ctx, entry);
    // Panning trips the camera's own motion detection: no event for that.
    let motion_before = e.rt.lock().expect("poisoned").activity.get(&Detection::Motion) == Some(&true);
    if e.ptz.turned_recently() && !motion_before {
        active.remove(&Detection::Motion);
    }
    let now = ctx.clock.now();
    let mut started: Vec<Event> = Vec::new();
    let mut ended: Vec<String> = Vec::new();
    let cam = {
        let mut rt = e.rt.lock().expect("poisoned");
        let camera_id = rt.record.id.clone();
        // Kinds the camera lists, plus any active now: a kind it doesn't list
        // (or a camera that lists none) must still be able to end.
        let kinds: BTreeSet<Detection> = rt
            .info
            .capabilities
            .detections
            .iter()
            .copied()
            .chain(active.iter().copied())
            .chain(rt.activity.iter().filter(|(_, on)| **on).map(|(d, _)| *d))
            .collect();
        let mut changed = false;
        for d in kinds {
            let was = rt.activity.get(&d).copied().unwrap_or(false);
            let is = active.contains(&d);
            if is && !was {
                let ev = Event {
                    id: camstead_core::ids::new_id(),
                    camera_id: camera_id.clone(),
                    kind: d,
                    started_at: now,
                    ended_at: None,
                    has_snapshot: false,
                    has_clip: false,
                    clip_id: None,
                    ai: by_hub.get(&d).map(|(labels, boxes)| EventAi {
                        by_hub: true,
                        labels: labels.clone(),
                        boxes: boxes.clone(),
                        caption: None,
                    }),
                };
                rt.open_events.insert(d, ev.id.clone());
                rt.last_event_at = Some(now);
                started.push(ev);
            } else if !is
                && was
                && let Some(id) = rt.open_events.remove(&d)
            {
                ended.push(id);
            }
            if is != was {
                changed = true;
            }
            rt.activity.insert(d, is);
        }
        if !changed {
            return;
        }
        rt.view()
    };

    // Home or Away, for the updates that may alert (ADR 0109), as the
    // notifier reads it for pushes.
    let mode = if started.is_empty() {
        None
    } else {
        ctx.store.mode().ok().flatten().map(|m| m.mode)
    };
    for ev in &started {
        let rec = EventRecord {
            id: ev.id.clone(),
            camera_id: ev.camera_id.clone(),
            kind: ev.kind,
            started_at: ev.started_at,
            ended_at: None,
            has_snapshot: false,
            clip_id: None,
        };
        if let Err(err) = ctx.store.insert_event(&rec) {
            warn!("storing event: {err}");
        }
        if let Some(ai) = &ev.ai
            && let Err(err) = ctx
                .store
                .set_event_by_hub(&ev.id)
                .and_then(|()| ctx.store.set_event_found(&ev.id, &ai.labels, &ai.boxes))
        {
            warn!("storing what the AI saw: {err}");
        }
        info!(camera = %cam.name, kind = ev.kind.as_str(), "event started");
        // Motion, people, vehicles and pets that start together on a camera
        // are one moment with one alert, as its most specific kind (ADR
        // 0019, 2026-12-10): the event is announced now, its alert when the
        // moment closes. Rings, crying and sounds alert as before.
        if camstead_core::notify::moment_rank(ev.kind).is_some() {
            let _ = ctx.ws.send(WsMessage::Event {
                event: ev.clone(),
                notify: false,
            });
            let opened = ctx.moments.lock().expect("poisoned").join(&ev.camera_id, (cam.clone(), ev.clone()));
            if opened {
                let ctx = ctx.clone();
                let camera_id = ev.camera_id.clone();
                let wait = Duration::from_millis(ctx.moment_ms.load(std::sync::atomic::Ordering::Relaxed));
                tokio::spawn(async move {
                    tokio::time::sleep(wait).await;
                    close_moment(&ctx, &camera_id);
                });
            }
            continue;
        }
        // The update that announces it alerts the devices that hear it, as
        // the notifier's pushes do (`crate::alerting`): each has its
        // switches for this camera and mode, and what the hub hears alerts
        // a few times in a row (ADR 0117).
        let one = std::slice::from_ref(ev);
        let told = ctx.alerting.decide(&ctx.store, &cam, one, mode, now).remove(0);
        if told.nobody() {
            debug!(camera = %cam.name, kind = ev.kind.as_str(), "event kept, nobody to alert now");
        }
        // Before the push, which waits for its caption.
        ctx.alerting.describe(&cam, one);
        let notify = crate::push::update_alerts(ev.kind) && !told.devices.is_empty();
        let _ = ctx.ws.send(WsMessage::Event { event: ev.clone(), notify });
        if ev.kind == Detection::Visitor {
            // A doorbell press rings, at most once a spell per camera; the
            // presses in between are only events (ADR 0023).
            if !ctx.rings.lock().expect("poisoned").ring(&ev.camera_id, now) {
                info!(camera = %cam.name, "doorbell pressed again: no new ring");
                continue;
            }
            info!(camera = %cam.name, "doorbell ring");
            let _ = ctx.ws.send(WsMessage::Ring {
                event: ev.clone(),
                camera_name: cam.name.clone(),
                quiet: false,
                // Each device's view says whether it hears rings now.
                notify: true,
            });
        }
        (ctx.notifier)(&cam, ev);
    }
    if !started.is_empty() {
        ctx.recorder
            .event_started(&cam.id, started.iter().map(|e| (e.id.clone(), e.kind)).collect());
    }
    if cam.activity.values().all(|active| !active) {
        ctx.recorder.all_clear(&cam.id);
    }
    for id in &ended {
        if let Err(err) = ctx.store.end_event(id, &now) {
            warn!("ending event: {err}");
        }
        if let Ok(Some(rec)) = ctx.store.event(id) {
            let _ = ctx.ws.send(WsMessage::Event {
                event: api_event(&ctx.store, &rec),
                notify: false,
            });
        }
    }
    let _ = ctx.ws.send(WsMessage::Camera { camera: Box::new(cam) });

    if !started.is_empty() {
        // One snapshot for everything that started together.
        let ids: Vec<String> = started.iter().map(|e| e.id.clone()).collect();
        let ctx = ctx.clone();
        let driver = Arc::clone(&e.driver);
        let (simulated, from_video, camera_id, areas) = {
            let mut rt = e.rt.lock().expect("poisoned");
            (
                rt.simulated_snapshot.take(),
                rt.keyframe_streams(StreamId::Sub),
                rt.record.id.clone(),
                rt.zones.privacy().to_vec(),
            )
        };
        // A keyframe from after the camera saw it (ADR 0106).
        let began = Instant::now().checked_sub(crate::pictures::EVENT_LOOKBACK);
        tokio::spawn(async move {
            // The small picture: a full-size JPEG at the moment the camera is
            // busiest (its own detection, recording, alerts) is what stopped
            // the E1 Pro's video while HD streamed (2026-10-10). Thumbnails
            // and alert pictures don't need more; the clip has the detail.
            // A camera with no picture of its own gets one from a keyframe
            // of its video (ADR 0106).
            let shot = match simulated {
                Some(jpeg) => Ok(jpeg),
                None if from_video.is_empty() => driver.snapshot(StreamId::Sub).await.map_err(|e| e.to_string()),
                None => crate::pictures::picture(&ctx.engine, &camera_id, &from_video, Some(began.unwrap_or_else(Instant::now)))
                    .await
                    .map_err(|e| e.to_string()),
            };
            // Its privacy zones painted black (ADR 0112); not kept unmasked.
            let shot = match shot {
                Ok(jpeg) => crate::hub_zones::mask_picture(jpeg, areas).await.map_err(|e| e.message),
                Err(e) => Err(e),
            };
            match shot {
                Ok(jpeg) => {
                    let mut analysed = Vec::new();
                    for id in ids {
                        let path = ctx.snapshots_dir.join(format!("{id}.jpg"));
                        if let Err(err) = tokio::fs::write(&path, &jpeg).await {
                            warn!("saving event snapshot: {err}");
                            continue;
                        }
                        let _ = ctx.store.set_event_snapshot(&id, true);
                        analysed.push(id.clone());
                        if let Ok(Some(rec)) = ctx.store.event(&id) {
                            let _ = ctx.ws.send(WsMessage::Event {
                                event: api_event(&ctx.store, &rec),
                                notify: false,
                            });
                        }
                    }
                    // What the local AI makes of it (ADR 0113).
                    if let Some(ai) = ctx.ai.get()
                        && !analysed.is_empty()
                        && !ctx.store.camera_ai_off(&camera_id).unwrap_or(false)
                    {
                        ai.event_picture(&camera_id, analysed, jpeg.clone());
                    }
                }
                Err(err) => warn!("event snapshot failed: {err}"),
            }
        });
    }
}

/// While a camera is busy, the newest keyframe of the video the hub already
/// receives goes to the AI once per tier interval (ADR 0113); never a
/// request to the camera.
fn start_sampler(ctx: &Ctx, entry: &Weak<Entry>) {
    let Some(ai) = ctx.ai.get().cloned() else { return };
    let Some(every) = ai.sample_every() else { return };
    let Some(e) = entry.upgrade() else { return };
    let id = {
        let mut rt = e.rt.lock().expect("poisoned");
        if rt.ai.sampling || rt.ai.off || !rt.ai.busy() || rt.health.privacy {
            return;
        }
        rt.ai.sampling = true;
        rt.record.id.clone()
    };
    drop(e);
    let (ctx, entry) = (ctx.clone(), entry.clone());
    tokio::spawn(async move {
        let mut last: Option<Instant> = None;
        loop {
            let Some(e) = entry.upgrade() else { return };
            {
                let mut rt = e.rt.lock().expect("poisoned");
                if rt.ai.off || !rt.ai.busy() || rt.health.privacy || ai.sample_every().is_none() {
                    rt.ai.sampling = false;
                    return;
                }
            }
            drop(e);
            let started = Instant::now();
            let streams = [StreamId::Sub, StreamId::Main];
            if let Ok(Ok(jpeg)) = tokio::time::timeout(every * 4, crate::pictures::picture(&ctx.engine, &id, &streams, last)).await {
                ai.sample(&id, jpeg);
            }
            last = Some(started);
            tokio::time::sleep(every.saturating_sub(started.elapsed())).await;
        }
    });
}

/// Closes a camera's moment: each device is alerted once, for the most
/// specific of its events it hears (`crate::alerting`), by the live update's
/// `notify` and by push; every event goes to the notifier.
fn close_moment(ctx: &Ctx, camera_id: &str) {
    let held = ctx.moments.lock().expect("poisoned").close(camera_id);
    let Some((cam, _)) = held.last() else { return };
    let mode = ctx.store.mode().ok().flatten().map(|m| m.mode);
    let events: Vec<Event> = held.iter().map(|(_, e)| e.clone()).collect();
    let told = ctx.alerting.decide(&ctx.store, cam, &events, mode, ctx.clock.now());
    if told.iter().all(|t| t.nobody()) {
        debug!(camera = %cam.name, events = held.len(), "events kept, nobody to alert now");
    }
    // Before the pushes, which wait for its caption.
    ctx.alerting.describe(cam, &events);
    for ((cam, ev), told) in held.iter().zip(&told) {
        if !told.devices.is_empty() {
            info!(camera = %cam.name, kind = ev.kind.as_str(), events = held.len(), devices = told.devices.len(), "a moment's alert");
            // The event as it is now (it may have ended or got its picture).
            let event = match ctx.store.event(&ev.id) {
                Ok(Some(rec)) => api_event(&ctx.store, &rec),
                _ => ev.clone(),
            };
            let _ = ctx.ws.send(WsMessage::Event { event, notify: true });
        }
        (ctx.notifier)(cam, ev);
    }
}

/// An event as the API shows it, with what the AI found.
pub fn api_event(store: &Store, r: &EventRecord) -> Event {
    let mut ev = to_api_event(r);
    ev.ai = store.event_ai(std::slice::from_ref(&r.id)).ok().and_then(|mut m| m.remove(&r.id));
    ev
}

pub fn to_api_event(r: &EventRecord) -> Event {
    Event {
        id: r.id.clone(),
        camera_id: r.camera_id.clone(),
        kind: r.kind,
        started_at: r.started_at,
        ended_at: r.ended_at,
        has_snapshot: r.has_snapshot,
        has_clip: r.clip_id.is_some(),
        clip_id: r.clip_id.clone(),
        ai: None,
    }
}

impl CameraManager {
    /// The local AI, once the hub made it (ADR 0113).
    pub fn set_ai(&self, ai: Arc<crate::ai::Ai>) {
        let _ = self.ctx.ai.set(ai);
    }

    /// What the hub's detection saw on camera `id` now: the kinds the camera
    /// doesn't report itself join its own for [`crate::ai::HOLD`] (ADR 0113).
    pub fn ai_seen(&self, id: &str, positions: &[camstead_core::hub_zones::Position], labels: &BTreeMap<Detection, Vec<String>>) {
        let Ok(entry) = self.entry(id) else { return };
        {
            let mut rt = entry.rt.lock().expect("poisoned");
            if rt.health.privacy || rt.ai.off {
                return;
            }
            // What the camera's own driver says it reports, not what the hub
            // adds.
            let rt = &mut *rt;
            rt.ai.see(positions, labels, &rt.info.capabilities.detections, Instant::now());
        }
        let weak = Arc::downgrade(&entry);
        apply_merged(&self.ctx, &weak);
        let ctx = self.ctx.clone();
        tokio::spawn(async move {
            tokio::time::sleep(crate::ai::HOLD + Duration::from_millis(50)).await;
            apply_merged(&ctx, &weak);
        });
    }

    /// An event with what the AI found, for the app's update.
    pub fn send_event_update(&self, event_id: &str) {
        if let Ok(Some(rec)) = self.ctx.store.event(event_id) {
            let _ = self.ctx.ws.send(WsMessage::Event {
                event: api_event(&self.ctx.store, &rec),
                notify: false,
            });
        }
    }
}

impl CameraManager {
    /// Dev only: pretend the camera reported `kind` for `seconds` (drives the
    /// real event path: events, snapshot, clip, notifications). `picture`
    /// stands in for the camera's snapshot (a camera without snapshots, or
    /// QA frames that show no real home).
    pub fn simulate(&self, id: &str, kind: Detection, seconds: u64, picture: Option<Bytes>) -> ApiResult<()> {
        self.ensure_not_private(id)?;
        let entry = self.entry(id)?;
        entry.rt.lock().expect("poisoned").simulated_snapshot = picture;
        let weak = Arc::downgrade(&entry);
        let ctx = self.ctx.clone();
        apply_detections(&ctx, &weak, BTreeSet::from([kind]));
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(seconds)).await;
            apply_detections(&ctx, &weak, BTreeSet::new());
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn hosts_with_control_characters_are_refused() {
        for host in ["192.168.1.5", "cam.local", "cam.local:8554", "[fe80::1]:554"] {
            assert!(!super::bad_host(host, false), "{host}");
        }
        assert!(!super::bad_host("", true));
        for host in [
            "",
            "cam.local\r\nCSeq: 9",
            "cam\n.local",
            "cam\t.local",
            "cam\u{0}",
            "cam\u{7f}",
            "cam\u{85}",
            "cam .local",
            "cam/x",
            "u@cam",
            "cam\\x",
        ] {
            assert!(super::bad_host(host, false), "{host:?}");
        }
        assert!(super::bad_host(&"a".repeat(254), false));
    }

    use super::*;

    #[test]
    fn a_typed_port_is_told_from_an_ipv6_address() {
        assert!(has_port("192.168.1.20:8000"));
        assert!(has_port("cam.lan:554"));
        assert!(has_port("[fe80::1]:8080"));
        assert!(!has_port("192.168.1.20"));
        assert!(!has_port("fe80::1"));
        assert!(!has_port("[fe80::1]"));
        assert!(!has_port("cam.lan:http"));
    }

    fn down_since(at: Instant) -> Health {
        Health {
            events_ok: false,
            video_ok: false,
            auth_failed: false,
            privacy: false,
            down_since: Some(at),
        }
    }

    /// A network change (ADR 0048) makes a camera that was offline
    /// "connecting" again for another 15 s, from the moment it's tried
    /// again; times are given, not read from the clock.
    #[test]
    fn a_retry_shows_a_down_camera_as_connecting_again() {
        let t0 = Instant::now();
        let s = |n: u64| t0 + Duration::from_secs(n);
        let mut h = down_since(t0);
        assert_eq!(h.status(s(5)), CameraStatus::Connecting);
        assert_eq!(h.status(s(20)), CameraStatus::Offline);
        h.retry_now(s(20));
        assert_eq!(h.status(s(20)), CameraStatus::Connecting);
        assert_eq!(h.status(s(34)), CameraStatus::Connecting);
        assert_eq!(h.status(s(35)), CameraStatus::Offline, "still nothing: offline again");
    }

    #[test]
    fn a_retry_leaves_cameras_that_answer_as_they_are() {
        let t0 = Instant::now();
        let later = t0 + Duration::from_secs(60);
        // Online by its events: nothing to try again.
        let mut up = Health {
            events_ok: true,
            down_since: None,
            ..down_since(t0)
        };
        up.retry_now(later);
        assert_eq!((up.status(later), up.down_since), (CameraStatus::Online, None));
        // Its password was refused: still refused, not "connecting".
        let mut refused = Health {
            auth_failed: true,
            ..down_since(t0)
        };
        refused.retry_now(later);
        assert_eq!(refused.status(later), CameraStatus::AuthFailed);
        assert_eq!(refused.down_since, Some(t0));
        // Asleep (privacy mode) and answering: unchanged.
        let mut asleep = Health {
            events_ok: true,
            privacy: true,
            down_since: None,
            ..down_since(t0)
        };
        asleep.retry_now(later);
        assert_eq!(asleep.status(later), CameraStatus::Privacy);
    }
}
