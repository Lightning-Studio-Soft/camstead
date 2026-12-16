//! `IvideonFactory` and `IvideonCamera`: the hub's driver for Ivideon (ADR
//! 0101).
//!
//! Adding: the Ivideon account's email (the camera's user name) and its
//! password, sent once to Ivideon's token endpoint (a refusal is held 30
//! minutes for that password). The sign-in is kept 15 minutes, so each
//! chosen camera is added without another. Every server's cameras are the
//! account's channels, in Ivideon's order.
//!
//! What a camera keeps: its Ivideon id (`{server}:{camera}`) in `extra`,
//! and as its password only the [`Login`] (the refresh token, the owner
//! id, the API's host and the hub's device id), handed to the hub through
//! `extra[KEEP_AS_PASSWORD]`; the password never. Cameras of one account
//! share one [`Account`] and one camera list.
//!
//! Video comes only through Ivideon's cloud (ADR 0061): nothing is fetched
//! until the owner turns it on for the camera (`set_cloud_video`); main and
//! sub are one live stream, shared by its viewers and ended 10 s after the
//! last. Pictures come from Ivideon's live preview. Ivideon's events aren't
//! read (no open-source client shows them): the camera's presence is the
//! server list, read again every minute.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_cloudkeys::session::{MakerStream, SharedSession, Timing};
use camstead_cloudkeys::{FeedFrames, FeedOpener, LoginHold};
use camstead_core::api::{DeviceChannel, DeviceChannels, DeviceKind, PtzRequest, StreamId, StreamInfo};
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

use crate::api::{self, Camera};
use crate::auth::{self, Account, Endpoints, Error, Login, MAKER, Token};
use crate::live;

pub const BRAND: &str = "ivideon";
/// How long a camera's live stream outlives its last viewer.
pub const LINGER: Duration = Duration::from_secs(10);
/// How long a sign-in serves the cameras picked next.
const SIGN_IN_KEPT: Duration = Duration::from_secs(15 * 60);

/// How the driver reaches Ivideon.
#[derive(Debug, Clone)]
pub struct Options {
    pub endpoints: Endpoints,
    pub timing: Timing,
    /// How long the account's camera list serves its cameras.
    pub list_fresh: Duration,
    /// How often a watched camera's presence is read again.
    pub recheck: Duration,
    /// How long a preview serves.
    pub preview_fresh: Duration,
    /// After a refused password, how long the same one waits.
    pub hold: Duration,
}

impl Default for Options {
    /// Ivideon's own cloud. A QA build (feature `qa`, never a release one)
    /// takes another from `CAMSTEAD_QA_IVIDEON_CLOUD` (the fake's address).
    fn default() -> Self {
        #[cfg(feature = "qa")]
        if let Some(base) = std::env::var("CAMSTEAD_QA_IVIDEON_CLOUD")
            .ok()
            .and_then(|b| url::Url::parse(&b).ok())
        {
            warn!("a QA build: Ivideon is {base}");
            return Self::at(&base);
        }
        Self::ivideon()
    }
}

impl Options {
    /// Ivideon's own cloud, whatever the build.
    pub fn ivideon() -> Self {
        Self {
            endpoints: Endpoints::ivideon(),
            timing: Timing {
                linger: LINGER,
                first_frame: Duration::from_secs(20),
                retry_after: Duration::from_secs(10),
            },
            list_fresh: Duration::from_secs(20),
            recheck: Duration::from_secs(60),
            preview_fresh: Duration::from_secs(30),
            hold: camstead_cloudkeys::hold::HOLD,
        }
    }

    /// Ivideon at one address (the fake, QA).
    pub fn at(base: &url::Url) -> Self {
        Self {
            endpoints: Endpoints::at(base),
            ..Self::ivideon()
        }
    }
}

/// An account and its cameras as last read, shared by its cameras.
pub struct Shared {
    pub account: Arc<Account>,
    list: Mutex<Option<(Instant, Vec<Camera>)>>,
    listing: tokio::sync::Mutex<()>,
}

impl Shared {
    fn new(account: Arc<Account>) -> Arc<Self> {
        Arc::new(Self {
            account,
            list: Mutex::new(None),
            listing: tokio::sync::Mutex::new(()),
        })
    }

    /// The account's cameras, read at most every `within`.
    pub async fn cameras(&self, within: Duration) -> Result<Vec<Camera>, Error> {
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

struct SignedIn {
    at: Instant,
    login: Login,
    token: Token,
}

pub struct IvideonFactory {
    opts: Options,
    http: reqwest::Client,
    hold: LoginHold,
    accounts: Mutex<HashMap<String, Weak<Shared>>>,
    signed: Mutex<HashMap<String, SignedIn>>,
}

impl Default for IvideonFactory {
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

/// What a camera keeps (`DriverInfo::extra`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Saved {
    camera: String,
}

impl Saved {
    fn to_json(&self) -> Value {
        json!({ "camera": self.camera })
    }

    fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            camera: v["camera"].as_str().filter(|c| api::valid_id(c))?.to_string(),
        })
    }
}

