//! `HomekitFactory` and `HomekitCamera`: the hub's driver for HomeKit
//! cameras (ADR 0062).
//!
//! Adding: the accessory's address (found by mDNS) and its pairing id as
//! the user name, the setup code as the password. The hub pairs with it
//! (once: a refused code is held 30 minutes), then keeps the pairing
//! ([`Pairing::encode`]) as the camera's password through
//! `extra[KEEP_AS_PASSWORD]`; the code itself isn't kept. A bridge with
//! several cameras (Arlo's base station) answers `ChooseChannel`; its
//! cameras share the pairing and one connection.
//!
//! The connection (pair-verify, then the encrypted session) carries the
//! accessory's events, pictures and streams. When it fails, the accessory
//! is looked up again by its pairing id (HAP accessories change port, and
//! address, when they restart). Removing the last camera of an accessory
//! removes the hub's pairing from it.

use std::collections::{BTreeSet, HashMap};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_cloudkeys::{FeedError, FeedFrames, FeedOpener, UnitSource};
use camstead_core::api::{Capabilities, Detection, DeviceChannel, DeviceChannels, DeviceKind, PtzRequest, StreamId, StreamInfo};
use camstead_core::driver::{
    CameraDriver, ConnectRequest, Discovered, DriverError, DriverEvent, DriverFactory, DriverInfo, KEEP_AS_PASSWORD, StreamSource, TalkSink,
};
use camstead_core::frames::FrameSource;
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Instant;
use tracing::{info, warn};

use crate::accessories::{Accessory, Database, characteristic, service};
use crate::guard::{Guard, Held};
use crate::mdns::{self, Targets};
use crate::pairing::{self, PairError, Pairing};
use crate::session::{ConnError, Connection};
use crate::setup;
use crate::stream::{self, StreamService, Streams};
use crate::stream_config::{AudioCodec, AudioOffer, VideoOffer, srtp_suites};
use crate::talk::Talker;

pub const BRAND: &str = "homekit";

/// How long a doorbell press shows as a visitor.
const RING_FOR: Duration = Duration::from_secs(5);
/// How long removing a camera waits for the accessory to drop the hub's
/// pairing.
const FORGET_FOR: Duration = Duration::from_secs(20);
/// How long the accessory database is reused.
const DB_FRESH: Duration = Duration::from_secs(10);

/// Where the driver looks for accessories.
#[derive(Debug, Clone)]
pub struct Options {
    /// `None`: the mDNS group on the hub's own LAN interfaces.
    pub mdns: Option<Targets>,
    /// How long one search listens.
    pub browse: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            mdns: None,
            browse: Duration::from_millis(2500),
        }
    }
}

impl Options {
    /// Searches straight at these responders (tests; QA with
    /// `CAMSTEAD_HOMEKIT_MDNS`).
    pub fn unicast(addrs: Vec<SocketAddr>) -> Self {
        Self {
            mdns: Some(Targets::Unicast(addrs)),
            browse: Duration::from_millis(1200),
        }
    }

    fn targets(&self, lan: Option<&[std::net::IpAddr]>) -> Targets {
        if let Some(t) = &self.mdns {
            return t.clone();
        }
        let ifaces: Vec<std::net::Ipv4Addr> = match lan {
            Some(l) => l
                .iter()
                .filter_map(|a| match a {
                    std::net::IpAddr::V4(v) if !v.is_loopback() => Some(*v),
                    _ => None,
                })
                .collect(),
            None => mdns::lan_ipv4(),
        };
        Targets::Multicast(ifaces)
    }
}

/// What the factory and its cameras share.
#[derive(Default)]
struct Registry {
    /// One per accessory (by pairing id), while cameras hold it.
    devices: Mutex<HashMap<String, Weak<Device>>>,
    /// Pairings this hub has (made or restored), by accessory: another
    /// camera of a bridge is added without its code.
    pairings: Mutex<HashMap<String, Pairing>>,
}

pub struct HomekitFactory {
    opts: Options,
    guard: Guard,
    registry: Arc<Registry>,
}

impl Default for HomekitFactory {
    fn default() -> Self {
        Self::new(Options::default())
    }
}

impl HomekitFactory {
    pub fn new(opts: Options) -> Self {
        Self {
            opts,
            guard: Guard::default(),
            registry: Arc::new(Registry::default()),
        }
    }

