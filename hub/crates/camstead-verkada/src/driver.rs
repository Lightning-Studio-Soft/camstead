//! `VerkadaFactory` and `VerkadaCamera`: the hub's driver for Verkada (ADR
//! 0073).
//!
//! Adding: the organization's id (the camera's user name, from the top of
//! Command's API Keys page) and an API key its admin made there with the
//! cameras' read permission and live streaming (the password). The key's
//! region is found by asking each of Verkada's regions for a token, the
//! organization's last one first; the one that answers is kept. The cameras
//! the key reaches are the organization's channels, in the order Verkada
//! added them.
//!
//! What a camera keeps: its Verkada camera id and the region in `extra`,
//! and the API key as its password (sealed as every camera's). The API
//! token and the streaming token live in memory. Cameras of one
//! organization share one [`Account`], one list of cameras and one poll of
//! events; a key given again for one camera serves them all
//! (`login_updates`).
//!
//! Video comes only through Verkada's cloud (ADR 0061): nothing is fetched
//! until the owner turns it on for the camera (`set_cloud_video`); main is
//! Verkada's `high_res` stream and sub its `low_res`, each one HLS session
//! shared by its viewers and ended 10 s after the last.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_cloudkeys::hls::Timing as HlsTiming;
use camstead_cloudkeys::session::{MakerStream, SharedSession, Timing};
use camstead_cloudkeys::{FeedError, FeedFrames, FeedOpener, LoginHold, UnitSource};
use camstead_core::api::{DeviceChannel, DeviceChannels, DeviceKind, PtzRequest, StreamId, StreamInfo};
use camstead_core::clock::{Clock, SystemClock};
use camstead_core::driver::{
    CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, MakerCloudError, StreamSource,
};
use camstead_core::frames::FrameSource;
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Instant;
use tracing::{info, warn};

use crate::api::{self, Camera};
use crate::auth::{self, Account, ApiError, AuthError, Cloud, MAKER, Region};
use crate::events::{Feeds, Item, POLL_EVERY, Tracker};
use crate::live::{self, Codecs, Resolution};

pub const BRAND: &str = "verkada";
/// How long a camera's HLS session outlives its last viewer.
pub const LINGER: Duration = Duration::from_secs(10);
/// How often a camera's place in the organization is checked.
pub const RECHECK_EVERY: Duration = Duration::from_secs(60);
/// How long the organization's camera list serves its cameras.
pub const CAMERAS_FRESH: Duration = Duration::from_secs(30);
/// How long a sign-in serves the cameras picked next.
const SIGN_IN_KEPT: Duration = Duration::from_secs(15 * 60);
/// How long a thumbnail serves (Verkada makes one about a minute).
const THUMB_FRESH: Duration = Duration::from_secs(30);

/// How the driver reaches Verkada.
#[derive(Clone)]
pub struct Options {
    pub cloud: Cloud,
    pub timing: Timing,
    pub hls: HlsTiming,
    pub poll_every: Duration,
    pub recheck: Duration,
    pub cameras_fresh: Duration,
    /// The time the events' reads start from (rule 8: injected).
    pub clock: Arc<dyn Clock>,
    /// After a refused key, how long the same key waits.
    pub hold: Duration,
}

impl std::fmt::Debug for Options {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Options").field("cloud", &self.cloud).finish_non_exhaustive()
    }
}

impl Default for Options {
    /// Verkada's own API. A QA build (feature `qa`, never a release one)
    /// takes another from `CAMSTEAD_QA_VERKADA_CLOUD` (the fake's address).
    fn default() -> Self {
        #[cfg(feature = "qa")]
        if let Some(base) = std::env::var("CAMSTEAD_QA_VERKADA_CLOUD")
            .ok()
            .and_then(|b| url::Url::parse(&b).ok())
        {
            warn!("a QA build: Verkada's API is {base}");
            return Self::at(&base);
        }
        Self::verkada()
    }
}

impl Options {
    /// Verkada's own API, whatever the build.
    pub fn verkada() -> Self {
        Self {
            cloud: Cloud::Verkada,
            timing: Timing {
                linger: LINGER,
                // Verkada's segments are seconds long: the first can take a few.
                first_frame: Duration::from_secs(25),
                ..Timing::default()
            },
            hls: HlsTiming::default(),
            poll_every: POLL_EVERY,
            recheck: RECHECK_EVERY,
            cameras_fresh: CAMERAS_FRESH,
            clock: Arc::new(SystemClock),
            hold: camstead_cloudkeys::hold::HOLD,
        }
    }

