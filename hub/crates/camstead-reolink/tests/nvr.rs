//! Reolink NVRs and Home Hubs against a fake device: a Baichuan server and an
//! HTTPS API answering from `tests/fixtures` (see the README there). Covers
//! detection, the channel listing, per-channel abilities and stream URLs,
//! one shared session per device, event routing, reconnects and logouts.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use camstead_core::api::{Detection, DeviceKind, PtzCaps, StreamId};
use camstead_core::driver::{ConnectRequest, DriverError, DriverEvent, DriverFactory};
use camstead_reolink::ReolinkFactory;
use camstead_reolink::baichuan::codec::{CH_PUSH, MAGIC, full_mess_id};
use camstead_reolink::baichuan::crypto::{AesKey, bc_xor};
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::net::tcp::OwnedWriteHalf;
use tokio::task::JoinHandle;

const PASSWORD: &str = "not-a-real-password";
const NONCE: &str = "0-FAKENONCE00000000000";
const XML: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" ?>\n";

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Nvr,
    Hub,
    Camera,
}

#[derive(Default, Clone, Debug)]
struct Counts {
    /// Baichuan connections accepted, and still open.
    connections: usize,
    open: usize,
    /// Logins tried (the second cmd 1) and accepted.
    login_attempts: usize,
    logins: usize,
    /// Push subscriptions (cmd 31).
    subscriptions: usize,
    http_logins: usize,
    http_logouts: usize,
}

type Writer = Arc<tokio::sync::Mutex<OwnedWriteHalf>>;

struct Shared {
    kind: Kind,
    https_port: Mutex<u16>,
    counts: Mutex<Counts>,
    /// Logged-in sessions: where to write, their key, their task.
    sessions: Mutex<Vec<(Writer, AesKey, JoinHandle<()>)>>,
    reject_logins: AtomicBool,
}

struct FakeDevice {
    bc_port: u16,
    https_port: u16,
    shared: Arc<Shared>,
}

impl FakeDevice {
    async fn start(kind: Kind) -> Self {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let shared = Arc::new(Shared {
            kind,
            https_port: Mutex::new(0),
            counts: Mutex::new(Counts::default()),
            sessions: Mutex::new(Vec::new()),
            reject_logins: AtomicBool::new(false),
        });
        let bc = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let https = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (bc_port, https_port) = (bc.local_addr().unwrap().port(), https.local_addr().unwrap().port());
        *shared.https_port.lock().unwrap() = https_port;

        let s = Arc::clone(&shared);
        tokio::spawn(async move {
            while let Ok((stream, _)) = bc.accept().await {
                {
                    let mut c = s.counts.lock().unwrap();
                    c.connections += 1;
                    c.open += 1;
                }
                let s = Arc::clone(&s);
                let task = tokio::spawn(serve_baichuan(stream, Arc::clone(&s)));
                // The session keeps its task once logged in (see serve_baichuan).
                drop(task);
            }
        });

        let acceptor = tls_acceptor();
        let s = Arc::clone(&shared);
        tokio::spawn(async move {
            while let Ok((stream, _)) = https.accept().await {
                let (acceptor, s) = (acceptor.clone(), Arc::clone(&s));
                tokio::spawn(async move {
                    if let Ok(tls) = acceptor.accept(stream).await {
                        serve_https(tls, &s).await;
                    }
                });
            }
        });
        Self {
            bc_port,
            https_port,
            shared,
        }
    }

    fn counts(&self) -> Counts {
        self.shared.counts.lock().unwrap().clone()
    }

    fn factory(&self) -> ReolinkFactory {
        ReolinkFactory::with_baichuan_port(self.bc_port)
    }

    /// An alarm push (cmd 33) to every logged-in session.
    async fn push(&self, xml: &str) {
        let sessions: Vec<(Writer, AesKey)> = self
            .shared
            .sessions
            .lock()
            .unwrap()
            .iter()
            .map(|(w, k, _)| (Arc::clone(w), k.clone()))
            .collect();
        for (writer, key) in sessions {
            let msg = frame(33, full_mess_id(CH_PUSH, 0), 200, &key.encrypt(xml.as_bytes()), &[]);
            let _ = writer.lock().await.write_all(&msg).await;
        }
    }

