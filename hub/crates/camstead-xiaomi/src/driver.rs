//! `XiaomiFactory` and `XiaomiCamera` (ADR 0060).
//!
//! Adding a camera: the owner's opt-in first (nothing is sent without it),
//! then the Mi account's login (a code check answers `maker_code_needed`,
//! the owner's code finishes it), the camera found by its LAN address among
//! the account's devices in each region, and both streams probed once.
//! Stored: the camera's `did`, model and region, and the opt-in; the
//! account's password is the camera's password (sealed in Phone only).
//!
//! Every connection (each time the hub's media engine pulls a stream)
//! fetches a new signed key from Xiaomi (`miss_get_vendor`, a new X25519
//! pair), then reaches the camera on the LAN over CS2. The engine opens
//! those connections through the camera's own frame source
//! (`camstead_cloudkeys::FeedFrames`, ADR 0059).

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use camstead_cloudkeys::redact::scrub;
use camstead_cloudkeys::{Feed, FeedError, FeedFrames, FeedOpener, LoginHold, Unit, UnitSource, policy};
use camstead_core::api::{Capabilities, PtzRequest, StreamId, StreamInfo};
use camstead_core::driver::{
    CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, MakerCloudError, StreamSource,
};
use camstead_core::frames::FrameSource;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tracing::{info, warn};

use crate::cloud::{Cloud, CloudError, Device, Endpoints, Login, Session, Vendor, Verify};
use crate::{crypto, miss};

/// The brand stored with the camera.
pub const BRAND: &str = "xiaomi";
/// The maker, as the opt-in's label and errors name it.
pub const MAKER: &str = "Xiaomi";

/// A code check is answered within this long, or starts over.
const CODE_VALID: Duration = Duration::from_secs(10 * 60);
/// Looking for the camera in every region.
const FIND: Duration = Duration::from_secs(20);

struct Shared {
    cloud: Cloud,
    hold: LoginHold,
    /// The accounts the cameras log in with, by user (lower case).
    accounts: Mutex<HashMap<String, Arc<Account>>>,
}

/// Creates Xiaomi cameras.
pub struct XiaomiFactory {
    shared: Arc<Shared>,
}

impl Default for XiaomiFactory {
    fn default() -> Self {
        Self::new()
    }
}

impl XiaomiFactory {
    /// Xiaomi's own servers. A `qa` build takes the fakes' from
    /// `CAMSTEAD_QA_XIAOMI_CLOUD` (and `CAMSTEAD_QA_XIAOMI_CS2_PORT`).
    pub fn new() -> Self {
        Self::with_endpoints(default_endpoints())
    }

    pub fn with_endpoints(endpoints: Endpoints) -> Self {
        Self::with_hold(endpoints, LoginHold::new())
    }

    /// Tests: a shorter hold after a refused login.
    pub fn with_hold(endpoints: Endpoints, hold: LoginHold) -> Self {
        Self {
            shared: Arc::new(Shared {
                cloud: Cloud::new(Arc::new(endpoints)),
                hold,
                accounts: Mutex::new(HashMap::new()),
            }),
        }
    }

    /// The account for this login: the one the cameras share when it's the
    /// same password, a new one (replacing it) when the password changed.
    fn account(&self, user: &str, password: &str) -> Arc<Account> {
        let key = user.trim().to_lowercase();
        let mut accounts = self.shared.accounts.lock().expect("poisoned");
        if let Some(a) = accounts.get(&key)
            && a.password == password
        {
            return Arc::clone(a);
        }
        let a = Arc::new(Account {
            user: user.trim().to_string(),
            password: password.to_string(),
            shared: Arc::clone(&self.shared),
            state: tokio::sync::Mutex::new(State::default()),
        });
        accounts.insert(key, Arc::clone(&a));
        a
    }
}

fn default_endpoints() -> Endpoints {
    #[cfg(feature = "qa")]
    if let Ok(base) = std::env::var("CAMSTEAD_QA_XIAOMI_CLOUD") {
        let port = std::env::var("CAMSTEAD_QA_XIAOMI_CS2_PORT")
            .ok()
            .and_then(|p| p.parse().ok())
            .unwrap_or(32108);
        warn!("a QA build: Xiaomi's servers are {base}");
        let mut e = Endpoints::at(&base, port);
        if let Some(p) = std::env::var("CAMSTEAD_QA_TUTK_PORT").ok().and_then(|p| p.parse().ok()) {
            warn!("a QA build: TUTK cameras answer on port {p}");
            e.tutk_port = p;
        }
        return e;
    }
    Endpoints::xiaomi()
}

#[derive(Default)]
struct State {
    session: Option<Session>,
    /// A code check under way, and when it started.
    code: Option<(Instant, Verify)>,
}

