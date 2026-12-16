//! `SimplisafeFactory` and `SimplisafeCamera`: the hub's driver for
//! SimpliSafe (ADR 0068).
//!
//! Adding: the account's email (the camera's user name; no password: the
//! owner types it on SimpliSafe's own page). With no sign-in yet the
//! driver answers [`MakerCloudError::ConsentNeeded`] with SimpliSafe's
//! sign-in page (a PKCE challenge and a `state` the factory keeps 30
//! minutes); the app sends back the address that page ended on as
//! `oauth.code`. The sign-in is kept 15 minutes, so each chosen camera is
//! added without another. The account's cameras and doorbells (every
//! system's) are its channels.
//!
//! What a camera keeps: its uuid, serial and system in `extra`, and as its
//! password only the [`Login`] (SimpliSafe's refresh token and the user
//! id), handed to the hub through `extra[KEEP_AS_PASSWORD]`. Cameras of one
//! account share one [`Account`] (and its camera list, 15 s) and one event
//! socket.
//!
//! **Never the alarm**: nothing here arms, disarms, opens a shutter or
//! changes a setting. The privacy shutter the owner set for the alarm's
//! mode is honoured: while it's closed the camera is in privacy mode for
//! the hub (no picture, no video). Anything that could open it (the media
//! server's picture, a live view, a wake) is asked only after a read of the
//! camera made for it says it's open (`Shared::shutter_open`), never on
//! the shared list's word: the owner may have closed it since.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_cloudkeys::session::{MakerStream, SharedSession, Timing};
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
use tracing::{debug, info, warn};

use crate::api::{self, Camera, Live, LiveView};
use crate::auth::{self, Account, ApiError, AuthError, Endpoints, Login, Pending, Token};
use crate::events::{Feeds, Item, Tracker};
use crate::live::{self, FlvStream};
use crate::{kvs, livekit};

pub const BRAND: &str = "simplisafe";

/// How long SimpliSafe's sign-in page (its PKCE verifier) is waited for.
const PAGE_KEPT: Duration = Duration::from_secs(30 * 60);
/// How long a sign-in is kept for the cameras the owner picks next.
const SIGN_IN_KEPT: Duration = Duration::from_secs(15 * 60);
pub const LINGER: Duration = Duration::from_secs(10);
const RECHECK_EVERY: Duration = Duration::from_secs(60);
/// The account's camera list is shared this long (SimpliSafe publishes no
/// limits; Home Assistant reads every 30 s).
const LIST_FRESH: Duration = Duration::from_secs(15);
/// An event's picture is offered this long after the event.
const EVENT_PICTURE_FOR: Duration = Duration::from_secs(10 * 60);
/// The picture's width.
const PICTURE_WIDTH: u32 = 640;

/// How the driver reaches SimpliSafe.
#[derive(Debug, Clone)]
pub struct Options {
    pub endpoints: Endpoints,
    pub timing: Timing,
    /// How long a WebRTC camera's first picture may take (a battery camera
    /// wakes first). Under the 20 s the media engine gives a frame source.
    pub first_frame: Duration,
    /// Where event pictures may come from: SimpliSafe's domains (and, for
    /// the fake, its address).
    pub picture_hosts: Vec<String>,
    /// How often a camera's system is read again (its shutter, its state).
    pub recheck_every: Duration,
}

impl Default for Options {
    /// SimpliSafe's own cloud. A QA build (feature `qa`, never a release
    /// one) takes the fake's address from `CAMSTEAD_QA_SIMPLISAFE_CLOUD`.
    fn default() -> Self {
        #[cfg(feature = "qa")]
        if let Some(base) = std::env::var("CAMSTEAD_QA_SIMPLISAFE_CLOUD")
            .ok()
            .and_then(|b| url::Url::parse(&b).ok())
        {
            warn!("a QA build: SimpliSafe's cloud is {base}");
            return Self::at(&base);
        }
        Self::simplisafe()
    }
}

