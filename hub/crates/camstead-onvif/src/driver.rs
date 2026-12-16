//! The hub's driver for ONVIF cameras (Profile S and T): any brand that
//! speaks ONVIF works without code of its own (ADR 0020, ADR 0051).
//!
//! Adding one: find its device service (from WS-Discovery, or by trying the
//! usual ports), read the camera's clock, log in, read who it is, its
//! profiles (Media 2 when the camera has it, else Media 1; the largest
//! H.264 one is main, the smallest sub), their RTSP addresses, its snapshot
//! address, PTZ (presets, home), event topics, the talk back-channel and
//! whether an H.265 encoder can switch to H.264. All of that is kept in
//! `extra`, so a restart rebuilds the driver without asking again.
//!
//! A refused login is never tried again in a loop: Hikvision and Dahua
//! lock the hub's address out after a few. The driver answers
//! `AuthFailed` without calling for [`REFUSED_HOLD`], and a new password
//! makes a new driver.

use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use camstead_core::api::{Capabilities, Detection, PtzCaps, PtzRequest, StreamId};
use camstead_core::codec::{CameraCodec, H264, VideoEncoder};
use camstead_core::detection::Level;
use camstead_core::driver::{
    CameraDriver, ConnectRequest, Discovered, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource, TalkSink,
};
use camstead_core::ptz::{GuardPatch, PtzGuard, PtzPreset, PtzPresets};
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::time::Instant;
use tracing::{debug, info, warn};

use crate::device::{self, rehome};
use crate::events::{self, Activity};
use crate::media::{self, Profile, Version};
use crate::ptz;
use crate::soap::{Client, SoapError};

pub const BRAND: &str = "onvif";

/// Where ONVIF device services usually are, tried in turn for an address
/// without discovery: 80 (most), 8000 (Reolink), 8080, 8899 (Xiongmai and
/// its white labels), 2020 (Tapo), 5000, 888 (Foscam).
const DEVICE_PATHS: &[&str] = &[
    "http://{host}/onvif/device_service",
    "http://{host}:8000/onvif/device_service",
    "http://{host}:8080/onvif/device_service",
    "http://{host}:8899/onvif/device_service",
    "http://{host}:2020/onvif/device_service",
    "http://{host}:5000/onvif/device_service",
    "http://{host}:888/onvif/device_service",
];

/// The longest the snapshot check at setup may take.
const SNAPSHOT_CHECK: Duration = Duration::from_secs(12);
/// The longest the talk back-channel check at setup may take.
const TALK_CHECK: Duration = Duration::from_secs(8);
/// After a refused login, how long the driver doesn't log in again.
pub const REFUSED_HOLD: Duration = Duration::from_secs(10 * 60);
/// A clock that moved by more than this since it was read is worth one
/// more try after a refusal (the token was signed with the old one).
const CLOCK_MOVED: chrono::TimeDelta = chrono::TimeDelta::seconds(5);
/// Reads after a preset write, half a second apart, until it shows.
const READ_BACKS: usize = 8;

/// What's kept with the camera (`DriverInfo::extra`).
#[derive(Debug, Clone, Default, PartialEq)]
struct Saved {
    device: String,
    media: Option<String>,
    /// `media` is a Media 2 service.
    media2: bool,
    /// The camera's Media 2 service, when it has one: its encoders show
    /// H.265 where Media 1's don't, so codec reads and switches go there.
    media2_url: Option<String>,
    ptz: Option<String>,
    events: Option<String>,
    main_profile: String,
    sub_profile: Option<String>,
    main_url: String,
    sub_url: Option<String>,
    snapshot: Option<String>,
    /// How many presets the camera keeps (0: none).
    max_presets: u16,
    /// It has a home position (the hub's guard).
    home: bool,
}

impl Saved {
    fn version(&self) -> Version {
        if self.media2 { Version::V2 } else { Version::V1 }
    }

    /// Where codecs are read and switched: Media 2 when the camera has it,
    /// else the service it streams from.
    fn codec_media(&self) -> Option<(String, Version)> {
        match (&self.media2_url, &self.media) {
            (Some(url), _) => Some((url.clone(), Version::V2)),
            (None, Some(url)) => Some((url.clone(), self.version())),
            (None, None) => None,
        }
    }

    fn to_json(&self) -> Value {
        let mut v = json!({
            "device": self.device, "media": self.media, "ptz": self.ptz, "events": self.events,
            "mainProfile": self.main_profile, "mainUrl": self.main_url, "subUrl": self.sub_url,
            "snapshot": self.snapshot,
        });
        // Left out when they say nothing: what older hubs kept stays the same.
        if self.media2 {
            v["media2"] = json!(true);
        }
        if let Some(url) = &self.media2_url {
            v["media2Url"] = json!(url);
        }
        if let Some(sub) = &self.sub_profile {
            v["subProfile"] = json!(sub);
        }
        if self.max_presets > 0 {
            v["maxPresets"] = json!(self.max_presets);
        }
        if self.home {
            v["home"] = json!(true);
        }
        v
    }

    fn from_json(v: &Value) -> Option<Self> {
        let s = |k: &str| v[k].as_str().map(str::to_string);
        Some(Self {
            device: s("device")?,
            media: s("media"),
            media2: v["media2"].as_bool().unwrap_or(false),
            media2_url: s("media2Url"),
            ptz: s("ptz"),
            events: s("events"),
            main_profile: s("mainProfile")?,
            sub_profile: s("subProfile"),
            main_url: s("mainUrl")?,
            sub_url: s("subUrl"),
            snapshot: s("snapshot"),
            max_presets: v["maxPresets"].as_u64().and_then(|n| u16::try_from(n).ok()).unwrap_or(0),
            home: v["home"].as_bool().unwrap_or(false),
        })
    }
}