    fn device(&self, pairing: &Pairing, addr: SocketAddr) -> Arc<Device> {
        let mut map = self.registry.devices.lock().expect("poisoned");
        // Only with the same pairing: a camera removed and added again pairs
        // anew, while the old one may still be closing.
        if let Some(d) = map.get(&pairing.accessory).and_then(Weak::upgrade)
            && d.pairing == *pairing
        {
            return d;
        }
        let d = Arc::new(Device {
            pairing: pairing.clone(),
            addr: Mutex::new(addr),
            targets: self.opts.targets(None),
            browse: self.opts.browse,
            conn: tokio::sync::Mutex::new(None),
            db: Mutex::new(None),
            cameras: AtomicUsize::new(0),
            registry: Arc::downgrade(&self.registry),
        });
        map.insert(pairing.accessory.clone(), Arc::downgrade(&d));
        self.registry
            .pairings
            .lock()
            .expect("poisoned")
            .insert(pairing.accessory.clone(), pairing.clone());
        d
    }

    /// The accessory `id` or at `host`, from mDNS.
    async fn find(&self, id: Option<&str>, host: &str) -> Option<mdns::Service> {
        let found = mdns::browse(&self.opts.targets(None), self.opts.browse).await;
        let host_ip: Option<std::net::IpAddr> = host.parse().ok();
        found.into_iter().find(|s| match id {
            Some(id) => s.id().as_deref() == Some(id),
            None => host_ip.is_some_and(|ip| s.addrs.contains(&ip)),
        })
    }

    /// Pairs with the setup code `code`, held as the guard says.
    async fn pair(&self, addr: SocketAddr, target: &str, code: &str, mfi: bool) -> Result<Pairing, DriverError> {
        match self.guard.check(target, code) {
            Ok(()) => {}
            Err(Held::Code(left)) => {
                info!(
                    accessory = target,
                    "that setup code was refused {} min ago: not sent again",
                    (pairing_hold() - left) / 60
                );
                return Err(DriverError::AuthFailed);
            }
            Err(Held::Accessory(left)) => return Err(DriverError::LockedOut(Some(left.min(u64::from(u32::MAX)) as u32))),
        }
        let attempt = async {
            let mut stream = TcpStream::connect(addr).await?;
            let _ = stream.set_nodelay(true);
            pairing::pair_setup(&mut stream, &addr.to_string(), code, mfi).await
        };
        let r = tokio::time::timeout(Duration::from_secs(30), attempt)
            .await
            .unwrap_or_else(|_| Err(PairError::Io("pair-setup took too long".into())));
        match r {
            Ok(p) => {
                info!(accessory = %p.accessory, "paired with the HomeKit accessory");
                Ok(p)
            }
            Err(PairError::WrongCode) => {
                self.guard.refused(target, code);
                warn!(accessory = target, "the accessory refused the setup code; held 30 minutes");
                Err(DriverError::AuthFailed)
            }
            Err(PairError::AlreadyPaired) => Err(DriverError::PairedElsewhere),
            Err(PairError::Backoff(s)) => {
                let s = s.unwrap_or(60).max(1);
                self.guard.hold_accessory(target, Duration::from_secs(u64::from(s)));
                Err(DriverError::LockedOut(Some(s)))
            }
            Err(PairError::MaxTries) => {
                self.guard.hold_accessory(target, crate::guard::HOLD);
                warn!(accessory = target, "the accessory takes no more setup tries until it's reset");
                Err(DriverError::LockedOut(None))
            }
            Err(PairError::MaxPeers) => Err(DriverError::Unsupported(
                "the camera has as many controllers as it takes: reset it first".into(),
            )),
            Err(e @ (PairError::Io(_) | PairError::Busy)) => Err(DriverError::Offline(e.to_string())),
            Err(e) => Err(DriverError::Other(e.to_string())),
        }
    }
}

fn pairing_hold() -> u64 {
    crate::guard::HOLD.as_secs()
}

/// `host`, or `host:port`.
fn host_port(raw: &str) -> Result<(String, Option<u16>), DriverError> {
    let s = raw.trim();
    if s.is_empty() || s.contains(['/', ' ', '@', '?', '#']) {
        return Err(DriverError::InvalidSetting("the accessory's address".into()));
    }
    if let Ok(SocketAddr::V4(a)) = s.parse::<SocketAddr>() {
        return Ok((a.ip().to_string(), Some(a.port())));
    }
    if s.parse::<std::net::IpAddr>().is_ok() || !s.contains(':') {
        return Ok((s.to_string(), None));
    }
    let (h, p) = s.rsplit_once(':').expect("a colon");
    let p: u16 = p.parse().map_err(|_| DriverError::InvalidSetting("the accessory's port".into()))?;
    Ok((h.to_string(), Some(p)))
}

