//! `TuyaFactory` and `TuyaCamera`: the hub's driver for Tuya and Smart Life
//! cameras through Tuya's cloud (ADR 0067).
//!
//! Adding: the owner's cloud project's Access ID (the camera's user name)
//! and Access Secret (the password). The hub finds the data center the
//! linked app account's devices are in (the one the phone's region names
//! first, then the others: a project's token works in each data center it
//! serves, the devices only in their own), and keeps that sign-in 15
//! minutes, so each chosen camera is added without another search. The
//! linked accounts' cameras are the project's channels, in their ids'
//! order; none linked: `not_in_account` (link the app account to the
//! project on Tuya's platform).
//!
//! What a camera keeps: its Tuya device id in `extra`, and as its password
//! the [`Login`] (the Access ID, the Access Secret, the data center),
//! handed to the hub through `extra[KEEP_AS_PASSWORD]` and kept up to date
//! through `login_updates` (a secret given again for one camera serves the
//! project's others). Cameras of one project share one [`Account`] (one
//! token, one renewal at a time, the device list) and one message
//! consumer.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_cloudkeys::session::{SharedSession, Timing};
use camstead_cloudkeys::tls::MakerTrust;
use camstead_cloudkeys::{FeedFrames, FeedOpener};
use camstead_core::api::{DeviceChannel, DeviceChannels, DeviceKind, PtzRequest, StreamId, StreamInfo};
use camstead_core::clock::{Clock, SystemClock};
use camstead_core::driver::{
    CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, KEEP_AS_PASSWORD, MakerCloudError, StreamSource,
};
use camstead_core::frames::FrameSource;
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Instant;
use tracing::info;

use crate::api::{self, Device, short};
use crate::auth::{self, Account, ApiError, AuthError, Cloud, Login, MAKER, Token};
use crate::events::{Event, FeedConfig, Feeds, Item, Tracker};

pub const BRAND: &str = "tuya";

/// How long a sign-in is kept for the cameras the owner picks next.
const SIGN_IN_KEPT: Duration = Duration::from_secs(15 * 60);
/// How long Tuya's view outlives its last viewer.
pub const LINGER: Duration = Duration::from_secs(10);
/// How often a camera's state is read again from the project's device
/// list (shared by its cameras; Tuya counts every call against the
/// project's quota, and the message service says offline sooner).
pub const RECHECK_EVERY: Duration = Duration::from_secs(5 * 60);
/// The domains Tuya's media servers are in: a stream link's server must
/// show a certificate for a host in one of them.
pub const TUYA_DOMAINS: &[&str] = &["tuyaus.com", "tuyaeu.com", "tuyacn.com", "tuyain.com", "iotbing.com", "tuya.com"];

/// How the driver reaches Tuya.
#[derive(Clone)]
pub struct Options {
    pub cloud: Cloud,
    /// What the media servers and the message service must show.
    pub trust: MakerTrust,
    pub timing: Timing,
    pub recheck: Duration,
    /// How long a project's device list serves its cameras.
    pub devices_fresh: Duration,
    /// The time Tuya's signatures carry (rule 8: injected).
    pub clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for Options {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Options").field("cloud", &self.cloud).finish_non_exhaustive()
    }
}

impl Default for Options {
    /// Tuya's own cloud. A QA build (feature `qa`, never a release one)
    /// takes the fake's address from `CAMSTEAD_QA_TUYA_CLOUD`, its
    /// authority (a PEM file) from `CAMSTEAD_QA_TUYA_CA` and its domain from
    /// `CAMSTEAD_QA_TUYA_DOMAIN`.
    fn default() -> Self {
        #[cfg(feature = "qa")]
        if let Some(base) = std::env::var("CAMSTEAD_QA_TUYA_CLOUD").ok().and_then(|b| url::Url::parse(&b).ok()) {
            let ca = std::env::var("CAMSTEAD_QA_TUYA_CA")
                .ok()
                .and_then(|p| std::fs::read_to_string(p).ok())
                .and_then(|pem| camstead_cloudkeys::tls::pem_der(&pem));
            let domain = std::env::var("CAMSTEAD_QA_TUYA_DOMAIN").unwrap_or_else(|_| "tuya.test".into());
            if let Some(ca) = ca {
                tracing::warn!("a QA build: Tuya's cloud is {base}");
                return Self::at(&base, ca, &domain);
            }
        }
        Self::tuya()
    }
}