    /// The device drops every session (it rebooted, or lost the network).
    fn drop_sessions(&self) {
        for (_, _, task) in self.shared.sessions.lock().unwrap().drain(..) {
            task.abort();
        }
    }
}

fn tls_acceptor() -> tokio_rustls::TlsAcceptor {
    use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
    let ck = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(ck.signing_key.serialize_der()));
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![ck.cert.der().clone()], key)
        .unwrap();
    tokio_rustls::TlsAcceptor::from(Arc::new(config))
}

/// A reply as the device frames it (24-byte header, status, payload offset).
fn frame(cmd: u32, mess_id: u32, status: u16, xml: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&cmd.to_le_bytes());
    out.extend_from_slice(&((xml.len() + payload.len()) as u32).to_le_bytes());
    out.extend_from_slice(&mess_id.to_le_bytes());
    out.extend_from_slice(&status.to_le_bytes());
    out.extend_from_slice(&[0x14, 0x64]);
    let offset = if payload.is_empty() { 0 } else { xml.len() as u32 };
    out.extend_from_slice(&offset.to_le_bytes());
    out.extend_from_slice(xml);
    out.extend_from_slice(payload);
    out
}

struct Msg {
    cmd: u32,
    mess_id: u32,
    legacy: bool,
    ext: Vec<u8>,
}

/// One message from the client: a 20-byte header (+4 for the modern
/// class's extension length), then the extension and body.
async fn read_msg(rd: &mut (impl AsyncRead + Unpin)) -> Option<Msg> {
    let mut head = [0u8; 20];
    rd.read_exact(&mut head).await.ok()?;
    assert_eq!(head[..4], MAGIC);
    let le = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap());
    let (cmd, len, mess_id) = (le(&head[4..8]), le(&head[8..12]) as usize, le(&head[12..16]));
    let legacy = head[18..20] == [0x14, 0x65];
    let ext_len = if legacy {
        0
    } else {
        let mut b = [0u8; 4];
        rd.read_exact(&mut b).await.ok()?;
        le(&b) as usize
    };
    let mut data = vec![0u8; len];
    rd.read_exact(&mut data).await.ok()?;
    Some(Msg {
        cmd,
        mess_id,
        legacy,
        ext: data[..ext_len.min(len)].to_vec(),
    })
}

fn channel_of(ext: &str) -> Option<u8> {
    let start = ext.find("<channelId>")? + "<channelId>".len();
    let end = ext[start..].find('<')? + start;
    ext[start..end].trim().parse().ok()
}

