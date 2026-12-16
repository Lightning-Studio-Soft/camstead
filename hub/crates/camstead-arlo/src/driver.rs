//! `ArloFactory` and `ArloCamera`: the hub's driver for Arlo (ADR 0065).
//!
//! Adding: the account's email and password (the camera's user name and
//! password), then the code Arlo sends when it wants one (`CodeNeeded`,
//! sent again as the `makerCode` option; the hub keeps the half-done
//! sign-in in memory meanwhile). The sign-in is kept 15 minutes, so each
//! chosen camera is added without another code. The account's cameras and
//! doorbells (those on a base station and those on Wi-Fi alone) are its
//! channels, in their ids' order.
//!
//! What a camera keeps: its Arlo id and base station in `extra`, and as its
//! password the [`Login`] (the account's password, the hub's device id and
//! the trusted-browser cookie), handed to the hub through
//! `extra[KEEP_AS_PASSWORD]` and kept up to date through `login_updates`.
//! Cameras of one account share one [`Account`] (one session, one sign-in
//! at a time) and one event connection.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_cloudkeys::session::{SharedSession, Timing};
use camstead_cloudkeys::tls::MakerTrust;
use camstead_cloudkeys::{FeedFrames, FeedOpener};
use camstead_core::api::{DeviceChannel, DeviceChannels, DeviceKind, PtzRequest, StreamId, StreamInfo};
use camstead_core::driver::{
    CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, KEEP_AS_PASSWORD, StreamSource,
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
use crate::auth::{self, Account, AuthError, Endpoints, Login, Session};
use crate::events::{FeedConfig, Feeds, Item, PING_EVERY, Tracker};

pub const BRAND: &str = "arlo";

/// How long a sign-in is kept for the cameras the owner picks next, and a
/// code asked for waits to be typed.
const SIGN_IN_KEPT: Duration = Duration::from_secs(15 * 60);
/// How long Arlo's stream outlives its last viewer.
pub const LINGER: Duration = Duration::from_secs(10);
/// How often a camera's device is read again for its state.
const RECHECK_EVERY: Duration = Duration::from_secs(60);
/// The domains Arlo's media servers, broker and pictures are in.
pub const ARLO_DOMAINS: &[&str] = &["arlo.com", "arloxcld.com"];

/// How the driver reaches Arlo.
#[derive(Debug, Clone)]
pub struct Options {
    pub endpoints: Endpoints,
    /// What the media servers and the event broker must show.
    pub trust: MakerTrust,
    /// Where the last pictures may come from (https only).
    pub image_domains: Vec<String>,
    pub timing: Timing,
    pub ping_every: Duration,
}

impl Default for Options {
    /// Arlo's own cloud. A QA build (feature `qa`, never a release one)
    /// takes the fake's address from `CAMSTEAD_QA_ARLO_CLOUD`, its
    /// authority (a PEM file) from `CAMSTEAD_QA_ARLO_CA` and its domain from
    /// `CAMSTEAD_QA_ARLO_DOMAIN`.
    fn default() -> Self {
        #[cfg(feature = "qa")]
        if let Some(base) = std::env::var("CAMSTEAD_QA_ARLO_CLOUD").ok().and_then(|b| url::Url::parse(&b).ok()) {
            let ca = std::env::var("CAMSTEAD_QA_ARLO_CA")
                .ok()
                .and_then(|p| std::fs::read_to_string(p).ok())
                .and_then(|pem| camstead_cloudkeys::tls::pem_der(&pem));
            let domain = std::env::var("CAMSTEAD_QA_ARLO_DOMAIN").unwrap_or_else(|_| "arlo.test".into());
            if let Some(ca) = ca {
                warn!("a QA build: Arlo's cloud is {base}");
                return Self::at(&base, ca, &domain);
            }
        }
        Self::arlo()
    }
}

impl Options {
    /// Arlo's own cloud, whatever the build.
    pub fn arlo() -> Self {
        Self {
            endpoints: Endpoints::arlo(),
            trust: MakerTrust::web(ARLO_DOMAINS),
            image_domains: ARLO_DOMAINS.iter().map(|d| d.to_string()).collect(),
            timing: Timing {
                linger: LINGER,
                ..Timing::default()
            },
            ping_every: PING_EVERY,
        }
    }

    /// Arlo's cloud at one address (the fake, QA): its media server's and
    /// broker's certificates from the authority `ca`, in `domain`.
    pub fn at(base: &url::Url, ca: rustls::pki_types::CertificateDer<'static>, domain: &str) -> Self {
        let mut roots = rustls::RootCertStore::empty();
        roots.add(ca).expect("the fake's authority");
        Self {
            endpoints: Endpoints::at(base),
            trust: MakerTrust {
                roots: Arc::new(roots),
                domains: vec![domain.to_string()],
            },
            image_domains: vec![domain.to_string()],
            ..Self::arlo()
        }
    }
}

/// A sign-in waiting for the cameras the owner picks.
struct SignedIn {
    at: Instant,
    login: Login,
    session: Session,
}

/// A code Arlo sent, waiting for the owner to type it.
struct CodeWait {
    at: Instant,
    login: Login,
    pending: auth::Pending,
}

pub struct ArloFactory {
    opts: Options,
    http: reqwest::Client,
    tls: Arc<rustls::ClientConfig>,
    accounts: Mutex<HashMap<String, Weak<Account>>>,
    signed: Mutex<HashMap<String, SignedIn>>,
    codes: Mutex<HashMap<String, CodeWait>>,
    feeds: Arc<Feeds>,
}

impl Default for ArloFactory {
    fn default() -> Self {
        Self::new(Options::default())
    }
}

impl ArloFactory {
    pub fn new(opts: Options) -> Self {
        let tls = opts.trust.client_config().expect("a TLS configuration");
        Self {
            opts,
            http: auth::http_client(),
            tls,
            accounts: Mutex::new(HashMap::new()),
            signed: Mutex::new(HashMap::new()),
            codes: Mutex::new(HashMap::new()),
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

    /// The account's shared sign-in; a fresh `session` replaces its own, a
    /// kept login alone is offered (a restore).
    fn account(&self, host: &str, email: &str, login: Login, session: Option<Session>) -> Arc<Account> {
        let mut map = self.accounts.lock().expect("poisoned");
        if let Some(a) = map.get(host).and_then(Weak::upgrade) {
            match session {
                Some(s) => a.replace(login, s),
                None => a.offer(login),
            }
            return a;
        }
        let a = Account::new(self.http.clone(), self.opts.endpoints.clone(), email, login, session);
        map.insert(host.to_string(), Arc::downgrade(&a));
        a
    }

    fn existing(&self, host: &str) -> Option<Arc<Account>> {
        self.accounts.lock().expect("poisoned").get(host).and_then(Weak::upgrade)
    }

    /// The account, signed in: with a sign-in from the last few minutes,
    /// else afresh (Arlo may send a code; the half-done sign-in waits).
    async fn account_for(&self, host: &str, email: &str, password: &str, code: Option<&str>) -> Result<Arc<Account>, DriverError> {
        let key = pending_key(email, password);
        if code.is_none() {
            let kept = {
                let mut s = self.signed.lock().expect("poisoned");
                s.retain(|_, x| x.at.elapsed() < SIGN_IN_KEPT);
                s.get(&key).map(|x| (x.login.clone(), x.session.clone()))
            };
            if let Some((login, session)) = kept {
                let account = match self.existing(host) {
                    Some(a) if !a.revoked() => a,
                    _ => self.account(host, email, login, Some(session)),
                };
                if !account.revoked() {
                    return Ok(account);
                }
                self.signed.lock().expect("poisoned").remove(&key);
            }
        }
        let waiting = {
            let mut c = self.codes.lock().expect("poisoned");
            c.retain(|_, w| w.at.elapsed() < SIGN_IN_KEPT);
            if code.is_some() { c.remove(&key) } else { None }
        };
        let (mut login, mut pending) = match waiting {
            Some(w) => (w.login, Some(w.pending)),
            None => {
                // Signing in again keeps the hub's device id and trusted
                // browser: Arlo may then not ask for a code at all.
                let mut l = self.existing(host).map(|a| a.login()).unwrap_or_else(|| Login::new(password));
                l.pw = password.to_string();
                (l, None)
            }
        };
        let r = auth::sign_in(&self.http, &self.opts.endpoints, email, &mut login, code, &mut pending, true).await;
        match r {
            Ok(session) => {
                self.signed.lock().expect("poisoned").insert(
                    key,
                    SignedIn {
                        at: Instant::now(),
                        login: login.clone(),
                        session: session.clone(),
                    },
                );
                Ok(self.account(host, email, login, Some(session)))
            }
            Err(e @ (AuthError::NeedsCode(_) | AuthError::WrongCode)) => {
                if let Some(p) = pending {
                    self.codes.lock().expect("poisoned").insert(
                        key,
                        CodeWait {
                            at: Instant::now(),
                            login,
                            pending: p,
                        },
                    );
                }
                Err(e.into())
            }
            Err(e) => Err(e.into()),
        }
    }

    fn camera(&self, host: &str, account: Arc<Account>, saved: Saved) -> ArloCamera {
        let id = saved.device.clone();
        let acc = Arc::clone(&account);
        let tls = Arc::clone(&self.tls);
        let session = SharedSession::new(format!("arlo/{}", short(&id)), auth::MAKER, self.opts.timing, move || {
            let acc = Arc::clone(&acc);
            let id = id.clone();
            let tls = Arc::clone(&tls);
            Box::pin(async move { crate::live::start(acc, id, tls).await })
        });
        // The media engine opens the stream through the camera's own frame
        // source (ADR 0059); `main` and `sub` share it.
        let frames = FeedFrames::new(BRAND, Arc::new(session.clone()) as Arc<dyn FeedOpener>);
        ArloCamera {
            host: host.to_string(),
            saved,
            account,
            session,
            frames,
            feeds: Arc::clone(&self.feeds),
            feed: FeedConfig {
                tls: Arc::clone(&self.tls),
                ping_every: self.opts.ping_every,
            },
            image_domains: self.opts.image_domains.clone(),
            last: Mutex::new(None),
        }
    }
}

fn short(id: &str) -> &str {
    &id[..id.len().min(6)]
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
    device: String,
    parent: String,
    model: String,
}

impl Saved {
    fn of(d: &Device) -> Self {
        Self {
            device: d.device_id.clone(),
            parent: d.parent().to_string(),
            model: d.model_id.clone(),
        }
    }

    fn to_json(&self) -> Value {
        json!({ "device": self.device, "parent": self.parent, "model": self.model })
    }

    fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            device: v["device"].as_str().filter(|s| !s.is_empty())?.to_string(),
            parent: v["parent"].as_str().unwrap_or_default().to_string(),
            model: v["model"].as_str().unwrap_or_default().to_string(),
        })
    }
}

