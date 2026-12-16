//! `WyzeFactory` and `WyzeCamera`: the hub's driver for Wyze (ADR 0070).
//!
//! Adding: the account's email (the camera's user name) and password, and
//! the developer API key and its id the owner made on Wyze's console
//! (`ConnectRequest::options` `makerKey`). When Wyze asks for its code the
//! driver answers [`MakerCloudError::CodeNeeded`] with where it went (the
//! second step waits 15 minutes, by email and password), and the code comes
//! back as `makerCode`. The sign-in is kept 15 minutes, so each chosen
//! camera is added without another. The account's cameras and doorbells
//! are its channels.
//!
//! What a camera keeps: its MAC and model in `extra`, and as its password
//! only the [`Login`] (the refresh token, the user id and the phone id),
//! handed to the hub through `extra[KEEP_AS_PASSWORD]`; the password and
//! the developer key are never kept. Cameras of one account share one
//! [`Account`] (and its device list, 20 s) and one poll of its events.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_cloudkeys::session::{MakerStream, SharedSession, Timing};
use camstead_cloudkeys::{FeedError, FeedFrames, FeedOpener, UnitSource};
use camstead_core::api::{DeviceChannel, DeviceChannels, DeviceKind, PtzRequest, StreamId, StreamInfo};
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
use tracing::{debug, info, warn};

use crate::api::{self, ApiError, Camera};
use crate::auth::{self, Account, AuthError, DevKey, Endpoints, Login, Pending, SignIn, Token};
use crate::events::{Feeds, Item, POLL_EVERY, Tracker};
use crate::live::{self, short};
use crate::local::{self as home, LocalKeys, Voice};

pub const BRAND: &str = "wyze";

/// How long Wyze's second step is waited for (its code).
const CODE_KEPT: Duration = Duration::from_secs(15 * 60);
/// How long a sign-in is kept for the cameras the owner picks next.
const SIGN_IN_KEPT: Duration = Duration::from_secs(15 * 60);
pub const LINGER: Duration = Duration::from_secs(10);
/// The account's device list is shared this long (wyzeapy reads it at
/// most every 5 minutes "to avoid Wyze bans"; a camera's thumbnail comes
/// from it).
const LIST_FRESH: Duration = Duration::from_secs(20);
/// A camera is read again this often while its events are watched.
const RECHECK_EVERY: Duration = Duration::from_secs(5 * 60);
/// An event's picture is offered this long after the event.
const EVENT_PICTURE_FOR: Duration = Duration::from_secs(10 * 60);

/// How the driver reaches Wyze.
#[derive(Debug, Clone)]
pub struct Options {
    pub endpoints: Endpoints,
    pub timing: Timing,
    /// How long the first picture may take (a battery camera wakes). Under
    /// the 20 s the media engine gives a frame source.
    pub first_frame: Duration,
    /// Where pictures may come from: Wyze's domains and Amazon's S3, where
    /// its presigned thumbnails are (and, for the fake, its address).
    pub picture_hosts: Vec<String>,
    /// How often the account's events are read.
    pub poll_every: Duration,
    /// How long the device list is shared.
    pub list_fresh: Duration,
    /// How often a watched camera is read again.
    pub recheck_every: Duration,
    /// The UDP port cameras answer TUTK on at home (ADR 0082).
    pub tutk_port: u16,
}

impl Default for Options {
    /// Wyze's own cloud. A QA build (feature `qa`, never a release one)
    /// takes the fake's address from `CAMSTEAD_QA_WYZE_CLOUD`, and the
    /// fake TUTK cameras' port from `CAMSTEAD_QA_TUTK_PORT`.
    fn default() -> Self {
        #[cfg(feature = "qa")]
        {
            let cloud = std::env::var("CAMSTEAD_QA_WYZE_CLOUD").ok().and_then(|b| url::Url::parse(&b).ok());
            let port = std::env::var("CAMSTEAD_QA_TUTK_PORT").ok().and_then(|p| p.parse::<u16>().ok());
            if cloud.is_some() || port.is_some() {
                let mut o = cloud.map_or_else(Self::wyze, |base| {
                    warn!("a QA build: Wyze's cloud is {base}");
                    Self::at(&base)
                });
                if let Some(p) = port {
                    warn!("a QA build: TUTK cameras answer on port {p}");
                    o.tutk_port = p;
                }
                return o;
            }
        }
        Self::wyze()
    }
}