    /// Verkada's API at one address (the fake, QA).
    pub fn at(base: &url::Url) -> Self {
        Self {
            cloud: Cloud::At(base.clone()),
            ..Self::verkada()
        }
    }
}

/// An organization: its account and its cameras as last read.
pub struct Org {
    account: Arc<Account>,
    cameras: Mutex<Option<(Instant, Vec<Camera>)>>,
    turn: tokio::sync::Mutex<()>,
}

impl Org {
    fn new(account: Arc<Account>) -> Arc<Self> {
        Arc::new(Self {
            account,
            cameras: Mutex::new(None),
            turn: tokio::sync::Mutex::new(()),
        })
    }

    pub fn account(&self) -> &Arc<Account> {
        &self.account
    }

    /// The cameras, read at most every `within`.
    async fn cameras(&self, within: Duration) -> Result<Vec<Camera>, ApiError> {
        let fresh = || {
            self.cameras
                .lock()
                .expect("poisoned")
                .as_ref()
                .filter(|(at, _)| at.elapsed() < within)
                .map(|(_, c)| c.clone())
        };
        if let Some(c) = fresh() {
            return Ok(c);
        }
        let _turn = self.turn.lock().await;
        if let Some(c) = fresh() {
            return Ok(c);
        }
        let c = api::cameras(&self.account).await?;
        *self.cameras.lock().expect("poisoned") = Some((Instant::now(), c.clone()));
        Ok(c)
    }
}

pub struct VerkadaFactory {
    opts: Options,
    http: reqwest::Client,
    hold: LoginHold,
    orgs: Mutex<HashMap<String, Weak<Org>>>,
    /// Organizations signed in to lately, kept for the cameras the owner
    /// picks next (and the hub's check of a new key).
    recent: Mutex<HashMap<String, (Instant, Arc<Org>)>>,
    feeds: Arc<Feeds>,
    codecs: Arc<Codecs>,
}

impl Default for VerkadaFactory {
    fn default() -> Self {
        Self::new(Options::default())
    }
}

/// What a camera keeps (`DriverInfo::extra`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Saved {
    camera: String,
    region: Region,
}

impl Saved {
    fn to_json(&self) -> Value {
        json!({ "camera": self.camera, "region": self.region.code() })
    }

    fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            camera: v["camera"].as_str().filter(|c| !c.is_empty())?.to_string(),
            region: v["region"].as_str().and_then(Region::from_code).unwrap_or(Region::Us),
        })
    }
}

fn streams() -> Vec<StreamInfo> {
    [StreamId::Main, StreamId::Sub]
        .into_iter()
        .map(|id| StreamInfo {
            id,
            codec: "h264".into(),
            width: 0,
            height: 0,
            fps: 0,
            bitrate_kbps: 0,
        })
        .collect()
}

fn listing(cameras: &[Camera]) -> DeviceChannels {
    DeviceChannels {
        kind: DeviceKind::Account,
        name: "Verkada".into(),
        model: None,
        channels: cameras
            .iter()
            .take(usize::from(u8::MAX) + 1)
            .enumerate()
            .map(|(i, c)| DeviceChannel {
                channel: u8::try_from(i).unwrap_or(u8::MAX),
                name: c.name(),
                online: c.online(),
                model: Some(c.label()),
                added: false,
                capabilities: c.capabilities(),
            })
            .collect(),
    }
}

fn info_of(c: &Camera, index: u8, extra: Value) -> DriverInfo {
    DriverInfo {
        name: c.name(),
        model: Some(c.model()),
        firmware: c.firmware(),
        serial: c.serial.clone().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
        capabilities: c.capabilities(),
        streams: streams(),
        channel: Some(index),
        extra,
        factory_login: false,
    }
}

