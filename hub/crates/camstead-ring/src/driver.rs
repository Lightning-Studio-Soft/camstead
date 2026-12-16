//! `RingFactory` and `RingCamera`: the hub's driver for Ring (ADR 0061).
//!
//! Adding: the account's email and password (the camera's user name and
//! password), then Ring's two-step code (`CodeNeeded`, sent again as the
//! `code` option). The sign-in is kept in memory for 15 minutes, so each
//! chosen camera is added without another code. The account's cameras and
//! doorbells are its channels (in Ring's id order).
//!
//! What a camera keeps: its Ring id and location in `extra`, and as its
//! password only the [`Login`] (Ring's refresh token and the hub's
//! hardware id), handed to the hub through `extra[KEEP_AS_PASSWORD]` and
//! kept up to date through `login_updates` as Ring turns it over. The
//! account's password is never kept.
//!
//! Cameras of one account share one [`Account`] (one access token, one
//! refresh at a time) and one event poll per location.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_cloudkeys::{FeedFrames, FeedOpener};
use camstead_core::api::{DeviceChannel, DeviceChannels, DeviceKind, LightRequest, LightState, PtzRequest, StreamId, StreamInfo};
use camstead_core::driver::{
    CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, KEEP_AS_PASSWORD, StreamSource, TalkSink,
};
use camstead_core::frames::FrameSource;
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Instant;
use tracing::{info, warn};

use crate::api::{self, Device};
use crate::auth::{self, Account, Endpoints, Login, Token};
use crate::events::{Feeds, Item, POLL_EVERY, Tracker};
use crate::live::{LiveVideo, RingFeeds};
use crate::peer::{self, CallConfig};

pub const BRAND: &str = "ring";

/// How long a sign-in is kept for the cameras the owner picks next.
const SIGN_IN_KEPT: Duration = Duration::from_secs(15 * 60);
/// How long Ring's session outlives its last viewer.
pub const LINGER: Duration = Duration::from_secs(10);
/// How often a camera's device is read again for its state.
const RECHECK_EVERY: Duration = Duration::from_secs(60);

/// How the driver reaches Ring.
#[derive(Debug, Clone)]
pub struct Options {
    pub endpoints: Endpoints,
    pub call: CallConfig,
    pub poll_every: Duration,
    pub linger: Duration,
}

impl Default for Options {
    /// Ring's own cloud. A QA build (feature `qa`, never a release one)
    /// takes another from `CAMSTEAD_QA_RING_CLOUD` (the fake's address).
    fn default() -> Self {
        #[cfg(feature = "qa")]
        if let Some(base) = std::env::var("CAMSTEAD_QA_RING_CLOUD").ok().and_then(|b| url::Url::parse(&b).ok()) {
            warn!("a QA build: Ring's cloud is {base}");
            return Self::at(&base);
        }
        Self::ring()
    }
}

impl Options {
    /// Ring's own cloud, whatever the build.
    pub fn ring() -> Self {
        Self {
            endpoints: Endpoints::ring(),
            call: CallConfig::default(),
            poll_every: POLL_EVERY,
            linger: LINGER,
        }
    }

    /// Ring's cloud at one address (the fake cloud, QA): no STUN.
    pub fn at(base: &url::Url) -> Self {
        Self {
            endpoints: Endpoints::at(base),
            call: CallConfig {
                stun: Vec::new(),
                ..CallConfig::default()
            },
            ..Self::ring()
        }
    }
}

/// A sign-in waiting for the cameras the owner picks.
struct Pending {
    at: Instant,
    login: Login,
    token: Token,
}

pub struct RingFactory {
    opts: Options,
    http: reqwest::Client,
    accounts: Mutex<HashMap<String, Weak<Account>>>,
    pending: Mutex<HashMap<String, Pending>>,
    feeds: Arc<Feeds>,
}

impl Default for RingFactory {
    fn default() -> Self {
        Self::new(Options::default())
    }
}

impl RingFactory {
    pub fn new(opts: Options) -> Self {
        Self {
            opts,
            http: auth::http_client(),
            accounts: Mutex::new(HashMap::new()),
            pending: Mutex::new(HashMap::new()),
            feeds: Arc::new(Feeds::default()),
        }
    }

    /// Accounts some camera still holds (tests).
    pub fn live_accounts(&self) -> usize {
        self.accounts
            .lock()
            .expect("poisoned")
            .values()
            .filter(|w| w.strong_count() > 0)
            .count()
    }

    /// The account's shared sign-in; `login` replaces its own when given
    /// (a fresh sign-in), or is offered (a restore).
    fn account(&self, host: &str, login: Login, token: Option<Token>) -> Arc<Account> {
        let mut map = self.accounts.lock().expect("poisoned");
        if let Some(a) = map.get(host).and_then(Weak::upgrade) {
            match token {
                Some(t) => a.replace(login, t),
                None => a.offer(login),
            }
            return a;
        }
        let a = Account::new(self.http.clone(), self.opts.endpoints.clone(), login, token);
        map.insert(host.to_string(), Arc::downgrade(&a));
        a
    }