impl Options {
    pub fn wyze() -> Self {
        Self {
            endpoints: Endpoints::wyze(),
            timing: Timing {
                linger: LINGER,
                first_frame: Duration::from_secs(18),
                retry_after: Duration::from_secs(10),
            },
            first_frame: Duration::from_secs(16),
            picture_hosts: vec!["wyze.com".into(), "wyzecam.com".into(), "amazonaws.com".into()],
            poll_every: POLL_EVERY,
            list_fresh: LIST_FRESH,
            recheck_every: RECHECK_EVERY,
            tutk_port: camstead_tutk::LAN_PORT,
        }
    }

    /// Wyze's cloud at one address (the fake, QA).
    pub fn at(base: &url::Url) -> Self {
        Self {
            endpoints: Endpoints::at(base),
            picture_hosts: vec![base.host_str().unwrap_or("127.0.0.1").to_string()],
            ..Self::wyze()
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
    pending: Pending,
}

/// An account and the list of its cameras, shared by its cameras.
pub struct Shared {
    pub account: Arc<Account>,
    list: Mutex<Option<(Instant, Vec<Camera>)>>,
    listing: tokio::sync::Mutex<()>,
    /// The newest event picture per camera: when, and its link.
    pictures: Mutex<HashMap<String, (Instant, String)>>,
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

    /// The account's cameras, read at most every `within`.
    pub async fn cameras(&self, within: Duration) -> Result<Vec<Camera>, ApiError> {
        let fresh = |l: &Option<(Instant, Vec<Camera>)>| l.as_ref().filter(|(at, _)| at.elapsed() < within).map(|(_, c)| c.clone());
        if let Some(c) = fresh(&self.list.lock().expect("poisoned")) {
            return Ok(c);
        }
        let _turn = self.listing.lock().await;
        if let Some(c) = fresh(&self.list.lock().expect("poisoned")) {
            return Ok(c);
        }
        let c = api::cameras(&self.account).await?;
        *self.list.lock().expect("poisoned") = Some((Instant::now(), c.clone()));
        Ok(c)
    }

    fn forget_list(&self) {
        *self.list.lock().expect("poisoned") = None;
    }
}

pub struct WyzeFactory {
    opts: Options,
    http: reqwest::Client,
    accounts: Mutex<HashMap<String, Weak<Shared>>>,
    signed: Mutex<HashMap<String, SignedIn>>,
    codes: Mutex<HashMap<String, CodeWait>>,
    feeds: Arc<Feeds>,
}

impl Default for WyzeFactory {
    fn default() -> Self {
        Self::new(Options::default())
    }
}

/// A sign-in's key: the email and the password, hashed (never kept as is).
fn key(email: &str, password: &str) -> String {
    let mut h = Sha256::new();
    h.update(email.trim().to_lowercase().as_bytes());
    h.update([0]);
    h.update(password.as_bytes());
    hex::encode(h.finalize())
}

impl WyzeFactory {
    pub fn new(opts: Options) -> Self {
        Self {
            opts,
            http: auth::http_client(),
            accounts: Mutex::new(HashMap::new()),
            signed: Mutex::new(HashMap::new()),
            codes: Mutex::new(HashMap::new()),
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

    fn kept(&self, k: &str) -> Option<(Login, Token)> {
        let mut s = self.signed.lock().expect("poisoned");
        s.retain(|_, x| x.at.elapsed() < SIGN_IN_KEPT);
        s.get(k).map(|x| (x.login.clone(), x.token.clone()))
    }

    fn keep(&self, k: String, login: &Login, token: &Token) {
        self.signed.lock().expect("poisoned").insert(
            k,
            SignedIn {
                at: Instant::now(),
                login: login.clone(),
                token: token.clone(),
            },
        );
    }

    /// The account, signed in: a sign-in kept from the last few minutes,
    /// else Wyze's sign-in with the developer key (and the code it sent).
    async fn account_for(&self, host: &str, email: &str, password: &str, options: &Value) -> Result<Arc<Shared>, DriverError> {
        let k = key(email, password);
        let code = camstead_cloudkeys::policy::code(options);
        if code.is_none()
            && let Some((login, token)) = self.kept(&k)
        {
            let shared = match self.existing(host) {
                Some(s) if !s.account.revoked() => s,
                _ => self.shared(host, login, Some(token)),
            };
            if !shared.account.revoked() {
                return Ok(shared);
            }
            self.signed.lock().expect("poisoned").remove(&k);
        }
        let dev = DevKey::from_options(options)
            .ok_or_else(|| DriverError::InvalidSetting("sign in with the developer API key and its id from Wyze's console".into()))?;
        let phone_id = self
            .existing(host)
            .map(|s| s.account.login().pid)
            .unwrap_or_else(auth::new_phone_id);
        let ep = &self.opts.endpoints;
        let pending = {
            let mut c = self.codes.lock().expect("poisoned");
            c.retain(|_, w| w.at.elapsed() < CODE_KEPT);
            c.get(&k).map(|w| w.pending.clone())
        };
        let (login, token) = match (code, pending) {
            (Some(code), Some(pending)) => {
                let signed = auth::verify(&self.http, ep, &dev, email, password, &pending, &code).await?;
                self.codes.lock().expect("poisoned").remove(&k);
                signed
            }
            // A code with nothing waiting for it (the hub restarted): sign
            // in again, which asks for a new one.
            (_, _) => match auth::sign_in(&self.http, ep, &dev, email, password, &phone_id).await? {
                SignIn::Done(login, token) => (login, token),
                SignIn::Code(pending, to) => {
                    self.codes.lock().expect("poisoned").insert(
                        k,
                        CodeWait {
                            at: Instant::now(),
                            pending,
                        },
                    );
                    return Err(AuthError::NeedsCode(to).into());
                }
            },
        };
        self.keep(k, &login, &token);
        Ok(self.shared(host, login, Some(token)))
    }

    fn camera(&self, host: &str, shared: Arc<Shared>, saved: Saved) -> WyzeCamera {
        let s = Arc::clone(&shared);
        let mac = saved.mac.clone();
        let first_frame = self.opts.first_frame;
        let label = format!("wyze/{}", short(&mac));
        let session = SharedSession::new(label.clone(), auth::MAKER, self.opts.timing, move || {
            let s = Arc::clone(&s);
            let mac = mac.clone();
            let label = label.clone();
            Box::pin(async move {
                let all = s.cameras(Duration::from_secs(5)).await.map_err(live::feed_error)?;
                let cam = all
                    .iter()
                    .find(|c| c.mac == mac)
                    .cloned()
                    .ok_or_else(|| FeedError::Camera("the Wyze account no longer has this camera".into()))?;
                let stream: Box<dyn MakerStream> = Box::new(live::start(&s.account, &cam, first_frame, label).await?);
                Ok(stream)
            })
        });
        let video = Arc::new(Video {
            shared: Arc::clone(&shared),
            mac: saved.mac.clone(),
            model: saved.model.clone(),
            home: saved.local,
            keys: Mutex::new(None),
            local: Arc::new(home::Shared::default()),
            cloud: session.clone(),
            port: self.opts.tutk_port,
            list_fresh: self.opts.list_fresh,
        });
        let frames = FeedFrames::new(BRAND, Arc::clone(&video) as Arc<dyn FeedOpener>);
        WyzeCamera {
            host: host.to_string(),
            saved,
            shared,
            session,
            video,
            frames,
            feeds: Arc::clone(&self.feeds),
            http: self.http.clone(),
            opts: self.opts.clone(),
        }
    }
}

/// A camera's streams: at home over TUTK first (ADR 0082), through
/// Wyze's cloud only when it doesn't answer there and the owner allowed
/// that (ADR 0070's session, refused while off).
struct Video {
    shared: Arc<Shared>,
    mac: String,
    model: String,
    /// Added with keys for home.
    home: bool,
    /// The newest keys Wyze gave, kept in memory (video goes on with
    /// Wyze's cloud down).
    keys: Mutex<Option<LocalKeys>>,
    local: Arc<home::Shared>,
    cloud: SharedSession,
    port: u16,
    list_fresh: Duration,
}

impl Video {
    /// The camera's keys: from the device list (shared a few seconds), else
    /// the last ones read.
    async fn keys(&self) -> Option<LocalKeys> {
        if let Ok(all) = self.shared.cameras(self.list_fresh.max(Duration::from_secs(5))).await {
            let fresh = all.iter().find(|c| c.mac == self.mac).and_then(|c| c.local.clone());
            if let Some(k) = &fresh {
                *self.keys.lock().expect("poisoned") = Some(k.clone());
            }
            return fresh;
        }
        self.keys.lock().expect("poisoned").clone()
    }
}

#[async_trait]
impl FeedOpener for Video {
    async fn open(&self, stream: StreamId) -> Result<Box<dyn UnitSource>, FeedError> {
        if self.home {
            match self.keys().await {
                Some(keys) => match home::open(&keys, &self.model, stream == StreamId::Main, self.port, Arc::clone(&self.local)).await {
                    Ok(s) => {
                        debug!(camera = %short(&self.mac), stream = stream.as_str(), "Wyze camera at home");
                        return Ok(Box::new(s));
                    }
                    Err(e) if self.cloud.allowed() => {
                        info!(camera = %short(&self.mac), "the Wyze camera {e}: through Wyze's cloud, as the owner allowed");
                    }
                    Err(e) => return Err(e),
                },
                None if !self.cloud.allowed() => {
                    return Err(FeedError::Camera("Wyze gave no keys to reach it at home".into()));
                }
                None => {}
            }
        }
        self.cloud.open(stream).await
    }
}

/// What a probe at home learned: whether the camera takes sound back, and
/// in which format.
async fn probe_home(keys: &LocalKeys, model: &str, port: u16) -> Option<(bool, Option<Voice>)> {
    let shared = Arc::new(home::Shared::default());
    let mut src = tokio::time::timeout(Duration::from_secs(8), home::open(keys, model, false, port, Arc::clone(&shared)))
        .await
        .ok()?
        .ok()?;
    let two_way = src.av().two_way();
    let deadline = Instant::now() + Duration::from_secs(3);
    while shared.voice.lock().expect("poisoned").is_none() && Instant::now() < deadline {
        if tokio::time::timeout_at(deadline, src.next()).await.is_err() {
            break;
        }
    }
    src.av().close().await;
    let voice = *shared.voice.lock().expect("poisoned");
    Some((two_way, voice))
}

/// Talk through a camera at home.
struct HomeTalk(home::Talk);

#[async_trait]
impl TalkSink for HomeTalk {
    fn sample_rate(&self) -> u32 {
        self.0.sample_rate()
    }

    async fn send_pcm(&mut self, samples: &[i16]) -> Result<(), DriverError> {
        self.0.send(samples).await.map_err(|e| DriverError::Offline(e.to_string()))
    }

    async fn close(&mut self) {
        self.0.close().await;
    }
}

/// What a camera keeps (`DriverInfo::extra`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Saved {
    mac: String,
    model: String,
    /// Added with keys for home: its video comes from there first (ADR
    /// 0082). The keys themselves are read from Wyze again, never kept.
    local: bool,
    /// Its speaker takes sound at home (a probe said so when added).
    talk: bool,
}

impl Saved {
    fn of(c: &Camera) -> Self {
        Self {
            mac: c.mac.clone(),
            model: c.model_code.clone(),
            local: c.local.is_some(),
            talk: false,
        }
    }

    fn to_json(&self) -> Value {
        let mut v = json!({ "mac": self.mac, "model": self.model });
        if self.local {
            v["local"] = json!(true);
        }
        if self.talk {
            v["talk"] = json!(true);
        }
        v
    }

    fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            mac: v["mac"].as_str().filter(|m| api::valid_mac(m))?.to_string(),
            model: v["model"].as_str().unwrap_or_default().to_string(),
            local: v["local"].as_bool() == Some(true),
            talk: v["talk"].as_bool() == Some(true),
        })
    }
}