/// The SOAP client with what keeps it from locking the camera out: its
/// clock read before the first signed call, and the time of the last
/// refused login.
struct Session {
    client: Client,
    device: String,
    refused: Mutex<Option<Instant>>,
    /// The camera's clock was read (a restored driver reads it before its
    /// first call: a token signed with ours would be a failed login).
    synced: AtomicBool,
}

impl Session {
    fn new(client: Client, device: &str, synced: bool) -> Self {
        Self {
            client,
            device: device.to_string(),
            refused: Mutex::new(None),
            synced: AtomicBool::new(synced),
        }
    }

    /// Refused within [`REFUSED_HOLD`]: answered without calling.
    fn held(&self) -> Result<(), SoapError> {
        match *self.refused.lock().expect("poisoned") {
            Some(at) if at.elapsed() < REFUSED_HOLD => Err(SoapError::NotAuthorized),
            _ => Ok(()),
        }
    }

    /// Not held, and signing with the camera's clock.
    async fn ready(&self) -> Result<(), SoapError> {
        self.held()?;
        if !self.synced.swap(true, Ordering::SeqCst) {
            // No login needed; a camera that doesn't answer it signs with ours.
            let _ = self.client.sync_clock(&self.device).await;
        }
        Ok(())
    }

    fn refuse(&self) {
        warn!(
            "ONVIF login refused; not logging in again for {} minutes",
            REFUSED_HOLD.as_secs() / 60
        );
        *self.refused.lock().expect("poisoned") = Some(Instant::now());
    }

    /// A read: refused once means refused, unless the camera's clock moved
    /// since it was read (then one more try, signed with the new one).
    async fn call(&self, url: &str, body: &str) -> Result<String, SoapError> {
        self.call_with(url, body, None, None).await
    }

    async fn call_with(&self, url: &str, body: &str, action: Option<&str>, wait: Option<Duration>) -> Result<String, SoapError> {
        self.ready().await?;
        let once = || async {
            match (action, wait) {
                (None, None) => self.client.call(url, body).await,
                (action, wait) => {
                    self.client
                        .call_with(url, body, action, wait.unwrap_or(Duration::from_secs(15)))
                        .await
                }
            }
        };
        match once().await {
            Err(SoapError::NotAuthorized) => {
                let before = self.client.clock_offset();
                let moved = self.client.sync_clock(&self.device).await.is_ok() && (self.client.clock_offset() - before).abs() > CLOCK_MOVED;
                if moved && let Ok(answer) = once().await {
                    return Ok(answer);
                }
                self.refuse();
                Err(SoapError::NotAuthorized)
            }
            r => r,
        }
    }

    /// A write: a refusal there is this login's rights, not its password
    /// (an Operator can't change the encoder), so it holds nothing back.
    async fn write(&self, url: &str, body: &str) -> Result<String, DriverError> {
        self.ready().await?;
        match self.client.call(url, body).await {
            Err(SoapError::NotAuthorized) => Err(DriverError::Unsupported("this camera login can't change that".into())),
            r => r.map_err(DriverError::from),
        }
    }
}

#[derive(Default)]
pub struct OnvifFactory {
    /// Device services seen by discovery or a probe, by host.
    seen: Mutex<HashMap<String, String>>,
}

impl OnvifFactory {
    pub fn new() -> Self {
        Self::default()
    }

    /// The device service for `host` (`host` or `host:port`): seen before,
    /// else the first usual address that answers (a clock without a login,
    /// or a refusal that proves the service is there).
    async fn device_url(&self, host: &str) -> Option<String> {
        if let Some(url) = self.seen.lock().expect("poisoned").get(host).cloned() {
            return Some(url);
        }
        let candidates: Vec<String> = if host.contains(':') {
            vec![format!("http://{host}/onvif/device_service")]
        } else {
            DEVICE_PATHS.iter().map(|p| p.replace("{host}", host)).collect()
        };
        let client = Client::new("", "").ok()?;
        let tries = candidates.into_iter().map(|url| {
            let client = &client;
            async move {
                match client.sync_clock(&url).await {
                    Ok(()) | Err(SoapError::NotAuthorized) => Some(url),
                    Err(_) => None,
                }
            }
        });
        let url = futures::future::join_all(tries).await.into_iter().flatten().next()?;
        self.seen.lock().expect("poisoned").insert(host.to_string(), url.clone());
        Some(url)
    }
}

/// `host` without a port (what the hub stores and shows).
fn bare_host(host: &str) -> &str {
    host.rsplit_once(':').map_or(host, |(h, _)| h)
}

#[async_trait]
impl DriverFactory for OnvifFactory {
    fn brand(&self) -> &'static str {
        BRAND
    }

    /// WS-Discovery's scopes name the maker and model; no call to the
    /// cameras themselves, which would count as a failed login on some.
    async fn discover(&self, lan: &[std::net::IpAddr]) -> Vec<Discovered> {
        let found = crate::discovery::search(&crate::discovery::targets(lan), Duration::from_secs(2)).await;
        let mut seen = self.seen.lock().expect("poisoned");
        found
            .into_iter()
            .map(|f| {
                seen.insert(f.host.clone(), rehome(&f.device_url, &f.host));
                let model = f.label();
                Discovered {
                    host: f.host,
                    name: f.name,
                    model,
                    id: None,
                    paired: None,
                }
            })
            .collect()
    }

    async fn probe(&self, host: &str) -> bool {
        // Past `sync_clock`'s 6 s: a busy camera's first answer is slow.
        tokio::time::timeout(Duration::from_secs(8), self.device_url(host))
            .await
            .ok()
            .flatten()
            .is_some()
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let device = self
            .device_url(&req.host)
            .await
            .ok_or_else(|| DriverError::Offline("no ONVIF service at this address".into()))?;
        let host = bare_host(&req.host).to_string();
        let client = Client::new(&req.username, &req.password).map_err(DriverError::from)?;
        // A camera that wants a login even for its clock signs without it.
        match client.sync_clock(&device).await {
            Ok(()) | Err(SoapError::NotAuthorized) => {}
            Err(e) => return Err(e.into()),
        }
        let session = Session::new(client, &device, true);
        let fallback = req.options[camstead_rtsp::SNAPSHOT_URL].as_str();
        let (saved, info) = read_camera(&session, &host, &device, fallback).await?;
        let driver = OnvifCamera::with_session(&host, session, saved);
        Ok((Arc::new(driver), info))
    }

    fn restore(&self, host: &str, username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let saved = Saved::from_json(extra).ok_or_else(|| DriverError::InvalidSetting("ONVIF details missing".into()))?;
        Ok(Arc::new(OnvifCamera::new(host, username, password, saved)?))
    }
}

