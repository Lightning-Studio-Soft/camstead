//! `NestFactory` and `NestCamera`: the hub's driver for Google Nest
//! cameras and doorbells through the SDM API (ADR 0064).
//!
//! Adding: the owner's Device Access project id (the camera's user name),
//! their OAuth client's secret (the password), and in `options.oauth` the
//! client's id and the Pub/Sub subscription. With no code yet the driver
//! answers [`MakerCloudError::ConsentNeeded`] with Google's consent page;
//! the app opens it, and sends back what the browser ended on as
//! `oauth.code`. The tokens are kept in memory for 15 minutes, so each
//! chosen camera is added without another consent. The devices the owner
//! shared are the account's channels (sorted by Google's device id).
//!
//! What a camera keeps: its device name and how it streams in `extra`, and
//! as its password only the [`Login`] (Google's refresh token, the
//! client's id and secret, the subscription), handed to the hub through
//! `extra[KEEP_AS_PASSWORD]`.
//!
//! Cameras of one account share one [`Account`] (one access token, one
//! refresh at a time) and one Pub/Sub pull.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_cloudkeys::{FeedFrames, FeedOpener};
use camstead_core::api::{DeviceChannel, DeviceChannels, DeviceKind, PtzRequest, StreamId, StreamInfo};
use camstead_core::driver::{
    CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, KEEP_AS_PASSWORD, StreamSource, TalkSink,
};
use camstead_core::frames::FrameSource;
use futures::StreamExt;
use futures::stream::BoxStream;
use rustls::RootCertStore;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Instant;
use tracing::{info, warn};

use crate::api::{self, Device, Protocol};
use crate::auth::{self, Account, AuthError, Client, Endpoints, Login, Token};
use crate::events::{Feeds, Item, Kind, PULL_WAIT, Tracker};
use crate::live::{LiveVideo, NestFeeds};
use crate::webrtc::CallConfig;

pub const BRAND: &str = "nest";

/// How long a consent page's `state` is waited for.
const CONSENT_KEPT: Duration = Duration::from_secs(30 * 60);
/// How long a sign-in is kept for the cameras the owner picks next.
const SIGN_IN_KEPT: Duration = Duration::from_secs(15 * 60);
/// How long Google's stream outlives its last viewer.
pub const LINGER: Duration = Duration::from_secs(10);
/// How often a camera's device is read again.
const RECHECK_EVERY: Duration = Duration::from_secs(60);
/// Google makes an event's picture only this long after the event.
const EVENT_IMAGE_WITHIN: Duration = Duration::from_secs(25);
/// The event pictures' width (the hub's thumbnails and alert pictures).
const EVENT_IMAGE_WIDTH: u32 = 640;

/// How the driver reaches Google.
#[derive(Debug, Clone)]
pub struct Options {
    pub endpoints: Endpoints,
    pub call: CallConfig,
    /// What Google's RTSPS servers' certificates are checked against (web
    /// PKI: Mozilla's roots).
    pub roots: Arc<RootCertStore>,
    /// How long a Pub/Sub pull waits for messages.
    pub pull_wait: Duration,
    pub linger: Duration,
}

impl Default for Options {
    /// Google's own cloud. A QA build (feature `qa`, never a release one)
    /// takes another from `CAMSTEAD_QA_NEST_CLOUD` (the fake's address),
    /// and one more root from `CAMSTEAD_QA_NEST_CA` (the fake's RTSPS
    /// authority, DER): Google's certificates are still checked as ever.
    fn default() -> Self {
        #[cfg(feature = "qa")]
        if let Some(base) = std::env::var("CAMSTEAD_QA_NEST_CLOUD").ok().and_then(|b| url::Url::parse(&b).ok()) {
            warn!("a QA build: Google's cloud for Nest is {base}");
            let mut opts = Self::at(&base);
            if let Some(der) = std::env::var("CAMSTEAD_QA_NEST_CA").ok().and_then(|p| std::fs::read(p).ok()) {
                opts.add_root(der);
            }
            return opts;
        }
        Self::google()
    }
}