fn streams() -> Vec<StreamInfo> {
    // One session serves both: Wyze sends one stream.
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

fn listing(all: &[Camera]) -> DeviceChannels {
    DeviceChannels {
        kind: DeviceKind::Account,
        name: "Wyze".into(),
        model: None,
        channels: all
            .iter()
            .take(usize::from(u8::MAX) + 1)
            .enumerate()
            .map(|(i, c)| DeviceChannel {
                channel: u8::try_from(i).unwrap_or(u8::MAX),
                name: c.name(),
                online: c.online,
                model: Some(c.model()),
                added: false,
                capabilities: c.capabilities(),
            })
            .collect(),
    }
}

fn info_of(c: &Camera, index: u8, saved: &Saved, extra: Value) -> DriverInfo {
    let mut capabilities = c.capabilities();
    // As added: video at home first or not, talk or not (ADR 0082).
    capabilities.local_video = saved.local;
    capabilities.talk = saved.local && saved.talk;
    DriverInfo {
        name: c.name(),
        model: Some(c.model()),
        firmware: c.firmware.clone(),
        serial: Some(c.mac.clone()),
        capabilities,
        streams: streams(),
        channel: Some(index),
        extra,
        factory_login: false,
    }
}

#[async_trait]
impl DriverFactory for WyzeFactory {
    fn brand(&self) -> &str {
        BRAND
    }

    fn account_host(&self, username: &str) -> Option<String> {
        Some(crate::account_host(username))
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let email = req.username.trim();
        if email.is_empty() || !email.contains('@') || email.len() > 64 || req.password.is_empty() {
            return Err(DriverError::InvalidSetting(
                "sign in with the Wyze account's email and password".into(),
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
        let host = crate::account_host(email);
        // A login the hub kept (a camera moved from Phone only gives its
        // stored login, not the account's password): no sign-in.
        let kept = Login::decode_kept(&req.password);
        let mut shared = match &kept {
            Some(login) => self.shared(&host, login.clone(), None),
            None => self.account_for(&host, email, &req.password, &req.options).await?,
        };
        let all = match shared.cameras(self.opts.list_fresh).await {
            // A kept sign-in Wyze stopped taking: once more, afresh.
            Err(ApiError::Auth(AuthError::Revoked)) if kept.is_none() && camstead_cloudkeys::policy::code(&req.options).is_none() => {
                self.signed.lock().expect("poisoned").remove(&key(email, &req.password));
                shared = self.account_for(&host, email, &req.password, &req.options).await?;
                shared.cameras(self.opts.list_fresh).await?
            }
            r => r?,
        };
        if all.is_empty() {
            return Err(DriverError::Unsupported("this Wyze account has no cameras or doorbells".into()));
        }
        let Some(index) = chosen else {
            return Err(DriverError::ChooseChannel(Box::new(listing(&all))));
        };
        let cam = all
            .get(usize::from(index))
            .cloned()
            .ok_or_else(|| DriverError::Unsupported(format!("this Wyze account has no camera {}", u32::from(index) + 1)))?;
        if !cam.webrtc && cam.local.is_none() {
            return Err(DriverError::Unsupported(format!(
                "Wyze gives the {} no live view the hub can play",
                cam.model()
            )));
        }
        let mut saved = Saved::of(&cam);
        // At home (ADR 0082): a short session says whether it talks back.
        if let Some(keys) = &cam.local {
            match probe_home(keys, &cam.model_code, self.opts.tutk_port).await {
                Some((two_way, voice)) => saved.talk = two_way && voice.is_some(),
                None => info!(camera = %short(&cam.mac), "the Wyze camera didn't answer at home yet"),
            }
        }
        let mut extra = saved.to_json();
        extra[KEEP_AS_PASSWORD] = json!(shared.account.login().encode());
        let info = info_of(&cam, index, &saved, extra);
        info!(account = %host, camera = %short(&cam.mac), model = %cam.model(), channel = index, home = saved.local, talk = saved.talk, "Wyze camera added");
        Ok((Arc::new(self.camera(&host, shared, saved)), info))
    }

    fn restore(&self, host: &str, _username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let saved = Saved::from_json(extra).ok_or_else(|| DriverError::InvalidSetting("Wyze details missing".into()))?;
        let login = Login::decode_kept(password).ok_or(DriverError::AuthFailed)?;
        let shared = self.shared(host, login, None);
        Ok(Arc::new(self.camera(host, shared, saved)))
    }
}

/// One Wyze camera or doorbell.
pub struct WyzeCamera {
    host: String,
    saved: Saved,
    shared: Arc<Shared>,
    session: SharedSession,
    video: Arc<Video>,
    frames: Arc<FeedFrames>,
    feeds: Arc<Feeds>,
    http: reqwest::Client,
    opts: Options,
}

impl WyzeCamera {
    pub fn session(&self) -> &SharedSession {
        &self.session
    }

    async fn now(&self, within: Duration) -> Result<(Camera, usize), DriverError> {
        let all = self.shared.cameras(within).await?;
        all.iter()
            .enumerate()
            .find(|(_, c)| c.mac == self.saved.mac)
            .map(|(i, c)| (c.clone(), i))
            .ok_or_else(|| DriverError::Offline("the Wyze account no longer has this camera".into()))
    }

    /// Whether a picture link is Wyze's (or its S3's): nothing is fetched
    /// from anywhere else.
    fn picture_allowed(&self, link: &str) -> bool {
        url::Url::parse(link).is_ok_and(|u| {
            let host = u.host_str().unwrap_or_default().to_ascii_lowercase();
            self.opts
                .picture_hosts
                .iter()
                .any(|d| host == *d || host.ends_with(&format!(".{d}")))
                && (u.scheme() == "https" || !self.shared.account.endpoints().is_wyze())
        })
    }

    async fn picture(&self, link: &str) -> Result<Bytes, DriverError> {
        if !self.picture_allowed(link) {
            return Err(DriverError::Unsupported("a picture from outside Wyze".into()));
        }
        // A presigned link: no token goes with it.
        let r = tokio::time::timeout(api::PICTURE_WAIT, self.http.get(link).send())
            .await
            .map_err(|_| DriverError::Offline("Wyze's picture didn't come in time".into()))?
            .map_err(|e| DriverError::Offline(auth::without_url(e)))?;
        if !r.status().is_success() {
            return Err(DriverError::Offline(format!("Wyze's picture answered {}", r.status())));
        }
        let jpeg = r.bytes().await.map_err(|e| DriverError::Offline(auth::without_url(e)))?;
        if !jpeg.starts_with(&[0xff, 0xd8]) {
            return Err(DriverError::Other("Wyze's picture isn't a JPEG".into()));
        }
        Ok(jpeg)
    }
}

#[async_trait]
impl CameraDriver for WyzeCamera {
    fn host(&self) -> &str {
        &self.host
    }

    /// `wyze://<account host>/<stream>`, no login: the engine opens it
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

    /// At home each stream is a TUTK session of its own (as Xiaomi's), so
    /// one at a time; through the cloud one session serves both.
    fn single_stream(&self, _model: Option<&str>) -> bool {
        self.saved.local
    }

    /// The speaker at home (ADR 0082): on the camera's open session when
    /// there is one, else a session of its own, in the sound format the
    /// camera sends.
    async fn open_talk(&self) -> Result<Box<dyn TalkSink>, DriverError> {
        if !(self.saved.local && self.saved.talk) {
            return Err(DriverError::Unsupported("talk to a Wyze camera works only at home".into()));
        }
        let local = &self.video.local;
        let voice = local.voice.lock().expect("poisoned").unwrap_or(Voice {
            codec: camstead_tutk::codec::PCMU,
            rate: 8000,
        });
        let open = local.session.lock().expect("poisoned").upgrade();
        let av = match open {
            Some(av) => av,
            None => {
                let keys = self
                    .video
                    .keys()
                    .await
                    .ok_or_else(|| DriverError::Offline("Wyze gave no keys to reach it at home".into()))?;
                home::connect(&keys, self.opts.tutk_port, home::REACH)
                    .await
                    .map_err(|e| DriverError::Offline(home::feed_error(e).to_string()))?
                    .av
            }
        };
        let talk = home::Talk::open(av, voice).await.map_err(|e| DriverError::Offline(e.to_string()))?;
        Ok(Box::new(HomeTalk(talk)))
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
        let (c, i) = self.now(self.opts.list_fresh.min(Duration::from_secs(10))).await?;
        Ok(Some(info_of(
            &c,
            u8::try_from(i).unwrap_or(u8::MAX),
            &self.saved,
            self.saved.to_json(),
        )))
    }

    /// The newest event's picture, else Wyze's last thumbnail: never a new
    /// one, which would wake a battery camera.
    async fn snapshot(&self, _stream: StreamId) -> Result<Bytes, DriverError> {
        let event = self
            .shared
            .pictures
            .lock()
            .expect("poisoned")
            .get(&self.saved.mac)
            .filter(|(at, _)| at.elapsed() < EVENT_PICTURE_FOR)
            .map(|(_, l)| l.clone());
        if let Some(link) = event {
            match self.picture(&link).await {
                Ok(j) => return Ok(j),
                Err(e) => debug!(camera = %short(&self.saved.mac), "an event's picture: {e}"),
            }
        }
        let (c, _) = self.now(self.opts.list_fresh).await?;
        let Some((link, _)) = c.thumbnail else {
            return Err(DriverError::Unsupported("Wyze has no picture of this camera yet".into()));
        };
        self.picture(&link).await
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("Wyze's pan isn't reached through its cloud yet".into()))
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("a Wyze siren isn't reached through its cloud".into()))
    }

    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let (c, _) = self.now(self.opts.list_fresh.min(Duration::from_secs(5))).await?;
        if !c.online {
            return Err(DriverError::Offline(format!("Wyze says {} is offline", c.name())));
        }
        let rx = self
            .feeds
            .subscribe(&self.host, &self.saved.mac, Arc::clone(&self.shared.account), self.opts.poll_every)
            .await?;
        let state = Watch {
            rx,
            tracker: Tracker::default(),
            mac: self.saved.mac.clone(),
            shared: Arc::clone(&self.shared),
            tick: tokio::time::interval(Duration::from_secs(1)),
            recheck: tokio::time::interval_at(Instant::now() + self.opts.recheck_every, self.opts.recheck_every),
            pending: vec![DriverEvent::Detections(BTreeSet::new())],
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
    mac: String,
    shared: Arc<Shared>,
    tick: tokio::time::Interval,
    recheck: tokio::time::Interval,
    pending: Vec<DriverEvent>,
}

impl Watch {
    /// Reads the camera again: `false` when it's gone or offline (the
    /// stream ends and the hub subscribes again).
    async fn recheck(&mut self) -> bool {
        self.shared.forget_list();
        match self.shared.cameras(Duration::ZERO).await {
            Ok(all) => all.iter().any(|c| c.mac == self.mac && c.online),
            Err(e) => {
                warn!(camera = %short(&self.mac), "Wyze's cameras didn't read: {e}");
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
                    Ok(Item::Event(e)) if e.mac == self.mac => {
                        if let Some(link) = &e.picture {
                            self.shared.pictures.lock().expect("poisoned").insert(self.mac.clone(), (Instant::now(), link.clone()));
                        }
                        if self.tracker.event(&e, Instant::now()) {
                            return Some(DriverEvent::Detections(self.tracker.current()));
                        }
                    }
                    Ok(Item::Event(_)) | Err(RecvError::Lagged(_)) => {}
                    Ok(Item::Down(e)) => {
                        debug!(camera = %short(&self.mac), "Wyze's events stopped: {e}");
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
                    if !self.recheck().await {
                        return None;
                    }
                }
            }
        }
    }
}
