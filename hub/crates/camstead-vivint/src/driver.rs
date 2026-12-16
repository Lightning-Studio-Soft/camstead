//! `VivintFactory` and `VivintCamera`: the hub's driver for Vivint (ADR
//! 0072).
//!
//! Adding: the owner's opt-in first ("Uses Vivint's servers to connect":
//! nothing is sent without it), then the Vivint account's email and
//! password (the camera's user name and password), then Vivint's code
//! (`maker_code_needed`, sent again as `makerCode`). The sign-in is kept in
//! memory for 15 minutes, so each chosen camera is added without another
//! code. Every system's cameras and doorbells are the account's channels.
//!
//! What a camera keeps: its Vivint device, panel and partition in `extra`
//! with the opt-in, and as its password only the [`Login`] (Vivint's
//! refresh token), handed to the hub through `extra[KEEP_AS_PASSWORD]` and
//! kept up to date through `login_updates`. The account's password, the
//! panel's and cameras' RTSP logins and the access token are never kept:
//! they live in memory, read from Vivint again when a login is refused or
//! Vivint says one changed.
//!
//! Video: the camera's own frame source (`camstead_cloudkeys::FeedFrames`,
//! ADR 0059) over [`crate::rtsp`], on the home network only: the camera's
//! own stream first, the panel's proxy if it doesn't answer. Once read, the
//! links serve while the hub runs, so live video goes on with Vivint's
//! cloud down.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_cloudkeys::{FeedError, FeedFrames, FeedOpener, LoginHold, Unit, UnitSource, policy};
use camstead_core::api::{Capabilities, Detection, DeviceChannel, DeviceChannels, DeviceKind, PtzRequest, StreamId, StreamInfo};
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
use tracing::{debug, info, warn};

use crate::api::{self, Camera, PanelLogin, User};
use crate::auth::{self, Account, ApiError, AuthError, Endpoints, Login, MAKER, Pending, Started, Token};
use crate::events::{Event, FeedConfig, Feeds, Item, LONG_POLL, Tracker};
use crate::rtsp::{self, Link, RtspStream, Via};

pub const BRAND: &str = "vivint";

/// How long a sign-in is kept for the cameras the owner picks next.
const SIGN_IN_KEPT: Duration = Duration::from_secs(15 * 60);
/// How long a sign-in waits for Vivint's code.
const CODE_WAIT: Duration = Duration::from_secs(10 * 60);
/// How often a camera's system is read again (Vivint's events stop after
/// 15 to 20 minutes without a call to its API, vivintpy's README says).
pub const RECHECK_EVERY: Duration = Duration::from_secs(5 * 60);
/// How long the account's camera list serves its cameras.
pub const CAMERAS_FRESH: Duration = Duration::from_secs(20);

/// How the driver reaches Vivint.
#[derive(Debug, Clone)]
pub struct Options {
    pub endpoints: Endpoints,
    pub recheck: Duration,
    pub cameras_fresh: Duration,
    /// After a refused login, how long the same password waits.
    pub hold: Duration,
}

impl Default for Options {
    /// Vivint's own cloud. A QA build (feature `qa`, never a release one)
    /// takes another from `CAMSTEAD_QA_VIVINT_CLOUD` (the fake's address).
    fn default() -> Self {
        #[cfg(feature = "qa")]
        if let Some(base) = std::env::var("CAMSTEAD_QA_VIVINT_CLOUD")
            .ok()
            .and_then(|b| url::Url::parse(&b).ok())
        {
            warn!("a QA build: Vivint's cloud is {base}");
            return Self::at(&base);
        }
        Self::vivint()
    }
}

impl Options {
    /// Vivint's own cloud, whatever the build.
    pub fn vivint() -> Self {
        Self {
            endpoints: Endpoints::vivint(),
            recheck: RECHECK_EVERY,
            cameras_fresh: CAMERAS_FRESH,
            hold: camstead_cloudkeys::hold::HOLD,
        }
    }

    /// Vivint's cloud at one address (the fake, QA).
    pub fn at(base: &url::Url) -> Self {
        Self {
            endpoints: Endpoints::at(base),
            ..Self::vivint()
        }
    }
}

