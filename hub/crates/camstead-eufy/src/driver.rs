//! `EufyFactory` and `EufyCamera` (ADR 0060).
//!
//! Adding a camera: the owner's opt-in first (nothing is sent without it),
//! then the eufy account's login (a code check answers
//! `maker_code_needed`, the owner's code finishes it), the station found
//! by its LAN address among the account's devices (a HomeBase's cameras
//! are its channels), and the stream probed once. Stored: the station's
//! serial and P2P id, the camera's channel and serial, the account's
//! country, and the opt-in; the account's password is the camera's
//! password (sealed in Phone only).
//!
//! Each connection reaches the station on the LAN only; its level-2 key
//! comes wrapped for a cipher whose key the account's cloud hands out once
//! (kept in memory). The engine opens those connections through the
//! camera's own frame source (`camstead_cloudkeys::FeedFrames`, ADR 0059).

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use camstead_cloudkeys::{Feed, FeedError, FeedFrames, FeedOpener, LoginHold, Tracks, UnitSource, policy};
use camstead_core::api::{Capabilities, PtzRequest, StreamId, StreamInfo};
use camstead_core::driver::{
    CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, MakerCloudError, StreamSource,
};
use camstead_core::frames::FrameSource;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::sync::OnceCell;
use tracing::{info, warn};

use crate::cloud::{Account, CloudError, Endpoints};
use crate::crypto::{self, MediaKey};
use crate::devices;
use crate::live::Live;
use crate::session::{CipherResolver, LiveStart, Session, Station, Timing};

/// The brand stored with the camera.
pub const BRAND: &str = "eufy";
/// The maker, as the opt-in's label and errors name it.
pub const MAKER: &str = "eufy";

/// The account's country when the request names none (eufy's servers are
/// regional; it picks the region).
const DEFAULT_COUNTRY: &str = "US";
/// Looking for the camera among the account's devices.
const FIND: Duration = Duration::from_secs(20);

struct Shared {
    endpoints: Endpoints,
    hold: LoginHold,
    timing: Timing,
    /// The accounts the cameras log in with, by email (lower case).
    accounts: Mutex<HashMap<String, Arc<Account>>>,
    /// Our RSA-1024 key for the cameras' media keys, made once.
    rsa: OnceCell<Arc<MediaKey>>,
}

impl Shared {
    async fn rsa(&self) -> Result<Arc<MediaKey>, FeedError> {
        self.rsa
            .get_or_try_init(|| async {
                tokio::task::spawn_blocking(MediaKey::generate)
                    .await
                    .map_err(|e| FeedError::Camera(format!("an RSA key: {e}")))?
                    .map(Arc::new)
                    .map_err(|e| FeedError::Camera(e.to_string()))
            })
            .await
            .cloned()
    }

    /// Logs in (once: a refusal is held). `code` finishes a code check.
    async fn login(&self, account: &Account, code: Option<&str>) -> Result<(), CloudError> {
        if self.hold.check(account.email(), account.password()).is_err() {
            return Err(CloudError::Refused);
        }
        match account.login(code).await {
            Ok(()) => {
                self.hold.accepted(account.email());
                Ok(())
            }
            Err(CloudError::Refused) => {
                warn!("eufy: the account's login was refused; not tried again for 30 minutes with this password");
                self.hold.refused(account.email(), account.password());
                Err(CloudError::Refused)
            }
            Err(e) => Err(e),
        }
    }
}

fn driver_error(account: &Account, e: CloudError) -> DriverError {
    match e {
        CloudError::Refused => DriverError::AuthFailed,
        CloudError::Code(to) => DriverError::maker(MAKER, MakerCloudError::CodeNeeded(to)),
        CloudError::Captcha => DriverError::maker(MAKER, MakerCloudError::Captcha),
        CloudError::Down(m) => DriverError::maker(MAKER, MakerCloudError::Unreachable(account.scrub(&m))),
    }
}

fn feed_error(account: &Account, e: CloudError) -> FeedError {
    match e {
        // A code or a captcha can't be answered without the owner: as a
        // refusal, the camera shows its login needs them.
        CloudError::Refused | CloudError::Code(_) | CloudError::Captcha => FeedError::Refused,
        CloudError::Down(m) => FeedError::CloudDown(account.scrub(&m)),
    }
}

/// Creates eufy cameras.
pub struct EufyFactory {
    shared: Arc<Shared>,
}

impl Default for EufyFactory {
    fn default() -> Self {
        Self::new()
    }
}

impl EufyFactory {
    /// eufy's own servers. A `qa` build takes the fakes' from
    /// `CAMSTEAD_QA_EUFY_CLOUD` (and `CAMSTEAD_QA_EUFY_P2P_PORT`).
    pub fn new() -> Self {
        let endpoints = Endpoints::from_env();
        #[cfg(feature = "qa")]
        if std::env::var("CAMSTEAD_QA_EUFY_CLOUD").is_ok() {
            warn!("a QA build: eufy's servers are the fakes'");
        }
        Self::with_endpoints(endpoints)
    }

    pub fn with_endpoints(endpoints: Endpoints) -> Self {
        Self::with(endpoints, LoginHold::new(), Timing::default())
    }