/// A pairing id as HAP writes it (`AA:BB:CC:DD:EE:FF`); `None` for any
/// other user name.
fn accessory_id(user: &str) -> Option<String> {
    let u = user.trim().to_uppercase();
    let parts: Vec<&str> = u.split(':').collect();
    (parts.len() == 6 && parts.iter().all(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_hexdigit()))).then_some(u)
}

fn pair_error(e: PairError) -> DriverError {
    match e {
        PairError::NotPaired => DriverError::AuthFailed,
        PairError::Untrusted(why) => DriverError::Other(format!("the accessory's identity didn't check out: {why}")),
        e @ PairError::WrongAccessory(_) => DriverError::Offline(e.to_string()),
        e => DriverError::Offline(e.to_string()),
    }
}

fn conn_error(e: ConnError) -> DriverError {
    DriverError::Offline(e.to_string())
}

/// One accessory: its pairing, where it was last, its connection.
pub struct Device {
    pairing: Pairing,
    addr: Mutex<SocketAddr>,
    targets: Targets,
    browse: Duration,
    conn: tokio::sync::Mutex<Option<Connection>>,
    db: Mutex<Option<(Instant, Arc<Database>)>>,
    /// Cameras of the hub on it.
    cameras: AtomicUsize,
    registry: Weak<Registry>,
}

impl Device {
    pub fn id(&self) -> &str {
        &self.pairing.accessory
    }

    pub fn address(&self) -> SocketAddr {
        *self.addr.lock().expect("poisoned")
    }

    /// The open connection, or a new one (where the accessory now is, when
    /// it moved).
    pub async fn connection(&self) -> Result<Connection, DriverError> {
        let mut slot = self.conn.lock().await;
        if let Some(c) = slot.as_ref()
            && c.closed().is_none()
        {
            return Ok(c.clone());
        }
        *slot = None;
        let addr = self.address();
        let c = match Connection::open(addr, &self.pairing).await {
            Ok(c) => c,
            Err(e @ (PairError::Io(_) | PairError::WrongAccessory(_))) => {
                // It may have a new port (it restarted) or address.
                let Some(found) = mdns::find(&self.targets, &self.pairing.accessory, self.browse)
                    .await
                    .and_then(|s| s.socket())
                else {
                    return Err(pair_error(e));
                };
                if found == addr {
                    return Err(pair_error(e));
                }
                info!(accessory = %self.pairing.accessory, %found, "the HomeKit accessory moved");
                *self.addr.lock().expect("poisoned") = found;
                Connection::open(found, &self.pairing).await.map_err(pair_error)?
            }
            Err(e) => return Err(pair_error(e)),
        };
        *slot = Some(c.clone());
        Ok(c)
    }

    /// The accessory database, read again when older than `fresh`.
    pub async fn database(&self, fresh: Duration) -> Result<Arc<Database>, DriverError> {
        if let Some((at, db)) = self.db.lock().expect("poisoned").clone()
            && at.elapsed() < fresh
        {
            return Ok(db);
        }
        let conn = self.connection().await?;
        let db = Arc::new(conn.accessories().await.map_err(conn_error)?);
        *self.db.lock().expect("poisoned") = Some((Instant::now(), Arc::clone(&db)));
        Ok(db)
    }

    async fn close(&self) {
        if let Some(c) = self.conn.lock().await.take() {
            c.close().await;
        }
    }

    /// Removes the hub's pairing from the accessory, and forgets it.
    async fn unpair(&self) {
        match self.connection().await {
            Ok(c) => match c.remove_pairing(&self.pairing).await {
                Ok(()) => info!(accessory = %self.pairing.accessory, "the hub's pairing was removed from the accessory"),
                Err(e) => warn!(accessory = %self.pairing.accessory, "removing the hub's pairing: {e}"),
            },
            Err(e) => warn!(
                accessory = %self.pairing.accessory,
                "the accessory didn't answer: its pairing with the hub stays until it's reset ({e})"
            ),
        }
        self.close().await;
        if let Some(r) = self.registry.upgrade() {
            r.pairings.lock().expect("poisoned").remove(&self.pairing.accessory);
        }
    }
}