impl Options {
    /// Tuya's own cloud, whatever the build.
    pub fn tuya() -> Self {
        Self {
            cloud: Cloud::Tuya,
            trust: MakerTrust::web(TUYA_DOMAINS),
            timing: Timing {
                linger: LINGER,
                ..Timing::default()
            },
            recheck: RECHECK_EVERY,
            devices_fresh: api::DEVICES_FRESH,
            clock: Arc::new(SystemClock),
        }
    }

    /// Tuya's cloud at one address (the fake, QA): its media server's
    /// certificate from the authority `ca`, in `domain`.
    pub fn at(base: &url::Url, ca: rustls::pki_types::CertificateDer<'static>, domain: &str) -> Self {
        let mut roots = rustls::RootCertStore::empty();
        roots.add(ca).expect("the fake's authority");
        Self {
            cloud: Cloud::At(base.clone()),
            trust: MakerTrust {
                roots: Arc::new(roots),
                domains: vec![domain.to_string()],
            },
            ..Self::tuya()
        }
    }
}

/// A sign-in waiting for the cameras the owner picks.
struct Found {
    at: Instant,
    login: Login,
    token: Token,
}

pub struct TuyaFactory {
    opts: Options,
    http: reqwest::Client,
    tls: Arc<rustls::ClientConfig>,
    accounts: Mutex<HashMap<String, Weak<Account>>>,
    found: Mutex<HashMap<String, Found>>,
    feeds: Arc<Feeds>,
}

impl Default for TuyaFactory {
    fn default() -> Self {
        Self::new(Options::default())
    }
}