    fn account_hid(&self, host: &str) -> Option<String> {
        let map = self.accounts.lock().expect("poisoned");
        map.get(host).and_then(Weak::upgrade).map(|a| a.login().hid)
    }

    /// A kept sign-in for this email and password, else a new one.
    /// The account, signed in: with a sign-in kept from the last few
    /// minutes (the account as it is, when cameras hold it: its login may
    /// have turned over since), else a fresh one, which every camera of the
    /// account takes.
    async fn account_for(&self, host: &str, email: &str, password: &str, code: Option<&str>) -> Result<Arc<Account>, DriverError> {
        let key = pending_key(email, password);
        let kept = {
            let mut p = self.pending.lock().expect("poisoned");
            p.retain(|_, s| s.at.elapsed() < SIGN_IN_KEPT);
            p.get(&key).filter(|_| code.is_none()).map(|s| (s.login.clone(), s.token.clone()))
        };
        if let Some((login, token)) = kept {
            let existing = self.accounts.lock().expect("poisoned").get(host).and_then(Weak::upgrade);
            let account = match existing {
                Some(a) if !a.revoked() => a,
                _ => self.account(host, login, Some(token)),
            };
            if !account.revoked() {
                return Ok(account);
            }
            // Ring no longer takes it: sign in afresh (Ring sends a code).
            self.pending.lock().expect("poisoned").remove(&key);
        }
        let (login, token) = self.signed_in(host, email, password, code).await?;
        Ok(self.account(host, login, Some(token)))
    }

    async fn signed_in(&self, host: &str, email: &str, password: &str, code: Option<&str>) -> Result<(Login, Token), DriverError> {
        let key = pending_key(email, password);
        let hid = self.account_hid(host).unwrap_or_else(auth::new_hardware_id);
        let (login, token) = auth::sign_in(&self.http, &self.opts.endpoints, email, password, code, &hid).await?;
        self.pending.lock().expect("poisoned").insert(
            key,
            Pending {
                at: Instant::now(),
                login: login.clone(),
                token: token.clone(),
            },
        );
        Ok((login, token))
    }

    fn camera(&self, host: &str, account: Arc<Account>, saved: Saved) -> Result<RingCamera, DriverError> {
        let device = saved.device;
        let cfg = self.opts.call.clone();
        let acc = Arc::clone(&account);
        let live = LiveVideo::new(format!("ring/{device}"), self.opts.linger, cfg.first_frame, move || {
            let acc = Arc::clone(&acc);
            let cfg = cfg.clone();
            Box::pin(async move { peer::start(&acc, device, &cfg).await })
        });
        // The media engine opens the session through the camera's own frame
        // source (ADR 0059); `main` and `sub` share it.
        let frames = FeedFrames::new(BRAND, Arc::new(RingFeeds(live.clone())) as Arc<dyn FeedOpener>);
        Ok(RingCamera {
            host: host.to_string(),
            saved,
            account,
            live,
            frames,
            feeds: Arc::clone(&self.feeds),
            poll_every: self.opts.poll_every,
            last: Mutex::new(None),
        })
    }
}

fn pending_key(email: &str, password: &str) -> String {
    let mut h = Sha256::new();
    h.update(email.trim().to_lowercase().as_bytes());
    h.update([0]);
    h.update(password.as_bytes());
    hex::encode(h.finalize())
}

/// What a camera keeps (`DriverInfo::extra`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Saved {
    device: u64,
    location: Option<String>,
    kind: String,
}

impl Saved {
    fn of(d: &Device) -> Self {
        Self {
            device: d.id,
            location: d.location_id.clone(),
            kind: d.kind.clone(),
        }
    }

    fn to_json(&self) -> Value {
        json!({ "device": self.device, "location": self.location, "kind": self.kind })
    }

    fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            device: v["device"].as_u64()?,
            location: v["location"].as_str().map(str::to_string),
            kind: v["kind"].as_str().unwrap_or_default().to_string(),
        })
    }
}

