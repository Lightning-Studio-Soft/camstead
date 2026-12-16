//! `RoborockFactory` and `RoborockCamera`: the hub's driver for Roborock
//! vacuums with a camera (brand `roborock`, ADR 0094, ADR 0060's opt-in):
//! S6 MaxV, S7 MaxV, S8 MaxV Ultra, Qrevo MaxV and their kin.
//!
//! Adding: the owner's opt-in first ("Uses Roborock's servers to
//! connect": nothing is sent without it), then the Roborock account's
//! email, then the code Roborock emails (`maker_code_needed`, sent again as
//! `makerCode`); the camera's pattern, when the owner drew one in the
//! Roborock app, as digits 1 to 9 in the password field. The sign-in is
//! kept 15 minutes, so each vacuum of the account is added without another
//! code. The account's vacuums are its channels; a chosen one is asked its
//! camera's status (a vacuum without a camera can't be added) and, with a
//! pattern, checked once (a wrong one held 30 minutes: the vacuum locks
//! after a few).
//!
//! What a camera keeps: its vacuum's id in `extra` with the opt-in, and as
//! its password only the [`Login`] (the account's token and keys, the
//! vacuum's local key, the pattern's MD5), sealed in Phone only. Never the
//! code.
//!
//! Video: only while someone watches or records, one preview per vacuum
//! shared by every viewer (`camstead_cloudkeys::session`), WebRTC on the
//! home network only (`crate::live`): its commands go through Roborock's
//! broker, its picture and sound never through Roborock's relay.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use async_trait::async_trait;
use camstead_cloudkeys::session::{MakerStream, SharedSession, Timing as SessionTiming};
use camstead_cloudkeys::{FeedFrames, FeedOpener, LoginHold, policy};
use camstead_core::api::{Capabilities, DeviceChannel, DeviceChannels, DeviceKind, PtzRequest, StreamId, StreamInfo};
use camstead_core::driver::{
    CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, KEEP_AS_PASSWORD, MakerCloudError, StreamSource,
};
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::time::Instant;
use tracing::{info, warn};

use crate::cloud::{self, AuthError, Cloud, Device, Login, MAKER, Rriot};
use crate::crypto;
use crate::live;
use crate::mqtt::{self, Mqtt};
use crate::rpc::{Rpc, RpcError};

pub const BRAND: &str = "roborock";

/// How long a sign-in is kept for the vacuums the owner picks next.
const SIGN_IN_KEPT: Duration = Duration::from_secs(15 * 60);
/// How long a sign-in waits for Roborock's code.
const CODE_WAIT: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone)]
pub struct Options {
    pub cloud: Cloud,
    pub request: Duration,
    pub session: SessionTiming,
    pub live: live::Timing,
    /// A refused pattern is held this long.
    pub hold: Duration,
    /// How often the broker's connection is checked while nobody watches.
    pub presence: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            cloud: Cloud::roborock(),
            request: Duration::from_secs(10),
            session: SessionTiming::default(),
            live: live::Timing::default(),
            hold: camstead_cloudkeys::hold::HOLD,
            presence: Duration::from_secs(5),
        }
    }
}

impl Options {
    /// The defaults; with the `qa` feature, Roborock's cloud is the fake at
    /// `CAMSTEAD_QA_ROBOROCK_CLOUD`, its broker's authority the PEM file at
    /// `CAMSTEAD_QA_ROBOROCK_CA` (QA hubs only, never a release).
    pub fn from_env() -> Self {
        #[allow(unused_mut)]
        let mut o = Self::default();
        #[cfg(feature = "qa")]
        if let Ok(base) = std::env::var("CAMSTEAD_QA_ROBOROCK_CLOUD") {
            let mut trust = o.cloud.trust.clone();
            if let Some(der) = std::env::var("CAMSTEAD_QA_ROBOROCK_CA")
                .ok()
                .and_then(|p| std::fs::read_to_string(p).ok())
                .and_then(|pem| camstead_cloudkeys::tls::pem_der(&pem))
            {
                let mut roots = rustls::RootCertStore::empty();
                let _ = roots.add(der);
                trust = camstead_cloudkeys::tls::MakerTrust {
                    roots: Arc::new(roots),
                    domains: vec!["roborock.test".into()],
                };
            }
            o.cloud = Cloud::at(&base, trust);
        }
        o
    }
}