/// One Mi account: its login, shared by its cameras.
struct Account {
    user: String,
    password: String,
    shared: Arc<Shared>,
    state: tokio::sync::Mutex<State>,
}

impl Account {
    /// What a message must never show.
    fn secrets(&self, state: Option<&State>) -> Vec<String> {
        let mut s = vec![self.user.clone(), self.password.clone()];
        if let Some(session) = state.and_then(|st| st.session.as_ref()) {
            s.extend(session.secrets());
        }
        s
    }

    fn scrub(&self, text: &str) -> String {
        let secrets = self.secrets(None);
        let refs: Vec<&str> = secrets.iter().map(String::as_str).collect();
        scrub(text, &refs, 300)
    }

    /// A logged-in session: the one it has, or a login (once: a refusal
    /// is held). `code` finishes a code check under way.
    async fn session(&self, code: Option<&str>) -> Result<Session, CloudError> {
        let mut state = self.state.lock().await;
        if let Some(s) = &state.session {
            return Ok(s.clone());
        }
        let shared = &self.shared;
        if shared.hold.check(&self.user, &self.password).is_err() {
            return Err(CloudError::Refused);
        }
        let pending = state.code.take().filter(|(at, _)| at.elapsed() < CODE_VALID);
        let result = match (code, pending) {
            (Some(code), Some((at, verify))) => match shared.cloud.verify(&verify, code).await {
                // A wrong code: ask again, same check.
                Err(CloudError::CodeNeeded(to)) => {
                    state.code = Some((at, verify));
                    Err(CloudError::CodeNeeded(to))
                }
                other => other,
            },
            _ => match shared.cloud.login(&self.user, &self.password).await {
                Ok(Login::Session(s)) => Ok(s),
                Ok(Login::Code(verify)) => {
                    let to = verify.to.clone();
                    state.code = Some((Instant::now(), verify));
                    Err(CloudError::CodeNeeded(to))
                }
                Err(e) => Err(e),
            },
        };
        match &result {
            Ok(s) => {
                shared.hold.accepted(&self.user);
                state.session = Some(s.clone());
            }
            Err(CloudError::Refused) => {
                warn!("xiaomi: the account's login was refused; not tried again for 30 minutes with this password");
                shared.hold.refused(&self.user, &self.password);
            }
            Err(_) => {}
        }
        result
    }

    /// One API request, logging in again once when the session ended.
    async fn call(&self, region: &str, path: &str, params: &str) -> Result<Value, CloudError> {
        let session = self.session(None).await?;
        match self.shared.cloud.request(&session, region, path, params).await {
            Err(CloudError::Expired) => {
                let renewed = {
                    let mut state = self.state.lock().await;
                    let renewed = self.shared.cloud.renew(&session).await;
                    state.session = renewed.as_ref().ok().cloned();
                    renewed
                };
                let session = match renewed {
                    Ok(s) => s,
                    Err(_) => self.session(None).await?,
                };
                self.shared.cloud.request(&session, region, path, params).await
            }
            other => other,
        }
    }

    /// The account's camera at `host` (its LAN address), and its region.
    async fn find(&self, host: &str) -> Result<(Device, String), DriverError> {
        let mut last = None;
        for region in &self.shared.cloud.endpoints.regions {
            match self.call(region, "/v2/home/device_list_page", "{}").await {
                Ok(result) => {
                    let found = result
                        .get("list")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(Device::from_json)
                        .find(|d| d.has_camera() && d.local_ip == host);
                    if let Some(d) = found {
                        return Ok((d, region.clone()));
                    }
                }
                Err(e @ (CloudError::Unreachable(_) | CloudError::Expired)) => last = Some(e),
                Err(e) => return Err(self.driver_error(e)),
            }
        }
        match last {
            Some(e) => Err(self.driver_error(e)),
            None => Err(DriverError::maker(MAKER, MakerCloudError::NotInAccount)),
        }
    }

    fn driver_error(&self, e: CloudError) -> DriverError {
        match e {
            CloudError::Refused | CloudError::Expired => DriverError::AuthFailed,
            CloudError::CodeNeeded(to) => DriverError::maker(MAKER, MakerCloudError::CodeNeeded(to)),
            CloudError::Captcha => DriverError::maker(MAKER, MakerCloudError::Captcha),
            CloudError::Unreachable(m) => DriverError::maker(MAKER, MakerCloudError::Unreachable(self.scrub(&m))),
            CloudError::Unsupported(m) => DriverError::Unsupported(m),
        }
    }

    fn feed_error(&self, e: CloudError) -> FeedError {
        match e {
            // A code or a captcha can't be answered without the owner: as
            // a refusal, the camera shows its login needs them.
            CloudError::Refused | CloudError::Expired | CloudError::CodeNeeded(_) | CloudError::Captcha => FeedError::Refused,
            CloudError::Unreachable(m) => FeedError::CloudDown(self.scrub(&m)),
            CloudError::Unsupported(m) => FeedError::Unsupported(m),
        }
    }
}