impl Options {
    pub fn simplisafe() -> Self {
        Self {
            endpoints: Endpoints::simplisafe(),
            timing: Timing {
                linger: LINGER,
                first_frame: Duration::from_secs(18),
                retry_after: Duration::from_secs(10),
            },
            first_frame: Duration::from_secs(16),
            picture_hosts: vec!["simplisafe.com".into()],
            recheck_every: RECHECK_EVERY,
        }
    }

    /// SimpliSafe's cloud at one address (the fake, QA).
    pub fn at(base: &url::Url) -> Self {
        Self {
            endpoints: Endpoints::at(base),
            picture_hosts: vec![base.host_str().unwrap_or("127.0.0.1").to_string()],
            ..Self::simplisafe()
        }
    }
}

struct SignedIn {
    at: Instant,
    login: Login,
    token: Token,
}

struct PageWait {
    at: Instant,
    pending: Pending,
}

/// An account and the list of its cameras, shared by its cameras.
pub struct Shared {
    pub account: Arc<Account>,
    /// The list, and when the read that gave it started.
    list: Mutex<Option<(Instant, Vec<Camera>)>>,
    listing: tokio::sync::Mutex<()>,
    /// The newest event picture per camera uuid: when, and its link.
    pictures: Mutex<HashMap<String, (Instant, String)>>,
}

const SHUTTER_CLOSED: &str = "the camera's privacy shutter is closed";

/// Why nothing that could open a camera's privacy shutter is asked now.
#[derive(Debug)]
enum NotNow {
    /// Closed for the alarm's mode.
    Shutter,
    /// The account no longer lists the camera.
    Gone,
    /// SimpliSafe's cameras didn't read: refused too, never the older list.
    Api(ApiError),
}

impl From<NotNow> for DriverError {
    fn from(e: NotNow) -> Self {
        match e {
            NotNow::Shutter => DriverError::Unsupported(SHUTTER_CLOSED.into()),
            NotNow::Gone => DriverError::Offline("the SimpliSafe account no longer has this camera".into()),
            NotNow::Api(e) => e.into(),
        }
    }
}

impl From<NotNow> for FeedError {
    fn from(e: NotNow) -> Self {
        match e {
            NotNow::Shutter => FeedError::Camera(format!("{SHUTTER_CLOSED} for the alarm's mode")),
            NotNow::Gone => FeedError::Camera("the SimpliSafe account no longer has this camera".into()),
            NotNow::Api(e) => live::feed_error(e),
        }
    }
}

impl Shared {
    fn new(account: Arc<Account>) -> Arc<Self> {
        Arc::new(Self {
            account,
            list: Mutex::new(None),
            listing: tokio::sync::Mutex::new(()),
            pictures: Mutex::new(HashMap::new()),
        })
    }

    /// The account's cameras, from a read that started under `within` ago.
    pub async fn cameras(&self, within: Duration) -> Result<Vec<Camera>, ApiError> {
        self.cameras_if(|started| started.elapsed() < within).await
    }

    /// The account's cameras, from a read that started at `since` or later:
    /// what it says is newer than anything that happened before `since`.
    pub async fn cameras_after(&self, since: Instant) -> Result<Vec<Camera>, ApiError> {
        self.cameras_if(|started| started >= since).await
    }

    async fn cameras_if(&self, fresh: impl Fn(Instant) -> bool) -> Result<Vec<Camera>, ApiError> {
        let kept = |l: &Option<(Instant, Vec<Camera>)>| l.as_ref().filter(|(at, _)| fresh(*at)).map(|(_, c)| c.clone());
        if let Some(c) = kept(&self.list.lock().expect("poisoned")) {
            return Ok(c);
        }
        let _turn = self.listing.lock().await;
        if let Some(c) = kept(&self.list.lock().expect("poisoned")) {
            return Ok(c);
        }
        // Stamped with the read's start: a change SimpliSafe made while it
        // was under way may be missing from it.
        let started = Instant::now();
        let c = api::cameras(&self.account).await?;
        *self.list.lock().expect("poisoned") = Some((started, c.clone()));
        Ok(c)
    }

    fn forget_list(&self) {
        *self.list.lock().expect("poisoned") = None;
    }