/// Mozilla's roots (webpki-roots): the same on every platform the hub
/// runs on, the phone's included.
pub fn web_roots() -> RootCertStore {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    roots
}

impl Options {
    /// Google's own cloud, whatever the build.
    pub fn google() -> Self {
        Self {
            endpoints: Endpoints::google(),
            call: CallConfig::default(),
            roots: Arc::new(web_roots()),
            pull_wait: PULL_WAIT,
            linger: LINGER,
        }
    }

    /// Google's cloud at one address (the fake cloud, QA): no STUN.
    pub fn at(base: &url::Url) -> Self {
        Self {
            endpoints: Endpoints::at(base),
            call: CallConfig {
                stun: Vec::new(),
                ..CallConfig::default()
            },
            ..Self::google()
        }
    }

    /// One more authority for RTSPS servers (tests and QA builds only: the
    /// fake's own). The web's roots stay.
    pub fn add_root(&mut self, der: Vec<u8>) {
        let mut roots = (*self.roots).clone();
        if roots.add(rustls::pki_types::CertificateDer::from(der)).is_ok() {
            self.roots = Arc::new(roots);
        }
    }
}

/// A sign-in waiting for the cameras the owner picks.
struct Pending {
    at: Instant,
    login: Login,
    token: Token,
}

pub struct NestFactory {
    opts: Options,
    http: reqwest::Client,
    accounts: Mutex<HashMap<String, Weak<Account>>>,
    /// Consent pages handed out: their `state`, by project and client.
    consents: Mutex<HashMap<String, (Instant, String)>>,
    pending: Mutex<HashMap<String, Pending>>,
    feeds: Arc<Feeds>,
}

impl Default for NestFactory {
    fn default() -> Self {
        Self::new(Options::default())
    }
}

/// What the add request says in `options.oauth`.
#[derive(Debug, Default)]
struct OAuthOptions {
    client_id: Option<String>,
    subscription: Option<String>,
    code: Option<String>,
}

fn oauth_options(options: &Value) -> OAuthOptions {
    let o = &options["oauth"];
    let s = |k: &str| o[k].as_str().map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
    OAuthOptions {
        client_id: s("clientId"),
        subscription: s("subscription"),
        code: s("code"),
    }
}

/// A Device Access project id: a UUID as the console shows it.
fn valid_project(p: &str) -> bool {
    (8..=64).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// A subscription's full name: `projects/{project}/subscriptions/{name}`.
fn valid_subscription(s: &str) -> bool {
    let parts: Vec<&str> = s.split('/').collect();
    parts.len() == 4
        && parts[0] == "projects"
        && parts[2] == "subscriptions"
        && !parts[1].is_empty()
        && !parts[3].is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~' | b'+' | b'%'))
}

fn key(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update([0]);
    }
    hex::encode(h.finalize())
}