/// The media service the hub streams from, with its profiles, and the
/// Media 2 service with its own when the camera has one (codecs).
struct Chosen {
    version: Version,
    url: String,
    profiles: Vec<Profile>,
    media2: Option<(String, Vec<Profile>)>,
}

/// Media 2 when the camera has it and lists a stream there (H.265 encoders
/// show only there on most, and some give no snapshot address through
/// Media 1), else Media 1.
async fn choose_media(session: &Session, services: &device::Services, host: &str) -> Result<Chosen, DriverError> {
    let mut media2 = None;
    let order = [(Version::V2, &services.media2), (Version::V1, &services.media)];
    let mut last_err = None;
    for (version, url) in order {
        let Some(url) = url.as_deref().map(|u| rehome(u, host)) else {
            continue;
        };
        match media::profiles(&session.client, &url, version).await {
            Ok(p) => {
                if version == Version::V2 {
                    media2 = Some((url.clone(), p.clone()));
                }
                if media::pick(&p).is_some() {
                    return Ok(Chosen {
                        version,
                        url,
                        profiles: p,
                        media2,
                    });
                }
            }
            Err(SoapError::NotAuthorized) => return Err(DriverError::AuthFailed),
            Err(e) => {
                debug!(version = ?version, error = %e, "ONVIF media service unread");
                last_err = Some(e);
            }
        }
    }
    Err(match last_err {
        Some(SoapError::Unreachable(m)) => DriverError::Offline(m),
        _ if services.media.is_none() && services.media2.is_none() => {
            DriverError::Unsupported("this camera has no ONVIF media service".into())
        }
        _ => DriverError::Unsupported("no H.264 or H.265 stream".into()),
    })
}

/// Whether `manufacturer` is `word` or begins with `word` at a word boundary
/// (`"Foscam Digital Technologies"`, not `"Foscamera"`).
fn matches_brand(manufacturer: &str, word: &str) -> bool {
    let (m, w) = (manufacturer.trim().to_ascii_lowercase(), word.to_ascii_lowercase());
    !w.is_empty()
        && (m == w
            || m.strip_prefix(&w)
                .is_some_and(|rest| rest.starts_with(|c: char| !c.is_ascii_alphanumeric())))
}

/// A brand preset's picture address for `who` at `host`, when ONVIF device
/// info names a maker with one in the catalog (ADR 0052).
fn preset_snapshot(who: &device::DeviceInfo, host: &str) -> Option<String> {
    let catalog = camstead_presets::catalog();
    let onvif: Vec<String> = [who.manufacturer.as_deref(), who.model.as_deref()]
        .into_iter()
        .flatten()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .collect();
    if onvif.is_empty() {
        return None;
    }
    let f = camstead_presets::Fingerprint {
        host: host.to_string(),
        onvif,
        ..Default::default()
    };
    let preset = camstead_presets::suggest(catalog, &f).map(|s| s.preset).or_else(|| {
        let m = who.manufacturer.as_deref()?;
        catalog.presets.iter().find(|p| {
            p.listed()
                && p.kind != camstead_core::catalog::PresetKind::Recorder
                && p.snapshot.is_some()
                && std::iter::once(&p.brand).chain(p.aliases.iter()).any(|b| matches_brand(m, b))
        })
    })?;
    let template = preset.snapshot.as_deref()?;
    let port = preset.rtsp.as_ref().and_then(|r| r.ports.first().copied()).unwrap_or(554);
    camstead_presets::template::fill(template, &camstead_presets::template::Vars { host, port, channel: 1 }).ok()
}