    /// Camera `uuid` and the account's cameras, from a read started for
    /// this call, only while its privacy shutter is open for the alarm's
    /// mode. Asked right before anything that could open the shutter (the
    /// media server's picture, a live view, a wake; ADR 0068 §5): the shared
    /// list may be older than the owner's change.
    async fn shutter_open(&self, uuid: &str) -> Result<(Camera, Vec<Camera>), NotNow> {
        let all = self.cameras_after(Instant::now()).await.map_err(NotNow::Api)?;
        let cam = all.iter().find(|c| c.uuid == uuid).cloned().ok_or(NotNow::Gone)?;
        if cam.private_now() {
            debug!(camera = %live::short(uuid), "{SHUTTER_CLOSED}: nothing asked");
            return Err(NotNow::Shutter);
        }
        Ok((cam, all))
    }
}

pub struct SimplisafeFactory {
    opts: Options,
    http: reqwest::Client,
    media: reqwest::Client,
    accounts: Mutex<HashMap<String, Weak<Shared>>>,
    signed: Mutex<HashMap<String, SignedIn>>,
    pages: Mutex<HashMap<String, PageWait>>,
    feeds: Arc<Feeds>,
}

impl Default for SimplisafeFactory {
    fn default() -> Self {
        Self::new(Options::default())
    }
}

fn key(email: &str) -> String {
    hex::encode(Sha256::digest(email.trim().to_lowercase().as_bytes()))
}

/// What the add request says in `options.oauth`: the address SimpliSafe's
/// page ended on.
fn pasted(options: &Value) -> Option<String> {
    options["oauth"]["code"]
        .as_str()
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map(str::to_string)
}

impl SimplisafeFactory {
    pub fn new(opts: Options) -> Self {
        Self {
            opts,
            http: auth::http_client(),
            media: live::stream_client(),
            accounts: Mutex::new(HashMap::new()),
            signed: Mutex::new(HashMap::new()),
            pages: Mutex::new(HashMap::new()),
            feeds: Arc::new(Feeds::default()),
        }
    }

    /// The account's shared sign-in; `token` given: a fresh sign-in, which
    /// replaces the account's; else `login` is offered (a restore).
    fn shared(&self, host: &str, login: Login, token: Option<Token>) -> Arc<Shared> {
        let mut map = self.accounts.lock().expect("poisoned");
        if let Some(s) = map.get(host).and_then(Weak::upgrade) {
            match token {
                Some(t) => s.account.replace(login, t),
                None => s.account.offer(login),
            }
            s.forget_list();
            return s;
        }
        let s = Shared::new(Account::new(self.http.clone(), self.opts.endpoints.clone(), login, token));
        map.insert(host.to_string(), Arc::downgrade(&s));
        s
    }

    fn existing(&self, host: &str) -> Option<Arc<Shared>> {
        self.accounts.lock().expect("poisoned").get(host).and_then(Weak::upgrade)
    }

    /// SimpliSafe's sign-in page for `email`, with a new verifier and state.
    fn page(&self, email: &str) -> DriverError {
        let pending = Pending::new();
        let url = auth::authorize_url(&self.opts.endpoints, &pending, email);
        let mut p = self.pages.lock().expect("poisoned");
        p.retain(|_, w| w.at.elapsed() < PAGE_KEPT);
        p.insert(
            key(email),
            PageWait {
                at: Instant::now(),
                pending,
            },
        );
        AuthError::ConsentNeeded(url).into()
    }

    /// The address SimpliSafe's page ended on, for the account's tokens.
    async fn sign_in(&self, host: &str, email: &str, pasted: &str) -> Result<Arc<Shared>, DriverError> {
        let pending = self
            .pages
            .lock()
            .expect("poisoned")
            .get(&key(email))
            .filter(|w| w.at.elapsed() < PAGE_KEPT)
            .map(|w| w.pending.clone());
        // The page the code came from is gone (half an hour, or the hub
        // restarted): a new one.
        let Some(pending) = pending else {
            return Err(self.page(email));
        };
        let (login, token) = auth::sign_in(&self.http, &self.opts.endpoints, pasted, &pending, email).await?;
        self.pages.lock().expect("poisoned").remove(&key(email));
        self.signed.lock().expect("poisoned").insert(
            key(email),
            SignedIn {
                at: Instant::now(),
                login: login.clone(),
                token: token.clone(),
            },
        );
        Ok(self.shared(host, login, Some(token)))
    }