/// A project's Access ID as Tuya's platform shows it (20 letters and
/// digits today).
fn valid_access_id(id: &str) -> bool {
    (8..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn key(id: &str, secret: &str) -> String {
    let mut h = Sha256::new();
    h.update(id.as_bytes());
    h.update([0]);
    h.update(secret.as_bytes());
    hex::encode(h.finalize())
}

impl TuyaFactory {
    pub fn new(opts: Options) -> Self {
        let tls = opts.trust.client_config().expect("a TLS configuration");
        Self {
            opts,
            http: auth::http_client(),
            tls,
            accounts: Mutex::new(HashMap::new()),
            found: Mutex::new(HashMap::new()),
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

    /// The project's shared sign-in; a fresh `token` replaces its own, a
    /// kept login alone is offered (a restore).
    fn account(&self, host: &str, login: Login, token: Option<Token>) -> Arc<Account> {
        let mut map = self.accounts.lock().expect("poisoned");
        if let Some(a) = map.get(host).and_then(Weak::upgrade) {
            match token {
                Some(t) => a.replace(login, Some(t)),
                None => a.offer(login),
            }
            return a;
        }
        let ep = self.opts.cloud.endpoints(login.data_center());
        let a = Account::with_fresh(
            self.http.clone(),
            ep,
            Arc::clone(&self.opts.clock),
            login,
            token,
            self.opts.devices_fresh,
        );
        map.insert(host.to_string(), Arc::downgrade(&a));
        a
    }

    fn existing(&self, host: &str) -> Option<Arc<Account>> {
        self.accounts.lock().expect("poisoned").get(host).and_then(Weak::upgrade)
    }

    /// The project signed in with `secret`: a sign-in of the last minutes,
    /// the project's account when it has this very login, else a search of
    /// the data centers for the one its linked devices are in.
    async fn account_for(&self, host: &str, id: &str, secret: &str, country: Option<&str>) -> Result<Arc<Account>, DriverError> {
        let k = key(id, secret);
        let kept = {
            let mut f = self.found.lock().expect("poisoned");
            f.retain(|_, x| x.at.elapsed() < SIGN_IN_KEPT);
            f.get(&k).map(|x| (x.login.clone(), x.token.clone()))
        };
        if let Some((login, token)) = kept {
            return Ok(match self.existing(host) {
                Some(a) if !a.revoked() && a.login() == login => a,
                _ => self.account(host, login, Some(token)),
            });
        }
        if let Some(a) = self.existing(host)
            && !a.revoked()
            && a.login().access_id == id
            && a.login().secret == secret
        {
            return Ok(a);
        }
        let clock = Arc::clone(&self.opts.clock);
        let (mut refused, mut linked_none, mut down, mut other) = (0, false, None, None);
        for dc in self.opts.cloud.data_centers(country) {
            let login = Login {
                access_id: id.to_string(),
                secret: secret.to_string(),
                dc: dc.code().to_string(),
            };
            let ep = self.opts.cloud.endpoints(dc);
            let token = match auth::sign_in(&self.http, &ep, clock.as_ref(), &login).await {
                Ok(t) => t,
                Err(AuthError::Refused) => {
                    refused += 1;
                    continue;
                }
                Err(AuthError::Offline(m)) => {
                    down = Some(m);
                    continue;
                }
                Err(AuthError::Other(m)) => {
                    other = Some(m);
                    continue;
                }
            };
            let probe = Account::with_fresh(
                self.http.clone(),
                ep,
                Arc::clone(&clock),
                login.clone(),
                Some(token.clone()),
                self.opts.devices_fresh,
            );
            match api::list(&probe).await {
                Ok(all) if !api::cameras(&all).is_empty() => {
                    info!(project = %auth::short(id), dc = dc.code(), "the Tuya project's cameras are in this data center");
                    self.found.lock().expect("poisoned").insert(
                        k,
                        Found {
                            at: Instant::now(),
                            login: login.clone(),
                            token: token.clone(),
                        },
                    );
                    let a = self.account(host, login, Some(token));
                    a.cache_devices(all);
                    return Ok(a);
                }
                Ok(_) => linked_none = true,
                Err(ApiError::Auth(AuthError::Refused)) => refused += 1,
                Err(ApiError::Offline(m)) => down = Some(m),
                Err(e) => other = Some(e.to_string()),
            }
        }
        if linked_none {
            return Err(DriverError::maker(MAKER, MakerCloudError::NotInAccount));
        }
        if let Some(m) = other {
            return Err(DriverError::Offline(m));
        }
        if let Some(m) = down {
            return Err(DriverError::maker(MAKER, MakerCloudError::Unreachable(m)));
        }
        let _ = refused;
        Err(DriverError::AuthFailed)
    }

    fn camera(&self, host: &str, account: Arc<Account>, saved: Saved) -> TuyaCamera {
        let id = saved.device.clone();
        let acc = Arc::clone(&account);
        let tls = Arc::clone(&self.tls);
        let session = SharedSession::new(format!("tuya/{}", short(&id)), MAKER, self.opts.timing, move || {
            let acc = Arc::clone(&acc);
            let id = id.clone();
            let tls = Arc::clone(&tls);
            Box::pin(async move { crate::live::start(acc, id, tls).await })
        });
        // The media engine opens the view through the camera's own frame
        // source (ADR 0059); `main` and `sub` share it.
        let frames = FeedFrames::new(BRAND, Arc::new(session.clone()) as Arc<dyn FeedOpener>);
        TuyaCamera {
            host: host.to_string(),
            saved,
            account,
            session,
            frames,
            feeds: Arc::clone(&self.feeds),
            feed: FeedConfig {
                tls: Arc::clone(&self.tls),
            },
            recheck: self.opts.recheck,
        }
    }
}

/// What a camera keeps (`DriverInfo::extra`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Saved {
    device: String,
    category: String,
}

impl Saved {
    fn of(d: &Device) -> Self {
        Self {
            device: d.id.clone(),
            category: d.category.clone(),
        }
    }

    fn to_json(&self) -> Value {
        json!({ "device": self.device, "category": self.category })
    }

    fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            device: v["device"].as_str().filter(|s| !s.is_empty())?.to_string(),
            category: v["category"].as_str().unwrap_or_default().to_string(),
        })
    }
}