/// How a camera's streams connect: a key from Xiaomi, then CS2 on the LAN.
struct Opener {
    account: Arc<Account>,
    did: String,
    model: String,
    region: String,
    ip: IpAddr,
    port: u16,
    /// TUTK's port at home, for a camera Xiaomi names TUTK for (ADR 0082).
    tutk_port: u16,
}

#[async_trait]
impl FeedOpener for Opener {
    async fn open(&self, stream: StreamId) -> Result<Box<dyn UnitSource>, FeedError> {
        let a = &self.account;
        // Doorbells and battery cameras sleep: Xiaomi wakes them (go2rtc
        // does it for every `.cateye.` model).
        if self.model.contains(".cateye.") {
            let wake = r#"{"id":1,"method":"wakeup","params":{"video":"1"}}"#;
            let _ = a.call(&self.region, &format!("/home/rpc/{}", self.did), wake).await;
        }
        let (public, private) = crypto::key_pair().map_err(FeedError::Camera)?;
        let params = json!({
            "app_pubkey": hex::encode(public),
            "did": self.did,
            "support_vendors": "TUTK_CS2_MTP",
        })
        .to_string();
        let answer = a
            .call(&self.region, "/v2/device/miss_get_vendor", &params)
            .await
            .map_err(|e| a.feed_error(e))?;
        let vendor = Vendor::from_json(&answer).ok_or_else(|| FeedError::CloudDown("Xiaomi's answer had no key".into()))?;
        // CS2, or TUTK at home with the UID Xiaomi named (ADR 0082).
        let link = match vendor.id {
            4 => None,
            1 if !vendor.uid.is_empty() => Some(&vendor.uid),
            _ => {
                return Err(FeedError::Unsupported(format!(
                    "this camera connects through {}, which Camstead doesn't speak yet (CS2 and TUTK only)",
                    vendor.name()
                )));
            }
        };
        let device_public =
            hex::decode(vendor.device_public.trim()).map_err(|_| FeedError::CloudDown("Xiaomi's key was malformed".into()))?;
        let key = crypto::shared_key(&private, &device_public).map_err(FeedError::CloudDown)?;
        let quality = miss::quality(&self.model, stream == StreamId::Main);
        let link = match link {
            None => miss::Link::cs2(self.ip, self.port).await?,
            Some(uid) => miss::Link::tutk(self.ip, self.tutk_port, uid).await?,
        };
        let session = miss::Session::open(link, &self.model, &public, &vendor.sign, key, quality).await?;
        Ok(Box::new(Source(session)))
    }
}

struct Source(miss::Session);

#[async_trait]
impl UnitSource for Source {
    async fn next(&mut self) -> Result<Unit, FeedError> {
        self.0.next().await
    }
}

/// A Xiaomi camera.
pub struct XiaomiCamera {
    host: String,
    opener: Arc<Opener>,
    /// Its streams for the media engine: [`Opener`] on each connection.
    frames: Arc<FeedFrames>,
}

impl XiaomiCamera {
    fn new(host: String, opener: Arc<Opener>) -> Self {
        let frames = FeedFrames::new(BRAND, Arc::clone(&opener) as Arc<dyn FeedOpener>);
        Self { host, opener, frames }
    }
}

#[async_trait]
impl CameraDriver for XiaomiCamera {
    fn host(&self) -> &str {
        &self.host
    }

    /// `xiaomi://<address>/<stream>`, no login: the engine opens it through
    /// [`Self::frame_source`].
    fn stream_source(&self, stream: StreamId) -> StreamSource {
        self.frames.link(&self.host, stream)
    }

    fn frame_source(&self) -> Option<Arc<dyn FrameSource>> {
        Some(Arc::clone(&self.frames) as Arc<dyn FrameSource>)
    }

    /// One miss session at a time: Mi Home and a second viewer lock each
    /// other out on some models (go2rtc #1982).
    fn single_stream(&self, _model: Option<&str>) -> bool {
        true
    }

    async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        Err(DriverError::Unsupported(
            "Xiaomi cameras give no picture on the home network".into(),
        ))
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("pan and tilt aren't built for Xiaomi yet".into()))
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("no siren".into()))
    }

    /// Xiaomi's cameras send no events on the home network (their alarms
    /// are Xiaomi's cloud's): the account's login is checked, and the
    /// camera's health comes from its video.
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let a = &self.opener.account;
        match a.session(None).await {
            Ok(_) => Err(DriverError::Unsupported("Xiaomi cameras send no events on the home network".into())),
            Err(e @ (CloudError::CodeNeeded(_) | CloudError::Captcha)) => {
                warn!(camera = %self.host, "xiaomi: the login wants {}: add the camera again", if matches!(e, CloudError::Captcha) { "a captcha" } else { "a code" });
                Err(DriverError::AuthFailed)
            }
            Err(e) => Err(match a.driver_error(e) {
                DriverError::MakerCloud {
                    error: MakerCloudError::Unreachable(m),
                    ..
                } => DriverError::Offline(m),
                other => other,
            }),
        }
    }

    /// Nothing open: the engine ends its connections when it drops the
    /// camera's streams.
    async fn close(&self) {}
}

