//! Generic RTSP driver: any camera that serves H.264 or H.265 (ADR 0049)
//! over RTSP. Live view and event-free clips work through the media engine,
//! and talk over the camera's ONVIF backchannel when it has one (`talk`,
//! ADR 0050); pictures from its brand preset's address over HTTP when that
//! answered as it was added (`snapshot`, ADR 0052). PTZ, siren and events
//! need a brand driver (or ONVIF).
//!
//! A link may need the camera's login inside it (Xiongmai's
//! `/user=…&password=…` paths): it's stored with `{user}` and `{pass}`
//! ([`link`], ADR 0052) and filled only when the RTSP client gets it.
//!
//! An `rtsps://` link (RTSP over TLS, ADR 0055) goes through
//! `camstead_rtsps`: the camera's certificate is trusted when it's added
//! (returned as `extra.tlsPin`, [`TLS_PIN`]) and checked from then on.

pub mod link;
pub mod snapshot;
pub mod talk;

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use camstead_core::api::{Capabilities, PtzRequest, StreamId, StreamInfo};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource, TalkSink};
use futures::stream::BoxStream;
use retina::client::{Credentials, Session, SessionGroup, SessionOptions};
use retina::codec::ParametersRef;
use serde_json::{Value, json};

const PROBE_TIMEOUT: Duration = Duration::from_secs(8);
/// An `rtsps://` link's TCP connection and TLS handshake (a small camera
/// CPU takes seconds over an RSA signature).
const TLS_TIMEOUT: Duration = Duration::from_secs(14);

/// The key, in a connect's `options` and a new camera's `extra`, of an
/// `rtsps://` camera's certificate (its SHA-256, ADR 0055): the one to
/// check, and the one learnt. The hub keeps it with the camera.
pub const TLS_PIN: &str = "tlsPin";

/// The key, in a new camera's `extra`, of its picture address over HTTP
/// (a brand preset's, `{user}`/`{pass}` kept as they are).
pub const SNAPSHOT_URL: &str = "snapshotUrl";

/// How long a picture may take.
const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(10);
/// A web server that refused the login isn't asked again for this long
/// (events ask for a picture each time; some cameras lock a user out).
pub const SNAPSHOT_REFUSED_HOLD: Duration = Duration::from_secs(10 * 60);

pub struct RtspCamera {
    host: String,
    username: String,
    password: String,
    main_url: String,
    sub_url: Option<String>,
    /// An `rtsps://` camera's certificate, as the hub trusts it
    /// (`tls_pinned`): talk's own TLS connections check it.
    tls_pin: std::sync::Mutex<Option<String>>,
    /// Its picture address ([`SNAPSHOT_URL`]) and the client for it.
    snapshot: Option<(String, reqwest::Client)>,
    /// When its web server last refused the login ([`SNAPSHOT_REFUSED_HOLD`]).
    snapshot_refused: std::sync::Mutex<Option<std::time::Instant>>,
}

impl RtspCamera {
    fn new(host: &str, username: &str, password: &str, main_url: &str, sub_url: Option<&str>, snapshot_url: Option<&str>) -> Self {
        Self {
            host: host.to_string(),
            username: username.to_string(),
            password: password.to_string(),
            main_url: main_url.to_string(),
            sub_url: sub_url.map(str::to_string),
            tls_pin: std::sync::Mutex::new(None),
            snapshot: snapshot_url.map(|u| (u.to_string(), snapshot::http_client(SNAPSHOT_TIMEOUT))),
            snapshot_refused: std::sync::Mutex::new(None),
        }
    }
}

#[async_trait]
impl CameraDriver for RtspCamera {
    fn host(&self) -> &str {
        &self.host
    }

    fn stream_source(&self, stream: StreamId) -> StreamSource {
        // A single-URL camera has just the "sub" (default) stream.
        let url = match (stream, &self.sub_url) {
            (StreamId::Main, Some(_)) => &self.main_url,
            (StreamId::Sub, Some(sub)) => sub,
            (_, None) => &self.main_url,
        };
        StreamSource {
            // A login in the path goes back here, for the RTSP client only.
            url: link::fill_login(url, &self.username, &self.password).into_owned(),
            username: self.username.clone(),
            password: self.password.clone(),
        }
    }