fn streams(c: &Camera) -> Vec<StreamInfo> {
    // One live stream serves both.
    [StreamId::Main, StreamId::Sub]
        .into_iter()
        .map(|id| StreamInfo {
            id,
            codec: "h264".into(),
            width: c.width,
            height: c.height,
            fps: 0,
            bitrate_kbps: 0,
        })
        .collect()
}

fn listing(all: &[Camera]) -> DeviceChannels {
    DeviceChannels {
        kind: DeviceKind::Account,
        name: "Ivideon".into(),
        model: None,
        channels: all
            .iter()
            .take(usize::from(u8::MAX) + 1)
            .enumerate()
            .map(|(i, c)| DeviceChannel {
                channel: u8::try_from(i).unwrap_or(u8::MAX),
                name: c.name(),
                online: c.online,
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
        model: Some(c.label()),
        firmware: None,
        serial: Some(c.id.clone()),
        capabilities: c.capabilities(),
        streams: streams(c),
        channel: Some(index),
        extra,
        factory_login: false,
    }
}

impl IvideonFactory {
    pub fn new(opts: Options) -> Self {
        Self {
            hold: LoginHold::with_hold(opts.hold),
            opts,
            http: auth::http_client(),
            accounts: Mutex::new(HashMap::new()),
            signed: Mutex::new(HashMap::new()),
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

    /// The account, signed in: a sign-in kept from the last few minutes,
    /// else Ivideon's sign-in with the email and password.
    async fn account_for(&self, host: &str, email: &str, password: &str) -> Result<Arc<Shared>, DriverError> {
        let k = key(email, password);
        let kept = {
            let mut s = self.signed.lock().expect("poisoned");
            s.retain(|_, x| x.at.elapsed() < SIGN_IN_KEPT);
            s.get(&k).map(|x| (x.login.clone(), x.token.clone()))
        };
        if let Some((login, token)) = kept {
            let shared = match self.existing(host) {
                Some(s) if !s.account.revoked() => s,
                _ => self.shared(host, login, Some(token)),
            };
            if !shared.account.revoked() {
                return Ok(shared);
            }
            self.signed.lock().expect("poisoned").remove(&k);
        }
        self.hold.check(host, password)?;
        let did = self
            .existing(host)
            .map(|s| s.account.login().did)
            .unwrap_or_else(auth::new_device_id);
        match auth::sign_in(&self.http, &self.opts.endpoints, email, password, &did).await {
            Ok((login, token)) => {
                self.hold.accepted(host);
                self.signed.lock().expect("poisoned").insert(
                    k,
                    SignedIn {
                        at: Instant::now(),
                        login: login.clone(),
                        token: token.clone(),
                    },
                );
                Ok(self.shared(host, login, Some(token)))
            }
            Err(Error::Refused) => {
                self.hold.refused(host, password);
                Err(DriverError::AuthFailed)
            }
            Err(e) => Err(e.into()),
        }
    }

    fn camera(&self, host: &str, shared: Arc<Shared>, saved: Saved) -> IvideonCamera {
        let account = Arc::clone(&shared.account);
        let camera = saved.camera.clone();
        let short: String = camera.chars().take(12).collect();
        let label = format!("ivideon/{short}");
        let task_label = label.clone();
        let session = SharedSession::new(label, MAKER, self.opts.timing, move || {
            let account = Arc::clone(&account);
            let camera = camera.clone();
            let label = task_label.clone();
            Box::pin(async move {
                let s = live::start(account, &camera, label).await?;
                Ok(Box::new(s) as Box<dyn MakerStream>)
            })
        });
        let frames = FeedFrames::new(BRAND, Arc::new(session.clone()) as Arc<dyn FeedOpener>);
        IvideonCamera {
            host: host.to_string(),
            saved,
            shared,
            session,
            frames,
            opts: self.opts.clone(),
            preview: Mutex::new(None),
        }
    }
}

#[async_trait]
impl DriverFactory for IvideonFactory {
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
                "sign in with the Ivideon account's email and password".into(),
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
            None => self.account_for(&host, email, &req.password).await?,
        };
        let all = match shared.cameras(Duration::ZERO).await {
            // A kept sign-in Ivideon stopped taking: once more, afresh.
            Err(Error::Revoked) if kept.is_none() => {
                self.signed.lock().expect("poisoned").remove(&key(email, &req.password));
                shared = self.account_for(&host, email, &req.password).await?;
                shared.cameras(Duration::ZERO).await?
            }
            r => r?,
        };
        if all.is_empty() {
            return Err(DriverError::maker(MAKER, MakerCloudError::NotInAccount));
        }
        let Some(index) = chosen else {
            return Err(DriverError::ChooseChannel(Box::new(listing(&all))));
        };
        let cam = all
            .get(usize::from(index))
            .cloned()
            .ok_or_else(|| DriverError::Unsupported(format!("this Ivideon account has no camera {}", u32::from(index) + 1)))?;
        if !api::valid_id(&cam.id) {
            return Err(DriverError::Unsupported(
                "Ivideon names this camera in a way the hub doesn't take".into(),
            ));
        }
        let saved = Saved { camera: cam.id.clone() };
        let mut extra = saved.to_json();
        extra[KEEP_AS_PASSWORD] = json!(shared.account.login().encode());
        let info = info_of(&cam, index, extra);
        info!(account = %host, channel = index, sound = cam.sound, "Ivideon camera added");
        Ok((Arc::new(self.camera(&host, shared, saved)), info))
    }

    fn restore(&self, host: &str, _username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let saved = Saved::from_json(extra).ok_or_else(|| DriverError::InvalidSetting("Ivideon details missing".into()))?;
        let login = Login::decode_kept(password).ok_or(DriverError::AuthFailed)?;
        let shared = self.shared(host, login, None);
        Ok(Arc::new(self.camera(host, shared, saved)))
    }
}

/// One Ivideon camera.
pub struct IvideonCamera {
    host: String,
    saved: Saved,
    shared: Arc<Shared>,
    session: SharedSession,
    frames: Arc<FeedFrames>,
    opts: Options,
    preview: Mutex<Option<(Instant, Bytes)>>,
}

impl IvideonCamera {
    pub fn session(&self) -> &SharedSession {
        &self.session
    }

    pub fn account(&self) -> &Arc<Account> {
        &self.shared.account
    }

    async fn find(&self, within: Duration) -> Result<(Camera, usize), DriverError> {
        let all = self.shared.cameras(within).await?;
        all.into_iter()
            .enumerate()
            .find(|(_, c)| c.id == self.saved.camera)
            .map(|(i, c)| (c, i))
            .ok_or_else(|| DriverError::Offline("the Ivideon account no longer has this camera".into()))
    }
}

#[async_trait]
impl CameraDriver for IvideonCamera {
    fn host(&self) -> &str {
        &self.host
    }

    /// `ivideon://<account host>/<stream>`, no login: the engine opens it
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
        let (c, i) = self.find(self.opts.list_fresh).await?;
        Ok(Some(info_of(&c, u8::try_from(i).unwrap_or(u8::MAX), self.saved.to_json())))
    }

    /// Ivideon's live preview, kept a little while.
    async fn snapshot(&self, _stream: StreamId) -> Result<Bytes, DriverError> {
        if let Some((at, b)) = self.preview.lock().expect("poisoned").clone()
            && at.elapsed() < self.opts.preview_fresh
        {
            return Ok(b);
        }
        let jpeg = api::preview(&self.shared.account, &self.saved.camera).await?;
        *self.preview.lock().expect("poisoned") = Some((Instant::now(), jpeg.clone()));
        Ok(jpeg)
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("Ivideon's PTZ isn't reached from the hub".into()))
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("Ivideon cameras have no siren the hub reaches".into()))
    }

    /// The camera's presence: online while Ivideon's list says so, read
    /// again every `recheck` (no events are read).
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let (c, _) = self.find(self.opts.list_fresh.min(Duration::from_secs(5))).await?;
        if !c.online {
            return Err(DriverError::Offline(format!("Ivideon says {} is offline", c.name())));
        }
        let state = Watch {
            shared: Arc::clone(&self.shared),
            camera: self.saved.camera.clone(),
            recheck: tokio::time::interval_at(Instant::now() + self.opts.recheck, self.opts.recheck),
            fresh: self.opts.list_fresh,
            started: false,
        };
        Ok(futures::stream::unfold(state, |mut w| async move { w.next().await.map(|e| (e, w)) }).boxed())
    }

    async fn close(&self) {
        self.session.set_allowed(false);
    }
}

struct Watch {
    shared: Arc<Shared>,
    camera: String,
    recheck: tokio::time::Interval,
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
            self.recheck.tick().await;
            match self.shared.cameras(self.fresh).await {
                Ok(all) => match all.iter().find(|c| c.id == self.camera) {
                    Some(c) if c.online => {}
                    _ => {
                        debug!("an Ivideon camera went offline or left the account");
                        return None;
                    }
                },
                Err(e) => {
                    warn!("Ivideon's cameras didn't read: {e}");
                    return None;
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
            camera: "100-shop:0".into(),
        };
        assert_eq!(Saved::from_json(&s.to_json()), Some(s));
        assert_eq!(Saved::from_json(&json!({"camera": "../x"})), None);
        assert_eq!(Saved::from_json(&json!({})), None);
        assert_ne!(key("a@b.c", "one"), key("a@b.c", "two"));
        assert_eq!(key("A@b.c ", "one"), key("a@b.c", "one"));
    }
}