/// An organization's id as Command shows it: letters, digits and dashes.
fn valid_org(org: &str) -> bool {
    (4..=64).contains(&org.len()) && org.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

impl VerkadaFactory {
    pub fn new(opts: Options) -> Self {
        Self {
            hold: LoginHold::with_hold(opts.hold),
            opts,
            http: auth::http_client(),
            orgs: Mutex::new(HashMap::new()),
            recent: Mutex::new(HashMap::new()),
            feeds: Arc::new(Feeds::default()),
            codecs: Arc::new(Codecs::default()),
        }
    }

    fn existing(&self, host: &str) -> Option<Arc<Org>> {
        if let Some(o) = self.orgs.lock().expect("poisoned").get(host).and_then(Weak::upgrade) {
            return Some(o);
        }
        let mut recent = self.recent.lock().expect("poisoned");
        recent.retain(|_, (at, _)| at.elapsed() < SIGN_IN_KEPT);
        recent.get(host).map(|(_, o)| Arc::clone(o))
    }

    /// The organization's shared account, the key given (or kept) taken.
    fn org(&self, host: &str, org: &str, region: Region, key: &str, token: Option<String>) -> Arc<Org> {
        let mut map = self.orgs.lock().expect("poisoned");
        if let Some(o) = map.get(host).and_then(Weak::upgrade)
            && o.account.region() == region
        {
            match token {
                Some(t) => o.account.replace(key, Some(t)),
                None => o.account.offer(key),
            }
            return o;
        }
        let account = Account::new(self.http.clone(), self.opts.cloud.base(region), org, region, key, token);
        let o = Org::new(account);
        map.insert(host.to_string(), Arc::downgrade(&o));
        o
    }

    /// A token for `key`, from the region that takes it.
    async fn sign_in(&self, host: &str, org: &str, key: &str, first: Option<Region>) -> Result<Arc<Org>, DriverError> {
        self.hold.check(host, key)?;
        let mut offline: Option<String> = None;
        for region in self.opts.cloud.regions(first) {
            match auth::token(&self.http, &self.opts.cloud.base(region), key).await {
                Ok(token) => {
                    self.hold.accepted(host);
                    let o = self.org(host, org, region, key, Some(token));
                    self.recent
                        .lock()
                        .expect("poisoned")
                        .insert(host.to_string(), (Instant::now(), Arc::clone(&o)));
                    return Ok(o);
                }
                Err(AuthError::Refused) => {}
                Err(AuthError::Offline(m)) => offline = Some(m),
                Err(e) => return Err(e.into()),
            }
        }
        if let Some(m) = offline {
            return Err(AuthError::Offline(m).into());
        }
        self.hold.refused(host, key);
        Err(DriverError::AuthFailed)
    }

    fn camera(&self, host: &str, org: Arc<Org>, saved: Saved) -> VerkadaCamera {
        let session = |res: Resolution| {
            let acc = Arc::clone(&org.account);
            let camera = saved.camera.clone();
            let hls = self.opts.hls;
            let others = self.opts.cloud == Cloud::Verkada;
            let codecs = Arc::clone(&self.codecs);
            let short: String = camera.chars().take(8).collect();
            let label = format!("verkada/{short}/{}", if res == Resolution::High { "main" } else { "sub" });
            SharedSession::new(label, MAKER, self.opts.timing, move || {
                let acc = Arc::clone(&acc);
                let camera = camera.clone();
                let codecs = Arc::clone(&codecs);
                Box::pin(async move {
                    let s = live::start(acc, &camera, res, hls, others, &codecs).await?;
                    Ok(Box::new(s) as Box<dyn MakerStream>)
                })
            })
        };
        let main = session(Resolution::High);
        let sub = session(Resolution::Low);
        let opener = Sessions {
            main: main.clone(),
            sub: sub.clone(),
        };
        let frames = FeedFrames::new(BRAND, Arc::new(opener) as Arc<dyn FeedOpener>);
        VerkadaCamera {
            host: host.to_string(),
            saved,
            org,
            main,
            sub,
            frames,
            feeds: Arc::clone(&self.feeds),
            opts: self.opts.clone(),
            thumbs: Mutex::new(HashMap::new()),
        }
    }
}

#[async_trait]
impl DriverFactory for VerkadaFactory {
    fn brand(&self) -> &str {
        BRAND
    }

    fn account_host(&self, username: &str) -> Option<String> {
        Some(crate::account_host(username))
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let org_id = req.username.trim();
        let key = req.password.trim();
        if !valid_org(org_id) || key.is_empty() {
            return Err(DriverError::InvalidSetting(
                "give the Verkada organization's id and an API key from Command".into(),
            ));
        }
        let chosen = match &req.options["channel"] {
            Value::Null => None,
            v => Some(
                v.as_u64()
                    .and_then(|n| u8::try_from(n).ok())
                    .ok_or_else(|| DriverError::InvalidSetting("channel must be 0-255".into()))?,
            ),
        };
        let host = crate::account_host(org_id);
        let first = req.options["region"]
            .as_str()
            .and_then(Region::from_code)
            .or_else(|| self.existing(&host).map(|o| o.account.region()));
        // The organization's account when it has this very key and Verkada
        // still takes it; a token from the key otherwise.
        let org = match self.existing(&host) {
            Some(o) if o.account.key() == key && !o.account.revoked() => o,
            _ => self.sign_in(&host, org_id, key, first).await?,
        };
        let cameras = match org.cameras(Duration::ZERO).await {
            Err(ApiError::Auth(_)) => {
                self.hold.refused(&host, key);
                return Err(DriverError::AuthFailed);
            }
            r => r?,
        };
        if cameras.is_empty() {
            return Err(DriverError::maker(MAKER, MakerCloudError::NotInAccount));
        }
        let Some(index) = chosen else {
            return Err(DriverError::ChooseChannel(Box::new(listing(&cameras))));
        };
        let camera = cameras
            .get(usize::from(index))
            .cloned()
            .ok_or_else(|| DriverError::Unsupported(format!("this Verkada organization has no camera {}", u32::from(index) + 1)))?;
        let saved = Saved {
            camera: camera.camera_id.clone(),
            region: org.account.region(),
        };
        let info = info_of(&camera, index, saved.to_json());
        info!(org = %host, model = %camera.model(), channel = index, region = saved.region.code(), "Verkada camera added");
        Ok((Arc::new(self.camera(&host, org, saved)), info))
    }

    fn restore(&self, host: &str, username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let saved = Saved::from_json(extra).ok_or_else(|| DriverError::InvalidSetting("Verkada details missing".into()))?;
        let key = password.trim();
        if key.is_empty() {
            return Err(DriverError::AuthFailed);
        }
        let org = self.org(host, username.trim(), saved.region, key, None);
        Ok(Arc::new(self.camera(host, org, saved)))
    }
}

/// Main through Verkada's `high_res` session, sub through its `low_res`.
struct Sessions {
    main: SharedSession,
    sub: SharedSession,
}

#[async_trait]
impl FeedOpener for Sessions {
    async fn open(&self, stream: StreamId) -> Result<Box<dyn UnitSource>, FeedError> {
        match stream {
            StreamId::Main => self.main.open(stream).await,
            StreamId::Sub => self.sub.open(stream).await,
        }
    }
}

/// One Verkada camera.
pub struct VerkadaCamera {
    host: String,
    saved: Saved,
    org: Arc<Org>,
    main: SharedSession,
    sub: SharedSession,
    frames: Arc<FeedFrames>,
    feeds: Arc<Feeds>,
    opts: Options,
    thumbs: Mutex<HashMap<bool, (Instant, Bytes)>>,
}

impl VerkadaCamera {
    /// The main (`high_res`) and sub (`low_res`) sessions.
    pub fn sessions(&self) -> (&SharedSession, &SharedSession) {
        (&self.main, &self.sub)
    }

    pub fn account(&self) -> &Arc<Account> {
        &self.org.account
    }

    async fn find(&self, within: Duration) -> Result<(Camera, usize), DriverError> {
        let cameras = self.org.cameras(within).await?;
        cameras
            .into_iter()
            .enumerate()
            .find(|(_, c)| c.camera_id == self.saved.camera)
            .map(|(i, c)| (c, i))
            .ok_or_else(|| DriverError::Offline("the Verkada API key no longer reaches this camera".into()))
    }

    async fn thumbnail(&self, hi_res: bool) -> Result<Bytes, ApiError> {
        if let Some((at, b)) = self.thumbs.lock().expect("poisoned").get(&hi_res).cloned()
            && at.elapsed() < THUMB_FRESH
        {
            return Ok(b);
        }
        let b = api::thumbnail(&self.org.account, &self.saved.camera, hi_res).await?;
        self.thumbs.lock().expect("poisoned").insert(hi_res, (Instant::now(), b.clone()));
        Ok(b)
    }
}

#[async_trait]
impl CameraDriver for VerkadaCamera {
    fn host(&self) -> &str {
        &self.host
    }

    fn stream_source(&self, stream: StreamId) -> StreamSource {
        self.frames.link(&self.host, stream)
    }

    fn frame_source(&self) -> Option<Arc<dyn FrameSource>> {
        Some(Arc::clone(&self.frames) as Arc<dyn FrameSource>)
    }

    fn set_cloud_video(&self, on: bool) {
        self.main.set_allowed(on);
        self.sub.set_allowed(on);
    }

    fn login_updates(&self) -> Option<BoxStream<'static, String>> {
        let rx = self.org.account.login_updates();
        Some(
            futures::stream::unfold(rx, |mut rx| async move {
                loop {
                    match rx.recv().await {
                        Ok(v) => return Some((v, rx)),
                        Err(RecvError::Lagged(_)) => continue,
                        Err(RecvError::Closed) => return None,
                    }
                }
            })
            .boxed(),
        )
    }

    async fn refresh_info(&self) -> Result<Option<DriverInfo>, DriverError> {
        let (c, i) = self.find(self.opts.cameras_fresh).await?;
        Ok(Some(info_of(&c, u8::try_from(i).unwrap_or(u8::MAX), self.saved.to_json())))
    }

    /// Verkada's latest thumbnail: hi-res for the main stream when Verkada
    /// makes them (time lapse on), low-res otherwise.
    async fn snapshot(&self, stream: StreamId) -> Result<Bytes, DriverError> {
        if stream == StreamId::Main {
            match self.thumbnail(true).await {
                Ok(b) => return Ok(b),
                Err(e @ (ApiError::Auth(_) | ApiError::Offline(_) | ApiError::Slow)) => return Err(e.into()),
                Err(_) => {}
            }
        }
        Ok(self.thumbnail(false).await?)
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("Verkada's PTZ isn't reached from the hub".into()))
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("Verkada cameras have no siren the hub reaches".into()))
    }

    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let (c, _) = self.find(self.opts.cameras_fresh.min(Duration::from_secs(5))).await?;
        if !c.online() {
            return Err(DriverError::Offline(format!("Verkada says {} is offline", c.name())));
        }
        let rx = self
            .feeds
            .subscribe(
                &self.host,
                Arc::clone(&self.org.account),
                self.opts.poll_every,
                Arc::clone(&self.opts.clock),
            )
            .await?;
        let state = Watch {
            rx,
            tracker: Tracker::default(),
            camera: self.saved.camera.clone(),
            tick: tokio::time::interval(Duration::from_secs(1)),
            recheck: tokio::time::interval_at(Instant::now() + self.opts.recheck, self.opts.recheck),
            org: Arc::clone(&self.org),
            fresh: self.opts.cameras_fresh,
            started: false,
        };
        Ok(futures::stream::unfold(state, |mut w| async move { w.next().await.map(|e| (e, w)) }).boxed())
    }

    async fn close(&self) {
        self.set_cloud_video(false);
    }
}