    /// Tests: a shorter hold after a refused login, other P2P timings.
    pub fn with(endpoints: Endpoints, hold: LoginHold, timing: Timing) -> Self {
        Self {
            shared: Arc::new(Shared {
                endpoints,
                hold,
                timing,
                accounts: Mutex::new(HashMap::new()),
                rsa: OnceCell::new(),
            }),
        }
    }

    /// The account for this login: the one its cameras share while the
    /// password and country are the same, a new one when they changed.
    fn account(&self, email: &str, password: &str, country: &str) -> Arc<Account> {
        let key = email.trim().to_lowercase();
        let mut accounts = self.shared.accounts.lock().expect("poisoned");
        if let Some(a) = accounts.get(&key)
            && a.password() == password
            && a.country() == country.trim().to_uppercase()
        {
            return Arc::clone(a);
        }
        let a = Arc::new(Account::new(email, password, country, self.shared.endpoints.clone()));
        accounts.insert(key, Arc::clone(&a));
        a
    }
}

/// What a camera's streams connect with.
struct Opener {
    shared: Arc<Shared>,
    account: Arc<Account>,
    station: Station,
    channel: u8,
    home_base: bool,
    admin: Option<String>,
}

#[async_trait]
impl FeedOpener for Opener {
    async fn open(&self, _stream: StreamId) -> Result<Box<dyn UnitSource>, FeedError> {
        let rsa = self.shared.rsa().await?;
        let account_id = match &self.admin {
            Some(a) => a.clone(),
            None => {
                self.shared
                    .login(&self.account, None)
                    .await
                    .map_err(|e| feed_error(&self.account, e))?;
                self.account.user_id().await.unwrap_or_default()
            }
        };
        let resolve: CipherResolver = {
            let (shared, account) = (Arc::clone(&self.shared), Arc::clone(&self.account));
            let (station, admin) = (self.station.sn.clone(), self.admin.clone());
            Arc::new(move |cipher| {
                let (shared, account, station, admin) = (Arc::clone(&shared), Arc::clone(&account), station.clone(), admin.clone());
                Box::pin(async move {
                    if let Err(e) = shared.login(&account, None).await {
                        warn!("eufy: no level-2 key: {}", account.scrub(&format!("{e:?}")));
                        return None;
                    }
                    match account.cipher(&station, admin.as_deref(), cipher).await {
                        Ok(hex) => crypto::ec_key_from_hex(&hex).ok(),
                        Err(e) => {
                            warn!("eufy: no level-2 key: {}", account.scrub(&format!("{e:?}")));
                            None
                        }
                    }
                })
            })
        };
        let session = Session::connect(&self.station, resolve, self.shared.timing).await?;
        session.start_live(LiveStart {
            channel: self.channel,
            account_id,
            home_base: self.home_base,
            modulus_hex: rsa.modulus_hex(),
        });
        Ok(Box::new(Live::new(session, rsa)))
    }
}

/// A eufy camera.
pub struct EufyCamera {
    host: String,
    opener: Arc<Opener>,
    /// Its stream for the media engine: [`Opener`] on each connection.
    frames: Arc<FeedFrames>,
}

impl EufyCamera {
    fn new(host: String, opener: Arc<Opener>) -> Self {
        let frames = FeedFrames::new(BRAND, Arc::clone(&opener) as Arc<dyn FeedOpener>);
        Self { host, opener, frames }
    }
}

#[async_trait]
impl CameraDriver for EufyCamera {
    fn host(&self) -> &str {
        &self.host
    }

    /// `eufy://<address>/<stream>`, no login: the engine opens it through
    /// [`Self::frame_source`].
    fn stream_source(&self, stream: StreamId) -> StreamSource {
        self.frames.link(&self.host, stream)
    }

    fn frame_source(&self) -> Option<Arc<dyn FrameSource>> {
        Some(Arc::clone(&self.frames) as Arc<dyn FrameSource>)
    }

    /// One live stream per station session at a time.
    fn single_stream(&self, _model: Option<&str>) -> bool {
        true
    }

    async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        Err(DriverError::Unsupported("eufy cameras give no picture on the home network".into()))
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("pan and tilt aren't built for eufy yet".into()))
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("the siren isn't built for eufy".into()))
    }

    /// eufy's events are its cloud's pushes, not used (ADR 0060): the
    /// account's login is checked, and the camera's health comes from its
    /// video.
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let o = &self.opener;
        match o.shared.login(&o.account, None).await {
            Ok(()) => Err(DriverError::Unsupported("eufy cameras send no events on the home network".into())),
            Err(e @ (CloudError::Code(_) | CloudError::Captcha)) => {
                warn!(camera = %self.host, "eufy: the login wants {}: add the camera again", if matches!(e, CloudError::Captcha) { "a captcha" } else { "a code" });
                Err(DriverError::AuthFailed)
            }
            Err(CloudError::Refused) => Err(DriverError::AuthFailed),
            Err(CloudError::Down(m)) => Err(DriverError::Offline(o.account.scrub(&m))),
        }
    }

    /// Nothing open: the engine ends its connection when it drops the
    /// camera's stream.
    async fn close(&self) {}
}

