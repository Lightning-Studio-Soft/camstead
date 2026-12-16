//! `BlinkFactory` and `BlinkCamera`: the hub's driver for Blink (ADR 0066).
//!
//! Adding: the account's email and password (the camera's user name and
//! password), then the PIN Blink sends (`CodeNeeded`, sent again as the
//! `makerCode` option; the half-done sign-in waits in memory meanwhile).
//! The sign-in is kept 15 minutes, so each chosen camera is added without
//! another PIN. The account's cameras (on their Sync Modules), Minis and
//! doorbells are its channels, in their ids' order.
//!
//! What a camera keeps: its Blink id, network, kind and serial in `extra`,
//! and as its password only the [`Login`] (Blink's refresh token and the
//! hub's hardware id), handed to the hub through `extra[KEEP_AS_PASSWORD]`
//! and kept up to date through `login_updates`. The account's password is
//! never kept. Cameras of one account share one [`Account`] and one poll
//! of its clips.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_cloudkeys::session::{MakerStream, SharedSession, Timing};
use camstead_cloudkeys::tls::MakerTrust;
use camstead_cloudkeys::{FeedError, FeedFrames, FeedOpener};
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

use crate::api::{self, Device, Homescreen, Kind};
use crate::auth::{self, Account, AuthError, Endpoints, Login, Token};
use crate::events::{Feeds, Item, POLL_EVERY, Tracker};
use crate::immis::{self, ImmisStream};

pub const BRAND: &str = "blink";

const SIGN_IN_KEPT: Duration = Duration::from_secs(15 * 60);
pub const LINGER: Duration = Duration::from_secs(10);
const RECHECK_EVERY: Duration = Duration::from_secs(60);
/// The homescreen is read at most this often (blinkpy throttles it too).
const HOMESCREEN_FRESH: Duration = Duration::from_secs(30);

/// How the driver reaches Blink.
#[derive(Debug, Clone)]
pub struct Options {
    pub endpoints: Endpoints,
    /// What the live-view servers must show.
    pub trust: MakerTrust,
    pub timing: Timing,
    pub poll_every: Duration,
}

impl Default for Options {
    /// Blink's own cloud. A QA build (feature `qa`, never a release one)
    /// takes the fake's address from `CAMSTEAD_QA_BLINK_CLOUD`, its
    /// authority (a PEM file) from `CAMSTEAD_QA_BLINK_CA` and its domain from
    /// `CAMSTEAD_QA_BLINK_DOMAIN`.
    fn default() -> Self {
        #[cfg(feature = "qa")]
        if let Some(base) = std::env::var("CAMSTEAD_QA_BLINK_CLOUD").ok().and_then(|b| url::Url::parse(&b).ok()) {
            let ca = std::env::var("CAMSTEAD_QA_BLINK_CA")
                .ok()
                .and_then(|p| std::fs::read_to_string(p).ok())
                .and_then(|pem| camstead_cloudkeys::tls::pem_der(&pem));
            let domain = std::env::var("CAMSTEAD_QA_BLINK_DOMAIN").unwrap_or_else(|_| "blink.test".into());
            if let Some(ca) = ca {
                warn!("a QA build: Blink's cloud is {base}");
                return Self::at(&base, ca, &domain);
            }
        }
        Self::blink()
    }
}

impl Options {
    pub fn blink() -> Self {
        Self {
            endpoints: Endpoints::blink(),
            trust: MakerTrust::web(immis::DOMAINS),
            timing: Timing {
                linger: LINGER,
                ..Timing::default()
            },
            poll_every: POLL_EVERY,
        }
    }

    /// Blink's cloud at one address (the fake, QA): its live-view server's
    /// certificate from the authority `ca`, in `domain`.
    pub fn at(base: &url::Url, ca: rustls::pki_types::CertificateDer<'static>, domain: &str) -> Self {
        let mut roots = rustls::RootCertStore::empty();
        roots.add(ca).expect("the fake's authority");
        Self {
            endpoints: Endpoints::at(base),
            trust: MakerTrust {
                roots: Arc::new(roots),
                domains: vec![domain.to_string()],
            },
            ..Self::blink()
        }
    }
}

struct SignedIn {
    at: Instant,
    login: Login,
    token: Token,
}

struct CodeWait {
    at: Instant,
    pending: auth::Pending,
}

pub struct BlinkFactory {
    opts: Options,
    http: reqwest::Client,
    tls: Arc<rustls::ClientConfig>,
    accounts: Mutex<HashMap<String, Weak<Account>>>,
    signed: Mutex<HashMap<String, SignedIn>>,
    codes: Mutex<HashMap<String, CodeWait>>,
    feeds: Arc<Feeds>,
}

impl Default for BlinkFactory {
    fn default() -> Self {
        Self::new(Options::default())
    }
}

impl BlinkFactory {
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

    fn existing(&self, host: &str) -> Option<Arc<Account>> {
        self.accounts.lock().expect("poisoned").get(host).and_then(Weak::upgrade)
    }