async fn probe(opener: &Arc<Opener>, stream: StreamId) -> Result<camstead_cloudkeys::Tracks, DriverError> {
    let source = opener.open(stream).await.map_err(|e| e.into_driver(MAKER))?;
    let feed = Feed::probe(source, Duration::from_secs(8), Duration::from_millis(1500))
        .await
        .map_err(|e| e.into_driver(MAKER))?;
    Ok(feed.tracks().clone())
}

fn stream_info(id: StreamId, t: &camstead_cloudkeys::Tracks) -> StreamInfo {
    let (width, height, fps) = t.picture();
    StreamInfo {
        id,
        codec: t.video.as_str().to_string(),
        width,
        height,
        fps,
        bitrate_kbps: 0,
    }
}

#[async_trait]
impl DriverFactory for XiaomiFactory {
    fn brand(&self) -> &str {
        BRAND
    }

    /// Added through the catalog's `xiaomi` preset only: an address isn't
    /// probed (nothing would answer without Xiaomi's key anyway).
    async fn probe(&self, _host: &str) -> bool {
        false
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        // Nothing leaves the hub before the owner's opt-in (ADR 0060 §1).
        policy::require(&req.options, MAKER)?;
        let host = req.host.trim().to_string();
        let ip: IpAddr = host
            .parse()
            .map_err(|_| DriverError::InvalidSetting("give the camera's IP address on this network".into()))?;
        if req.username.trim().is_empty() || req.password.is_empty() {
            return Err(DriverError::InvalidSetting("give the Mi account's email and password".into()));
        }
        let account = self.account(&req.username, &req.password);
        let code = policy::code(&req.options);
        account.session(code.as_deref()).await.map_err(|e| account.driver_error(e))?;
        let (device, region) = tokio::time::timeout(FIND, account.find(&host))
            .await
            .map_err(|_| DriverError::maker(MAKER, MakerCloudError::Unreachable("looking for the camera took too long".into())))??;
        let opener = Arc::new(Opener {
            account: Arc::clone(&account),
            did: device.did.clone(),
            model: device.model.clone(),
            region: region.clone(),
            ip,
            port: self.shared.cloud.endpoints.cs2_port,
            tutk_port: self.shared.cloud.endpoints.tutk_port,
        });
        let sub = probe(&opener, StreamId::Sub).await?;
        let main = probe(&opener, StreamId::Main).await?;
        info!(camera = %host, model = %device.model, region = %region, codec = sub.video.as_str(), sound = sub.audio.is_some(), "xiaomi: added");
        let info = DriverInfo {
            name: if device.name.trim().is_empty() {
                "Xiaomi camera".into()
            } else {
                device.name.clone()
            },
            model: Some(device.model.clone()),
            firmware: None,
            serial: None,
            capabilities: Capabilities {
                audio: sub.audio.is_some() || main.audio.is_some(),
                ..Capabilities::default()
            },
            streams: vec![stream_info(StreamId::Main, &main), stream_info(StreamId::Sub, &sub)],
            channel: None,
            extra: json!({
                policy::OPT_IN: true,
                "did": device.did,
                "model": device.model,
                "region": region,
            }),
            factory_login: false,
        };
        let camera = Arc::new(XiaomiCamera::new(host, opener));
        Ok((camera, info))
    }

    fn restore(&self, host: &str, username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        // A camera stored without the opt-in never connects.
        policy::require(extra, MAKER)?;
        let ip: IpAddr = host
            .trim()
            .parse()
            .map_err(|_| DriverError::InvalidSetting("the camera's address isn't an IP address".into()))?;
        let field = |k: &str| extra.get(k).and_then(Value::as_str).map(str::to_string);
        let (Some(did), Some(model), Some(region)) = (field("did"), field("model"), field("region")) else {
            return Err(DriverError::Other("the camera's Xiaomi details are missing: add it again".into()));
        };
        let account = self.account(username, password);
        Ok(Arc::new(XiaomiCamera::new(
            host.trim().to_string(),
            Arc::new(Opener {
                account,
                did,
                model,
                region,
                ip,
                port: self.shared.cloud.endpoints.cs2_port,
                tutk_port: self.shared.cloud.endpoints.tutk_port,
            }),
        )))
    }
}