/// A sign-in waiting for the cameras the owner picks.
struct Signed {
    at: Instant,
    login: Login,
    token: Token,
}

/// A sign-in waiting for Vivint's code.
struct Waiting {
    at: Instant,
    pending: Pending,
}

pub struct VivintFactory {
    opts: Options,
    http: reqwest::Client,
    /// PubNub's held subscribes need a longer timeout.
    pubnub: reqwest::Client,
    hold: LoginHold,
    accounts: Mutex<HashMap<String, Weak<Shared>>>,
    signed: Mutex<HashMap<String, Signed>>,
    waiting: Mutex<HashMap<String, Waiting>>,
    feeds: Arc<Feeds>,
}

impl Default for VivintFactory {
    fn default() -> Self {
        Self::new(Options::default())
    }
}

fn key(email: &str, password: &str) -> String {
    let mut h = Sha256::new();
    h.update(email.trim().to_lowercase().as_bytes());
    h.update([0]);
    h.update(password.as_bytes());
    hex::encode(h.finalize())
}

/// What the cameras of one account share: the sign-in, the user (its
/// PubNub channel), the camera list, the panels' logins, the links read.
pub struct Shared {
    account: Arc<Account>,
    user: Mutex<Option<User>>,
    cameras: Mutex<Option<(Instant, Vec<Camera>)>>,
    listing: tokio::sync::Mutex<()>,
    panels: Mutex<HashMap<u64, PanelLogin>>,
    /// The links that last worked or were read, by camera and HD.
    links: Mutex<HashMap<(u64, bool), Vec<Link>>>,
    fresh: Duration,
}

impl Shared {
    fn new(account: Arc<Account>, fresh: Duration) -> Arc<Self> {
        Arc::new(Self {
            account,
            user: Mutex::new(None),
            cameras: Mutex::new(None),
            listing: tokio::sync::Mutex::new(()),
            panels: Mutex::new(HashMap::new()),
            links: Mutex::new(HashMap::new()),
            fresh,
        })
    }

    pub fn account(&self) -> &Arc<Account> {
        &self.account
    }

    async fn user(&self) -> Result<User, ApiError> {
        if let Some(u) = self.user.lock().expect("poisoned").clone() {
            return Ok(u);
        }
        let u = api::user(&self.account).await?;
        *self.user.lock().expect("poisoned") = Some(u.clone());
        Ok(u)
    }

    /// The account's cameras, read within `fresh` (or afresh: `force`).
    async fn cameras(&self, force: bool) -> Result<Vec<Camera>, ApiError> {
        let cached = |max: Duration| {
            self.cameras
                .lock()
                .expect("poisoned")
                .as_ref()
                .filter(|(at, _)| at.elapsed() < max)
                .map(|(_, c)| c.clone())
        };
        if !force && let Some(c) = cached(self.fresh) {
            return Ok(c);
        }
        let _turn = self.listing.lock().await;
        if !force && let Some(c) = cached(self.fresh) {
            return Ok(c);
        }
        let user = self.user().await?;
        let all = api::all_cameras(&self.account, &user).await?;
        *self.cameras.lock().expect("poisoned") = Some((Instant::now(), all.clone()));
        Ok(all)
    }

    async fn camera(&self, device: u64, force: bool) -> Result<Camera, ApiError> {
        self.cameras(force)
            .await?
            .into_iter()
            .find(|c| c.id == device)
            .ok_or(ApiError::NotFound)
    }

    async fn panel_login(&self, panid: u64, force: bool) -> Result<PanelLogin, ApiError> {
        if !force && let Some(l) = self.panels.lock().expect("poisoned").get(&panid).cloned() {
            return Ok(l);
        }
        let l = api::panel_login(&self.account, panid).await?;
        self.panels.lock().expect("poisoned").insert(panid, l.clone());
        Ok(l)
    }

    /// Forgets what was read about how to reach `device` (a login refused,
    /// or Vivint said it changed).
    fn forget_links(&self, device: u64) {
        self.links.lock().expect("poisoned").retain(|(d, _), _| *d != device);
    }