/// What the hub knows of one camera of an accessory.
fn camera_parts(db: &Database, aid: u64) -> Result<(&Accessory, Streams), DriverError> {
    let acc = db
        .accessory(aid)
        .filter(|a| a.is_camera())
        .ok_or_else(|| DriverError::Offline(format!("the accessory has no camera {aid} any more")))?;
    let mut services = Vec::new();
    let (mut video, mut audio, mut suites) = (None, None, Vec::new());
    for s in acc.services_of(service::RTP_STREAM_MANAGEMENT) {
        let (Some(status), Some(setup), Some(selected)) = (
            s.iid(characteristic::STREAMING_STATUS),
            s.iid(characteristic::SETUP_ENDPOINTS),
            s.iid(characteristic::SELECTED_RTP_STREAM_CONFIG),
        ) else {
            continue;
        };
        services.push(StreamService { status, setup, selected });
        if video.is_none() {
            video = s
                .characteristic(characteristic::SUPPORTED_VIDEO_CONFIG)
                .and_then(|c| c.tlv())
                .and_then(|t| VideoOffer::parse(&t).ok());
            audio = s
                .characteristic(characteristic::SUPPORTED_AUDIO_CONFIG)
                .and_then(|c| c.tlv())
                .and_then(|t| AudioOffer::parse(&t).ok());
            suites = s
                .characteristic(characteristic::SUPPORTED_RTP_CONFIG)
                .and_then(|c| c.tlv())
                .map(|t| srtp_suites(&t))
                .unwrap_or_default();
        }
    }
    let video = video.ok_or_else(|| DriverError::Unsupported("the camera lists no H.264 stream".into()))?;
    Ok((
        acc,
        Streams {
            aid,
            services,
            video,
            audio: audio.unwrap_or_default(),
            suites,
            speaker: acc.service(service::SPEAKER).is_some(),
        },
    ))
}

fn capabilities(acc: &Accessory, streams: &Streams) -> Capabilities {
    let mut detections = Vec::new();
    if acc.service(service::MOTION_SENSOR).is_some() {
        detections.push(Detection::Motion);
    }
    if acc.service(service::DOORBELL).is_some() {
        detections.push(Detection::Visitor);
    }
    Capabilities {
        snapshot: true,
        audio: streams.audio.pick().is_some_and(|(_, plays)| plays),
        // Talk goes into a stream session, in the codec it agreed.
        talk: streams.speaker
            && streams
                .audio
                .pick()
                .is_some_and(|(c, _)| matches!(c.codec, AudioCodec::Opus | AudioCodec::Pcma | AudioCodec::Pcmu)),
        detections,
        battery: acc.service(service::BATTERY).is_some(),
        ..Capabilities::default()
    }
}

fn stream_infos(streams: &Streams) -> Vec<StreamInfo> {
    [StreamId::Main, StreamId::Sub]
        .into_iter()
        .map(|id| {
            let s = streams.size(id);
            StreamInfo {
                id,
                codec: "h264".into(),
                width: u32::from(s.width),
                height: u32::from(s.height),
                fps: u32::from(s.fps),
                bitrate_kbps: u32::from(Streams::kbps(id)),
            }
        })
        .collect()
}

fn listing(db: &Database, name: &str) -> DeviceChannels {
    let bridge = db.accessory(1);
    DeviceChannels {
        kind: DeviceKind::Hub,
        name: bridge.and_then(Accessory::name).unwrap_or_else(|| name.to_string()),
        model: bridge.and_then(Accessory::model),
        channels: db
            .cameras()
            .into_iter()
            .take(256)
            .enumerate()
            .map(|(i, a)| DeviceChannel {
                channel: i as u8,
                name: a.name().unwrap_or_else(|| format!("Camera {}", i + 1)),
                online: true,
                model: a.model(),
                added: false,
                capabilities: camera_parts(db, a.aid).map(|(acc, s)| capabilities(acc, &s)).unwrap_or_default(),
            })
            .collect(),
    }
}

/// What a camera keeps (`DriverInfo::extra`): its accessory's id and port,
/// its `aid`, the category and how many streams it has (never a key).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Saved {
    id: String,
    port: u16,
    aid: u64,
    streams: usize,
}

impl Saved {
    fn to_json(&self) -> Value {
        json!({ "id": self.id, "port": self.port, "aid": self.aid, "streams": self.streams })
    }

    fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            id: v["id"].as_str()?.to_string(),
            port: v["port"].as_u64().and_then(|p| u16::try_from(p).ok())?,
            aid: v["aid"].as_u64()?,
            streams: v["streams"].as_u64().unwrap_or(2) as usize,
        })
    }
}

#[async_trait]
impl DriverFactory for HomekitFactory {
    fn brand(&self) -> &str {
        BRAND
    }