async fn serve_baichuan(stream: tokio::net::TcpStream, s: Arc<Shared>) {
    let (mut rd, wr) = stream.into_split();
    let writer: Writer = Arc::new(tokio::sync::Mutex::new(wr));
    let send = |msg: Vec<u8>| {
        let writer = Arc::clone(&writer);
        async move {
            let _ = writer.lock().await.write_all(&msg).await;
        }
    };
    let key = AesKey::derive(NONCE, PASSWORD);
    let mut logged_in = false;
    // Logged in, the session's reading continues in a task the device can
    // abort (`drop_sessions`); until then it runs here.
    while let Some(msg) = read_msg(&mut rd).await {
        if msg.cmd == 1 && msg.legacy {
            let xml =
                format!("{XML}<body>\n<Encryption version=\"1.1\">\n<type>md5</type>\n<nonce>{NONCE}</nonce>\n</Encryption>\n</body>\n");
            send(frame(1, msg.mess_id, 200, &bc_xor(xml.as_bytes(), 250), &[])).await;
            continue;
        }
        if msg.cmd == 1 {
            s.counts.lock().unwrap().login_attempts += 1;
            if s.reject_logins.load(Ordering::SeqCst) {
                send(frame(1, msg.mess_id, 401, &[], &[])).await;
                continue;
            }
            s.counts.lock().unwrap().logins += 1;
            let (kind, channels) = match s.kind {
                Kind::Nvr => ("NVR", 8),
                Kind::Hub => ("HOMEHUB", 8),
                Kind::Camera => ("IPC", 1),
            };
            let xml = format!(
                "{XML}<body>\n<DeviceInfo version=\"1.1\">\n<type>{kind}</type>\n<channelNum>{channels}</channelNum>\n</DeviceInfo>\n</body>\n"
            );
            send(frame(1, msg.mess_id, 200, &bc_xor(xml.as_bytes(), 250), &[])).await;
            logged_in = true;
            break;
        }
        send(frame(msg.cmd, msg.mess_id, 401, &[], &[])).await;
    }
    if !logged_in {
        s.counts.lock().unwrap().open -= 1;
        return;
    }
    let s2 = Arc::clone(&s);
    let w2 = Arc::clone(&writer);
    let k2 = key.clone();
    let task = tokio::spawn(async move {
        let (s, writer, key) = (s2, w2, k2);
        struct Closed(Arc<Shared>);
        impl Drop for Closed {
            fn drop(&mut self) {
                self.0.counts.lock().unwrap().open -= 1;
            }
        }
        let _closed = Closed(Arc::clone(&s));
        while let Some(msg) = read_msg(&mut rd).await {
            let ext = String::from_utf8(key.decrypt(&msg.ext)).unwrap_or_default();
            let channel = channel_of(&ext);
            let enc = |xml: String| key.encrypt(format!("{XML}{xml}").as_bytes());
            let replies = match msg.cmd {
                37 => {
                    let https = *s.https_port.lock().unwrap();
                    vec![frame(
                        37,
                        msg.mess_id,
                        200,
                        &enc(format!(
                            "<body><HttpsPort version=\"1.1\"><httpsPort>{https}</httpsPort><enable>1</enable></HttpsPort><RtspPort version=\"1.1\"><rtspPort>554</rtspPort><enable>1</enable></RtspPort></body>"
                        )),
                        &[],
                    )]
                }
                31 => {
                    s.counts.lock().unwrap().subscriptions += 1;
                    vec![frame(31, msg.mess_id, 200, &[], &[])]
                }
                93 => vec![frame(93, msg.mess_id, 200, &[], &[])],
                109 => {
                    let picture = format!("JPEG of channel {}", channel.unwrap_or(255)).into_bytes();
                    let xml = enc(format!(
                        "<body><Snap version=\"1.1\"><channelId>{}</channelId><pictureSize>{}</pictureSize></Snap></body>",
                        channel.unwrap_or(255),
                        picture.len()
                    ));
                    vec![frame(109, msg.mess_id, 200, &xml, &picture), frame(109, msg.mess_id, 200, &[], &[])]
                }
                // Not on this device (privacy mode, Wi-Fi signal…).
                other => vec![frame(other, msg.mess_id, 400, &[], &[])],
            };
            for r in replies {
                if writer.lock().await.write_all(&r).await.is_err() {
                    return;
                }
            }
        }
    });
    s.sessions.lock().unwrap().push((writer, key, task));
}

fn fixture(name: &str) -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{name}: {e}"))).unwrap()
}

fn not_supported(cmd: &str) -> Value {
    json!([{ "cmd": cmd, "code": 1, "error": { "detail": "not support", "rspCode": -9 } }])
}