    /// The links to try for `device`'s HD or SD stream: the camera's own
    /// first, then the panel's proxy. Read from Vivint when none are kept,
    /// or `force`; kept ones serve while Vivint's cloud is down.
    async fn links(&self, device: u64, hd: bool, force: bool) -> Result<Vec<Link>, ApiError> {
        if !force && let Some(l) = self.links.lock().expect("poisoned").get(&(device, hd)).cloned() {
            return Ok(l);
        }
        let cam = self.camera(device, force).await?;
        let mut links = Vec::new();
        if let Some(d) = &cam.direct
            && let Some(l) = rtsp::camera_link(d, hd)
        {
            links.push(l);
        }
        let panel = if hd { cam.panel_hd.as_deref() } else { cam.panel_sd.as_deref() };
        if let Some(raw) = panel {
            let login = self.panel_login(cam.panid, force).await?;
            if let Some(l) = rtsp::panel_link(raw, &login) {
                links.push(l);
            } else {
                warn!(device, "Vivint named a panel address off the home network; not used");
            }
        }
        self.links.lock().expect("poisoned").insert((device, hd), links.clone());
        Ok(links)
    }

    /// The link that worked goes first next time.
    fn worked(&self, device: u64, hd: bool, link: &Link) {
        if let Some(l) = self.links.lock().expect("poisoned").get_mut(&(device, hd))
            && let Some(i) = l.iter().position(|x| x == link)
        {
            l[..=i].rotate_right(1);
        }
    }
}