fn streams() -> Vec<StreamInfo> {
    // One session serves both: Ring sends one stream.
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

fn listing(devices: &[Device]) -> DeviceChannels {
    DeviceChannels {
        kind: DeviceKind::Account,
        name: "Ring".into(),
        model: None,
        channels: devices
            .iter()
            .take(usize::from(u8::MAX) + 1)
            .enumerate()
            .map(|(i, d)| DeviceChannel {
                channel: u8::try_from(i).unwrap_or(u8::MAX),
                name: d.name(),
                online: d.online(),
                model: Some(d.model()),
                added: false,
                capabilities: d.capabilities(),
            })
            .collect(),
    }
}

fn info_of(d: &Device, index: u8, extra: Value) -> DriverInfo {
    DriverInfo {
        name: d.name(),
        model: Some(d.model()),
        firmware: d.firmware(),
        serial: None,
        capabilities: d.capabilities(),
        streams: streams(),
        channel: Some(index),
        extra,
        factory_login: false,
    }
}

#[async_trait]
impl DriverFactory for RingFactory {
    fn brand(&self) -> &str {
        BRAND
    }

    fn account_host(&self, username: &str) -> Option<String> {
        Some(crate::account_host(username))
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let email = req.username.trim();
        if email.is_empty() || !email.contains('@') || req.password.is_empty() {
            return Err(DriverError::InvalidSetting(
                "sign in with the Ring account's email and password".into(),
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
        // Ring's two-step code goes where ADR 0060's makers' does.
        let code = camstead_cloudkeys::policy::code(&req.options);
        let code = code.as_deref();
        let host = crate::account_host(email);
        // A login the hub kept (a camera moved from Phone only to a hub
        // gives its stored login, not the account's password): no sign-in.
        let mut account = match Login::decode_kept(&req.password) {
            Some(login) => self.account(&host, login, None),
            None => self.account_for(&host, email, &req.password, code).await?,
        };
        let devices = match api::devices(&account).await {
            // A kept sign-in Ring stopped taking: once more, afresh.
            Err(auth::ApiError::Auth(_)) if code.is_none() && Login::decode_kept(&req.password).is_none() => {
                self.pending.lock().expect("poisoned").remove(&pending_key(email, &req.password));
                account = self.account_for(&host, email, &req.password, None).await?;
                api::devices(&account).await?
            }
            r => r?,
        };
        if devices.is_empty() {
            return Err(DriverError::Unsupported("this Ring account has no cameras or doorbells".into()));
        }
        let Some(index) = chosen else {
            return Err(DriverError::ChooseChannel(Box::new(listing(&devices))));
        };
        let device = devices
            .get(usize::from(index))
            .cloned()
            .ok_or_else(|| DriverError::Unsupported(format!("this Ring account has no camera {}", u32::from(index) + 1)))?;
        let saved = Saved::of(&device);
        let mut extra = saved.to_json();
        extra[KEEP_AS_PASSWORD] = json!(account.login().encode());
        let info = info_of(&device, index, extra);
        info!(account = %host, device = device.id, model = %device.model(), channel = index, "Ring camera added");
        let camera = self.camera(&host, account, saved)?;
        *camera.last.lock().expect("poisoned") = Some((Instant::now(), device));
        Ok((Arc::new(camera), info))
    }

    fn restore(&self, host: &str, _username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let saved = Saved::from_json(extra).ok_or_else(|| DriverError::InvalidSetting("Ring details missing".into()))?;
        let login = Login::decode(password).ok_or(DriverError::AuthFailed)?;
        let account = self.account(host, login, None);
        Ok(Arc::new(self.camera(host, account, saved)?))
    }
}

/// One Ring camera or doorbell.
pub struct RingCamera {
    host: String,
    saved: Saved,
    account: Arc<Account>,
    live: LiveVideo,
    /// The session as the media engine's frame source (ADR 0059).
    frames: Arc<FeedFrames>,
    feeds: Arc<Feeds>,
    poll_every: Duration,
    /// The device as last read, and when.
    last: Mutex<Option<(Instant, Device)>>,
}

impl RingCamera {
    /// The camera's live sessions (tests, the hub's checks).
    pub fn live(&self) -> &LiveVideo {
        &self.live
    }

    pub fn device_id(&self) -> u64 {
        self.saved.device
    }

    /// The device now, from the account's list.
    async fn device(&self) -> Result<Device, DriverError> {
        let all = api::devices(&self.account).await?;
        let d = all
            .into_iter()
            .find(|d| d.id == self.saved.device)
            .ok_or_else(|| DriverError::Offline("the Ring account no longer has this device".into()))?;
        *self.last.lock().expect("poisoned") = Some((Instant::now(), d.clone()));
        Ok(d)
    }

    async fn device_fresh(&self, within: Duration) -> Result<Device, DriverError> {
        if let Some((at, d)) = self.last.lock().expect("poisoned").clone()
            && at.elapsed() < within
        {
            return Ok(d);
        }
        self.device().await
    }
}

fn offline(d: &Device) -> DriverError {
    DriverError::Offline(format!("Ring says {} is offline", d.name()))
}

#[async_trait]
impl CameraDriver for RingCamera {
    fn host(&self) -> &str {
        &self.host
    }

    /// `ring://<account host>/<stream>`, no login: the engine opens it
    /// through [`Self::frame_source`].
    fn stream_source(&self, stream: StreamId) -> StreamSource {
        self.frames.link(&self.host, stream)
    }

    fn frame_source(&self) -> Option<Arc<dyn FrameSource>> {
        Some(Arc::clone(&self.frames) as Arc<dyn FrameSource>)
    }

    fn set_cloud_video(&self, on: bool) {
        self.live.set_allowed(on);
    }

    fn login_updates(&self) -> Option<BoxStream<'static, String>> {
        let rx = self.account.login_updates();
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
        let d = self.device_fresh(Duration::from_secs(10)).await?;
        let all = api::devices(&self.account).await.unwrap_or_default();
        let index = all.iter().position(|x| x.id == d.id).unwrap_or(0);
        Ok(Some(info_of(&d, u8::try_from(index).unwrap_or(u8::MAX), self.saved.to_json())))
    }

    async fn snapshot(&self, _stream: StreamId) -> Result<Bytes, DriverError> {
        let d = self.device_fresh(RECHECK_EVERY).await?;
        if !d.online() {
            return Err(offline(&d));
        }
        // A forced picture wakes a battery camera: only for wired ones.
        Ok(api::snapshot(&self.account, self.saved.device, !d.battery()).await?)
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("Ring cameras don't turn".into()))
    }

    async fn siren(&self, on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        let d = self.device_fresh(RECHECK_EVERY).await?;
        if !d.has_siren() {
            return Err(DriverError::Unsupported("this Ring device has no siren".into()));
        }
        Ok(api::set_siren(&self.account, self.saved.device, on).await?)
    }

    /// Two-way talk through the camera's Ring session (ADR 0061): only
    /// while video through Ring is on (nothing is asked of Ring before),
    /// and only for a device with a speaker.
    async fn open_talk(&self) -> Result<Box<dyn TalkSink>, DriverError> {
        if !self.live.allowed() {
            return Err(crate::live::off());
        }
        let d = self.device_fresh(RECHECK_EVERY).await?;
        if !d.has_speaker() {
            return Err(DriverError::Unsupported("this Ring device has no speaker".into()));
        }
        if !d.online() {
            return Err(offline(&d));
        }
        Ok(Box::new(self.live.talk().await?))
    }

    async fn light(&self) -> Result<LightState, DriverError> {
        let d = self.device().await?;
        if !d.has_light() {
            return Err(DriverError::Unsupported("this Ring device has no light".into()));
        }
        Ok(LightState {
            on: d.led_status.as_str() == Some("on"),
            brightness: None,
        })
    }

    async fn set_light(&self, req: &LightRequest) -> Result<LightState, DriverError> {
        api::set_light(&self.account, self.saved.device, req.on).await?;
        *self.last.lock().expect("poisoned") = None;
        Ok(LightState {
            on: req.on,
            brightness: None,
        })
    }

    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let d = self.device().await?;
        if !d.online() {
            return Err(offline(&d));
        }
        let location = self
            .saved
            .location
            .clone()
            .or(d.location_id.clone())
            .ok_or_else(|| DriverError::Other("Ring gave no location for this device".into()))?;
        let key = format!("{}/{location}", self.host);
        let rx = self
            .feeds
            .subscribe(&key, Arc::clone(&self.account), &location, self.poll_every)
            .await?;
        let state = Watch {
            rx,
            tracker: Tracker::default(),
            device: self.saved.device,
            tick: tokio::time::interval(Duration::from_secs(1)),
            recheck: tokio::time::interval_at(Instant::now() + RECHECK_EVERY, RECHECK_EVERY),
            account: Arc::clone(&self.account),
            started: false,
        };
        Ok(futures::stream::unfold(state, |mut w| async move { w.next().await.map(|e| (e, w)) }).boxed())
    }

    async fn close(&self) {
        self.live.set_allowed(false);
    }
}

/// A camera's event stream.
struct Watch {
    rx: tokio::sync::broadcast::Receiver<Item>,
    tracker: Tracker,
    device: u64,
    tick: tokio::time::Interval,
    recheck: tokio::time::Interval,
    account: Arc<Account>,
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
                    Ok(Item::Event(e)) if e.doorbot_id == self.device => {
                        if self.tracker.event(&e, Instant::now()) {
                            return Some(DriverEvent::Detections(self.tracker.current()));
                        }
                    }
                    Ok(Item::Event(_)) | Err(RecvError::Lagged(_)) => {}
                    Ok(Item::Down(e)) => {
                        warn!(device = self.device, "Ring's events stopped: {e}");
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
                    match api::devices(&self.account).await {
                        Ok(all) => match all.iter().find(|d| d.id == self.device) {
                            Some(d) if d.online() => {}
                            _ => return None,
                        },
                        Err(_) => return None,
                    }
                }
            }
        }
    }
}