/// The HTTPS API's answer to one command, from the fixtures.
fn answer(s: &Shared, cmd: &str, param: &Value) -> Value {
    let prefix = match s.kind {
        Kind::Nvr => "nvr",
        Kind::Hub => "hub",
        Kind::Camera => "camera",
    };
    match cmd {
        "Login" => {
            s.counts.lock().unwrap().http_logins += 1;
            json!([{ "cmd": "Login", "code": 0, "value": { "Token": { "leaseTime": 3600, "name": "faketoken0000" } } }])
        }
        "Logout" => {
            s.counts.lock().unwrap().http_logouts += 1;
            json!([{ "cmd": "Logout", "code": 0, "value": { "rspCode": 200 } }])
        }
        "GetDevInfo" if s.kind == Kind::Camera => json!([{ "cmd": "GetDevInfo", "code": 0, "value": { "DevInfo": {
            "channelNum": 1, "exactType": "IPC", "type": "IPC", "firmVer": "v3.1.0.2368", "model": "RLC-510A", "name": "Porch", "serial": "00000000000000"
        }}}]),
        "GetChannelstatus" if s.kind == Kind::Camera => not_supported(cmd),
        "GetAbility" if s.kind == Kind::Camera => json!([{ "cmd": "GetAbility", "code": 0, "value": { "Ability": {
            "supportWebhook": { "permit": 6, "ver": 1 },
            "abilityChn": [{ "alarmMd": { "permit": 6, "ver": 1 }, "snap": { "permit": 6, "ver": 1 } }]
        }}}]),
        "GetDevInfo" => fixture(&format!("{prefix}_dev_info.json")),
        "GetChannelstatus" => fixture(&format!("{prefix}_channel_status.json")),
        "GetAbility" => fixture(&format!("{prefix}_ability.json")),
        "GetEnc" => {
            let mut enc = fixture("nvr_enc.json");
            enc[0]["value"]["Enc"]["channel"] = param["channel"].clone();
            enc
        }
        _ => not_supported(cmd),
    }
}