    async fn discover(&self, lan: &[std::net::IpAddr]) -> Vec<Discovered> {
        let targets = self.opts.targets(Some(lan));
        // A hub on loopback only (tests) asks no network.
        if targets == Targets::Multicast(Vec::new()) {
            return Vec::new();
        }
        let found = mdns::browse(&targets, self.opts.browse).await;
        found
            .into_iter()
            .filter(mdns::Service::is_camera)
            .filter_map(|s| {
                Some(Discovered {
                    host: s.address()?.to_string(),
                    name: Some(s.name.clone()),
                    model: s.model(),
                    id: s.id(),
                    paired: Some(s.paired()),
                })
            })
            .collect()
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let (host, port) = host_port(&req.host)?;
        let chosen = match &req.options["channel"] {
            Value::Null => None,
            v => Some(
                v.as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or_else(|| DriverError::InvalidSetting("channel must be 0-255".into()))?,
            ),
        };
        let kept = Pairing::decode(&req.password);
        let id = accessory_id(&req.username).or_else(|| kept.as_ref().map(|p| p.accessory.clone()));
        // Where it is now, and what it says of itself.
        let found = self.find(id.as_deref(), &host).await;
        let addr = match (&found, port) {
            (_, Some(p)) => SocketAddr::new(
                host.parse()
                    .map_err(|_| DriverError::InvalidSetting("an address, not a name, with a port".into()))?,
                p,
            ),
            (Some(s), None) => s
                .socket()
                .ok_or_else(|| DriverError::Offline("the accessory gave no address".into()))?,
            (None, None) => {
                return Err(DriverError::Offline(format!(
                    "no HomeKit accessory answers at {host}: is it on this network?"
                )));
            }
        };
        let id = id.or_else(|| found.as_ref().and_then(mdns::Service::id));
        let known = id
            .as_ref()
            .and_then(|i| self.registry.pairings.lock().expect("poisoned").get(i).cloned());
        let from_code = kept.is_none();
        // A pairing the hub has (kept, or another camera's of this
        // accessory) is tried first; one the accessory no longer knows (it
        // was reset) gives way to the setup code, when one was given.
        let mut paired: Option<(Arc<Device>, Arc<Database>)> = None;
        if let Some(p) = kept.or(known) {
            if id.as_ref().is_some_and(|i| *i != p.accessory) {
                return Err(DriverError::Offline(format!("another accessory ({}) answers there", p.accessory)));
            }
            let device = self.device(&p, addr);
            match device.database(Duration::ZERO).await {
                Ok(db) => paired = Some((device, db)),
                Err(DriverError::AuthFailed) if from_code && setup::normalize(&req.password).is_ok() => {
                    info!(accessory = %p.accessory, "the accessory no longer knows the hub's pairing: pairing again");
                    self.registry.pairings.lock().expect("poisoned").remove(&p.accessory);
                }
                Err(e) => return Err(e),
            }
        }
        let (device, db) = match paired {
            Some(d) => d,
            None => {
                let code = setup::normalize(&req.password).map_err(|e| DriverError::InvalidSetting(e.to_string()))?;
                if found.as_ref().is_some_and(mdns::Service::paired) {
                    return Err(DriverError::PairedElsewhere);
                }
                let target = id.clone().unwrap_or_else(|| addr.ip().to_string());
                let mfi = found.as_ref().is_some_and(mdns::Service::mfi);
                let p = self.pair(addr, &target, &code, mfi).await?;
                if id.as_ref().is_some_and(|i| *i != p.accessory) {
                    return Err(DriverError::Offline(format!("another accessory ({}) answers there", p.accessory)));
                }
                let device = self.device(&p, addr);
                let db = device.database(Duration::ZERO).await?;
                (device, db)
            }
        };
        let pairing = device.pairing.clone();
        let cams = db.cameras();
        if cams.is_empty() {
            return Err(DriverError::Unsupported("this HomeKit accessory has no camera".into()));
        }
        let (index, acc) = match (chosen, cams.len()) {
            (None, 1) => (None, cams[0]),
            (None, _) => {
                let name = found.as_ref().map_or("HomeKit bridge", |s| s.name.as_str());
                return Err(DriverError::ChooseChannel(Box::new(listing(&db, name))));
            }
            (Some(c), _) => (
                Some(c),
                *cams
                    .get(c)
                    .ok_or_else(|| DriverError::Unsupported(format!("this bridge has no camera {}", c + 1)))?,
            ),
        };
        let (acc, streams) = camera_parts(&db, acc.aid)?;
        let saved = Saved {
            id: pairing.accessory.clone(),
            port: device.address().port(),
            aid: acc.aid,
            streams: streams.services.len(),
        };
        let mut extra = saved.to_json();
        extra[KEEP_AS_PASSWORD] = json!(pairing.encode());
        let info = DriverInfo {
            name: acc
                .name()
                .or_else(|| found.as_ref().map(|s| s.name.clone()))
                .unwrap_or_else(|| "HomeKit camera".into()),
            model: acc.model().or_else(|| found.as_ref().and_then(mdns::Service::model)),
            firmware: acc.info(characteristic::FIRMWARE_REVISION),
            serial: acc.info(characteristic::SERIAL_NUMBER),
            capabilities: capabilities(acc, &streams),
            streams: stream_infos(&streams),
            channel: index.map(|c| c as u8),
            extra,
            factory_login: false,
        };
        info!(accessory = %saved.id, aid = saved.aid, model = ?info.model, "HomeKit camera added");
        let camera = HomekitCamera::new(&host, device, saved, Some(streams));
        Ok((Arc::new(camera), info))
    }