struct Signed {
    at: Instant,
    base: String,
    token: String,
    rriot: Rriot,
    client: String,
    devices: Vec<Device>,
}

struct Waiting {
    at: Instant,
    base: String,
    client: String,
}

/// An account's broker connection, shared by its vacuums.
pub struct Link {
    rriot: Rriot,
    user: String,
    pass: String,
    cloud: Cloud,
    mqtt: tokio::sync::Mutex<Option<Arc<Mqtt>>>,
}

impl Link {
    fn new(rriot: Rriot, cloud: Cloud) -> Arc<Self> {
        let (user, pass) = crypto::mqtt_login(&rriot.u, &rriot.s, &rriot.k);
        Arc::new(Self {
            rriot,
            user,
            pass,
            cloud,
            mqtt: tokio::sync::Mutex::new(None),
        })
    }

    /// Whether the broker is a fake on the loopback.
    fn loopback(&self) -> bool {
        cloud::broker(&self.rriot.mqtt)
            .is_some_and(|(_, h, _)| h == "localhost" || h.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback()))
    }

    /// The broker's connection, opened again when it closed.
    pub async fn mqtt(&self) -> Result<Arc<Mqtt>, RpcError> {
        let mut slot = self.mqtt.lock().await;
        if let Some(m) = slot.as_ref().filter(|m| !m.closed()) {
            return Ok(Arc::clone(m));
        }
        let (tls, host, port) =
            cloud::broker(&self.rriot.mqtt).ok_or_else(|| RpcError::Broker("Roborock's broker address isn't one the hub uses".into()))?;
        let tcp = tokio::time::timeout(Duration::from_secs(10), TcpStream::connect((host.as_str(), port)))
            .await
            .map_err(|_| RpcError::Broker("Roborock's broker didn't answer".into()))?
            .map_err(|e| RpcError::Broker(format!("Roborock's broker: {}", e.kind())))?;
        let client = format!("camstead-{}", hex::encode(rand::random::<[u8; 6]>()));
        let m = if tls {
            let config = self.cloud.trust.client_config().map_err(RpcError::Broker)?;
            let name = rustls::pki_types::ServerName::try_from(host.clone()).map_err(|_| RpcError::Broker("the broker's name".into()))?;
            let stream = tokio::time::timeout(Duration::from_secs(10), tokio_rustls::TlsConnector::from(config).connect(name, tcp))
                .await
                .map_err(|_| RpcError::Broker("Roborock's broker didn't finish TLS".into()))?
                .map_err(|e| RpcError::Broker(format!("Roborock's broker's certificate: {}", e.kind())))?;
            Mqtt::start(stream, &client, &self.user, &self.pass).await
        } else {
            Mqtt::start(tcp, &client, &self.user, &self.pass).await
        }
        .map_err(|e| match e {
            mqtt::Error::Refused => RpcError::Refused,
            mqtt::Error::Failed(m) => RpcError::Broker(m),
        })?;
        *slot = Some(Arc::clone(&m));
        Ok(m)
    }

    pub async fn rpc(&self, duid: &str, local_key: &str) -> Result<Arc<Rpc>, RpcError> {
        let m = self.mqtt().await?;
        Ok(Arc::new(Rpc::new(m, &self.rriot, &self.user, duid, local_key).await?))
    }
}