    /// The picture at its brand preset's address, logged in as the camera
    /// asks; the login only in the request, never kept or logged.
    async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        let Some((url, http)) = &self.snapshot else {
            return Err(DriverError::Unsupported("snapshots need a brand driver".into()));
        };
        if matches!(*self.snapshot_refused.lock().expect("poisoned"), Some(at) if at.elapsed() < SNAPSHOT_REFUSED_HOLD) {
            return Err(DriverError::AuthFailed);
        }
        let filled = link::fill_login(url, &self.username, &self.password);
        let shot = snapshot::fetch(http, &filled, &self.username, &self.password).await;
        if matches!(shot, Err(DriverError::AuthFailed)) {
            *self.snapshot_refused.lock().expect("poisoned") = Some(std::time::Instant::now());
        }
        shot.map(|s| s.jpeg)
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("no PTZ over plain RTSP".into()))
    }

    async fn siren(&self, _on: bool, _duration: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("no siren over plain RTSP".into()))
    }

    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        Err(DriverError::Unsupported("no events over plain RTSP".into()))
    }

    /// The camera's speaker over its ONVIF backchannel (G.711), when its
    /// RTSP server has one (`capabilities.talk`, checked when added).
    async fn open_talk(&self) -> Result<Box<dyn TalkSink>, DriverError> {
        // The stream live view opens first, its login filled in as for it.
        let s = self.stream_source(StreamId::Sub);
        // Over TLS only to the certificate the hub trusts (ADR 0055).
        let pin = self
            .tls_pin
            .lock()
            .expect("poisoned")
            .as_deref()
            .map(|fp| Arc::new(camstead_rtsps::Pin::new(Some(fp))));
        Ok(Box::new(
            talk::RtspTalk::open_with(&s.url, &s.username, &s.password, pin.as_ref()).await?,
        ))
    }

    fn tls_pinned(&self, fingerprint: Option<&str>) {
        *self.tls_pin.lock().expect("poisoned") = fingerprint.map(str::to_string);
    }

    async fn close(&self) {}
}

/// Checks an RTSP URL for use: rtsp(s) scheme, a host, no embedded
/// credentials (`{user}`/`{pass}` placeholders are fine).
pub fn validate_url(raw: &str) -> Result<url::Url, DriverError> {
    let u = url::Url::parse(raw.trim()).map_err(|e| DriverError::Other(format!("not a URL: {e}")))?;
    if !matches!(u.scheme(), "rtsp" | "rtsps") {
        return Err(DriverError::Other("the URL must start with rtsp:// or rtsps://".into()));
    }
    if u.host_str().is_none_or(str::is_empty) {
        return Err(DriverError::Other("the URL has no host".into()));
    }
    if !u.username().is_empty() || u.password().is_some() {
        return Err(DriverError::Other(
            "put the username and password in their own fields, not in the URL".into(),
        ));
    }
    Ok(u)
}

/// What DESCRIBE says of a stream's video.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probed {
    /// `h264` or `h265` (ADR 0049).
    pub codec: &'static str,
    /// 0 × 0 when the SDP doesn't say.
    pub width: u32,
    pub height: u32,
}

impl Probed {
    /// For people: `H.264`, `H.265`.
    pub fn label(&self) -> &'static str {
        if self.codec == "h265" { "H.265" } else { "H.264" }
    }
}

/// What a DESCRIBE found, before the codec is judged ([`check_codec`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Described {
    /// The first video stream's codec as the SDP names it (`h264`, `h265`,
    /// `jpeg`…), or None without video.
    pub video: Option<String>,
    /// Its size, when the SDP says.
    pub dims: (u32, u32),
}