    fn restore(&self, host: &str, _username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let saved = Saved::from_json(extra).ok_or_else(|| DriverError::InvalidSetting("HomeKit details missing".into()))?;
        let pairing = Pairing::decode(password).ok_or(DriverError::AuthFailed)?;
        let ip = host
            .parse()
            .map_err(|_| DriverError::InvalidSetting("the accessory's address".into()))?;
        let device = self.device(&pairing, SocketAddr::new(ip, saved.port));
        Ok(Arc::new(HomekitCamera::new(host, device, saved, None)))
    }
}

/// The camera's streams for the media engine (ADR 0060's feed).
struct Feeds {
    cam: Weak<CameraState>,
}

#[async_trait]
impl FeedOpener for Feeds {
    async fn open(&self, stream: StreamId) -> Result<Box<dyn UnitSource>, FeedError> {
        let cam = self
            .cam
            .upgrade()
            .ok_or_else(|| FeedError::Camera("the camera was removed".into()))?;
        let conn = cam.device.connection().await.map_err(|e| match e {
            DriverError::AuthFailed => FeedError::Refused,
            e => FeedError::Camera(e.to_string()),
        })?;
        let streams = cam.streams().await.map_err(|e| FeedError::Camera(e.to_string()))?;
        let label = format!("{}/{}", cam.saved.id, stream.as_str());
        let _turn = cam.opening.lock().await;
        Ok(Box::new(stream::open(conn, &streams, stream, &label, &cam.held, &cam.talk).await?))
    }
}

struct CameraState {
    device: Arc<Device>,
    saved: Saved,
    streams: Mutex<Option<Arc<Streams>>>,
    /// One stream opened at a time, and the services its streams hold.
    opening: tokio::sync::Mutex<()>,
    held: stream::Held,
    /// Where talk goes now: the newest running stream session.
    talk: stream::TalkSlot,
}

impl CameraState {
    async fn streams(&self) -> Result<Arc<Streams>, DriverError> {
        if let Some(s) = self.streams.lock().expect("poisoned").clone() {
            return Ok(s);
        }
        let db = self.device.database(DB_FRESH).await?;
        let (_, s) = camera_parts(&db, self.saved.aid)?;
        let s = Arc::new(s);
        *self.streams.lock().expect("poisoned") = Some(Arc::clone(&s));
        Ok(s)
    }
}

/// One HomeKit camera (an accessory, or one camera of a bridge).
pub struct HomekitCamera {
    host: String,
    state: Arc<CameraState>,
    frames: Arc<FeedFrames>,
}

impl HomekitCamera {
    fn new(host: &str, device: Arc<Device>, saved: Saved, streams: Option<Streams>) -> Self {
        device.cameras.fetch_add(1, Ordering::SeqCst);
        let state = Arc::new(CameraState {
            device,
            saved,
            streams: Mutex::new(streams.map(Arc::new)),
            opening: tokio::sync::Mutex::new(()),
            held: stream::Held::default(),
            talk: stream::TalkSlot::default(),
        });
        let frames = FeedFrames::new(
            BRAND,
            Arc::new(Feeds {
                cam: Arc::downgrade(&state),
            }) as Arc<dyn FeedOpener>,
        );
        Self {
            host: host.to_string(),
            state,
            frames,
        }
    }

    /// The accessory's pairing id.
    pub fn accessory(&self) -> &str {
        self.state.device.id()
    }

    /// Where the accessory is now (it moves when it restarts).
    pub fn address(&self) -> SocketAddr {
        self.state.device.address()
    }

    fn aid(&self) -> u64 {
        self.state.saved.aid
    }
}