pub struct RoborockFactory {
    http: reqwest::Client,
    opts: Options,
    signed: Mutex<HashMap<String, Signed>>,
    waiting: Mutex<HashMap<String, Waiting>>,
    links: Mutex<HashMap<String, Weak<Link>>>,
    patterns: LoginHold,
}

impl Default for RoborockFactory {
    fn default() -> Self {
        Self::new(Options::from_env())
    }
}

fn auth_error(e: AuthError) -> DriverError {
    match e {
        AuthError::Refused => DriverError::maker(MAKER, MakerCloudError::CodeWrong),
        AuthError::NoAccount => DriverError::maker(MAKER, MakerCloudError::NotInAccount),
        AuthError::TooMany => DriverError::maker(
            MAKER,
            MakerCloudError::Unreachable("Roborock wants the hub to wait before asking for another code".into()),
        ),
        AuthError::Agreement => DriverError::Unsupported("accept Roborock's user agreement in its app first".into()),
        AuthError::Offline(m) | AuthError::Bad(m) => DriverError::maker(MAKER, MakerCloudError::Unreachable(m)),
    }
}

fn rpc_error(e: RpcError) -> DriverError {
    match e {
        RpcError::Broker(m) => DriverError::maker(MAKER, MakerCloudError::Unreachable(m)),
        // The kept login no longer works: "Sign in to Roborock again".
        RpcError::Refused => DriverError::AuthFailed,
        RpcError::Timeout => DriverError::Offline("the vacuum didn't answer through Roborock's servers".into()),
        e => DriverError::Offline(e.to_string()),
    }
}

/// The pattern as typed: digits 1 to 9, row by row, as the Roborock app's
/// grid; nothing typed is none.
pub fn pattern_of(typed: &str) -> Result<Option<String>, DriverError> {
    let t = typed.trim();
    if t.is_empty() {
        return Ok(None);
    }
    if !(4..=9).contains(&t.len()) || !t.chars().all(|c| ('1'..='9').contains(&c)) {
        return Err(DriverError::InvalidSetting(
            "type the camera's pattern as the digits 1 to 9 it passes through".into(),
        ));
    }
    Ok(Some(crypto::pattern(t)))
}

fn listing(devices: &[Device]) -> DeviceChannels {
    DeviceChannels {
        kind: DeviceKind::Account,
        name: "Roborock".into(),
        model: None,
        channels: devices
            .iter()
            .take(usize::from(u8::MAX) + 1)
            .enumerate()
            .map(|(i, d)| DeviceChannel {
                channel: u8::try_from(i).unwrap_or(u8::MAX),
                name: d.name.clone(),
                online: d.online,
                model: d.model.clone(),
                added: false,
                capabilities: capabilities(),
            })
            .collect(),
    }
}

fn capabilities() -> Capabilities {
    Capabilities {
        audio: true,
        ..Capabilities::default()
    }
}

fn info_of(name: &str, model: Option<String>, firmware: Option<String>, index: u8, extra: Value) -> DriverInfo {
    DriverInfo {
        name: name.to_string(),
        model: model.or_else(|| Some("Roborock vacuum".into())),
        firmware,
        serial: None,
        capabilities: capabilities(),
        streams: [StreamId::Main, StreamId::Sub]
            .into_iter()
            .map(|id| StreamInfo {
                id,
                codec: "h264".into(),
                width: 0,
                height: 0,
                fps: 0,
                bitrate_kbps: 0,
            })
            .collect(),
        channel: Some(index),
        extra,
        factory_login: false,
    }
}

impl RoborockFactory {
    pub fn new(opts: Options) -> Self {
        Self {
            http: camstead_cloudkeys::http::client(opts.request),
            patterns: LoginHold::with_hold(opts.hold),
            opts,
            signed: Mutex::new(HashMap::new()),
            waiting: Mutex::new(HashMap::new()),
            links: Mutex::new(HashMap::new()),
        }
    }