struct Watch {
    rx: tokio::sync::broadcast::Receiver<Item>,
    tracker: Tracker,
    camera: String,
    tick: tokio::time::Interval,
    recheck: tokio::time::Interval,
    org: Arc<Org>,
    fresh: Duration,
    started: bool,
}

impl Watch {
    async fn next(&mut self) -> Option<DriverEvent> {
        if !self.started {
            self.started = true;
            return Some(DriverEvent::Detections(BTreeSet::new()));
        }
        loop {
            tokio::select! {
                item = self.rx.recv() => match item {
                    Ok(Item::Event(e)) if e.device_id == self.camera => {
                        if self.tracker.event(&e, Instant::now()) {
                            return Some(DriverEvent::Detections(self.tracker.current()));
                        }
                    }
                    Ok(Item::Event(_)) | Err(RecvError::Lagged(_)) => {}
                    Ok(Item::Down(e)) => {
                        warn!("Verkada's events stopped: {e}");
                        return None;
                    }
                    Err(RecvError::Closed) => return None,
                },
                _ = self.tick.tick() => {
                    if self.tracker.tick(Instant::now()) {
                        return Some(DriverEvent::Detections(self.tracker.current()));
                    }
                }
                _ = self.recheck.tick() => {
                    match self.org.cameras(self.fresh).await {
                        Ok(c) => match c.iter().find(|c| c.camera_id == self.camera) {
                            Some(c) if c.online() => {}
                            _ => return None,
                        },
                        // Over the rate limit: checked at the next turn.
                        Err(ApiError::Slow) => {}
                        Err(_) => return None,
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
    fn what_a_camera_keeps() {
        let s = Saved {
            camera: "c-1".into(),
            region: Region::Eu,
        };
        assert_eq!(Saved::from_json(&s.to_json()), Some(s));
        assert_eq!(Saved::from_json(&json!({"camera": "c"})).unwrap().region, Region::Us);
        assert_eq!(Saved::from_json(&json!({})), None);
        assert!(valid_org("1f2e3d4c-0000-4000-8000-00000000fa4e"));
        assert!(!valid_org("a b"));
        assert!(!valid_org(""));
    }
}