    fn kept(&self, email: &str) -> Option<(Login, Token)> {
        let mut s = self.signed.lock().expect("poisoned");
        s.retain(|_, x| x.at.elapsed() < SIGN_IN_KEPT);
        s.get(&key(email)).map(|x| (x.login.clone(), x.token.clone()))
    }

    fn camera(&self, host: &str, shared: Arc<Shared>, saved: Saved) -> SimplisafeCamera {
        let s = Arc::clone(&shared);
        let media = self.media.clone();
        let uuid = saved.uuid.clone();
        let first_frame = self.opts.first_frame;
        let label = format!("simplisafe/{}", live::short(&uuid));
        let session = SharedSession::new(label.clone(), auth::MAKER, self.opts.timing, move || {
            let s = Arc::clone(&s);
            let media = media.clone();
            let uuid = uuid.clone();
            let label = label.clone();
            Box::pin(async move {
                // Every start (a viewer, a recording, LiveKit's next ten
                // minutes, a retry) reads the camera again first.
                let (cam, all) = s.shutter_open(&uuid).await?;
                if !cam.live_view {
                    return Err(FeedError::Unsupported("SimpliSafe's plan gives this system no live view".into()));
                }
                let stream: Box<dyn MakerStream> = match cam.live {
                    Live::Flv => Box::new(FlvStream::start(Arc::clone(&s.account), media, &cam).await?),
                    Live::Other => {
                        return Err(FeedError::Unsupported(
                            "this SimpliSafe camera's live view isn't one the hub speaks".into(),
                        ));
                    }
                    Live::LiveKit | Live::Kvs => {
                        // A battery camera may sleep through its live view
                        // unless woken; SimpliSafe wakes a whole system's
                        // cameras at once, so only when no other battery
                        // camera is on it (nobody else's is woken).
                        let others_asleep = all.iter().any(|c| c.sid == cam.sid && c.uuid != cam.uuid && c.battery);
                        if cam.battery && !others_asleep {
                            match api::wake(&s.account, cam.sid).await {
                                Ok(()) => debug!(camera = %label, "SimpliSafe woke the camera"),
                                Err(e) => debug!(camera = %label, "SimpliSafe's wake: {e}"),
                            }
                            // The wake took a round trip: read again before
                            // the live view is asked for.
                            s.shutter_open(&uuid).await?;
                        }
                        match api::live_view(&s.account, &cam).await.map_err(live::feed_error)? {
                            LiveView::LiveKit { url, token } => Box::new(livekit::start(&url, &token, first_frame, label).await?),
                            LiveView::Kvs { url, ice, .. } => Box::new(kvs::start(&url, ice, first_frame, label).await?),
                        }
                    }
                };
                Ok(stream)
            })
        });
        let frames = FeedFrames::new(BRAND, Arc::new(session.clone()) as Arc<dyn FeedOpener>);
        SimplisafeCamera {
            host: host.to_string(),
            saved,
            shared,
            session,
            frames,
            feeds: Arc::clone(&self.feeds),
            recheck_every: self.opts.recheck_every,
            media: self.media.clone(),
            picture_hosts: self.opts.picture_hosts.clone(),
        }
    }
}

/// What a camera keeps (`DriverInfo::extra`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Saved {
    uuid: String,
    serial: String,
    sid: u64,
}

impl Saved {
    fn of(c: &Camera) -> Self {
        Self {
            uuid: c.uuid.clone(),
            serial: c.serial.clone(),
            sid: c.sid,
        }
    }

    fn to_json(&self) -> Value {
        json!({ "uuid": self.uuid, "serial": self.serial, "sid": self.sid })
    }