/// Everything the hub keeps of the camera, read from it: at setup, and
/// again after a codec switch.
async fn read_camera(
    session: &Session,
    host: &str,
    device_url: &str,
    fallback_snapshot: Option<&str>,
) -> Result<(Saved, DriverInfo), DriverError> {
    let client = &session.client;
    // One ONVIF call at a time: many cameras answer them in turn, so
    // calls sent together wait on each other and time out (and Tapo
    // refuses calls sent together).
    let who = device::info(client, device_url).await.map_err(DriverError::from)?;
    let services = device::services(client, device_url).await.map_err(DriverError::from)?;
    let chosen = choose_media(session, &services, host).await?;
    let (version, media_url) = (chosen.version, chosen.url.clone());
    let (main, sub) = media::pick(&chosen.profiles).ok_or_else(|| DriverError::Unsupported("no H.264 or H.265 stream".into()))?;
    let main_url = rehome(
        &media::stream_uri(client, &media_url, &main.token, version)
            .await
            .map_err(DriverError::from)?,
        host,
    );
    let sub_url = match &sub {
        Some(p) => Some(rehome(
            &media::stream_uri(client, &media_url, &p.token, version)
                .await
                .map_err(DriverError::from)?,
            host,
        )),
        None => None,
    };
    let snapshot_url = media::snapshot_uri(client, &media_url, &sub.as_ref().unwrap_or(&main).token, version)
        .await
        .ok()
        .map(|u| rehome(&u, host));
    let fallback_snapshot = fallback_snapshot.map(str::to_string).or_else(|| preset_snapshot(&who, host));
    let ptz_url = services.ptz.as_deref().map(|u| rehome(u, host));
    // Tried even when the camera says it has no pull point (Axis, Bosch do).
    let events_url = services.events.as_deref().map(|u| rehome(u, host));
    let (user, password) = client.credentials();
    // The snapshot comes from the camera's web server and talk from its
    // RTSP server, not its ONVIF one: checked while the ONVIF calls run.
    // Without `GetSnapshotUri`, try the brand preset's picture address once.
    let snapshot = async {
        match snapshot_url {
            Some(url) => checked_snapshot(client, url).await,
            None => match fallback_snapshot {
                Some(url) => crate::snapshot::checked_preset(&url, user, password).await,
                None => None,
            },
        }
    };
    let talk_url = sub_url.clone().unwrap_or_else(|| main_url.clone());
    let talk = async {
        tokio::time::timeout(TALK_CHECK, camstead_rtsp::talk::RtspTalk::supported(&talk_url, user, password))
            .await
            .is_ok_and(|r| r.unwrap_or(false))
    };
    let onvif = async {
        let node = match (&ptz_url, main.ptz) {
            (Some(url), true) => match ptz::node(client, url).await {
                Ok(n) => Some(n).filter(|n| n.caps.pan || n.caps.tilt || n.caps.zoom),
                // The profile has a PTZ configuration; only the axes are
                // unknown while the camera is too busy to say. A button
                // that doesn't move beats no PTZ for good.
                Err(e) => {
                    warn!(error = %e, "ONVIF PTZ nodes unread; assuming pan and tilt");
                    Some(ptz::Node {
                        caps: PtzCaps {
                            pan: true,
                            tilt: true,
                            ..Default::default()
                        },
                        ..Default::default()
                    })
                }
            },
            _ => None,
        };
        let detections = match &events_url {
            Some(url) => event_kinds(client, url, host).await,
            None => None,
        };
        // Codecs as Media 2 shows them, where the camera has it.
        let switch = match &chosen.media2 {
            Some((url, profiles)) => codec_switchable(client, url, profiles, Version::V2).await,
            None => codec_switchable(client, &media_url, &chosen.profiles, version).await,
        };
        (node, detections, switch)
    };
    let (snapshot, talk, (node, detections, codec_switch)) = tokio::join!(snapshot, talk, onvif);
    let saved = Saved {
        device: device_url.to_string(),
        media: Some(media_url),
        media2: version == Version::V2,
        media2_url: chosen.media2.as_ref().map(|(url, _)| url.clone()),
        ptz: ptz_url.filter(|_| node.is_some()),
        events: events_url.filter(|_| detections.is_some()),
        main_profile: main.token.clone(),
        sub_profile: sub.as_ref().map(|s| s.token.clone()),
        main_url,
        sub_url,
        snapshot,
        max_presets: node.as_ref().map_or(0, |n| n.max_presets),
        home: node.as_ref().is_some_and(|n| n.home),
    };
    let mut streams = vec![main.info(StreamId::Main)];
    if let Some(s) = &sub {
        streams.push(s.info(StreamId::Sub));
    }
    let caps = Capabilities {
        ptz: node.map(|n| n.caps),
        snapshot: saved.snapshot.is_some(),
        talk,
        detections: detections.unwrap_or_default(),
        codec_switch,
        ..Default::default()
    };
    let maker = who.manufacturer.as_deref().and_then(crate::discovery::maker_name);
    info!(model = ?who.model, manufacturer = ?who.manufacturer, media = ?version, "ONVIF camera connected");
    let info = DriverInfo {
        name: who.model.clone().unwrap_or_else(|| "ONVIF camera".into()),
        model: crate::discovery::label(maker.as_deref(), who.model.as_deref()),
        firmware: who.firmware,
        serial: who.serial,
        capabilities: caps,
        streams,
        channel: None,
        extra: saved.to_json(),
        factory_login: false,
    };
    Ok((saved, info))
}

/// An H.265 encoder that takes H.264: the camera offers it, and the hub
/// can switch (one options call for the first such encoder).
async fn codec_switchable(client: &Client, media_url: &str, profiles: &[Profile], version: Version) -> bool {
    let Some(p) = profiles.iter().find(|p| p.is_h265() && p.encoder.is_some()) else {
        return false;
    };
    match media::options(client, media_url, p, version).await {
        Ok(opts) => opts.iter().any(|o| o.encoding == "H264"),
        Err(e) => {
            debug!(error = %e, "ONVIF encoder options unread");
            false
        }
    }
}

/// The snapshot address if one picture comes back (where it came from, past
/// any redirect). A camera that answers wrongly (refused login, not a JPEG)
/// loses it; a slow one keeps it.
async fn checked_snapshot(client: &Client, url: String) -> Option<String> {
    let (u, p) = client.credentials();
    match tokio::time::timeout(SNAPSHOT_CHECK, crate::snapshot::fetch(client.http(), &url, u, p)).await {
        Ok(Ok(shot)) => Some(shot.from),
        Ok(Err(DriverError::Offline(why))) => {
            warn!(%why, "ONVIF snapshot slow at setup; keeping it");
            Some(url)
        }
        Err(_) => {
            warn!("ONVIF snapshot slow at setup; keeping it");
            Some(url)
        }
        Ok(Err(e)) => {
            warn!(error = %e, "ONVIF snapshot doesn't work; leaving it off");
            None
        }
    }
}