fn stream_info(t: &Tracks) -> StreamInfo {
    let (width, height, fps) = t.picture();
    StreamInfo {
        // One live stream: the always-on one.
        id: StreamId::Sub,
        codec: t.video.as_str().to_string(),
        width,
        height,
        fps,
        bitrate_kbps: 0,
    }
}

fn station_addr(host: &str, port: u16) -> Result<SocketAddr, DriverError> {
    let ip: IpAddr = host
        .trim()
        .parse()
        .map_err(|_| DriverError::InvalidSetting("give the camera's or HomeBase's IP address on this network".into()))?;
    Ok(SocketAddr::new(ip, port))
}

#[async_trait]
impl DriverFactory for EufyFactory {
    fn brand(&self) -> &str {
        BRAND
    }

    /// Added through the catalog's `eufy-p2p` preset only: an address isn't
    /// probed.
    async fn probe(&self, _host: &str) -> bool {
        false
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        // Nothing leaves the hub before the owner's opt-in (ADR 0060 §1).
        policy::require(&req.options, MAKER)?;
        let host = req.host.trim().to_string();
        let addr = station_addr(&host, self.shared.endpoints.p2p_port)?;
        if req.username.trim().is_empty() || req.password.is_empty() {
            return Err(DriverError::InvalidSetting("give the eufy account's email and password".into()));
        }
        let country = req
            .options
            .get("country")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|c| c.len() == 2 && c.chars().all(|ch| ch.is_ascii_alphabetic()))
            .unwrap_or(DEFAULT_COUNTRY)
            .to_uppercase();
        let account = self.account(&req.username, &req.password, &country);
        let code = policy::code(&req.options);
        self.shared
            .login(&account, code.as_deref())
            .await
            .map_err(|e| driver_error(&account, e))?;
        let channel = req
            .options
            .get("channel")
            .and_then(Value::as_u64)
            .and_then(|c| u8::try_from(c).ok());
        let list = tokio::time::timeout(FIND, account.devices())
            .await
            .map_err(|_| {
                DriverError::maker(
                    MAKER,
                    MakerCloudError::Unreachable("listing the account's devices took too long".into()),
                )
            })?
            .map_err(|e| driver_error(&account, e))?;
        let (station, camera) = devices::find(&list, &host, channel)?;
        let opener = Arc::new(Opener {
            shared: Arc::clone(&self.shared),
            account: Arc::clone(&account),
            station: Station {
                sn: station.sn.clone(),
                did: station.did.clone(),
                addr,
            },
            channel: camera.channel,
            home_base: camera.home_base,
            admin: camera.admin.clone(),
        });
        let source = opener.open(StreamId::Sub).await.map_err(|e| e.into_driver(MAKER))?;
        let feed = Feed::probe(source, Duration::from_secs(8), Duration::from_millis(1500))
            .await
            .map_err(|e| e.into_driver(MAKER))?;
        let tracks = feed.tracks().clone();
        drop(feed);
        info!(camera = %host, model = ?camera.model, codec = tracks.video.as_str(), sound = tracks.audio.is_some(), home_base = camera.home_base, "eufy: added");
        let info = DriverInfo {
            name: camera.name.clone(),
            model: camera.model.clone(),
            firmware: camera.firmware.clone(),
            serial: None,
            capabilities: Capabilities {
                audio: tracks.audio.is_some(),
                battery: camera.battery,
                ..Capabilities::default()
            },
            streams: vec![stream_info(&tracks)],
            channel: camera.home_base.then_some(camera.channel),
            extra: json!({
                policy::OPT_IN: true,
                "country": country,
                "station": station.sn,
                "did": station.did,
                "camera": camera.sn,
                "channel": camera.channel,
                "homeBase": camera.home_base,
                "admin": camera.admin,
            }),
            factory_login: false,
        };
        let camera = Arc::new(EufyCamera::new(host, opener));
        Ok((camera, info))
    }

    fn restore(&self, host: &str, username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        // A camera stored without the opt-in never connects.
        policy::require(extra, MAKER)?;
        let addr = station_addr(host, self.shared.endpoints.p2p_port)?;
        let field = |k: &str| extra.get(k).and_then(Value::as_str).filter(|v| !v.is_empty()).map(str::to_string);
        let (Some(station), Some(did)) = (field("station"), field("did")) else {
            return Err(DriverError::Other("the camera's eufy details are missing: add it again".into()));
        };
        let country = field("country").unwrap_or_else(|| DEFAULT_COUNTRY.into());
        let account = self.account(username, password, &country);
        Ok(Arc::new(EufyCamera::new(
            host.trim().to_string(),
            Arc::new(Opener {
                shared: Arc::clone(&self.shared),
                account,
                station: Station { sn: station, did, addr },
                channel: extra
                    .get("channel")
                    .and_then(Value::as_u64)
                    .and_then(|c| u8::try_from(c).ok())
                    .unwrap_or(0),
                home_base: extra.get("homeBase").and_then(Value::as_bool).unwrap_or(false),
                admin: field("admin"),
            }),
        )))
    }
}