async fn serve_https(mut tls: tokio_rustls::server::TlsStream<tokio::net::TcpStream>, s: &Shared) {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        match tls.read(&mut chunk).await {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_lowercase();
    let len: usize = head
        .lines()
        .find_map(|l| l.strip_prefix("content-length:"))
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0);
    while buf.len() < head_end + len {
        match tls.read(&mut chunk).await {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
    let request: Value = serde_json::from_slice(&buf[head_end..head_end + len]).unwrap_or(Value::Null);
    let cmd = request[0]["cmd"].as_str().unwrap_or("");
    let body = answer(s, cmd, &request[0]["param"]).to_string();
    let reply = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = tls.write_all(reply.as_bytes()).await;
    let _ = tls.shutdown().await;
}

fn req(channel: Option<u8>) -> ConnectRequest {
    ConnectRequest {
        host: "127.0.0.1".into(),
        username: "admin".into(),
        password: PASSWORD.into(),
        options: json!({ "mainUrl": null, "subUrl": null, "channel": channel }),
    }
}

async fn eventually(what: &str, f: impl Fn() -> bool) {
    for _ in 0..200 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("timed out waiting for {what}");
}

async fn next(events: &mut BoxStream<'static, DriverEvent>) -> Option<DriverEvent> {
    tokio::time::timeout(Duration::from_secs(5), events.next())
        .await
        .expect("an event in time")
}

fn alarm(channel: u8, status: &str, ai: &str) -> String {
    format!(
        "{XML}<body><AlarmEventList version=\"1.1\"><AlarmEvent version=\"1.1\"><channelId>{channel}</channelId><status>{status}</status><recording>0</recording><timeStamp>0</timeStamp><AItype>{ai}</AItype></AlarmEvent></AlarmEventList></body>"
    )
}

fn detections(d: &[Detection]) -> DriverEvent {
    DriverEvent::Detections(d.iter().copied().collect::<BTreeSet<_>>())
}

#[tokio::test]
async fn an_nvr_lists_its_channels_with_what_each_can_do() {
    let nvr = FakeDevice::start(Kind::Nvr).await;
    let factory = nvr.factory();
    let Err(DriverError::ChooseChannel(device)) = factory.connect(&req(None)).await else {
        panic!("an NVR without a channel answers its listing");
    };
    assert_eq!(
        (device.kind, device.name.as_str(), device.model.as_deref()),
        (DeviceKind::Nvr, "NVR", Some("RLN8-410"))
    );
    assert_eq!(device.channels.len(), 8);

    let [driveway, garden, unnamed, empty, ..] = device.channels.as_slice() else {
        panic!("eight channels");
    };
    assert_eq!(
        (driveway.name.as_str(), driveway.online, driveway.model.as_deref()),
        ("Driveway", true, Some("RLC-810A"))
    );
    assert_eq!(driveway.capabilities.ptz, None);
    assert!(driveway.capabilities.siren && driveway.capabilities.snapshot && !driveway.capabilities.battery);
    assert_eq!(
        driveway.capabilities.detections,
        [Detection::Motion, Detection::Person, Detection::Vehicle]
    );
    assert_eq!(
        garden.capabilities.ptz,
        Some(PtzCaps {
            pan: true,
            tilt: true,
            zoom: true,
            presets: true,
            ..Default::default()
        })
    );
    assert!(garden.capabilities.light);
    assert!(garden.capabilities.detections.contains(&Detection::Pet));
    // A name of "0" isn't a name (reolink_aio); the recorder's own buzzer
    // isn't the camera's siren.
    assert_eq!(unnamed.name, "Channel 3");
    assert!(!unnamed.capabilities.siren);
    assert_eq!(
        (empty.name.as_str(), empty.online, empty.capabilities.snapshot),
        ("Channel 4", false, false)
    );
    assert!(
        device
            .channels
            .iter()
            .all(|c| !c.added && !c.capabilities.alert_webhook && !c.capabilities.sd_card)
    );

    // Only listed: logged out, and nothing keeps the device.
    eventually("the HTTPS logout", || nvr.counts().http_logouts == 1).await;
    eventually("the session to close", || nvr.counts().open == 0).await;
    assert_eq!(factory.devices().live(), 0);
}

#[tokio::test]
async fn channels_share_one_session_and_get_their_own_events() {
    let nvr = FakeDevice::start(Kind::Nvr).await;
    let factory = nvr.factory();
    let (driveway, info0) = factory.connect(&req(Some(0))).await.unwrap();
    let (garden, info1) = factory.connect(&req(Some(1))).await.unwrap();
    let c = nvr.counts();
    assert_eq!((c.connections, c.logins, c.http_logins), (1, 1, 1), "{c:?}");
    assert_eq!(factory.devices().live(), 1);

    assert_eq!((info0.channel, info1.channel), (Some(0), Some(1)));
    assert_eq!((info1.name.as_str(), info1.model.as_deref()), ("Back Garden", Some("TrackMix PoE")));
    // The recorder's firmware and serial aren't the camera's.
    assert_eq!((info1.firmware.as_deref(), info1.serial.as_deref()), (None, None));
    assert_eq!(info1.extra["channel"], 1);
    assert_eq!(info1.extra["kind"], "nvr");
    assert_eq!(info1.streams.len(), 2);
    assert!(info1.capabilities.audio && info1.capabilities.ptz.is_some() && !info0.capabilities.ptz.is_some());
    assert_eq!(driveway.stream_source(StreamId::Main).url, "rtsp://127.0.0.1/h264Preview_01_main");
    assert_eq!(garden.stream_source(StreamId::Sub).url, "rtsp://127.0.0.1/h264Preview_02_sub");

    let mut ev0 = driveway.events().await.unwrap();
    let mut ev1 = garden.events().await.unwrap();
    assert_eq!(nvr.counts().subscriptions, 1, "one subscription serves every channel");

    // One push with both channels: each camera gets its own.
    nvr.push(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/nvr_alarm_push.xml")).unwrap())
        .await;
    assert_eq!(next(&mut ev0).await, Some(detections(&[Detection::Motion])));
    assert_eq!(next(&mut ev1).await, Some(detections(&[Detection::Person, Detection::Vehicle])));
    // Channel 1 clears; channel 0 hears nothing of it.
    nvr.push(&alarm(1, "none", "none")).await;
    assert_eq!(next(&mut ev1).await, Some(detections(&[])));
    assert!(
        tokio::time::timeout(Duration::from_millis(300), ev0.next()).await.is_err(),
        "channel 0 got channel 1's event"
    );

    // Snapshots come from their own channel, over the shared session.
    assert_eq!(&garden.snapshot(StreamId::Sub).await.unwrap()[..], b"JPEG of channel 1");
    assert_eq!(&driveway.snapshot(StreamId::Sub).await.unwrap()[..], b"JPEG of channel 0");
    assert_eq!(nvr.counts().logins, 1);
}

#[tokio::test]
async fn the_last_channel_closed_logs_out() {
    let nvr = FakeDevice::start(Kind::Nvr).await;
    let factory = nvr.factory();
    let (driveway, _) = factory.connect(&req(Some(0))).await.unwrap();
    let (garden, _) = factory.connect(&req(Some(1))).await.unwrap();

    driveway.close().await;
    assert_eq!(nvr.counts().http_logouts, 0);
    assert_eq!(nvr.counts().open, 1, "the other channel still uses the session");
    assert_eq!(&garden.snapshot(StreamId::Sub).await.unwrap()[..], b"JPEG of channel 1");

    garden.close().await;
    assert_eq!(nvr.counts().http_logouts, 1);
    eventually("the session to close", || nvr.counts().open == 0).await;
    drop((driveway, garden));
    assert_eq!(factory.devices().live(), 0);
}

#[tokio::test]
async fn restored_channels_share_a_session() {
    let nvr = FakeDevice::start(Kind::Nvr).await;
    let factory = nvr.factory();
    let extra = |channel: u8| json!({ "httpsPort": nvr.https_port, "rtspPort": 554, "channel": channel, "kind": "nvr" });
    let driveway = factory.restore("127.0.0.1", "admin", PASSWORD, &extra(0)).unwrap();
    let garden = factory.restore("127.0.0.1", "admin", PASSWORD, &extra(1)).unwrap();
    assert_eq!(factory.devices().live(), 1);
    assert_eq!(garden.stream_source(StreamId::Sub).url, "rtsp://127.0.0.1/h264Preview_02_sub");
    // Nothing is contacted until used.
    assert_eq!(nvr.counts().connections, 0);

    let mut ev0 = driveway.events().await.unwrap();
    let mut ev1 = garden.events().await.unwrap();
    assert_eq!((nvr.counts().logins, nvr.counts().subscriptions), (1, 1));
    nvr.push(&alarm(1, "MD", "none")).await;
    assert_eq!(next(&mut ev1).await, Some(detections(&[Detection::Motion])));
    assert!(tokio::time::timeout(Duration::from_millis(300), ev0.next()).await.is_err());

    // A camera stored before channels existed (no channel) is channel 0.
    let old = factory
        .restore(
            "127.0.0.1",
            "admin",
            PASSWORD,
            &json!({ "httpsPort": nvr.https_port, "rtspPort": 554 }),
        )
        .unwrap();
    assert_eq!(old.stream_source(StreamId::Sub).url, "rtsp://127.0.0.1/h264Preview_01_sub");
}

#[tokio::test]
async fn a_rebooted_nvr_is_logged_in_to_once_for_every_channel() {
    let nvr = FakeDevice::start(Kind::Nvr).await;
    let factory = nvr.factory();
    let mut cams = Vec::new();
    for n in 0..3 {
        cams.push(factory.connect(&req(Some(n))).await.unwrap().0);
    }
    let mut events = Vec::new();
    for cam in &cams {
        events.push(cam.events().await.unwrap());
    }
    assert_eq!((nvr.counts().logins, nvr.counts().subscriptions), (1, 1));

    nvr.drop_sessions();
    for ev in &mut events {
        assert_eq!(next(ev).await, None, "every channel's events end with the session");
    }
    // Every channel resubscribes at once: one login, one subscription.
    let (a, b, c) = tokio::join!(cams[0].events(), cams[1].events(), cams[2].events());
    let mut events = vec![a.unwrap(), b.unwrap(), c.unwrap()];
    let counts = nvr.counts();
    assert_eq!((counts.logins, counts.subscriptions), (2, 2), "{counts:?}");
    nvr.push(&alarm(2, "none", "people")).await;
    assert_eq!(next(&mut events[2]).await, Some(detections(&[Detection::Person])));

    // A refused login (the password changed) is tried once for them all.
    nvr.shared.reject_logins.store(true, Ordering::SeqCst);
    nvr.drop_sessions();
    for ev in &mut events {
        assert_eq!(next(ev).await, None);
    }
    let before = nvr.counts().login_attempts;
    let (a, b, c) = tokio::join!(cams[0].events(), cams[1].events(), cams[2].events());
    for r in [a, b, c] {
        assert_eq!(r.err(), Some(DriverError::AuthFailed));
    }
    assert_eq!(nvr.counts().login_attempts, before + 1);
}

#[tokio::test]
async fn a_home_hub_marks_its_battery_cameras() {
    let hub = FakeDevice::start(Kind::Hub).await;
    let factory = hub.factory();
    let Err(DriverError::ChooseChannel(device)) = factory.connect(&req(None)).await else {
        panic!("a Home Hub answers its listing");
    };
    assert_eq!((device.kind, device.name.as_str()), (DeviceKind::Hub, "Home Hub"));
    let gate = &device.channels[1];
    // Asleep still counts as online: the hub wakes it.
    assert_eq!(
        (gate.name.as_str(), gate.online, gate.capabilities.battery),
        ("Side Gate", true, true)
    );
    assert!(gate.capabilities.light && gate.capabilities.siren);
    assert!(!device.channels[0].capabilities.battery);
    assert_eq!(device.channels.iter().filter(|c| c.online).count(), 2);

    let (cam, info) = factory.connect(&req(Some(1))).await.unwrap();
    assert!(info.capabilities.battery);
    assert_eq!(info.extra["kind"], "hub");
    assert_eq!(cam.stream_source(StreamId::Sub).url, "rtsp://127.0.0.1/h264Preview_02_sub");
    assert_eq!(&cam.snapshot(StreamId::Sub).await.unwrap()[..], b"JPEG of channel 1");
}

#[tokio::test]
async fn a_camera_on_its_own_is_one_camera() {
    let porch = FakeDevice::start(Kind::Camera).await;
    let factory = porch.factory();
    let (cam, info) = factory.connect(&req(None)).await.unwrap();
    assert_eq!((info.name.as_str(), info.channel), ("Porch", None));
    assert!(info.extra.get("channel").is_none());
    assert!(info.capabilities.alert_webhook, "its own abilities still count");
    assert_eq!(cam.stream_source(StreamId::Sub).url, "rtsp://127.0.0.1/h264Preview_01_sub");
    match factory.connect(&req(Some(1))).await {
        Err(DriverError::Unsupported(_)) => {}
        other => panic!("a camera has no channel 1: {:?}", other.map(|(_, i)| i)),
    }
    // Its session wasn't touched by the refused channel.
    assert_eq!(&cam.snapshot(StreamId::Sub).await.unwrap()[..], b"JPEG of channel 0");
    assert_eq!(porch.counts().logins, 1);
}

/// A Reolink typed with its port (`192.168.1.20:9000`, or the port the owner
/// moved Baichuan to): the driver logs in there, keeps the port for a
/// restart, and its probe claims only Baichuan's own port (v1 follow-up,
/// 2026-12-05: `ip:9000` couldn't be added by address alone).
#[tokio::test]
async fn a_typed_port_is_the_baichuan_port() {
    let porch = FakeDevice::start(Kind::Camera).await;
    let typed = format!("127.0.0.1:{}", porch.bc_port);
    // Typed as Baichuan's port: claimed. Another open port (its HTTPS): not.
    assert!(porch.factory().probe(&typed).await);
    assert!(!porch.factory().probe(&format!("127.0.0.1:{}", porch.https_port)).await);

    // A factory on 9000 given the typed port connects there.
    let factory = ReolinkFactory::new();
    let (cam, info) = factory
        .connect(&ConnectRequest {
            host: typed.clone(),
            ..req(None)
        })
        .await
        .unwrap();
    assert_eq!(info.name, "Porch");
    assert_eq!(cam.host(), "127.0.0.1", "the hub keeps the host bare");
    assert_eq!(info.extra["baichuanPort"], porch.bc_port);
    assert_eq!(porch.counts().logins, 1);
    // The factory's own port isn't written down.
    let (_, own) = porch.factory().connect(&req(None)).await.unwrap();
    assert!(own.extra.get("baichuanPort").is_none());

    // Restored after a restart (bare host, the kept port): it logs in there.
    cam.close().await;
    let restored = ReolinkFactory::new().restore("127.0.0.1", "admin", PASSWORD, &info.extra).unwrap();
    let _events = restored.events().await.unwrap();
    eventually("the restored camera logs in at the typed port", || porch.counts().logins >= 3).await;
}