impl VivintFactory {
    pub fn new(opts: Options) -> Self {
        Self {
            hold: LoginHold::with_hold(opts.hold),
            opts,
            http: auth::http_client(),
            pubnub: camstead_cloudkeys::http::client(LONG_POLL),
            accounts: Mutex::new(HashMap::new()),
            signed: Mutex::new(HashMap::new()),
            waiting: Mutex::new(HashMap::new()),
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

    /// Events subscriptions running (tests).
    pub fn feeds_running(&self) -> usize {
        self.feeds.running()
    }

    /// The account's shared state; a fresh `token` replaces its sign-in, a
    /// kept login alone is offered (a restore).
    fn shared(&self, host: &str, login: Login, token: Option<Token>) -> Arc<Shared> {
        let mut map = self.accounts.lock().expect("poisoned");
        if let Some(s) = map.get(host).and_then(Weak::upgrade) {
            match token {
                Some(t) => s.account.replace(login, t),
                None => s.account.offer(login),
            }
            return s;
        }
        let account = Account::new(self.http.clone(), self.opts.endpoints.clone(), login, token);
        let s = Shared::new(account, self.opts.cameras_fresh);
        map.insert(host.to_string(), Arc::downgrade(&s));
        s
    }

    fn existing(&self, host: &str) -> Option<Arc<Shared>> {
        self.accounts.lock().expect("poisoned").get(host).and_then(Weak::upgrade)
    }

    /// The account signed in: a sign-in of the last minutes, else Vivint's
    /// sign-in (which may want its code), the code finishing one that did.
    async fn signed_in(&self, host: &str, email: &str, password: &str, code: Option<&str>) -> Result<Arc<Shared>, DriverError> {
        let k = key(email, password);
        let kept = {
            let mut s = self.signed.lock().expect("poisoned");
            s.retain(|_, x| x.at.elapsed() < SIGN_IN_KEPT);
            s.get(&k).filter(|_| code.is_none()).map(|x| (x.login.clone(), x.token.clone()))
        };
        if let Some((login, token)) = kept {
            return Ok(match self.existing(host) {
                Some(s) if !s.account.revoked() => s,
                _ => self.shared(host, login, Some(token)),
            });
        }
        let email_key = email.trim().to_lowercase();
        let (login, token) = match code {
            Some(code) => {
                let pending = {
                    let mut w = self.waiting.lock().expect("poisoned");
                    w.retain(|_, x| x.at.elapsed() < CODE_WAIT);
                    w.get(&email_key).map(|x| x.pending.clone())
                };
                // No sign-in waits for a code (the hub restarted, or it's
                // over 10 minutes): Vivint is asked again, and sends a new one.
                let Some(pending) = pending else {
                    return self.start(host, email, password).await;
                };
                match auth::verify(&self.http, &self.opts.endpoints, &pending, email, password, code).await {
                    Ok(signed) => {
                        self.waiting.lock().expect("poisoned").remove(&email_key);
                        signed
                    }
                    Err(e) => return Err(e.into()),
                }
            }
            None => return self.start(host, email, password).await,
        };
        self.hold.accepted(email);
        self.keep(host, email, password, login, token)
    }

    /// Vivint's sign-in with the email and password: signed in, or its
    /// code wanted. A refused password is sent once, then held.
    async fn start(&self, host: &str, email: &str, password: &str) -> Result<Arc<Shared>, DriverError> {
        self.hold.check(email, password)?;
        match auth::sign_in(&self.http, &self.opts.endpoints, email, password).await {
            Ok(Started::Signed(login, token)) => {
                self.hold.accepted(email);
                self.keep(host, email, password, login, token)
            }
            Ok(Started::Code(pending)) => {
                let kind = pending.kind;
                self.waiting.lock().expect("poisoned").insert(
                    email.trim().to_lowercase(),
                    Waiting {
                        at: Instant::now(),
                        pending,
                    },
                );
                info!(account = %host, "Vivint wants its code");
                Err(DriverError::maker(MAKER, MakerCloudError::CodeNeeded(kind.sent_to().into())))
            }
            Err(AuthError::Refused) => {
                warn!(account = %host, "Vivint refused the account's login; not tried again for a while with this password");
                self.hold.refused(email, password);
                Err(DriverError::AuthFailed)
            }
            Err(e) => Err(e.into()),
        }
    }

    fn keep(&self, host: &str, email: &str, password: &str, login: Login, token: Token) -> Result<Arc<Shared>, DriverError> {
        self.signed.lock().expect("poisoned").insert(
            key(email, password),
            Signed {
                at: Instant::now(),
                login: login.clone(),
                token: token.clone(),
            },
        );
        Ok(self.shared(host, login, Some(token)))
    }

    fn camera(&self, host: &str, shared: Arc<Shared>, saved: Saved) -> VivintCamera {
        let opener = Arc::new(Opener {
            shared: Arc::clone(&shared),
            device: saved.device,
        });
        VivintCamera {
            host: host.to_string(),
            saved,
            frames: FeedFrames::new(BRAND, opener as Arc<dyn FeedOpener>),
            shared,
            feeds: Arc::clone(&self.feeds),
            pubnub: self.pubnub.clone(),
            recheck: self.opts.recheck,
        }
    }
}

/// What a camera keeps (`DriverInfo::extra`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Saved {
    device: u64,
    panid: u64,
    parid: u64,
}

impl Saved {
    fn of(c: &Camera) -> Self {
        Self {
            device: c.id,
            panid: c.panid,
            parid: c.parid,
        }
    }

    fn to_json(&self) -> Value {
        json!({
            policy::OPT_IN: true,
            "device": self.device,
            "panid": self.panid,
            "parid": self.parid,
        })
    }

    fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            device: v["device"].as_u64()?,
            panid: v["panid"].as_u64()?,
            parid: v["parid"].as_u64().unwrap_or(1),
        })
    }
}