    /// Accounts with a broker connection held by a camera.
    pub fn live_links(&self) -> usize {
        self.links
            .lock()
            .expect("poisoned")
            .values()
            .filter(|w| w.strong_count() > 0)
            .count()
    }

    fn link(&self, rriot: &Rriot) -> Arc<Link> {
        let mut map = self.links.lock().expect("poisoned");
        map.retain(|_, w| w.strong_count() > 0);
        if let Some(l) = map.get(&rriot.u).and_then(Weak::upgrade)
            && l.rriot == *rriot
        {
            return l;
        }
        let l = Link::new(rriot.clone(), self.opts.cloud.clone());
        map.insert(rriot.u.clone(), Arc::downgrade(&l));
        l
    }

    /// The account signed in: a sign-in of the last minutes, the code
    /// finishing one that waits, else Roborock asked to email a code.
    async fn signed_in(&self, email: &str, code: Option<&str>) -> Result<(String, String, Rriot, String, Vec<Device>), DriverError> {
        let key = email.trim().to_lowercase();
        {
            let mut s = self.signed.lock().expect("poisoned");
            s.retain(|_, x| x.at.elapsed() < SIGN_IN_KEPT);
            if code.is_none()
                && let Some(x) = s.get(&key)
            {
                return Ok((
                    x.base.clone(),
                    x.token.clone(),
                    x.rriot.clone(),
                    x.client.clone(),
                    x.devices.clone(),
                ));
            }
        }
        let waiting = {
            let mut w = self.waiting.lock().expect("poisoned");
            w.retain(|_, x| x.at.elapsed() < CODE_WAIT);
            w.get(&key).map(|x| (x.base.clone(), x.client.clone()))
        };
        match (code, waiting) {
            (Some(code), Some((base, client))) => {
                let (token, rriot) = cloud::code_login(&self.http, &base, email, code.trim(), &client)
                    .await
                    .map_err(auth_error)?;
                self.waiting.lock().expect("poisoned").remove(&key);
                let home = cloud::home_id(&self.http, &base, &token, email, &client)
                    .await
                    .map_err(auth_error)?;
                let devices = cloud::devices(&self.http, &rriot, home).await.map_err(auth_error)?;
                info!(account = %crate::account_host(email), vacuums = devices.len(), "signed in to Roborock");
                self.signed.lock().expect("poisoned").insert(
                    key,
                    Signed {
                        at: Instant::now(),
                        base: base.clone(),
                        token: token.clone(),
                        rriot: rriot.clone(),
                        client: client.clone(),
                        devices: devices.clone(),
                    },
                );
                Ok((base, token, rriot, client, devices))
            }
            // No sign-in waits for this code: Roborock sends a new one.
            _ => {
                let base = cloud::region(&self.http, &self.opts.cloud, email).await.map_err(auth_error)?;
                let client = cloud::new_client();
                cloud::send_code(&self.http, &base, email, &client).await.map_err(auth_error)?;
                self.waiting.lock().expect("poisoned").insert(
                    key,
                    Waiting {
                        at: Instant::now(),
                        base,
                        client,
                    },
                );
                info!(account = %crate::account_host(email), "Roborock emailed its code");
                Err(DriverError::maker(MAKER, MakerCloudError::CodeNeeded(policy::mask(email))))
            }
        }
    }