/// The kinds the camera reports, or none without a pull point: the topics
/// it lists (`GetEventProperties`), and those the first pull names (cameras
/// send each state as a subscription starts).
async fn event_kinds(client: &Client, events_url: &str, host: &str) -> Option<Vec<Detection>> {
    let listed = match client.call(events_url, &events::event_properties_body()).await {
        Ok(xml) => events::parse_event_kinds(&xml).unwrap_or_default(),
        Err(_) => BTreeSet::new(),
    };
    let sub = match events::subscribe(client, events_url, host).await {
        Ok(s) => s,
        Err(e) => {
            debug!(error = %e, "ONVIF pull point refused; no events");
            return None;
        }
    };
    let mut a = Activity::default();
    if let Ok(messages) = sub.pull(client, events::FIRST_PULL_WAIT).await {
        a.apply(&messages, Instant::now());
    }
    sub.unsubscribe(client).await;
    let mut kinds: BTreeSet<Detection> = a.kinds();
    kinds.extend(listed);
    // Events but no topic named yet: at least motion.
    if kinds.is_empty() {
        kinds.insert(Detection::Motion);
    }
    Some(kinds.into_iter().collect())
}

pub struct OnvifCamera {
    host: String,
    session: Arc<Session>,
    saved: Mutex<Saved>,
    /// Preset numbers to the camera's tokens, from the last list.
    presets: Mutex<HashMap<u32, String>>,
    /// Read the camera again at the next `refresh_info` (after a switch).
    reread: AtomicBool,
    /// When the snapshot address last refused the login.
    snapshot_refused: Mutex<Option<Instant>>,
}

impl OnvifCamera {
    fn new(host: &str, username: &str, password: &str, saved: Saved) -> Result<Self, DriverError> {
        let client = Client::new(username, password).map_err(DriverError::from)?;
        let device = saved.device.clone();
        Ok(Self::with_session(host, Session::new(client, &device, false), saved))
    }

    fn with_session(host: &str, session: Session, saved: Saved) -> Self {
        Self {
            host: host.to_string(),
            session: Arc::new(session),
            saved: Mutex::new(saved),
            presets: Mutex::new(HashMap::new()),
            reread: AtomicBool::new(false),
            snapshot_refused: Mutex::new(None),
        }
    }

    fn saved(&self) -> Saved {
        self.saved.lock().expect("poisoned").clone()
    }

    async fn call(&self, url: &str, body: &str) -> Result<String, DriverError> {
        self.session.call(url, body).await.map_err(DriverError::from)
    }

    fn ptz_url(&self) -> Result<(String, String), DriverError> {
        let s = self.saved();
        let url = s.ptz.ok_or_else(|| DriverError::Unsupported("this camera can't move".into()))?;
        Ok((url, s.main_profile))
    }

    /// The camera's presets, and the numbers for their tokens kept.
    async fn read_presets(&self) -> Result<Vec<ptz::Preset>, DriverError> {
        let (url, profile) = self.ptz_url()?;
        let list = ptz::parse_presets(&self.call(&url, &ptz::presets_body(&profile)).await?).map_err(DriverError::from)?;
        let mut map = self.presets.lock().expect("poisoned");
        map.clear();
        map.extend(list.iter().map(|p| (ptz::preset_id(&p.token), p.token.clone())));
        Ok(list)
    }

    /// The token for preset `id`: the last list's, else a fresh one's, else
    /// the number itself (a camera whose tokens are numbers).
    async fn preset_token(&self, id: u32) -> Result<String, DriverError> {
        if let Some(t) = self.presets.lock().expect("poisoned").get(&id).cloned() {
            return Ok(t);
        }
        if let Ok(list) = self.read_presets().await
            && let Some(p) = list.iter().find(|p| ptz::preset_id(&p.token) == id)
        {
            return Ok(p.token.clone());
        }
        if id < 0x8000_0000 {
            return Ok(id.to_string());
        }
        Err(DriverError::InvalidSetting("no such preset".into()))
    }

    fn preset_list(&self, list: &[ptz::Preset]) -> PtzPresets {
        let max = self.saved().max_presets;
        PtzPresets {
            presets: list
                .iter()
                .map(|p| PtzPreset {
                    id: ptz::preset_id(&p.token),
                    name: p.name.clone(),
                })
                .collect(),
            max_presets: if max > 0 {
                max
            } else {
                u16::try_from(list.len()).unwrap_or(u16::MAX)
            },
            max_name_length: ptz::MAX_NAME,
        }
    }

    /// Reads the presets until `done` says the write shows (a camera lists
    /// a new one a moment after it answers).
    async fn presets_until(&self, done: impl Fn(&[ptz::Preset]) -> bool) -> Result<Vec<ptz::Preset>, DriverError> {
        let mut list = self.read_presets().await?;
        for _ in 1..READ_BACKS {
            if done(&list) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
            list = self.read_presets().await?;
        }
        Ok(list)
    }