/// Why a DESCRIBE failed, told apart for the owner (ADR 0052).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DescribeError {
    /// The login was refused: one wrong try, never repeated by the caller.
    AuthFailed,
    /// The server answered, but has no stream at that path (404, or the
    /// 400 and 454 some cameras answer instead).
    NotFound(u16),
    /// Nothing answered, or the connection was refused.
    Unreachable(String),
    /// An `rtsps://` link's TLS failed (ADR 0055): no login was sent.
    Tls(String),
    /// An `rtsps://` link's camera showed another certificate than the one
    /// pinned: no login was sent.
    CertificateChanged,
    Other(String),
}

impl From<DescribeError> for DriverError {
    fn from(e: DescribeError) -> Self {
        match e {
            DescribeError::AuthFailed => DriverError::AuthFailed,
            DescribeError::NotFound(status) => DriverError::Offline(format!("no stream at that path ({status})")),
            DescribeError::CertificateChanged => DriverError::Offline("the camera's certificate changed".into()),
            DescribeError::Unreachable(m) | DescribeError::Tls(m) | DescribeError::Other(m) => DriverError::Offline(m),
        }
    }
}

/// DESCRIBE `url` with one login: retina answers the camera's challenge
/// once, so a wrong password is one failed try. A `{user}`/`{pass}` link is
/// filled first ([`link::fill_login`]). An `rtsps://` one trusts the
/// certificate it's shown ([`describe_pinned`] checks a pin).
pub async fn describe(url: &str, username: &str, password: &str) -> Result<Described, DescribeError> {
    describe_pinned(url, username, password, &Arc::new(camstead_rtsps::Pin::new(None))).await
}

/// [`describe`], an `rtsps://` link's certificate checked with `pin` (ADR
/// 0055): the one pinned, or the first seen, which `pin` then keeps (the
/// camera's to store). Plain links ignore it.
pub async fn describe_pinned(
    url: &str,
    username: &str,
    password: &str,
    pin: &Arc<camstead_rtsps::Pin>,
) -> Result<Described, DescribeError> {
    let filled = link::fill_login(url, username, password);
    let parsed = url::Url::parse(&filled).map_err(|_| DescribeError::Other("not a URL".into()))?;
    // TLS here, retina on a loopback bridge; the login goes only once the
    // certificate checked out.
    let (parsed, _bridge) = if camstead_rtsps::is_rtsps(&filled) {
        let bridge = tokio::time::timeout(TLS_TIMEOUT, camstead_rtsps::open(&parsed, username, password, pin))
            .await
            .map_err(|_| DescribeError::Unreachable("no answer from the RTSPS server".into()))?
            .map_err(|e| match e {
                camstead_rtsps::Error::Unreachable(m) => DescribeError::Unreachable(m),
                camstead_rtsps::Error::CertificateChanged { .. } => DescribeError::CertificateChanged,
                e @ camstead_rtsps::Error::Tls(_) => DescribeError::Tls(e.to_string()),
                camstead_rtsps::Error::BadUrl(m) => DescribeError::Other(m),
            })?;
        (bridge.url().clone(), Some(bridge))
    } else {
        (parsed, None)
    };
    let opts = SessionOptions::default()
        .creds(Some(Credentials {
            username: username.into(),
            password: password.into(),
        }))
        .user_agent("camstead-hub".into())
        .session_group(Arc::new(SessionGroup::default()));
    let session = tokio::time::timeout(PROBE_TIMEOUT, Session::describe(parsed, opts))
        .await
        .map_err(|_| DescribeError::Unreachable("no answer from the RTSP server".into()))?
        .map_err(|e| match e.status_code() {
            Some(401) => DescribeError::AuthFailed,
            Some(status @ (400 | 404 | 454)) => DescribeError::NotFound(status),
            Some(status) => DescribeError::Other(format!("the RTSP server answered {status}")),
            None => {
                let msg = e.to_string();
                if msg.contains("Unable to connect") {
                    DescribeError::Unreachable("the RTSP port didn't take the connection".into())
                } else {
                    // The first line names the problem; the rest is retina's
                    // connection context (addresses, never the link).
                    DescribeError::Other(msg.lines().next().unwrap_or_default().to_string())
                }
            }
        })?;
    let video = session.streams().iter().find(|s| s.media() == "video");
    Ok(Described {
        video: video.map(|v| v.encoding_name().to_string()),
        dims: match video.and_then(|v| v.parameters()) {
            Some(ParametersRef::Video(v)) => v.pixel_dimensions(),
            _ => (0, 0),
        },
    })
}