impl NestFactory {
    pub fn new(opts: Options) -> Self {
        Self {
            opts,
            http: auth::http_client(),
            accounts: Mutex::new(HashMap::new()),
            consents: Mutex::new(HashMap::new()),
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

    /// The account's shared sign-in; `token` given: a fresh sign-in, which
    /// replaces the account's; else `login` is offered (a restore).
    fn account(&self, host: &str, project: &str, login: Login, token: Option<Token>) -> Arc<Account> {
        let mut map = self.accounts.lock().expect("poisoned");
        if let Some(a) = map.get(host).and_then(Weak::upgrade) {
            match token {
                Some(t) => a.replace(login, t),
                None => a.offer(login),
            }
            return a;
        }
        let a = Account::new(self.http.clone(), self.opts.endpoints.clone(), project, login, token);
        map.insert(host.to_string(), Arc::downgrade(&a));
        a
    }

    /// Google's consent page for this project and client, with a new
    /// `state` the code must come back with.
    fn consent(&self, project: &str, client: &Client) -> DriverError {
        let state = hex::encode(rand::random::<[u8; 16]>());
        {
            let mut c = self.consents.lock().expect("poisoned");
            c.retain(|_, (at, _)| at.elapsed() < CONSENT_KEPT);
            c.insert(key(&[project, &client.id]), (Instant::now(), state.clone()));
        }
        let url = auth::consent_url(&self.opts.endpoints, project, &client.id, &state);
        AuthError::ConsentNeeded(url).into()
    }

    /// The code the owner pasted, for the client's tokens.
    async fn exchange(&self, project: &str, client: &Client, pasted: &str) -> Result<(Login, Token), DriverError> {
        let state = self
            .consents
            .lock()
            .expect("poisoned")
            .get(&key(&[project, &client.id]))
            .filter(|(at, _)| at.elapsed() < CONSENT_KEPT)
            .map(|(_, s)| s.clone());
        let code = auth::code_from(pasted, state.as_deref())?;
        let (login, token) = auth::exchange(&self.http, &self.opts.endpoints, client, &code).await?;
        self.consents.lock().expect("poisoned").remove(&key(&[project, &client.id]));
        self.pending.lock().expect("poisoned").insert(
            key(&[project, &client.id, &client.secret]),
            Pending {
                at: Instant::now(),
                login: login.clone(),
                token: token.clone(),
            },
        );
        Ok((login, token))
    }

    /// A sign-in of the last few minutes for this project and client.
    fn kept(&self, project: &str, client: &Client) -> Option<(Login, Token)> {
        let mut p = self.pending.lock().expect("poisoned");
        p.retain(|_, s| s.at.elapsed() < SIGN_IN_KEPT);
        p.get(&key(&[project, &client.id, &client.secret]))
            .map(|s| (s.login.clone(), s.token.clone()))
    }

    fn camera(&self, host: &str, account: Arc<Account>, saved: Saved) -> NestCamera {
        let device = saved.device.clone();
        let acc = Arc::clone(&account);
        let cfg = self.opts.call.clone();
        let roots = Arc::clone(&self.opts.roots);
        let protocol = saved.protocol;
        let live = LiveVideo::new(
            format!("nest/{}", api::short(&device)),
            self.opts.linger,
            cfg.first_frame,
            move || {
                let acc = Arc::clone(&acc);
                let device = device.clone();
                let cfg = cfg.clone();
                let roots = Arc::clone(&roots);
                Box::pin(async move {
                    match protocol {
                        Protocol::WebRtc => crate::webrtc::start(acc, device, &cfg).await,
                        Protocol::Rtsp => crate::rtsp::start(acc, device, roots).await,
                    }
                })
            },
        );
        // The media engine opens the stream through the camera's own frame
        // source (ADR 0059); `main` and `sub` share it.
        let frames = FeedFrames::new(BRAND, Arc::new(NestFeeds(live.clone())) as Arc<dyn FeedOpener>);
        NestCamera {
            host: host.to_string(),
            saved,
            account,
            live,
            frames,
            feeds: Arc::clone(&self.feeds),
            pull_wait: self.opts.pull_wait,
            last: Mutex::new(None),
            recent: Arc::new(Mutex::new(None)),
        }
    }
}

/// What a camera keeps (`DriverInfo::extra`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Saved {
    /// `enterprises/{project}/devices/{id}`.
    device: String,
    kind: String,
    protocol: Protocol,
}

impl Saved {
    fn of(d: &Device) -> Result<Self, DriverError> {
        Ok(Self {
            device: d.name.clone(),
            kind: d.kind.clone(),
            protocol: d
                .protocol()
                .ok_or_else(|| DriverError::Unsupported("this Nest device streams in a way the hub doesn't speak".into()))?,
        })
    }

    fn to_json(&self) -> Value {
        json!({ "device": self.device, "kind": self.kind, "protocol": self.protocol.as_str() })
    }

    fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            device: v["device"].as_str()?.to_string(),
            kind: v["kind"].as_str().unwrap_or_default().to_string(),
            protocol: match v["protocol"].as_str()? {
                "RTSP" => Protocol::Rtsp,
                _ => Protocol::WebRtc,
            },
        })
    }
}

fn streams() -> Vec<StreamInfo> {
    // One stream serves both: Google sends one.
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
        name: "Google Nest".into(),
        model: None,
        channels: devices
            .iter()
            .take(usize::from(u8::MAX) + 1)
            .enumerate()
            .map(|(i, d)| DeviceChannel {
                channel: u8::try_from(i).unwrap_or(u8::MAX),
                name: d.display_name(),
                // Google doesn't say whether a camera is online.
                online: true,
                model: Some(d.model()),
                added: false,
                capabilities: d.capabilities(),
            })
            .collect(),
    }
}

fn info_of(d: &Device, index: u8, extra: Value) -> DriverInfo {
    DriverInfo {
        name: d.display_name(),
        model: Some(d.model()),
        firmware: None,
        serial: None,
        capabilities: d.capabilities(),
        streams: streams(),
        channel: Some(index),
        extra,
        factory_login: false,
    }
}

/// The devices sorted by their id: the same channel for a device each time
/// (Google promises no order).
fn sorted(mut devices: Vec<Device>) -> Vec<Device> {
    devices.sort_by(|a, b| a.id().cmp(b.id()));
    devices
}

#[async_trait]
impl DriverFactory for NestFactory {
    fn brand(&self) -> &str {
        BRAND
    }