    fn from_json(v: &Value) -> Option<Self> {
        let uuid = v["uuid"].as_str().filter(|u| api::valid_uuid(u))?.to_string();
        Some(Self {
            serial: v["serial"].as_str().unwrap_or_default().to_string(),
            sid: v["sid"].as_u64().unwrap_or_default(),
            uuid,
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

fn model_of(c: &Camera) -> String {
    if c.location.is_empty() {
        c.model()
    } else {
        format!("{}, {}", c.model(), c.location)
    }
}

fn listing(all: &[Camera]) -> DeviceChannels {
    DeviceChannels {
        kind: DeviceKind::Account,
        name: "SimpliSafe".into(),
        model: None,
        channels: all
            .iter()
            .take(usize::from(u8::MAX) + 1)
            .enumerate()
            .map(|(i, c)| DeviceChannel {
                channel: u8::try_from(i).unwrap_or(u8::MAX),
                name: c.name(),
                online: c.online,
                model: Some(model_of(c)),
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
        firmware: c.firmware.clone(),
        serial: Some(c.serial.clone()),
        capabilities: c.capabilities(),
        streams: streams(),
        channel: Some(index),
        extra,
        factory_login: false,
    }
}

#[async_trait]
impl DriverFactory for SimplisafeFactory {
    fn brand(&self) -> &str {
        BRAND
    }

    fn account_host(&self, username: &str) -> Option<String> {
        Some(crate::account_host(username))
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let email = req.username.trim();
        if email.is_empty() || !email.contains('@') || email.len() > 64 {
            return Err(DriverError::InvalidSetting("the SimpliSafe account's email".into()));
        }
        let chosen = match &req.options["channel"] {
            Value::Null => None,
            v => Some(
                v.as_u64()
                    .and_then(|n| u8::try_from(n).ok())
                    .ok_or_else(|| DriverError::InvalidSetting("channel must be 0-255".into()))?,
            ),
        };
        let host = crate::account_host(email);
        let code = pasted(&req.options);
        let kept = Login::decode_kept(&req.password);
        let shared = if let Some(code) = &code {
            self.sign_in(&host, email, code).await?
        } else if let Some(login) = kept.clone() {
            // A login the hub kept: a camera moved from Phone only, or a
            // sign-in again that may still work.
            self.shared(&host, login, None)
        } else if let Some((login, token)) = self.kept(email) {
            match self.existing(&host) {
                Some(s) if !s.account.revoked() => s,
                _ => self.shared(&host, login, Some(token)),
            }
        } else {
            return Err(self.page(email));
        };
        let all = match shared.cameras(LIST_FRESH).await {
            Ok(c) => c,
            // SimpliSafe no longer takes it: the owner signs in again.
            Err(ApiError::Auth(AuthError::Revoked)) if code.is_none() => return Err(self.page(email)),
            Err(e) => return Err(e.into()),
        };
        if all.is_empty() {
            return Err(DriverError::Unsupported("this SimpliSafe account has no cameras".into()));
        }
        let Some(index) = chosen else {
            return Err(DriverError::ChooseChannel(Box::new(listing(&all))));
        };
        let cam = all
            .get(usize::from(index))
            .cloned()
            .ok_or_else(|| DriverError::Unsupported(format!("this SimpliSafe account has no camera {}", u32::from(index) + 1)))?;
        let saved = Saved::of(&cam);
        let mut extra = saved.to_json();
        extra[KEEP_AS_PASSWORD] = json!(shared.account.login().encode());
        let info = info_of(&cam, index, extra);
        info!(account = %host, camera = %live::short(&cam.uuid), model = %cam.model(), live = cam.live.as_str(), channel = index, "SimpliSafe camera added");
        Ok((Arc::new(self.camera(&host, shared, saved)), info))
    }

    fn restore(&self, host: &str, _username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let saved = Saved::from_json(extra).ok_or_else(|| DriverError::InvalidSetting("SimpliSafe details missing".into()))?;
        let login = Login::decode_kept(password).ok_or(DriverError::AuthFailed)?;
        let shared = self.shared(host, login, None);
        Ok(Arc::new(self.camera(host, shared, saved)))
    }
}

/// One SimpliSafe camera or doorbell.
pub struct SimplisafeCamera {
    host: String,
    saved: Saved,
    shared: Arc<Shared>,
    session: SharedSession,
    frames: Arc<FeedFrames>,
    feeds: Arc<Feeds>,
    media: reqwest::Client,
    picture_hosts: Vec<String>,
    recheck_every: Duration,
}

impl SimplisafeCamera {
    pub fn session(&self) -> &SharedSession {
        &self.session
    }

    async fn now(&self, within: Duration) -> Result<(Camera, usize), DriverError> {
        let all = self.shared.cameras(within).await?;
        all.iter()
            .enumerate()
            .find(|(_, c)| c.uuid == self.saved.uuid)
            .map(|(i, c)| (c.clone(), i))
            .ok_or_else(|| DriverError::Offline("the SimpliSafe account no longer has this camera".into()))
    }

    /// Whether a picture link is SimpliSafe's (the token goes nowhere else).
    fn picture_allowed(&self, link: &str) -> bool {
        url::Url::parse(link).is_ok_and(|u| {
            let host = u.host_str().unwrap_or_default().to_ascii_lowercase();
            self.picture_hosts.iter().any(|d| host == *d || host.ends_with(&format!(".{d}")))
                && (u.scheme() == "https" || !self.shared.account.endpoints().is_simplisafe())
        })
    }

    async fn event_picture(&self) -> Result<Bytes, DriverError> {
        let link = self
            .shared
            .pictures
            .lock()
            .expect("poisoned")
            .get(&self.saved.uuid)
            .filter(|(at, _)| at.elapsed() < EVENT_PICTURE_FOR)
            .map(|(_, l)| l.clone());
        let Some(link) = link else {
            return Err(DriverError::Unsupported(
                "SimpliSafe gives this camera's picture only for an event".into(),
            ));
        };
        if !self.picture_allowed(&link) {
            return Err(DriverError::Unsupported("an event picture from outside SimpliSafe".into()));
        }
        let url = url::Url::parse(&link).map_err(|_| DriverError::Other("an event picture's link".into()))?;
        // Uploaded a moment after the event: 404 until then.
        for _ in 0..12 {
            match self.shared.account.send(reqwest::Method::GET, url.clone(), None).await {
                Ok(r) => {
                    let jpeg = r.bytes().await.map_err(|e| DriverError::Offline(auth::without_url(e)))?;
                    if jpeg.starts_with(&[0xff, 0xd8]) {
                        return Ok(jpeg);
                    }
                    return Err(DriverError::Other("SimpliSafe's picture isn't a JPEG".into()));
                }
                Err(ApiError::NotFound) => tokio::time::sleep(Duration::from_secs(1)).await,
                Err(e) => return Err(e.into()),
            }
        }
        Err(DriverError::Offline("SimpliSafe's event picture isn't there yet".into()))
    }
}

#[async_trait]
impl CameraDriver for SimplisafeCamera {
    fn host(&self) -> &str {
        &self.host
    }

    /// `simplisafe://<account host>/<stream>`, no login: the engine opens
    /// it through [`Self::frame_source`].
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

    async fn refresh_info(&self) -> Result<Option<DriverInfo>, DriverError> {
        let (c, i) = self.now(Duration::from_secs(10)).await?;
        Ok(Some(info_of(&c, u8::try_from(i).unwrap_or(u8::MAX), self.saved.to_json())))
    }

    /// The older cameras' picture from the media server, only while their
    /// shutter is open for the alarm's mode (asking would open it: the
    /// camera is read again first) and never a battery camera's; else the
    /// newest event's picture.
    async fn snapshot(&self, _stream: StreamId) -> Result<Bytes, DriverError> {
        let (c, _) = self.now(LIST_FRESH).await?;
        if c.private_now() {
            return Err(DriverError::Unsupported(SHUTTER_CLOSED.into()));
        }
        if c.live == Live::Flv && !c.battery && c.online {
            let (c, _) = self.shared.shutter_open(&self.saved.uuid).await?;
            match live::mjpeg_picture(&self.shared.account, &self.media, &c, PICTURE_WIDTH).await {
                Ok(j) => return Ok(j),
                Err(e) => debug!(camera = %live::short(&c.uuid), "SimpliSafe's picture: {e}"),
            }
        }
        self.event_picture().await
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("SimpliSafe cameras don't turn".into()))
    }

    /// SimpliSafe's siren is the alarm's: never sounded from the hub.
    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported(
            "SimpliSafe's siren is the alarm's; the hub never sounds it".into(),
        ))
    }

    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let (c, _) = self.now(Duration::from_secs(5)).await?;
        if !c.online {
            return Err(DriverError::Offline(format!("SimpliSafe says {} is offline", c.name())));
        }
        let rx = self.feeds.subscribe(&self.host, Arc::clone(&self.shared.account)).await?;
        let state = Watch {
            rx,
            tracker: Tracker::default(),
            saved: self.saved.clone(),
            shared: Arc::clone(&self.shared),
            tick: tokio::time::interval(Duration::from_secs(1)),
            recheck: tokio::time::interval_at(Instant::now() + self.recheck_every, self.recheck_every),
            recheck_soon: None,
            private: c.private_now(),
            pending: vec![DriverEvent::Detections(BTreeSet::new()), DriverEvent::Privacy(c.private_now())],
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
    saved: Saved,
    shared: Arc<Shared>,
    tick: tokio::time::Interval,
    recheck: tokio::time::Interval,
    /// An arming or the alarm: read the system again a moment later.
    recheck_soon: Option<Instant>,
    private: bool,
    pending: Vec<DriverEvent>,
}

async fn until(at: Option<Instant>) {
    match at {
        Some(t) => tokio::time::sleep_until(t).await,
        None => std::future::pending().await,
    }
}

impl Watch {
    /// Reads the camera again: `false` when it's gone or offline (the
    /// stream ends and the hub subscribes again).
    async fn recheck(&mut self) -> bool {
        self.shared.forget_list();
        match self.shared.cameras(Duration::ZERO).await {
            Ok(all) => match all.iter().find(|c| c.uuid == self.saved.uuid) {
                Some(c) if c.online => {
                    if c.private_now() != self.private {
                        self.private = c.private_now();
                        info!(camera = %live::short(&c.uuid), private = self.private, "SimpliSafe's privacy shutter");
                        self.pending.push(DriverEvent::Privacy(self.private));
                        if self.private && self.tracker.clear() {
                            self.pending.push(DriverEvent::Detections(BTreeSet::new()));
                        }
                    }
                    true
                }
                _ => false,
            },
            Err(e) => {
                warn!(camera = %live::short(&self.saved.uuid), "SimpliSafe's cameras didn't read: {e}");
                false
            }
        }
    }

    async fn next(&mut self) -> Option<DriverEvent> {
        loop {
            if !self.pending.is_empty() {
                return Some(self.pending.remove(0));
            }
            tokio::select! {
                item = self.rx.recv() => match item {
                    Ok(Item::Event(e)) if e.is(&self.saved.uuid, &self.saved.serial, self.saved.sid) => {
                        if let Some(link) = &e.picture {
                            self.shared.pictures.lock().expect("poisoned").insert(self.saved.uuid.clone(), (Instant::now(), link.clone()));
                        }
                        if !self.private && self.tracker.event(e.kind, Instant::now()) {
                            return Some(DriverEvent::Detections(self.tracker.current()));
                        }
                    }
                    Ok(Item::System(sid)) if sid.is_none_or(|s| s == self.saved.sid) => {
                        self.recheck_soon = Some(Instant::now() + Duration::from_secs(3));
                    }
                    Ok(Item::Event(_) | Item::System(_)) | Err(RecvError::Lagged(_)) => {}
                    Ok(Item::Down(e)) => {
                        debug!(camera = %live::short(&self.saved.uuid), "SimpliSafe's events stopped: {e}");
                        return None;
                    }
                    Err(RecvError::Closed) => return None,
                },
                _ = self.tick.tick() => {
                    if self.tracker.tick(Instant::now()) {
                        return Some(DriverEvent::Detections(self.tracker.current()));
                    }
                }
                () = until(self.recheck_soon) => {
                    self.recheck_soon = None;
                    if !self.recheck().await {
                        return None;
                    }
                }
                _ = self.recheck.tick() => {
                    if !self.recheck().await {
                        return None;
                    }
                }
            }
        }
    }
}