    fn camera(&self, host: &str, login: Login, duid: String) -> RoborockCamera {
        let link = self.link(&login.rriot);
        let (l2, key, pattern, timing, label) = (
            Arc::clone(&link),
            login.local_key.clone(),
            login.pattern.clone(),
            self.opts.live,
            format!("{host}/{duid}"),
        );
        let d2 = duid.clone();
        let session = SharedSession::new(label.clone(), MAKER, self.opts.session, move || {
            let (link, key, pattern, duid, label) = (Arc::clone(&l2), key.clone(), pattern.clone(), d2.clone(), label.clone());
            Box::pin(async move {
                let rpc = link.rpc(&duid, &key).await.map_err(|e| match e {
                    RpcError::Broker(m) => camstead_cloudkeys::FeedError::CloudDown(m),
                    RpcError::Refused => camstead_cloudkeys::FeedError::Refused,
                    e => camstead_cloudkeys::FeedError::Camera(e.to_string()),
                })?;
                let s: Box<dyn MakerStream> = live::start(rpc, pattern, label, timing, link.loopback()).await?;
                Ok(s)
            })
        });
        // ADR 0060's opt-in was given for this camera (checked before this).
        session.set_allowed(true);
        RoborockCamera {
            host: host.to_string(),
            duid,
            login,
            frames: FeedFrames::new(BRAND, Arc::new(session.clone()) as Arc<dyn FeedOpener>),
            session,
            link,
            presence: self.opts.presence,
        }
    }
}

#[async_trait]
impl DriverFactory for RoborockFactory {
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
        if email.is_empty() || !email.contains('@') {
            return Err(DriverError::InvalidSetting("sign in with the Roborock account's email".into()));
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
        // A login the hub kept (a camera moved from Phone only, or checked
        // again): that vacuum, no sign-in.
        if let Some(login) = Login::decode_kept(&req.password) {
            let duid = req.options["duid"]
                .as_str()
                .map(str::to_string)
                .or_else(|| login.duid.clone())
                .ok_or_else(|| DriverError::InvalidSetting("Roborock details missing".into()))?;
            let cam = self.camera(&host, login.clone(), duid.clone());
            let mut extra = json!({ policy::OPT_IN: true, "duid": duid });
            extra[KEEP_AS_PASSWORD] = json!(login.encode());
            let info = info_of("Vacuum", None, None, chosen.unwrap_or(0), extra);
            return Ok((Arc::new(cam), info));
        }
        let pattern = pattern_of(&req.password)?;
        let code = policy::code(&req.options);
        let (base, token, rriot, client, devices) = self.signed_in(email, code.as_deref()).await?;
        if devices.is_empty() {
            return Err(DriverError::maker(MAKER, MakerCloudError::NotInAccount));
        }
        let Some(index) = chosen else {
            return Err(DriverError::ChooseChannel(Box::new(listing(&devices))));
        };
        let d = devices
            .get(usize::from(index))
            .cloned()
            .ok_or_else(|| DriverError::Unsupported(format!("this Roborock account has no vacuum {}", u32::from(index) + 1)))?;
        if d.protocol != "1.0" {
            return Err(DriverError::Unsupported(format!(
                "this vacuum speaks Roborock's protocol {}, which the hub doesn't yet",
                d.protocol
            )));
        }
        if pattern.is_some() {
            self.patterns.check(&d.duid, req.password.trim())?;
        }
        // Its camera: a vacuum without one answers its status with an error.
        let link = self.link(&rriot);
        let rpc = match link.rpc(&d.duid, &d.local_key).await {
            Ok(rpc) => rpc,
            // Roborock revoked the sign-in kept for the other channels:
            // forgotten, and a new one asked for with its code.
            Err(RpcError::Refused) => {
                self.signed.lock().expect("poisoned").remove(&email.to_lowercase());
                if code.is_none() {
                    self.signed_in(email, None).await?;
                }
                return Err(DriverError::AuthFailed);
            }
            Err(e) => return Err(rpc_error(e)),
        };
        match rpc.call("get_homesec_connect_status", json!([])).await {
            Ok(_) => {}
            Err(RpcError::Device(_, _)) => {
                return Err(DriverError::Unsupported(format!("{} has no camera", d.name)));
            }
            Err(e) => return Err(rpc_error(e)),
        }
        if let Some(p) = &pattern {
            match rpc.call("check_homesec_password", json!({ "password": p })).await {
                Ok(_) => self.patterns.accepted(&d.duid),
                Err(RpcError::Device(_, _)) => {
                    warn!(vacuum = %d.duid, "the vacuum refused its camera's pattern; not sent again for 30 minutes");
                    self.patterns.refused(&d.duid, req.password.trim());
                    return Err(DriverError::AuthFailed);
                }
                Err(e) => return Err(rpc_error(e)),
            }
        }
        let login = Login {
            email: email.to_string(),
            base,
            token,
            rriot,
            client,
            local_key: d.local_key.clone(),
            pattern,
            duid: Some(d.duid.clone()),
        };
        let mut extra = json!({ policy::OPT_IN: true, "duid": d.duid });
        extra[KEEP_AS_PASSWORD] = json!(login.encode());
        let info = info_of(&d.name, d.model.clone(), d.firmware.clone(), index, extra);
        info!(account = %host, vacuum = %d.duid, model = ?d.model, channel = index, "Roborock vacuum's camera added");
        Ok((Arc::new(self.camera(&host, login, d.duid)), info))
    }