fn streams() -> Vec<StreamInfo> {
    // One view serves both: Tuya sends one stream.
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

/// The linked accounts' cameras to choose from.
fn listing(cams: &[Device]) -> DeviceChannels {
    DeviceChannels {
        kind: DeviceKind::Account,
        name: "Tuya".into(),
        model: None,
        channels: cams
            .iter()
            .take(usize::from(u8::MAX) + 1)
            .enumerate()
            .map(|(i, d)| DeviceChannel {
                channel: u8::try_from(i).unwrap_or(u8::MAX),
                name: d.display_name(),
                online: d.online,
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

#[async_trait]
impl DriverFactory for TuyaFactory {
    fn brand(&self) -> &str {
        BRAND
    }

    fn account_host(&self, username: &str) -> Option<String> {
        Some(crate::account_host(username))
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let id = req.username.trim();
        if !valid_access_id(id) {
            return Err(DriverError::InvalidSetting(
                "the cloud project's Access ID, as Tuya's platform shows it".into(),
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
        let country = req.options["country"].as_str();
        let host = crate::account_host(id);
        // A login the hub kept (a camera moved from Phone only to a hub).
        let kept = Login::decode(&req.password).filter(|l| l.access_id == id);
        let secret = req.password.trim();
        if kept.is_none() && (secret.is_empty() || secret.len() > 128) {
            return Err(DriverError::InvalidSetting("the cloud project's Access Secret".into()));
        }
        let mut account = match &kept {
            Some(login) => self.account(&host, login.clone(), None),
            None => self.account_for(&host, id, secret, country).await?,
        };
        let all = match api::devices(&account).await {
            // A sign-in Tuya stopped taking (the secret reset since): once
            // more, afresh.
            Err(ApiError::Auth(_)) if kept.is_none() => {
                self.found.lock().expect("poisoned").remove(&key(id, secret));
                account = self.account_for(&host, id, secret, country).await?;
                api::devices(&account).await?
            }
            r => r?,
        };
        let cams = api::cameras(&all);
        if cams.is_empty() {
            return Err(DriverError::maker(MAKER, MakerCloudError::NotInAccount));
        }
        let Some(index) = chosen else {
            return Err(DriverError::ChooseChannel(Box::new(listing(&cams))));
        };
        let device = cams
            .get(usize::from(index))
            .cloned()
            .ok_or_else(|| DriverError::Unsupported(format!("this Tuya project has no camera {}", u32::from(index) + 1)))?;
        let saved = Saved::of(&device);
        let mut extra = saved.to_json();
        extra[KEEP_AS_PASSWORD] = json!(account.login().encode());
        let info = info_of(&device, index, extra);
        info!(project = %host, device = %short(&device.id), category = %device.category, channel = index, "Tuya camera added");
        Ok((Arc::new(self.camera(&host, account, saved)), info))
    }

    fn restore(&self, host: &str, _username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let saved = Saved::from_json(extra).ok_or_else(|| DriverError::InvalidSetting("Tuya details missing".into()))?;
        let login = Login::decode(password).ok_or(DriverError::AuthFailed)?;
        let account = self.account(host, login, None);
        Ok(Arc::new(self.camera(host, account, saved)))
    }
}

/// One Tuya camera or doorbell.
pub struct TuyaCamera {
    host: String,
    saved: Saved,
    account: Arc<Account>,
    session: SharedSession,
    /// The session as the media engine's frame source (ADR 0059).
    frames: Arc<FeedFrames>,
    feeds: Arc<Feeds>,
    feed: FeedConfig,
    recheck: Duration,
}

impl TuyaCamera {
    /// The camera's view sessions (tests, the hub's checks).
    pub fn session(&self) -> &SharedSession {
        &self.session
    }

    pub fn device_id(&self) -> &str {
        &self.saved.device
    }

    /// The camera in the project's device list (shared, a few seconds old).
    async fn device(&self) -> Result<Device, DriverError> {
        let all = api::devices(&self.account).await?;
        all.into_iter()
            .find(|d| d.id == self.saved.device)
            .ok_or_else(|| DriverError::Offline("the Tuya project no longer has this camera".into()))
    }
}

#[async_trait]
impl CameraDriver for TuyaCamera {
    fn host(&self) -> &str {
        &self.host
    }

    /// `tuya://<project host>/<stream>`, no login: the engine opens it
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
        let all = api::devices(&self.account).await?;
        let cams = api::cameras(&all);
        let index = cams
            .iter()
            .position(|x| x.id == self.saved.device)
            .ok_or_else(|| DriverError::Offline("the Tuya project no longer has this camera".into()))?;
        let index = u8::try_from(index).unwrap_or(u8::MAX);
        Ok(Some(info_of(&cams[usize::from(index)], index, self.saved.to_json())))
    }

    /// Tuya's cloud gives a camera's picture only from a view, which would
    /// wake a battery camera and cost the project's quota: the hub never
    /// asks for one.
    async fn snapshot(&self, _stream: StreamId) -> Result<Bytes, DriverError> {
        Err(DriverError::Unsupported(
            "Tuya's cloud gives no picture of a camera without a live view".into(),
        ))
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("Tuya cameras don't turn from the hub".into()))
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("Tuya's siren isn't reached from the hub".into()))
    }

    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let d = self.device().await?;
        if !d.online {
            return Err(DriverError::Offline(format!("Tuya says {} is offline", d.display_name())));
        }
        let rx = self.feeds.subscribe(&self.host, Arc::clone(&self.account), self.feed.clone());
        let state = Watch {
            rx,
            tracker: Tracker::default(),
            device: self.saved.device.clone(),
            tick: tokio::time::interval(Duration::from_secs(1)),
            recheck: tokio::time::interval_at(Instant::now() + self.recheck, self.recheck),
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
                    Ok(Item::Event(e)) if e.device() == self.device => match e {
                        Event::Alarm { kinds, .. } => {
                            if self.tracker.alarm(&kinds, Instant::now()) {
                                return Some(DriverEvent::Detections(self.tracker.current()));
                            }
                        }
                        // Tuya says it went offline: the hub's reconnect asks again.
                        Event::Online { online: false, .. } => {
                            info!(device = %short(&self.device), "Tuya says the camera went offline");
                            return None;
                        }
                        Event::Online { online: true, .. } => {}
                    },
                    // The message service dropped: is Tuya's cloud there?
                    Ok(Item::Lost) => match api::devices(&self.account).await {
                        Ok(all) if all.iter().any(|d| d.id == self.device && d.online) => {}
                        _ => return None,
                    },
                    Ok(Item::Event(_)) | Err(RecvError::Lagged(_)) => {}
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
                            Some(d) if d.online => {}
                            _ => return None,
                        },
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
    fn what_the_form_gives_is_checked() {
        assert!(valid_access_id("fakeaccessid00000001"));
        assert!(valid_access_id("1KAD46OrT9HafiKdsXeg"));
        assert!(!valid_access_id("short") && !valid_access_id("has space in it now") && !valid_access_id("../../etc/passwd/x"));
        assert_ne!(key("a", "b"), key("a", "c"));
    }

    #[test]
    fn a_camera_s_details_round_trip() {
        let s = Saved {
            device: "vdevo1".into(),
            category: "sp".into(),
        };
        assert_eq!(Saved::from_json(&s.to_json()), Some(s));
        assert_eq!(Saved::from_json(&json!({})), None);
    }
}