    /// Waits until the camera stops moving (or 15 s), for a write that
    /// saves where it points.
    async fn wait_still(&self) {
        let Ok((url, profile)) = self.ptz_url() else { return };
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut still = 0;
        tokio::time::sleep(Duration::from_millis(500)).await;
        while Instant::now() < deadline {
            match self.call(&url, &ptz::status_body(&profile)).await.ok().map(|x| ptz::parse_idle(&x)) {
                Some(Ok(Some(true))) => {
                    still += 1;
                    if still >= 2 {
                        return;
                    }
                }
                Some(Ok(Some(false))) => still = 0,
                // No status: a fixed wait.
                _ => {
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
    }

    fn guard(&self) -> Result<PtzGuard, DriverError> {
        if !self.saved().home {
            return Err(DriverError::Unsupported("PTZ guard".into()));
        }
        // A home position: there to go to and to set; ONVIF has no return
        // by itself (`returnAfter` 0 to 0, `contracts/hub-api.md`).
        Ok(PtzGuard {
            revision: String::new(),
            enabled: false,
            set: true,
            return_after: Level { value: 0, min: 0, max: 0 },
        }
        .sealed())
    }

    /// The camera's video encoders as the hub's API shows them.
    async fn read_codec(&self) -> Result<(CameraCodec, Vec<Profile>), DriverError> {
        self.session.ready().await.map_err(DriverError::from)?;
        let saved = self.saved();
        let (url, version) = saved.codec_media().ok_or_else(|| DriverError::Unsupported("video codec".into()))?;
        let profiles =
            media::parse_profiles(&self.call(&url, &media::profiles_body(version)).await?, version).map_err(DriverError::from)?;
        // One entry per encoder (profiles can share one).
        let mut seen = BTreeSet::new();
        let mut encoders = Vec::new();
        let mut can_switch = false;
        let mut sorted: Vec<&Profile> = profiles.iter().collect();
        sorted.sort_by_key(|p| std::cmp::Reverse(p.pixels()));
        for p in sorted {
            let key = p.encoder.as_ref().map_or_else(|| p.token.clone(), |e| e.token.clone());
            if !seen.insert(key) {
                continue;
            }
            let codecs = if p.is_h265() {
                let opts = media::options(&self.session.client, &url, p, version).await.unwrap_or_default();
                can_switch |= opts.iter().any(|o| o.encoding == "H264");
                opts.iter().map(|o| media::wire_codec(&o.encoding)).collect()
            } else {
                Vec::new()
            };
            let stream = if p.token == saved.main_profile {
                Some(StreamId::Main)
            } else if saved.sub_profile.as_deref() == Some(&p.token) {
                Some(StreamId::Sub)
            } else {
                None
            };
            encoders.push(VideoEncoder {
                codec: media::wire_codec(&p.encoding),
                width: p.width,
                height: p.height,
                fps: p.fps,
                codecs,
                stream,
            });
        }
        Ok((CameraCodec { encoders, can_switch }, profiles))
    }
}

#[async_trait]
impl CameraDriver for OnvifCamera {
    fn host(&self) -> &str {
        &self.host
    }

    fn stream_source(&self, stream: StreamId) -> StreamSource {
        let saved = self.saved.lock().expect("poisoned");
        let url = match (stream, &saved.sub_url) {
            (StreamId::Sub, Some(sub)) => sub.clone(),
            _ => saved.main_url.clone(),
        };
        let (username, password) = self.session.client.credentials();
        StreamSource {
            url,
            username: username.to_string(),
            password: password.to_string(),
        }
    }

    async fn refresh_info(&self) -> Result<Option<DriverInfo>, DriverError> {
        if !self.reread.swap(false, Ordering::SeqCst) {
            return Ok(None);
        }
        let prev = self.saved();
        let (saved, info) = read_camera(&self.session, &self.host, &prev.device, prev.snapshot.as_deref()).await?;
        *self.saved.lock().expect("poisoned") = saved;
        Ok(Some(info))
    }

    async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        let url = self
            .saved()
            .snapshot
            .ok_or_else(|| DriverError::Unsupported("this camera has no snapshot address".into()))?;
        self.session.held().map_err(DriverError::from)?;
        if matches!(*self.snapshot_refused.lock().expect("poisoned"), Some(at) if at.elapsed() < REFUSED_HOLD) {
            return Err(DriverError::AuthFailed);
        }
        let (u, p) = self.session.client.credentials();
        let filled = camstead_rtsp::link::fill_login(&url, u, p);
        let shot = crate::snapshot::fetch(self.session.client.http(), &filled, u, p).await;
        if matches!(shot, Err(DriverError::AuthFailed)) {
            // Its web server refused the login: not again for a while.
            *self.snapshot_refused.lock().expect("poisoned") = Some(Instant::now());
        }
        shot.map(|s| s.jpeg)
    }

    async fn ptz(&self, req: &PtzRequest) -> Result<(), DriverError> {
        let (url, profile) = self.ptz_url()?;
        let body = match req {
            PtzRequest::Move { direction, speed } => ptz::continuous_move_body(&profile, ptz::velocity(*direction, *speed)),
            PtzRequest::Stop => ptz::stop_body(&profile),
            PtzRequest::Preset { preset } => ptz::goto_preset_body(&profile, &self.preset_token(*preset).await?),
            PtzRequest::Guard if self.saved().home => ptz::goto_home_body(&profile),
            PtzRequest::Guard => return Err(DriverError::Unsupported("this camera has no home position".into())),
        };
        self.call(&url, &body).await.map(|_| ())
    }

    async fn ptz_presets(&self) -> Result<PtzPresets, DriverError> {
        let list = self.read_presets().await?;
        Ok(self.preset_list(&list))
    }

    async fn save_ptz_preset(&self, name: &str) -> Result<PtzPreset, DriverError> {
        let (url, profile) = self.ptz_url()?;
        let before = self.read_presets().await?;
        let shown = self.preset_list(&before);
        let name = shown.name(name)?;
        if shown.full() {
            return Err(DriverError::InvalidSetting("the camera keeps no more presets".into()));
        }
        let token = match self.session.write(&url, &ptz::set_preset_body(&profile, &name, None)).await {
            Ok(xml) => ptz::parse_preset_token(&xml).map_err(DriverError::from)?,
            // Some cameras make no token themselves: the lowest free number.
            Err(DriverError::Other(why)) => {
                let token = ptz::free_token(&before, shown.max_presets).ok_or(DriverError::Other(why))?;
                let xml = self
                    .session
                    .write(&url, &ptz::set_preset_body(&profile, &name, Some(&token)))
                    .await?;
                ptz::parse_preset_token(&xml).unwrap_or(token)
            }
            Err(e) => return Err(e),
        };
        let list = self.presets_until(|l| l.iter().any(|p| p.token == token)).await?;
        let p = list
            .iter()
            .find(|p| p.token == token)
            .ok_or_else(|| DriverError::Other("the camera didn't keep the preset".into()))?;
        Ok(PtzPreset {
            id: ptz::preset_id(&p.token),
            name: p.name.clone(),
        })
    }

    async fn rename_ptz_preset(&self, id: u32, name: &str) -> Result<PtzPreset, DriverError> {
        let (url, profile) = self.ptz_url()?;
        let list = self.read_presets().await?;
        let name = self.preset_list(&list).name(name)?;
        let token = list
            .iter()
            .find(|p| ptz::preset_id(&p.token) == id)
            .map(|p| p.token.clone())
            .ok_or_else(|| DriverError::InvalidSetting("no such preset".into()))?;
        // `SetPreset` saves where the camera points: turn to it first.
        self.call(&url, &ptz::goto_preset_body(&profile, &token)).await?;
        self.wait_still().await;
        self.session
            .write(&url, &ptz::set_preset_body(&profile, &name, Some(&token)))
            .await?;
        let list = self.presets_until(|l| l.iter().any(|p| p.token == token && p.name == name)).await?;
        let p = list
            .iter()
            .find(|p| p.token == token)
            .ok_or_else(|| DriverError::Other("the camera lost the preset".into()))?;
        Ok(PtzPreset { id, name: p.name.clone() })
    }

    async fn delete_ptz_preset(&self, id: u32) -> Result<(), DriverError> {
        let (url, profile) = self.ptz_url()?;
        let token = self.preset_token(id).await?;
        self.session.write(&url, &ptz::remove_preset_body(&profile, &token)).await?;
        let list = self.presets_until(|l| !l.iter().any(|p| p.token == token)).await?;
        if list.iter().any(|p| p.token == token) {
            return Err(DriverError::Other("the camera kept the preset".into()));
        }
        Ok(())
    }

    async fn ptz_guard(&self) -> Result<PtzGuard, DriverError> {
        self.guard()
    }

    async fn set_ptz_guard(&self, patch: &GuardPatch) -> Result<PtzGuard, DriverError> {
        let guard = self.guard()?;
        guard.check(patch)?;
        if patch.enabled == Some(true) {
            return Err(DriverError::InvalidSetting("this camera doesn't go back by itself".into()));
        }
        if patch.set_here {
            let (url, profile) = self.ptz_url()?;
            self.session.write(&url, &ptz::set_home_body(&profile)).await?;
        }
        self.guard()
    }

    async fn open_talk(&self) -> Result<Box<dyn TalkSink>, DriverError> {
        let url = {
            let s = self.saved.lock().expect("poisoned");
            s.sub_url.clone().unwrap_or_else(|| s.main_url.clone())
        };
        let (u, p) = self.session.client.credentials();
        Ok(Box::new(camstead_rtsp::talk::RtspTalk::open(&url, u, p).await?))
    }

    async fn video_codec(&self) -> Result<CameraCodec, DriverError> {
        Ok(self.read_codec().await?.0)
    }

    async fn set_video_codec(&self, codec: &str) -> Result<CameraCodec, DriverError> {
        if codec != H264 {
            return Err(DriverError::InvalidSetting("the hub switches cameras to h264 only".into()));
        }
        let saved = self.saved();
        let (url, version) = saved.codec_media().ok_or_else(|| DriverError::Unsupported("video codec".into()))?;
        let (_, profiles) = self.read_codec().await?;
        let mut switched = BTreeSet::new();
        for p in profiles.iter().filter(|p| p.is_h265()) {
            let Some(enc) = p.encoder.as_ref() else { continue };
            if !switched.insert(enc.token.clone()) {
                continue;
            }
            let opts = media::options(&self.session.client, &url, p, version)
                .await
                .map_err(DriverError::from)?;
            let Some(h264) = opts.iter().find(|o| o.encoding == "H264") else {
                switched.remove(&enc.token);
                continue;
            };
            let target = media::target(p, h264);
            info!(encoder = %enc.token, ?target, "ONVIF encoder to H.264");
            let body = media::set_h264_body(p, &target, version).ok_or_else(|| DriverError::Other("no encoder to switch".into()))?;
            self.session.write(&url, &body).await?;
        }
        if switched.is_empty() {
            return Err(DriverError::Unsupported("no H.265 encoder here takes H.264".into()));
        }
        // The streams follow: the hub reads the camera again a moment later.
        self.reread.store(true, Ordering::SeqCst);
        let (after, profiles) = self.read_codec().await?;
        let kept: Vec<&str> = profiles
            .iter()
            .filter(|p| p.is_h265() && p.encoder.as_ref().is_some_and(|e| switched.contains(&e.token)))
            .map(|p| p.token.as_str())
            .collect();
        if !kept.is_empty() {
            warn!(?kept, "ONVIF encoder still H.265 after the switch");
            return Err(DriverError::Other("the camera kept H.265".into()));
        }
        Ok(after)
    }

    async fn siren(&self, _on: bool, _duration: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("ONVIF has no siren".into()))
    }

    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let url = self
            .saved()
            .events
            .ok_or_else(|| DriverError::Unsupported("this camera sends no events".into()))?;
        let session = Arc::clone(&self.session);
        session.held().map_err(DriverError::from)?;
        let sub = subscribe(&session, &url, &self.host).await.map_err(DriverError::from)?;
        debug!(host = %self.host, "ONVIF events: subscribed");
        let state = (session, sub, Activity::default(), Instant::now());
        let stream = futures::stream::unfold(Some(state), |state| async move {
            let (session, sub, mut activity, mut renewed) = state?;
            loop {
                // A moment that ended (a line crossed seconds ago).
                if let Some(active) = activity.expire(Instant::now()) {
                    return Some((DriverEvent::Detections(active), Some((session, sub, activity, renewed))));
                }
                if renewed.elapsed() > Duration::from_secs(30) {
                    if let Err(e) = sub.renew(&session.client).await {
                        warn!("ONVIF events: renew failed ({e}); subscribing again");
                        sub.unsubscribe(&session.client).await;
                        return None;
                    }
                    renewed = Instant::now();
                }
                // Not past the next moment's end.
                let wait = activity.next_end().map_or(events::PULL_WAIT, |end| {
                    end.saturating_duration_since(Instant::now())
                        .clamp(Duration::from_secs(1), events::PULL_WAIT)
                });
                match pull(&session, &sub, wait).await {
                    Ok(messages) => {
                        if let Some(active) = activity.apply(&messages, Instant::now()) {
                            return Some((DriverEvent::Detections(active), Some((session, sub, activity, renewed))));
                        }
                    }
                    Err(e) => {
                        warn!("ONVIF events: pull failed ({e})");
                        sub.unsubscribe(&session.client).await;
                        return None;
                    }
                }
            }
        });
        Ok(stream.boxed())
    }