fn streams() -> Vec<StreamInfo> {
    // One stream serves both: Arlo sends one.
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

/// The account's cameras to choose from: each named, with its model and,
/// on a base station, the base station's name.
fn listing(all: &[Device]) -> DeviceChannels {
    let cams = api::cameras(all);
    DeviceChannels {
        kind: DeviceKind::Account,
        name: "Arlo".into(),
        model: None,
        channels: cams
            .iter()
            .take(usize::from(u8::MAX) + 1)
            .enumerate()
            .map(|(i, d)| {
                let base = all.iter().find(|b| d.on_base() && b.device_id == d.parent());
                DeviceChannel {
                    channel: u8::try_from(i).unwrap_or(u8::MAX),
                    name: d.name(),
                    online: d.online(),
                    model: Some(match base {
                        Some(b) => format!("{}, {}", d.model(), b.name()),
                        None => d.model(),
                    }),
                    added: false,
                    capabilities: d.capabilities(),
                }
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
impl DriverFactory for ArloFactory {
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
                "sign in with the Arlo account's email and password".into(),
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
        let code = camstead_cloudkeys::policy::code(&req.options);
        let code = code.as_deref();
        let host = crate::account_host(email);
        // A login the hub kept (a camera moved from Phone only to a hub):
        // the account signs in with it by itself.
        let kept = Login::decode_kept(&req.password);
        let mut account = match &kept {
            Some(login) => self.account(&host, email, login.clone(), None),
            None => self.account_for(&host, email, &req.password, code).await?,
        };
        let all = match api::all_devices(&account).await {
            // A kept sign-in Arlo stopped taking: once more, afresh.
            Err(auth::ApiError::Auth(_)) if code.is_none() && kept.is_none() => {
                self.signed.lock().expect("poisoned").remove(&pending_key(email, &req.password));
                account = self.account_for(&host, email, &req.password, None).await?;
                api::all_devices(&account).await?
            }
            r => r?,
        };
        let cams = api::cameras(&all);
        if cams.is_empty() {
            return Err(DriverError::Unsupported("this Arlo account has no cameras or doorbells".into()));
        }
        let Some(index) = chosen else {
            return Err(DriverError::ChooseChannel(Box::new(listing(&all))));
        };
        let device = cams
            .get(usize::from(index))
            .cloned()
            .ok_or_else(|| DriverError::Unsupported(format!("this Arlo account has no camera {}", u32::from(index) + 1)))?;
        let saved = Saved::of(&device);
        let mut extra = saved.to_json();
        extra[KEEP_AS_PASSWORD] = json!(account.login().encode());
        let info = info_of(&device, index, extra);
        info!(account = %host, device = %short(&device.device_id), model = %device.model(), channel = index, "Arlo camera added");
        let camera = self.camera(&host, account, saved);
        *camera.last.lock().expect("poisoned") = Some((Instant::now(), device));
        Ok((Arc::new(camera), info))
    }

    fn restore(&self, host: &str, username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let saved = Saved::from_json(extra).ok_or_else(|| DriverError::InvalidSetting("Arlo details missing".into()))?;
        let login = Login::decode_kept(password).ok_or(DriverError::AuthFailed)?;
        let account = self.account(host, username, login, None);
        Ok(Arc::new(self.camera(host, account, saved)))
    }
}

/// One Arlo camera or doorbell.
pub struct ArloCamera {
    host: String,
    saved: Saved,
    account: Arc<Account>,
    session: SharedSession,
    /// The session as the media engine's frame source (ADR 0059).
    frames: Arc<FeedFrames>,
    feeds: Arc<Feeds>,
    feed: FeedConfig,
    image_domains: Vec<String>,
    /// The device as last read, and when.
    last: Mutex<Option<(Instant, Device)>>,
}

impl ArloCamera {
    /// The camera's stream sessions (tests, the hub's checks).
    pub fn session(&self) -> &SharedSession {
        &self.session
    }

    pub fn device_id(&self) -> &str {
        &self.saved.device
    }

    async fn device(&self) -> Result<Device, DriverError> {
        let all = api::all_devices(&self.account).await?;
        let d = all
            .into_iter()
            .find(|d| d.device_id == self.saved.device)
            .ok_or_else(|| DriverError::Offline("the Arlo account no longer has this camera".into()))?;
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
    DriverError::Offline(format!("Arlo says {} is offline", d.name()))
}

#[async_trait]
impl CameraDriver for ArloCamera {
    fn host(&self) -> &str {
        &self.host
    }

    /// `arlo://<account host>/<stream>`, no login: the engine opens it
    /// through [`Self::frame_source`].
    fn stream_source(&self, stream: StreamId) -> StreamSource {
        self.frames.link(&self.host, stream)
    }

    fn frame_source(&self) -> Option<Arc<dyn FrameSource>> {
        Some(Arc::clone(&self.frames) as Arc<dyn FrameSource>)
    }

    fn set_cloud_video(&self, on: bool) {
        self.session.set_allowed(on);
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
        let all = api::all_devices(&self.account).await?;
        let cams = api::cameras(&all);
        let index = cams.iter().position(|x| x.device_id == self.saved.device);
        let d = index
            .and_then(|i| cams.get(i).cloned())
            .ok_or_else(|| DriverError::Offline("the Arlo account no longer has this camera".into()))?;
        *self.last.lock().expect("poisoned") = Some((Instant::now(), d.clone()));
        let index = u8::try_from(index.unwrap_or(0)).unwrap_or(u8::MAX);
        Ok(Some(info_of(&d, index, self.saved.to_json())))
    }

    /// The last picture Arlo has (after a recording or a stream): asking
    /// for a new one would wake a battery camera, so the hub never does.
    async fn snapshot(&self, _stream: StreamId) -> Result<Bytes, DriverError> {
        let d = self.device_fresh(RECHECK_EVERY).await?;
        let url = d
            .presigned_last_image_url
            .clone()
            .filter(|u| !u.is_empty())
            .ok_or_else(|| DriverError::Unsupported("Arlo has no picture of this camera yet".into()))?;
        match api::last_image(&self.account, &url, &self.image_domains).await {
            Ok(jpeg) => Ok(jpeg),
            // A link that lapsed (they last a day): the device list again.
            Err(_) => {
                let d = self.device().await?;
                let url = d.presigned_last_image_url.unwrap_or_default();
                Ok(api::last_image(&self.account, &url, &self.image_domains).await?)
            }
        }
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("Arlo cameras don't turn".into()))
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("Arlo's siren isn't reached from the hub".into()))
    }

    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let d = self.device().await?;
        if !d.online() {
            return Err(offline(&d));
        }
        let base = d.on_base().then(|| d.parent().to_string());
        let rx = self
            .feeds
            .subscribe(&self.host, Arc::clone(&self.account), base, self.feed.clone())
            .await?;
        let state = Watch {
            rx,
            tracker: Tracker::default(),
            device: self.saved.device.clone(),
            tick: tokio::time::interval(Duration::from_secs(1)),
            recheck: tokio::time::interval_at(Instant::now() + RECHECK_EVERY, RECHECK_EVERY),
            account: Arc::clone(&self.account),
            started: false,
        };
        Ok(futures::stream::unfold(state, |mut w| async move { w.next().await.map(|e| (e, w)) }).boxed())
    }

    async fn close(&self) {
        self.session.set_allowed(false);
    }
}

/// A camera's event stream.
struct Watch {
    rx: tokio::sync::broadcast::Receiver<Item>,
    tracker: Tracker,
    device: String,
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
                    Ok(Item::Event(e)) if e.device == self.device => {
                        if self.tracker.event(&e, Instant::now()) {
                            return Some(DriverEvent::Detections(self.tracker.current()));
                        }
                    }
                    Ok(Item::Event(_)) | Err(RecvError::Lagged(_)) => {}
                    Ok(Item::Down(e)) => {
                        warn!(device = %short(&self.device), "Arlo's events stopped: {e}");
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
                    match api::all_devices(&self.account).await {
                        Ok(all) => match all.iter().find(|d| d.device_id == self.device) {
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