/// Whether the hub plays what [`describe`] found (H.264 or H.265): its
/// codec and size, else why not.
pub fn check_codec(d: &Described) -> Result<Probed, DriverError> {
    let codec = match d.video.as_deref() {
        Some("h264") => "h264",
        Some("h265") => "h265",
        Some(other) => {
            return Err(DriverError::Unsupported(format!(
                "{other} video isn't supported (H.264 or H.265 only)"
            )));
        }
        None => return Err(DriverError::Unsupported("the stream has no video".into())),
    };
    Ok(Probed {
        codec,
        width: d.dims.0,
        height: d.dims.1,
    })
}

/// DESCRIBE the URL: credentials work and there's H.264 or H.265 video.
/// Returns its codec and size if known. The driver test kit has its own
/// copy (`camstead-driver-kit/src/describe.rs`, as it links no hub crate):
/// change both together.
pub async fn probe(url: &url::Url, username: &str, password: &str) -> Result<Probed, DriverError> {
    let d = describe(url.as_str(), username, password).await?;
    check_codec(&d)
}

fn stream_info(id: StreamId, probed: &Probed) -> StreamInfo {
    StreamInfo {
        id,
        codec: probed.codec.into(),
        width: probed.width,
        height: probed.height,
        fps: 0,
        bitrate_kbps: 0,
    }
}

/// A camera whose streams already answered: the brand presets (ADR 0052)
/// DESCRIBE each address once and build the camera from what came back,
/// with no second login.
pub struct Answered<'a> {
    pub host: &'a str,
    pub username: &'a str,
    pub password: &'a str,
    /// The main link (`{user}`/`{pass}` kept as they are) and what it sends.
    pub main: (&'a str, Probed),
    /// The small one, when the camera has it.
    pub sub: Option<(&'a str, Probed)>,
    /// Its picture address over HTTP, once one answered
    /// ([`snapshot::checked_preset`]).
    pub snapshot: Option<String>,
    pub name: String,
    pub model: Option<String>,
    /// More to keep with the camera next to its links (an object).
    pub extra: Value,
}

impl Answered<'_> {
    /// The driver and its details. One link is the camera's only stream
    /// (`sub`, which live view and clips use).
    pub fn connected(self) -> (Arc<dyn CameraDriver>, DriverInfo) {
        let mut streams = Vec::new();
        match &self.sub {
            Some((_, sub)) => {
                streams.push(stream_info(StreamId::Main, &self.main.1));
                streams.push(stream_info(StreamId::Sub, sub));
            }
            None => streams.push(stream_info(StreamId::Sub, &self.main.1)),
        }
        let sub_url = self.sub.as_ref().map(|(u, _)| *u);
        let mut extra = json!({ "mainUrl": self.main.0, "subUrl": sub_url });
        if let Some(url) = &self.snapshot {
            extra[SNAPSHOT_URL] = json!(url);
        }
        if let (Some(all), Value::Object(more)) = (extra.as_object_mut(), self.extra) {
            all.extend(more);
        }
        let driver: Arc<dyn CameraDriver> = Arc::new(RtspCamera::new(
            self.host,
            self.username,
            self.password,
            self.main.0,
            sub_url,
            self.snapshot.as_deref(),
        ));
        // The certificate it was added with (ADR 0055), for talk.
        driver.tls_pinned(extra[TLS_PIN].as_str());
        let info = DriverInfo {
            name: self.name,
            model: self.model,
            firmware: None,
            serial: None,
            capabilities: Capabilities {
                snapshot: self.snapshot.is_some(),
                ..Capabilities::default()
            },
            streams,
            channel: None,
            extra,
            factory_login: false,
        };
        (driver, info)
    }
}

/// `host:port` (or `[v6]:port`) when the owner typed a port, for a
/// connection to it.
fn typed_port(host: &str) -> Option<String> {
    let host = host.trim();
    let (h, port) = host.rsplit_once(':')?;
    port.parse::<u16>().ok()?;
    let bracketed = h.starts_with('[') && h.ends_with(']');
    (!h.is_empty() && (bracketed || !h.contains(':'))).then(|| host.to_string())
}