impl Drop for HomekitCamera {
    fn drop(&mut self) {
        self.state.device.cameras.fetch_sub(1, Ordering::SeqCst);
    }
}

#[async_trait]
impl CameraDriver for HomekitCamera {
    fn host(&self) -> &str {
        &self.host
    }

    /// `homekit://<host>/<stream>`, no login: the engine opens it through
    /// [`Self::frame_source`].
    fn stream_source(&self, stream: StreamId) -> StreamSource {
        self.frames.link(&self.host, stream)
    }

    fn frame_source(&self) -> Option<Arc<dyn FrameSource>> {
        Some(Arc::clone(&self.frames) as Arc<dyn FrameSource>)
    }

    /// A camera with one stream service can't send main and sub at once.
    fn single_stream(&self, _model: Option<&str>) -> bool {
        self.state.saved.streams < 2
    }

    async fn refresh_info(&self) -> Result<Option<DriverInfo>, DriverError> {
        let db = self.state.device.database(DB_FRESH).await?;
        let (acc, streams) = camera_parts(&db, self.aid())?;
        let index = db.cameras().iter().position(|a| a.aid == self.aid());
        let info = DriverInfo {
            name: acc.name().unwrap_or_else(|| "HomeKit camera".into()),
            model: acc.model(),
            firmware: acc.info(characteristic::FIRMWARE_REVISION),
            serial: acc.info(characteristic::SERIAL_NUMBER),
            capabilities: capabilities(acc, &streams),
            streams: stream_infos(&streams),
            channel: if db.cameras().len() > 1 { index.map(|i| i as u8) } else { None },
            extra: Saved {
                port: self.state.device.address().port(),
                streams: streams.services.len(),
                ..self.state.saved.clone()
            }
            .to_json(),
            factory_login: false,
        };
        *self.state.streams.lock().expect("poisoned") = Some(Arc::new(streams));
        Ok(Some(info))
    }

    async fn snapshot(&self, stream: StreamId) -> Result<Bytes, DriverError> {
        let (w, h) = match stream {
            StreamId::Sub => (640, 360),
            StreamId::Main => self
                .state
                .streams()
                .await
                .map(|s| {
                    let m = s.size(StreamId::Main);
                    (u32::from(m.width), u32::from(m.height))
                })
                .unwrap_or((1920, 1080)),
        };
        let conn = self.state.device.connection().await?;
        let jpeg = conn.snapshot(self.aid(), w, h).await.map_err(conn_error)?;
        if !jpeg.starts_with(&[0xff, 0xd8]) {
            return Err(DriverError::Other("the camera's picture isn't a JPEG".into()));
        }
        Ok(Bytes::from(jpeg))
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("HomeKit cameras don't turn".into()))
    }

    /// Talk into the camera's newest stream session, or, with none running,
    /// one of its own kept while talk lasts.
    async fn open_talk(&self) -> Result<Box<dyn TalkSink>, DriverError> {
        let streams = self.state.streams().await?;
        if !streams.speaker {
            return Err(DriverError::Unsupported("this HomeKit camera has no speaker".into()));
        }
        if let Some(path) = self.state.talk.lock().expect("poisoned").clone() {
            return Ok(Box::new(Talker::new(path, None)?));
        }
        let conn = self.state.device.connection().await?;
        let own = {
            let _turn = self.state.opening.lock().await;
            let label = format!("{}/talk", self.state.saved.id);
            stream::open(conn, &streams, StreamId::Sub, &label, &self.state.held, &self.state.talk)
                .await
                .map_err(|e| e.into_driver(BRAND))?
        };
        let path = self
            .state
            .talk
            .lock()
            .expect("poisoned")
            .clone()
            .ok_or_else(|| DriverError::Unsupported("the camera's sound isn't one the hub can send".into()))?;
        Ok(Box::new(Talker::new(path, Some(own))?))
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("HomeKit cameras have no siren the hub can sound".into()))
    }

    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let conn = self.state.device.connection().await?;
        let db = self.state.device.database(DB_FRESH).await?;
        let aid = self.aid();
        let acc = db
            .accessory(aid)
            .ok_or_else(|| DriverError::Offline(format!("the accessory has no camera {aid} any more")))?;
        let motion = acc
            .characteristic(service::MOTION_SENSOR, characteristic::MOTION_DETECTED)
            .map(|c| c.iid);
        let ring = acc
            .characteristic(service::DOORBELL, characteristic::PROGRAMMABLE_SWITCH_EVENT)
            .map(|c| c.iid);
        // Listening before subscribing: nothing in between is lost.
        let rx = conn.events();
        let ids: Vec<(u64, u64)> = motion.into_iter().chain(ring).map(|i| (aid, i)).collect();
        conn.subscribe(&ids, true).await.map_err(conn_error)?;
        let moving = match motion {
            Some(iid) => conn
                .read(&[(aid, iid)])
                .await
                .ok()
                .and_then(|v| v.into_iter().find(|c| c.iid == iid))
                .and_then(|c| c.value)
                .is_some_and(|v| v.as_bool() == Some(true) || v.as_u64() == Some(1)),
            None => false,
        };
        let watch = Watch {
            rx,
            closed: Box::pin(conn.on_close()),
            aid,
            motion,
            ring,
            moving,
            ring_until: None,
            tick: tokio::time::interval(Duration::from_secs(1)),
            started: false,
        };
        Ok(futures::stream::unfold(watch, |mut w| async move { w.next().await.map(|e| (e, w)) }).boxed())
    }

    async fn forget(&self) {
        // The last camera of the accessory: the hub's pairing goes too (best
        // effort, and never for long: the owner's removal waits on it).
        if self.state.device.cameras.load(Ordering::SeqCst) <= 1
            && tokio::time::timeout(FORGET_FOR, self.state.device.unpair()).await.is_err()
        {
            warn!("the HomeKit accessory didn't answer the pairing's removal in time");
        }
    }

    async fn close(&self) {
        if self.state.device.cameras.load(Ordering::SeqCst) <= 1 {
            self.state.device.close().await;
        }
    }
}