fn streams() -> Vec<StreamInfo> {
    // HD and SD, sizes as the stream says once it plays.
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

fn capabilities(c: &Camera) -> Capabilities {
    let mut detections = vec![Detection::Motion, Detection::Person];
    if c.doorbell {
        detections.push(Detection::Visitor);
    }
    Capabilities {
        snapshot: c.thumbnail.is_some(),
        detections,
        ..Capabilities::default()
    }
}

fn listing(cams: &[Camera]) -> DeviceChannels {
    DeviceChannels {
        kind: DeviceKind::Account,
        name: "Vivint".into(),
        model: None,
        channels: cams
            .iter()
            .take(usize::from(u8::MAX) + 1)
            .enumerate()
            .map(|(i, c)| DeviceChannel {
                channel: u8::try_from(i).unwrap_or(u8::MAX),
                name: c.name.clone(),
                online: c.online,
                model: Some(c.model()),
                added: false,
                capabilities: capabilities(c),
            })
            .collect(),
    }
}

fn info_of(c: &Camera, index: u8, extra: Value) -> DriverInfo {
    DriverInfo {
        name: c.name.clone(),
        model: Some(c.model()),
        firmware: c.firmware.clone(),
        serial: None,
        capabilities: capabilities(c),
        streams: streams(),
        channel: Some(index),
        extra,
        factory_login: false,
    }
}

#[async_trait]
impl DriverFactory for VivintFactory {
    fn brand(&self) -> &str {
        BRAND
    }

    fn account_host(&self, username: &str) -> Option<String> {
        Some(crate::account_host(username))
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        // Nothing leaves the hub before the owner's opt-in (ADR 0060 §1).
        policy::require(&req.options, MAKER)?;
        let email = req.username.trim();
        if email.is_empty() || !email.contains('@') || req.password.is_empty() {
            return Err(DriverError::InvalidSetting(
                "sign in with the Vivint account's email and password".into(),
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
        let code = policy::code(&req.options);
        let host = crate::account_host(email);
        // A login the hub kept (a camera moved from Phone only to a hub, or
        // its sign-in checked again): no sign-in.
        let kept = Login::decode_kept(&req.password);
        let mut shared = match &kept {
            Some(login) => self.shared(&host, login.clone(), None),
            None => self.signed_in(&host, email, &req.password, code.as_deref()).await?,
        };
        let cams = match shared.cameras(true).await {
            // A kept sign-in Vivint stopped taking: once more, afresh.
            Err(ApiError::Auth(_)) if kept.is_none() && code.is_none() => {
                self.signed.lock().expect("poisoned").remove(&key(email, &req.password));
                shared = self.signed_in(&host, email, &req.password, None).await?;
                shared.cameras(true).await?
            }
            r => r?,
        };
        if cams.is_empty() {
            return Err(DriverError::maker(MAKER, MakerCloudError::NotInAccount));
        }
        let Some(index) = chosen else {
            return Err(DriverError::ChooseChannel(Box::new(listing(&cams))));
        };
        let cam = cams
            .get(usize::from(index))
            .cloned()
            .ok_or_else(|| DriverError::Unsupported(format!("this Vivint account has no camera {}", u32::from(index) + 1)))?;
        let saved = Saved::of(&cam);
        let mut extra = saved.to_json();
        extra[KEEP_AS_PASSWORD] = json!(shared.account.login().encode());
        let info = info_of(&cam, index, extra);
        info!(account = %host, device = cam.id, model = %cam.kind, channel = index, own_stream = cam.direct.is_some(), "Vivint camera added");
        Ok((Arc::new(self.camera(&host, shared, saved)), info))
    }

    fn restore(&self, host: &str, _username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        // A camera stored without the opt-in never connects.
        policy::require(extra, MAKER)?;
        let saved = Saved::from_json(extra).ok_or_else(|| DriverError::InvalidSetting("Vivint details missing".into()))?;
        let login = Login::decode_kept(password).ok_or(DriverError::AuthFailed)?;
        let shared = self.shared(host, login, None);
        Ok(Arc::new(self.camera(host, shared, saved)))
    }
}

fn feed_error(e: ApiError) -> FeedError {
    match e {
        ApiError::Auth(AuthError::Revoked | AuthError::Refused) => FeedError::Refused,
        ApiError::Auth(AuthError::Offline(m)) | ApiError::Offline(m) => FeedError::CloudDown(m),
        ApiError::Slow => FeedError::CloudDown("Vivint asked the hub to slow down".into()),
        e => FeedError::Camera(e.to_string()),
    }
}

/// How a camera's streams connect: on the home network, with the links
/// Vivint handed out.
struct Opener {
    shared: Arc<Shared>,
    device: u64,
}

#[async_trait]
impl FeedOpener for Opener {
    async fn open(&self, stream: StreamId) -> Result<Box<dyn UnitSource>, FeedError> {
        let hd = stream == StreamId::Main;
        let mut last = None;
        for fresh in [false, true] {
            let links = self.shared.links(self.device, hd, fresh).await.map_err(feed_error)?;
            if links.is_empty() {
                return Err(FeedError::Unsupported(
                    "Vivint names no stream on the home network for this camera".into(),
                ));
            }
            let mut refused = false;
            for link in &links {
                match RtspStream::open(link).await {
                    Ok(s) => {
                        self.shared.worked(self.device, hd, link);
                        return Ok(Box::new(Lan(s)));
                    }
                    Err(FeedError::Refused) => {
                        debug!(
                            device = self.device,
                            via = link.via.as_str(),
                            "the stream's login was refused; reading Vivint's again"
                        );
                        refused = true;
                        last = Some(FeedError::Refused);
                    }
                    Err(e) => {
                        debug!(device = self.device, via = link.via.as_str(), "the stream didn't answer: {e}");
                        last = Some(e);
                    }
                }
            }
            if !refused {
                break;
            }
            self.shared.forget_links(self.device);
        }
        Err(last.unwrap_or_else(|| FeedError::Camera("no stream answered".into())))
    }
}

/// A LAN stream as a feed.
struct Lan(RtspStream);

#[async_trait]
impl UnitSource for Lan {
    async fn next(&mut self) -> Result<Unit, FeedError> {
        self.0.next().await
    }
}

/// One Vivint camera or doorbell.
pub struct VivintCamera {
    host: String,
    saved: Saved,
    shared: Arc<Shared>,
    /// Its LAN streams as the media engine's frame source (ADR 0059).
    frames: Arc<FeedFrames>,
    feeds: Arc<Feeds>,
    pubnub: reqwest::Client,
    recheck: Duration,
}

impl VivintCamera {
    pub fn device(&self) -> u64 {
        self.saved.device
    }

    /// How its HD stream would be reached now (tests): the camera's own,
    /// else the panel's.
    pub async fn via(&self) -> Option<Via> {
        self.shared.links(self.saved.device, true, false).await.ok()?.first().map(|l| l.via)
    }
}

#[async_trait]
impl CameraDriver for VivintCamera {
    fn host(&self) -> &str {
        &self.host
    }

    /// `vivint://<account host>/<stream>`, no login: the engine opens it
    /// through [`Self::frame_source`], on the home network.
    fn stream_source(&self, stream: StreamId) -> StreamSource {
        self.frames.link(&self.host, stream)
    }

    fn frame_source(&self) -> Option<Arc<dyn FrameSource>> {
        Some(Arc::clone(&self.frames) as Arc<dyn FrameSource>)
    }

    fn login_updates(&self) -> Option<BoxStream<'static, String>> {
        let rx = self.shared.account.login_updates();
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

    fn network_changed(&self) {
        // Another network: the panel or the camera may have other addresses.
        self.shared.forget_links(self.saved.device);
    }

    async fn refresh_info(&self) -> Result<Option<DriverInfo>, DriverError> {
        let cams = self.shared.cameras(false).await?;
        let index = cams
            .iter()
            .position(|c| c.id == self.saved.device)
            .ok_or_else(|| DriverError::Offline("the Vivint account no longer has this camera".into()))?;
        let index = u8::try_from(index).unwrap_or(u8::MAX);
        Ok(Some(info_of(&cams[usize::from(index)], index, self.saved.to_json())))
    }

    /// The newest thumbnail Vivint has; the camera is never asked for a new
    /// one (that wakes it and costs Vivint a picture).
    async fn snapshot(&self, _stream: StreamId) -> Result<Bytes, DriverError> {
        let cam = self.shared.camera(self.saved.device, false).await?;
        let ms = cam
            .thumbnail_ms()
            .ok_or_else(|| DriverError::Unsupported("Vivint has no picture of this camera yet".into()))?;
        Ok(api::thumbnail(&self.shared.account, &cam, ms).await?)
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("Vivint cameras don't turn from the hub".into()))
    }

    /// Never: Vivint is an alarm system, and the hub doesn't touch it.
    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("the hub never sounds Vivint's alarm".into()))
    }

    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let cam = self.shared.camera(self.saved.device, true).await?;
        if !cam.online {
            return Err(DriverError::Offline(format!("Vivint says {} is offline", cam.name)));
        }
        let user = self.shared.user().await?;
        let rx = match &user.mbc {
            Some(mbc) => Some(self.feeds.subscribe(
                &self.host,
                FeedConfig {
                    pubnub: self.shared.account.endpoints().pubnub.clone(),
                    user: user.id.clone(),
                    mbc: mbc.clone(),
                    http: self.pubnub.clone(),
                },
            )),
            None => {
                info!(
                    device = self.saved.device,
                    "the Vivint account names no event channel: no events, video still plays"
                );
                None
            }
        };
        let state = Watch {
            rx,
            tracker: Tracker::default(),
            saved: self.saved.clone(),
            shared: Arc::clone(&self.shared),
            privacy: cam.privacy,
            started: 0,
            tick: tokio::time::interval(Duration::from_secs(1)),
            recheck: tokio::time::interval_at(Instant::now() + self.recheck, self.recheck),
        };
        Ok(futures::stream::unfold(state, |mut w| async move { w.next().await.map(|e| (e, w)) }).boxed())
    }

    async fn close(&self) {}
}