    fn account_host(&self, username: &str) -> Option<String> {
        Some(crate::account_host(username))
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let project = req.username.trim();
        if !valid_project(project) {
            return Err(DriverError::InvalidSetting(
                "the Device Access project id, as its console shows it".into(),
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
        let o = oauth_options(&req.options);
        if o.subscription.as_deref().is_some_and(|s| !valid_subscription(s)) {
            return Err(DriverError::InvalidSetting(
                "the subscription's full name: projects/…/subscriptions/…".into(),
            ));
        }
        let host = crate::account_host(project);
        // A login the hub kept (signing in again, or a camera moved from
        // Phone only): its client; else the one the form gives.
        let kept = Login::decode(&req.password);
        let client = match &kept {
            Some(l) => Client {
                subscription: o.subscription.clone().or_else(|| l.client.subscription.clone()),
                ..l.client.clone()
            },
            None => {
                let id = o
                    .client_id
                    .clone()
                    .filter(|id| id.len() <= 128 && id.ends_with(".apps.googleusercontent.com"))
                    .ok_or_else(|| DriverError::InvalidSetting("the OAuth client's id (….apps.googleusercontent.com)".into()))?;
                if req.password.trim().is_empty() {
                    return Err(DriverError::InvalidSetting("the OAuth client's secret".into()));
                }
                Client {
                    id,
                    secret: req.password.trim().to_string(),
                    subscription: o.subscription.clone(),
                }
            }
        };
        let account = if let Some(pasted) = &o.code {
            let (login, token) = self.exchange(project, &client, pasted).await?;
            self.account(&host, project, login, Some(token))
        } else if let Some(mut login) = kept {
            login.client = client.clone();
            self.account(&host, project, login, None)
        } else if let Some((login, token)) = self.kept(project, &client) {
            // (The map's lock is let go before `account` takes it again.)
            let held = self.accounts.lock().expect("poisoned").get(&host).and_then(Weak::upgrade);
            match held {
                // Cameras hold it: as it is (it may have changed since).
                Some(a) if !a.revoked() => a,
                _ => self.account(&host, project, login, Some(token)),
            }
        } else {
            return Err(self.consent(project, &client));
        };
        let devices = match api::devices(&account).await {
            Ok(d) => sorted(d),
            // Google no longer takes it: the owner allows the hub again.
            Err(auth::ApiError::Auth(AuthError::Revoked)) if o.code.is_none() => return Err(self.consent(project, &client)),
            Err(e) => return Err(e.into()),
        };
        if devices.is_empty() {
            return Err(DriverError::Unsupported(
                "the Google account shared no cameras or doorbells with this project".into(),
            ));
        }
        let Some(index) = chosen else {
            return Err(DriverError::ChooseChannel(Box::new(listing(&devices))));
        };
        let device = devices
            .get(usize::from(index))
            .cloned()
            .ok_or_else(|| DriverError::Unsupported(format!("this account shares no camera {}", u32::from(index) + 1)))?;
        let saved = Saved::of(&device)?;
        let mut extra = saved.to_json();
        extra[KEEP_AS_PASSWORD] = json!(account.login().encode());
        let info = info_of(&device, index, extra);
        info!(account = %host, device = %api::short(&device.name), protocol = saved.protocol.as_str(), channel = index, "Nest camera added");
        let camera = self.camera(&host, account, saved);
        *camera.last.lock().expect("poisoned") = Some((Instant::now(), device));
        Ok((Arc::new(camera), info))
    }

    fn restore(&self, host: &str, username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let saved = Saved::from_json(extra).ok_or_else(|| DriverError::InvalidSetting("Nest details missing".into()))?;
        let login = Login::decode(password).ok_or(DriverError::AuthFailed)?;
        let account = self.account(host, username.trim(), login, None);
        Ok(Arc::new(self.camera(host, account, saved)))
    }
}

/// One Nest camera or doorbell.
pub struct NestCamera {
    host: String,
    saved: Saved,
    account: Arc<Account>,
    live: LiveVideo,
    /// The stream as the media engine's frame source (ADR 0059).
    frames: Arc<FeedFrames>,
    feeds: Arc<Feeds>,
    pull_wait: Duration,
    /// The device as last read, and when.
    last: Mutex<Option<(Instant, Device)>>,
    /// The newest event Google can make a picture of: when, and its id.
    recent: Arc<Mutex<Option<(Instant, String)>>>,
}

impl NestCamera {
    /// The camera's live streams (tests, the hub's checks).
    pub fn live(&self) -> &LiveVideo {
        &self.live
    }

    /// `enterprises/{project}/devices/{id}`.
    pub fn device_name(&self) -> &str {
        &self.saved.device
    }

    /// The device now, from the account's list.
    async fn device(&self) -> Result<Device, DriverError> {
        let all = api::devices(&self.account).await?;
        let d = all
            .into_iter()
            .find(|d| d.name == self.saved.device)
            .ok_or_else(|| DriverError::Offline("the Google account no longer shares this device".into()))?;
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

#[async_trait]
impl CameraDriver for NestCamera {
    fn host(&self) -> &str {
        &self.host
    }

    /// `nest://<account host>/<stream>`, no login: the engine opens it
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
        let all = sorted(api::devices(&self.account).await?);
        let index = all
            .iter()
            .position(|x| x.name == self.saved.device)
            .ok_or_else(|| DriverError::Offline("the Google account no longer shares this device".into()))?;
        let d = all[index].clone();
        *self.last.lock().expect("poisoned") = Some((Instant::now(), d.clone()));
        Ok(Some(info_of(&d, u8::try_from(index).unwrap_or(u8::MAX), self.saved.to_json())))
    }

    /// Google makes a picture only for an event, within 30 s of it
    /// (`CameraEventImage`): the newest event's, when there is one that
    /// recent. Nothing else: no live picture is asked of Google.
    async fn snapshot(&self, _stream: StreamId) -> Result<Bytes, DriverError> {
        let recent = self
            .recent
            .lock()
            .expect("poisoned")
            .clone()
            .filter(|(at, _)| at.elapsed() < EVENT_IMAGE_WITHIN);
        let Some((_, event_id)) = recent else {
            return Err(DriverError::Unsupported(
                "Google gives a Nest camera's picture only for an event".into(),
            ));
        };
        let d = self.device_fresh(RECHECK_EVERY).await?;
        if !d.event_images() {
            return Err(DriverError::Unsupported("Google makes no pictures for this camera's events".into()));
        }
        Ok(api::event_image(&self.account, &self.saved.device, &event_id, EVENT_IMAGE_WIDTH).await?)
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("Nest cameras don't turn through Google's API".into()))
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("Google's API for Nest has no siren".into()))
    }

    /// The SDM API has no talk-back (ADR 0064).
    async fn open_talk(&self) -> Result<Box<dyn TalkSink>, DriverError> {
        Err(DriverError::Unsupported("Google's API for Nest has no two-way talk".into()))
    }

    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        self.device().await?;
        let rx = match self.account.login().client.subscription {
            Some(sub) => {
                let key = format!("{}/{sub}", self.host);
                Some(self.feeds.subscribe(&key, Arc::clone(&self.account), &sub, self.pull_wait).await?)
            }
            // No subscription given: no events, the camera still plays.
            None => None,
        };
        let state = Watch {
            rx,
            tracker: Tracker::default(),
            device: self.saved.device.clone(),
            tick: tokio::time::interval(Duration::from_secs(1)),
            recheck: tokio::time::interval_at(Instant::now() + RECHECK_EVERY, RECHECK_EVERY),
            account: Arc::clone(&self.account),
            recent: Arc::clone(&self.recent),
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
    rx: Option<tokio::sync::broadcast::Receiver<Item>>,
    tracker: Tracker,
    device: String,
    tick: tokio::time::Interval,
    recheck: tokio::time::Interval,
    account: Arc<Account>,
    recent: Arc<Mutex<Option<(Instant, String)>>>,
    started: bool,
}

async fn recv(rx: &mut Option<tokio::sync::broadcast::Receiver<Item>>) -> Result<Item, RecvError> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

impl Watch {
    async fn next(&mut self) -> Option<DriverEvent> {
        if !self.started {
            self.started = true;
            return Some(DriverEvent::Detections(BTreeSet::new()));
        }
        loop {
            tokio::select! {
                item = recv(&mut self.rx) => match item {
                    Ok(Item::Event(e)) if e.device == self.device => {
                        if let Some(id) = &e.event_id
                            && !e.kinds.iter().all(|k| *k == Kind::Clip)
                        {
                            *self.recent.lock().expect("poisoned") = Some((Instant::now(), id.clone()));
                        }
                        if self.tracker.event(&e, Instant::now()) {
                            return Some(DriverEvent::Detections(self.tracker.current()));
                        }
                    }
                    Ok(Item::Event(_)) | Err(RecvError::Lagged(_)) => {}
                    Ok(Item::Down(e)) => {
                        warn!(device = %api::short(&self.device), "Google's events stopped: {e}");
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
                        Ok(all) if all.iter().any(|d| d.name == self.device) => {}
                        _ => return None,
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
    fn what_the_form_gives_is_checked() {
        assert!(valid_project("a1b2c3d4-0000-4000-8000-000000000001"));
        assert!(!valid_project("short") && !valid_project("has space in it") && !valid_project("../../x/y/z"));
        assert!(valid_subscription("projects/my-cloud-123/subscriptions/camstead-nest"));
        assert!(!valid_subscription("camstead-nest"));
        assert!(!valid_subscription("projects/p/topics/t"));
        assert!(!valid_subscription("projects/p/subscriptions/a b"));
        let o = oauth_options(&json!({"oauth": {"clientId": " id.apps.googleusercontent.com ", "code": "", "subscription": null}}));
        assert_eq!(o.client_id.as_deref(), Some("id.apps.googleusercontent.com"));
        assert!(o.code.is_none() && o.subscription.is_none());
    }

    #[test]
    fn a_camera_s_details_round_trip() {
        let s = Saved {
            device: "enterprises/p/devices/d1".into(),
            kind: api::DOORBELL.into(),
            protocol: Protocol::Rtsp,
        };
        assert_eq!(Saved::from_json(&s.to_json()), Some(s));
        assert_eq!(Saved::from_json(&json!({})), None);
    }
}