    async fn account_for(&self, host: &str, email: &str, password: &str, code: Option<&str>) -> Result<Arc<Account>, DriverError> {
        let key = pending_key(email, password);
        if code.is_none() {
            let kept = {
                let mut s = self.signed.lock().expect("poisoned");
                s.retain(|_, x| x.at.elapsed() < SIGN_IN_KEPT);
                s.get(&key).map(|x| (x.login.clone(), x.token.clone()))
            };
            if let Some((login, token)) = kept {
                let account = match self.existing(host) {
                    Some(a) if !a.revoked() => a,
                    _ => self.account(host, login, Some(token)),
                };
                if !account.revoked() {
                    return Ok(account);
                }
                self.signed.lock().expect("poisoned").remove(&key);
            }
        }
        let mut pending = {
            let mut c = self.codes.lock().expect("poisoned");
            c.retain(|_, w| w.at.elapsed() < SIGN_IN_KEPT);
            if code.is_some() { c.remove(&key).map(|w| w.pending) } else { None }
        };
        // Signing in again keeps the hub's hardware id: the same device to Blink.
        let hid = self.existing(host).map(|a| a.login().hid).unwrap_or_else(auth::new_hardware_id);
        let r = auth::sign_in(&self.http, &self.opts.endpoints, email, password, &hid, code, &mut pending).await;
        match r {
            Ok((login, token)) => {
                self.signed.lock().expect("poisoned").insert(
                    key,
                    SignedIn {
                        at: Instant::now(),
                        login: login.clone(),
                        token: token.clone(),
                    },
                );
                Ok(self.account(host, login, Some(token)))
            }
            Err(e @ (AuthError::NeedsCode(_) | AuthError::WrongCode)) => {
                if let Some(p) = pending {
                    self.codes.lock().expect("poisoned").insert(
                        key,
                        CodeWait {
                            at: Instant::now(),
                            pending: p,
                        },
                    );
                }
                Err(e.into())
            }
            Err(e) => Err(e.into()),
        }
    }

    fn camera(&self, host: &str, account: Arc<Account>, saved: Saved) -> BlinkCamera {
        let acc = Arc::clone(&account);
        let tls = Arc::clone(&self.tls);
        let id = saved.device;
        let session = SharedSession::new(format!("blink/{id}"), auth::MAKER, self.opts.timing, move || {
            let acc = Arc::clone(&acc);
            let tls = Arc::clone(&tls);
            Box::pin(async move {
                let home = api::homescreen(&acc).await.map_err(|e| match e {
                    auth::ApiError::Auth(_) => FeedError::Refused,
                    auth::ApiError::Offline(m) => FeedError::CloudDown(m),
                    e => FeedError::Camera(e.to_string()),
                })?;
                let device = home
                    .devices()
                    .into_iter()
                    .find(|d| d.id == id)
                    .ok_or_else(|| FeedError::Camera("the Blink account no longer has this camera".into()))?;
                if !device.online() {
                    return Err(FeedError::Camera(format!("Blink says {} is offline", device.name())));
                }
                let s = ImmisStream::start(acc, device, tls).await?;
                Ok(Box::new(s) as Box<dyn MakerStream>)
            })
        });
        let frames = FeedFrames::new(BRAND, Arc::new(session.clone()) as Arc<dyn FeedOpener>);
        BlinkCamera {
            host: host.to_string(),
            saved,
            account,
            session,
            frames,
            feeds: Arc::clone(&self.feeds),
            poll_every: self.opts.poll_every,
            last: Mutex::new(None),
        }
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
    network: u64,
}

impl Saved {
    fn of(d: &Device) -> Self {
        Self {
            device: d.id,
            network: d.network_id,
        }
    }

    fn to_json(&self) -> Value {
        json!({ "device": self.device, "network": self.network })
    }

    fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            device: v["device"].as_u64()?,
            network: v["network"].as_u64().unwrap_or_default(),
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

/// The account's cameras: a Sync Module's named with it.
fn listing(home: &Homescreen) -> DeviceChannels {
    DeviceChannels {
        kind: DeviceKind::Account,
        name: "Blink".into(),
        model: None,
        channels: home
            .devices()
            .iter()
            .take(usize::from(u8::MAX) + 1)
            .enumerate()
            .map(|(i, d)| DeviceChannel {
                channel: u8::try_from(i).unwrap_or(u8::MAX),
                name: d.name(),
                online: d.online(),
                model: Some(match (d.kind, home.sync_module(d.network_id)) {
                    (Kind::Camera, Some(sm)) if !sm.name.trim().is_empty() => format!("{}, {}", d.model(), sm.name.trim()),
                    _ => d.model(),
                }),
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
        firmware: d.fw_version.clone().filter(|f| !f.is_empty()),
        serial: None,
        capabilities: d.capabilities(),
        streams: streams(),
        channel: Some(index),
        extra,
        factory_login: false,
    }
}

#[async_trait]
impl DriverFactory for BlinkFactory {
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
                "sign in with the Blink account's email and password".into(),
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
        let kept = Login::decode_kept(&req.password);
        let mut account = match &kept {
            Some(login) => self.account(&host, login.clone(), None),
            None => self.account_for(&host, email, &req.password, code).await?,
        };
        let home = match api::homescreen(&account).await {
            Err(auth::ApiError::Auth(_)) if code.is_none() && kept.is_none() => {
                self.signed.lock().expect("poisoned").remove(&pending_key(email, &req.password));
                account = self.account_for(&host, email, &req.password, None).await?;
                api::homescreen(&account).await?
            }
            r => r?,
        };
        let devices = home.devices();
        if devices.is_empty() {
            return Err(DriverError::Unsupported("this Blink account has no cameras".into()));
        }
        let Some(index) = chosen else {
            return Err(DriverError::ChooseChannel(Box::new(listing(&home))));
        };
        let device = devices
            .get(usize::from(index))
            .cloned()
            .ok_or_else(|| DriverError::Unsupported(format!("this Blink account has no camera {}", u32::from(index) + 1)))?;
        let saved = Saved::of(&device);
        let mut extra = saved.to_json();
        extra[KEEP_AS_PASSWORD] = json!(account.login().encode());
        let info = info_of(&device, index, extra);
        info!(account = %host, device = device.id, model = %device.model(), channel = index, "Blink camera added");
        let camera = self.camera(&host, account, saved);
        *camera.last.lock().expect("poisoned") = Some((Instant::now(), home));
        Ok((Arc::new(camera), info))
    }

    fn restore(&self, host: &str, _username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let saved = Saved::from_json(extra).ok_or_else(|| DriverError::InvalidSetting("Blink details missing".into()))?;
        let login = Login::decode_kept(password).ok_or(DriverError::AuthFailed)?;
        let account = self.account(host, login, None);
        Ok(Arc::new(self.camera(host, account, saved)))
    }
}

/// One Blink camera, Mini or doorbell.
pub struct BlinkCamera {
    host: String,
    saved: Saved,
    account: Arc<Account>,
    session: SharedSession,
    frames: Arc<FeedFrames>,
    feeds: Arc<Feeds>,
    poll_every: Duration,
    /// The homescreen as last read, and when.
    last: Mutex<Option<(Instant, Homescreen)>>,
}

impl BlinkCamera {
    pub fn session(&self) -> &SharedSession {
        &self.session
    }

    async fn home(&self, within: Duration) -> Result<Homescreen, DriverError> {
        if let Some((at, h)) = self.last.lock().expect("poisoned").clone()
            && at.elapsed() < within
        {
            return Ok(h);
        }
        let h = api::homescreen(&self.account).await?;
        *self.last.lock().expect("poisoned") = Some((Instant::now(), h.clone()));
        Ok(h)
    }

    async fn device(&self, within: Duration) -> Result<(Device, usize), DriverError> {
        let h = self.home(within).await?;
        h.devices()
            .into_iter()
            .enumerate()
            .find(|(_, d)| d.id == self.saved.device)
            .map(|(i, d)| (d, i))
            .ok_or_else(|| DriverError::Offline("the Blink account no longer has this camera".into()))
    }
}

#[async_trait]
impl CameraDriver for BlinkCamera {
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
        let (d, i) = self.device(Duration::from_secs(10)).await?;
        Ok(Some(info_of(&d, u8::try_from(i).unwrap_or(u8::MAX), self.saved.to_json())))
    }

    /// Blink's last picture: asking for a new one wakes a battery camera,
    /// so the hub never does.
    async fn snapshot(&self, _stream: StreamId) -> Result<Bytes, DriverError> {
        let (d, _) = self.device(HOMESCREEN_FRESH).await?;
        Ok(api::thumbnail(&self.account, &d).await?)
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("Blink cameras don't turn".into()))
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("Blink's siren isn't reached from the hub".into()))
    }

    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let (d, _) = self.device(Duration::from_secs(5)).await?;
        if !d.online() {
            return Err(DriverError::Offline(format!("Blink says {} is offline", d.name())));
        }
        let rx = self.feeds.subscribe(&self.host, Arc::clone(&self.account), self.poll_every).await?;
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
        self.session.set_allowed(false);
    }
}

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
                    Ok(Item::Clip(m)) if m.device_id == self.device => {
                        if self.tracker.clip(&m, Instant::now()) {
                            return Some(DriverEvent::Detections(self.tracker.current()));
                        }
                    }
                    Ok(Item::Clip(_)) | Err(RecvError::Lagged(_)) => {}
                    Ok(Item::Down(e)) => {
                        warn!(device = self.device, "Blink's clips stopped: {e}");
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
                    match api::homescreen(&self.account).await {
                        Ok(h) => match h.devices().iter().find(|d| d.id == self.device) {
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