/// How long [`RtspFactory`]'s probe waits for an answer.
const PROBE_WAIT: Duration = Duration::from_secs(2);

/// `addr` answers an OPTIONS with an RTSP status line within
/// [`PROBE_WAIT`]. Nothing else is sent: no login, no stream.
async fn answers_rtsp(addr: &str) -> bool {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let ask = async {
        let mut tcp = tokio::net::TcpStream::connect(addr).await.ok()?;
        let options = format!("OPTIONS rtsp://{addr}/ RTSP/1.0\r\nCSeq: 1\r\nUser-Agent: Camstead\r\n\r\n");
        tcp.write_all(options.as_bytes()).await.ok()?;
        let mut status = [0u8; 7];
        tcp.read_exact(&mut status).await.ok()?;
        Some(&status == b"RTSP/1.")
    };
    tokio::time::timeout(PROBE_WAIT, ask).await.ok().flatten().unwrap_or(false)
}

pub struct RtspFactory;

#[async_trait]
impl DriverFactory for RtspFactory {
    fn brand(&self) -> &'static str {
        "rtsp"
    }

    /// An address typed with its port answers RTSP's OPTIONS (no login: a
    /// plain RTSP server, a camera's RTSP port). Without a port, never: the
    /// brands' own probes look at their own ports.
    async fn probe(&self, host: &str) -> bool {
        match typed_port(host) {
            Some(addr) => answers_rtsp(&addr).await,
            None => false,
        }
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        // No link, an address with its port (found by `probe`): the
        // server's root, as a simple server serves its one stream.
        let link = req.options["mainUrl"].as_str().filter(|s| !s.trim().is_empty());
        let root = match link {
            Some(_) => None,
            None => typed_port(&req.host).map(|addr| format!("rtsp://{addr}/")),
        };
        let main = validate_url(
            link.or(root.as_deref())
                .ok_or_else(|| DriverError::Other("mainUrl is required".into()))?,
        )?;
        let sub = match req.options["subUrl"].as_str().filter(|s| !s.trim().is_empty()) {
            Some(s) => Some(validate_url(s)?),
            None => None,
        };
        // RTSPS (ADR 0055): both streams are one TLS server, whose
        // certificate is the one the hub has (`tlsPin`, a check of a new
        // password) or the first seen, kept with the camera.
        let tls = camstead_rtsps::is_rtsps(main.as_str()) || sub.as_ref().is_some_and(|s| camstead_rtsps::is_rtsps(s.as_str()));
        let pin = Arc::new(camstead_rtsps::Pin::new(req.options[TLS_PIN].as_str()));
        let main_probed = describe_pinned(main.as_str(), &req.username, &req.password, &pin)
            .await
            .map_err(|e| match e {
                // The root was a guess: the server is there, its path isn't.
                DescribeError::NotFound(_) if root.is_some() => {
                    DriverError::InvalidSetting("an RTSP server: give its stream's link".into())
                }
                e => e.into(),
            })?;
        let main_probed = check_codec(&main_probed)?;
        let sub = match &sub {
            Some(sub) => Some((
                sub.as_str(),
                check_codec(&describe_pinned(sub.as_str(), &req.username, &req.password, &pin).await?)?,
            )),
            None => None,
        };
        let host = if req.host.trim().is_empty() {
            main.host_str().unwrap_or_default().to_string()
        } else {
            req.host.trim().to_string()
        };
        let camera = Answered {
            host: &host,
            username: &req.username,
            password: &req.password,
            main: (main.as_str(), main_probed),
            sub,
            snapshot: None,
            name: format!("Camera {host}"),
            model: None,
            extra: match pin.pinned() {
                Some(fp) if tls => json!({ TLS_PIN: fp }),
                _ => json!({}),
            },
        };
        let (driver, mut info) = camera.connected();
        // An ONVIF backchannel on the camera's RTSP server: talk (ADR 0050),
        // over TLS to the same certificate (ADR 0055).
        let s = driver.stream_source(StreamId::Sub);
        info.capabilities.talk = talk::RtspTalk::supported_with(&s.url, &s.username, &s.password, tls.then_some(&pin))
            .await
            .unwrap_or(false);
        Ok((driver, info))
    }

    fn restore(&self, host: &str, username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let main_url = extra["mainUrl"]
            .as_str()
            .ok_or_else(|| DriverError::Other("stored camera has no mainUrl".into()))?
            .to_string();
        // The certificate comes from the hub (`tls_pinned`) once started.
        Ok(Arc::new(RtspCamera::new(
            host,
            username,
            password,
            &main_url,
            extra["subUrl"].as_str(),
            extra[SNAPSHOT_URL].as_str(),
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_typed_port_is_probed() {
        assert_eq!(typed_port(" 192.168.1.20:8554 ").as_deref(), Some("192.168.1.20:8554"));
        assert_eq!(typed_port("[fe80::1]:554").as_deref(), Some("[fe80::1]:554"));
        assert_eq!(typed_port("192.168.1.20"), None);
        assert_eq!(typed_port("fe80::1"), None);
        assert_eq!(typed_port("cam.lan:rtsp"), None);
    }

    #[tokio::test]
    async fn a_port_that_answers_otherwise_is_not_rtsp() {
        use tokio::io::AsyncWriteExt;
        let http = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = http.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            let (mut tcp, _) = http.accept().await.unwrap();
            let _ = tcp.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n").await;
        });
        assert!(!RtspFactory.probe(&addr).await);
    }

    #[test]
    fn url_validation() {
        assert!(validate_url("rtsp://192.168.1.20:554/stream1").is_ok());
        assert!(validate_url("http://x/stream").is_err());
        assert!(
            validate_url("rtsp://admin:pw@192.168.1.20/s").is_err(),
            "credentials belong in their own fields"
        );
        assert!(validate_url("not a url").is_err());
        assert!(
            validate_url("rtsp://h:554/user={user}&password={pass}&channel=1").is_ok(),
            "placeholders aren't a login"
        );
    }

    #[test]
    fn single_url_cameras_have_one_default_stream() {
        let f = RtspFactory;
        let cam = f
            .restore("h", "u", "p", &json!({ "mainUrl": "rtsp://h/main", "subUrl": null }))
            .unwrap();
        assert_eq!(cam.stream_source(StreamId::Sub).url, "rtsp://h/main");
        let cam = f
            .restore("h", "u", "p", &json!({ "mainUrl": "rtsp://h/main", "subUrl": "rtsp://h/sub" }))
            .unwrap();
        assert_eq!(cam.stream_source(StreamId::Sub).url, "rtsp://h/sub");
        assert_eq!(cam.stream_source(StreamId::Main).url, "rtsp://h/main");
    }

    #[test]
    fn a_login_in_the_path_reaches_only_the_rtsp_client() {
        let stored = json!({ "mainUrl": "rtsp://h:554/user={user}&password={pass}&channel=1&stream=0.sdp?real_stream" });
        let cam = RtspFactory.restore("h", "admin", "p&w", &stored).unwrap();
        assert_eq!(
            cam.stream_source(StreamId::Sub).url,
            "rtsp://h:554/user=admin&password=p%26w&channel=1&stream=0.sdp?real_stream"
        );
        assert!(!stored.to_string().contains("p&w"));
    }

    #[tokio::test]
    async fn unreachable_server_is_offline() {
        let req = ConnectRequest {
            host: String::new(),
            username: "u".into(),
            password: "p".into(),
            options: json!({ "mainUrl": "rtsp://127.0.0.1:9/x" }),
        };
        match RtspFactory.connect(&req).await {
            Err(DriverError::Offline(_)) => {}
            Err(other) => panic!("expected Offline, got {other:?}"),
            Ok(_) => panic!("connected to nothing"),
        }
        assert!(matches!(
            describe("rtsp://127.0.0.1:9/x", "u", "p").await,
            Err(DescribeError::Unreachable(_))
        ));
    }
}