    async fn close(&self) {}
}

/// A subscription through the session's refusal rules.
async fn subscribe(session: &Session, url: &str, host: &str) -> Result<events::PullPoint, SoapError> {
    session.ready().await?;
    match events::subscribe(&session.client, url, host).await {
        Err(SoapError::NotAuthorized) => {
            let before = session.client.clock_offset();
            if session.client.sync_clock(&session.device).await.is_ok()
                && (session.client.clock_offset() - before).abs() > CLOCK_MOVED
                && let Ok(sub) = events::subscribe(&session.client, url, host).await
            {
                return Ok(sub);
            }
            session.refuse();
            Err(SoapError::NotAuthorized)
        }
        r => r,
    }
}

async fn pull(session: &Session, sub: &events::PullPoint, wait: Duration) -> Result<Vec<events::Message>, SoapError> {
    session.held()?;
    match sub.pull(&session.client, wait).await {
        Err(SoapError::NotAuthorized) => {
            session.refuse();
            Err(SoapError::NotAuthorized)
        }
        r => r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_camera_keeps_comes_back() {
        let saved = Saved {
            device: "http://192.0.2.157:8000/onvif/device_service".into(),
            media: Some("http://192.0.2.157:8000/onvif/media_service".into()),
            media2: false,
            media2_url: Some("http://192.0.2.157:8000/onvif/media2".into()),
            ptz: None,
            events: Some("http://192.0.2.157:8000/onvif/event_service".into()),
            main_profile: "000".into(),
            sub_profile: Some("001".into()),
            main_url: "rtsp://192.0.2.157:554/Preview_01_main".into(),
            sub_url: Some("rtsp://192.0.2.157:554/Preview_01_sub".into()),
            snapshot: None,
            max_presets: 64,
            home: true,
        };
        assert_eq!(Saved::from_json(&saved.to_json()), Some(saved.clone()));
        assert_eq!(Saved::from_json(&json!({})), None);
        assert_eq!(bare_host("192.168.1.9:8080"), "192.168.1.9");
        // What a hub kept before ADR 0051 still reads, with nothing new on.
        let old = json!({
            "device": "d", "media": "m", "ptz": null, "events": null, "mainProfile": "000",
            "mainUrl": "rtsp://h/main", "subUrl": null, "snapshot": null,
        });
        let back = Saved::from_json(&old).unwrap();
        assert_eq!(
            (back.media2, back.max_presets, back.home, back.sub_profile.as_deref()),
            (false, 0, false, None)
        );
        assert_eq!(back.to_json(), old, "and writes back the same");
        let v2 = Saved { media2: true, ..saved };
        assert_eq!(Saved::from_json(&v2.to_json()).unwrap().version(), Version::V2);
    }

    #[test]
    fn its_streams_are_the_saved_addresses() {
        let saved = Saved {
            device: "d".into(),
            main_profile: "000".into(),
            main_url: "rtsp://h/main".into(),
            sub_url: None,
            ..Default::default()
        };
        let cam = OnvifCamera::new("h", "admin", "pw", saved).unwrap();
        assert_eq!(cam.stream_source(StreamId::Main).url, "rtsp://h/main");
        assert_eq!(cam.stream_source(StreamId::Sub).url, "rtsp://h/main", "one stream serves both");
        assert_eq!(cam.stream_source(StreamId::Sub).username, "admin");
    }

    #[test]
    fn a_home_position_is_a_guard_that_stays() {
        let cam = OnvifCamera::new(
            "h",
            "u",
            "p",
            Saved {
                home: true,
                ..Default::default()
            },
        )
        .unwrap();
        let g = cam.guard().unwrap();
        assert!(g.set && !g.enabled);
        assert_eq!((g.return_after.min, g.return_after.max), (0, 0));
        let none = OnvifCamera::new("h", "u", "p", Saved::default()).unwrap();
        assert!(matches!(none.guard(), Err(DriverError::Unsupported(_))));
    }

    #[test]
    fn preset_snapshot_matches_known_makers_and_leaves_others() {
        let info = |m: Option<&str>, model: Option<&str>| device::DeviceInfo {
            manufacturer: m.map(str::to_string),
            model: model.map(str::to_string),
            ..Default::default()
        };
        assert_eq!(
            preset_snapshot(&info(Some("HIKVISION"), Some("DS-2CD2043G2-I")), "192.168.1.64").as_deref(),
            Some("http://192.168.1.64/ISAPI/Streaming/channels/101/picture")
        );
        assert_eq!(
            preset_snapshot(&info(Some("Dahua"), Some("IPC-HDW")), "192.168.1.65").as_deref(),
            Some("http://192.168.1.65/cgi-bin/snapshot.cgi?channel=1")
        );
        assert_eq!(
            preset_snapshot(&info(Some("Foscam"), Some("R2M")), "192.168.1.66").as_deref(),
            Some("http://192.168.1.66:88/cgi-bin/CGIProxy.fcgi?cmd=snapPicture2&usr={user}&pwd={pass}")
        );
        assert_eq!(preset_snapshot(&info(Some("FAKECAM"), Some("FC-1")), "192.168.1.67"), None);
        assert_eq!(preset_snapshot(&info(None, None), "192.168.1.67"), None);
    }
}