    fn restore(&self, host: &str, _username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        // A camera stored without the opt-in never connects.
        policy::require(extra, MAKER)?;
        let login = Login::decode_kept(password).ok_or(DriverError::AuthFailed)?;
        let duid = extra["duid"]
            .as_str()
            .map(str::to_string)
            .or_else(|| login.duid.clone())
            .ok_or_else(|| DriverError::InvalidSetting("Roborock details missing".into()))?;
        Ok(Arc::new(self.camera(host, login, duid)))
    }
}

/// One vacuum's camera.
pub struct RoborockCamera {
    host: String,
    duid: String,
    login: Login,
    frames: Arc<FeedFrames>,
    session: SharedSession,
    link: Arc<Link>,
    presence: Duration,
}

impl RoborockCamera {
    pub fn duid(&self) -> &str {
        &self.duid
    }

    pub fn sessions_started(&self) -> u64 {
        self.session.sessions_started()
    }
}

#[async_trait]
impl CameraDriver for RoborockCamera {
    fn host(&self) -> &str {
        &self.host
    }

    fn stream_source(&self, stream: StreamId) -> StreamSource {
        self.frames.link(&format!("{}-{}", self.host, self.duid), stream)
    }

    fn frame_source(&self) -> Option<Arc<dyn camstead_core::frames::FrameSource>> {
        Some(Arc::clone(&self.frames) as Arc<dyn camstead_core::frames::FrameSource>)
    }

    // Main and sub hold one preview (the shared session), so both can be
    // open at once: not `single_stream`, whose Standard recordings would
    // hold nothing and so record nothing on a camera that is on demand.

    /// The vacuum's camera only while someone watches or records.
    fn on_demand(&self) -> bool {
        true
    }

    async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        Err(DriverError::Unsupported("a vacuum's picture comes from its stream".into()))
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        // Never: moving the camera moves the vacuum.
        Err(DriverError::Unsupported("Camstead never moves a vacuum".into()))
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("a vacuum's siren".into()))
    }

    /// No events: the account's broker connection, open, keeps the vacuum
    /// shown as reachable; the stream ends when the connection does.
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let rpc = self.link.rpc(&self.duid, &self.login.local_key).await.map_err(rpc_error)?;
        let every = self.presence;
        use futures::StreamExt as _;
        Ok(Box::pin(
            futures::stream::once(async move {
                while !rpc.closed() {
                    tokio::time::sleep(every).await;
                }
            })
            .filter_map(|()| async { None::<DriverEvent> }),
        ))
    }

    async fn close(&self) {
        self.session.set_allowed(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_is_digits_1_to_9() {
        assert_eq!(pattern_of("").unwrap(), None);
        assert_eq!(pattern_of(" 1235 ").unwrap(), Some(crypto::pattern("1235")));
        for bad in ["123", "1230", "12a4", "1234567890"] {
            assert!(pattern_of(bad).is_err(), "{bad}");
        }
    }
}