/// A camera's events from its accessory's connection.
struct Watch {
    rx: tokio::sync::broadcast::Receiver<Vec<crate::accessories::CharValue>>,
    closed: std::pin::Pin<Box<dyn std::future::Future<Output = String> + Send>>,
    aid: u64,
    motion: Option<u64>,
    ring: Option<u64>,
    moving: bool,
    ring_until: Option<Instant>,
    tick: tokio::time::Interval,
    started: bool,
}

impl Watch {
    fn current(&self) -> BTreeSet<Detection> {
        let mut s = BTreeSet::new();
        if self.moving {
            s.insert(Detection::Motion);
        }
        if self.ring_until.is_some_and(|u| u > Instant::now()) {
            s.insert(Detection::Visitor);
        }
        s
    }

    async fn next(&mut self) -> Option<DriverEvent> {
        if !self.started {
            self.started = true;
            return Some(DriverEvent::Detections(self.current()));
        }
        loop {
            tokio::select! {
                why = &mut self.closed => {
                    info!(aid = self.aid, "HomeKit events ended: {why}");
                    return None;
                }
                r = self.rx.recv() => match r {
                    Ok(values) => {
                        let before = self.current();
                        for v in values.into_iter().filter(|v| v.aid == self.aid) {
                            if Some(v.iid) == self.motion {
                                self.moving = v.value.as_ref().is_some_and(|x| x.as_bool() == Some(true) || x.as_u64() == Some(1));
                            } else if Some(v.iid) == self.ring && v.value.as_ref().is_some_and(|x| !x.is_null()) {
                                self.ring_until = Some(Instant::now() + RING_FOR);
                            }
                        }
                        let now = self.current();
                        if now != before {
                            return Some(DriverEvent::Detections(now));
                        }
                    }
                    Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return None,
                },
                _ = self.tick.tick() => {
                    if self.ring_until.is_some_and(|u| u <= Instant::now()) {
                        self.ring_until = None;
                        return Some(DriverEvent::Detections(self.current()));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_ids() {
        assert_eq!(host_port("10.0.0.5").unwrap(), ("10.0.0.5".into(), None));
        assert_eq!(host_port(" 10.0.0.5:51826 ").unwrap(), ("10.0.0.5".into(), Some(51826)));
        assert_eq!(host_port("cam.local").unwrap(), ("cam.local".into(), None));
        assert!(host_port("rtsp://x").is_err());
        assert!(host_port("h:port").is_err());
        assert_eq!(accessory_id("0e:12:a7:c3:55:f0").as_deref(), Some("0E:12:A7:C3:55:F0"));
        assert_eq!(accessory_id("admin"), None);
        assert_eq!(accessory_id("0E:12:A7:C3:55"), None);
    }

    #[test]
    fn what_a_camera_keeps() {
        let s = Saved {
            id: "0E:12:A7:C3:55:F0".into(),
            port: 51826,
            aid: 1,
            streams: 2,
        };
        assert_eq!(Saved::from_json(&s.to_json()), Some(s));
        assert_eq!(Saved::from_json(&json!({ "id": "x" })), None);
    }
}