/// A camera's event stream.
struct Watch {
    rx: Option<tokio::sync::broadcast::Receiver<Item>>,
    tracker: Tracker,
    saved: Saved,
    shared: Arc<Shared>,
    privacy: bool,
    started: u8,
    tick: tokio::time::Interval,
    recheck: tokio::time::Interval,
}

impl Watch {
    async fn next(&mut self) -> Option<DriverEvent> {
        // Nothing active, then the privacy switch as Vivint says it.
        if self.started == 0 {
            self.started = 1;
            return Some(DriverEvent::Detections(BTreeSet::new()));
        }
        if self.started == 1 {
            self.started = 2;
            return Some(DriverEvent::Privacy(self.privacy));
        }
        loop {
            let item = async {
                match self.rx.as_mut() {
                    Some(rx) => rx.recv().await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                item = item => match item {
                    Ok(Item::Event { panid, event }) if panid == self.saved.panid && event.device() == self.saved.device => match event {
                        Event::Detected { kinds, .. } => {
                            if self.tracker.saw(&kinds, Instant::now()) {
                                return Some(DriverEvent::Detections(self.tracker.current()));
                            }
                        }
                        Event::Privacy { on, .. } if on != self.privacy => {
                            self.privacy = on;
                            return Some(DriverEvent::Privacy(on));
                        }
                        Event::Privacy { .. } | Event::Thumbnail { .. } => {}
                        Event::Changed { .. } => {
                            debug!(device = self.saved.device, "Vivint says how the camera is reached changed");
                            self.shared.forget_links(self.saved.device);
                        }
                        Event::Online { online: false, .. } => {
                            info!(device = self.saved.device, "Vivint says the camera went offline");
                            return None;
                        }
                        Event::Online { online: true, .. } => {}
                    },
                    // The subscription dropped: is Vivint's cloud there?
                    Ok(Item::Lost) => match self.shared.camera(self.saved.device, true).await {
                        Ok(c) if c.online => {}
                        _ => return None,
                    },
                    Ok(Item::Event { .. }) | Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return None,
                },
                _ = self.tick.tick() => {
                    if self.tracker.tick(Instant::now()) {
                        return Some(DriverEvent::Detections(self.tracker.current()));
                    }
                }
                // Keeps Vivint's events coming, and reads the switch again.
                _ = self.recheck.tick() => match self.shared.camera(self.saved.device, true).await {
                    Ok(c) if c.online => {
                        if c.privacy != self.privacy {
                            self.privacy = c.privacy;
                            return Some(DriverEvent::Privacy(c.privacy));
                        }
                    }
                    _ => return None,
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cameras_details_round_trip_with_the_opt_in() {
        let s = Saved {
            device: 28,
            panid: 1234,
            parid: 1,
        };
        let v = s.to_json();
        assert!(policy::opted_in(&v));
        assert_eq!(Saved::from_json(&v), Some(s));
        assert_eq!(Saved::from_json(&json!({})), None);
        assert_ne!(key("a@b.c", "x"), key("a@b.c", "y"));
        assert_eq!(key("A@b.c ", "x"), key("a@b.c", "x"));
    }
}
