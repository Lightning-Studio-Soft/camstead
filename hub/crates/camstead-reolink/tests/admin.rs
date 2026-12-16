//! Camera administration and advanced network against a fake Reolink camera
//! that keeps state: a Baichuan server that checks each login's hashes
//! against its users, and an HTTPS API with users, a clock and zone,
//! firmware uploads, restarts, resets and network settings. Everything the
//! owner's camera may not have done to it (the admin's password, its
//! address and ports, firmware, a reset, a reboot) is tested here only.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use camstead_core::admin::{CameraTimePatch, DateFormat, HourFormat, NewCameraUser, UserLevel};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverFactory};
use camstead_core::network::{AddressMode, NetworkPatch, ServiceKind, ServicePatch};
use camstead_core::wifi::{Link, WifiBand, WifiSignal};
use camstead_reolink::ReolinkFactory;
use camstead_reolink::baichuan::codec::MAGIC;
use camstead_reolink::baichuan::crypto::{AesKey, bc_xor, md5_modern};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const NONCE: &str = "0-FAKENONCE00000000000";
const XML: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" ?>\n";

/// The fake camera's state.
struct Cam {
    https_port: u16,
    /// name → (password, level)
    users: Vec<(String, String, String)>,
    tokens: HashMap<String, String>,
    /// Its clock: the instant it holds, and its zone (Reolink's seconds
    /// west) and DST object.
    utc: DateTime<Utc>,
    time: Value,
    dst: Value,
    net_port: Value,
    local_link: Value,
    upnp: i64,
    /// Reolink's cloud connection (`P2p.enable`); its UID is made up.
    p2p: i64,
    /// What `SetP2p` was sent, raw.
    p2p_sets: Vec<Value>,
    /// Every command the HTTPS API was sent, in order (passwords left out).
    cmds: Vec<String>,
    modify_users: Vec<Value>,
    prepared: Option<String>,
    chunks: Vec<(String, Vec<u8>)>,
    reboots_http: u32,
    reboots_baichuan: u32,
    restores: u32,
    /// The HTTPS `Reboot` fails (the camera's web server is wedged).
    http_reboot_fails: bool,
    /// `SetLocalLink` closes the connection without an answer (the camera
    /// moved at once).
    link_drops: bool,
    check_answer: Value,
    /// `GetWifi`'s object as it keeps it (its password in clear: the
    /// camera answers it masked), and the networks around it with their
    /// passwords.
    wifi: Value,
    around: Vec<(String, String)>,
    /// What `TestWifi` and `SetWifi` were sent, raw.
    wifi_tests: Vec<Value>,
    wifi_sets: Vec<Value>,
    /// `SetWifi` closes the connection without an answer (it left at once).
    wifi_drops: bool,
    /// The camera has no Wi-Fi commands (`-9 not support`).
    no_wifi: bool,
}

type Shared = Arc<Mutex<Cam>>;

struct FakeCamera {
    bc_port: u16,
    cam: Shared,
}

fn now() -> DateTime<Utc> {
    // Summer in New York: DST is on there.
    DateTime::parse_from_rfc3339("2026-07-01T16:00:00Z").unwrap().with_timezone(&Utc)
}

impl FakeCamera {
    async fn start() -> Self {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let bc = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let https = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (bc_port, https_port) = (bc.local_addr().unwrap().port(), https.local_addr().unwrap().port());
        let cam = Arc::new(Mutex::new(Cam {
            https_port,
            // A reset camera: admin with no password.
            users: vec![("admin".into(), String::new(), "admin".into())],
            tokens: HashMap::new(),
            utc: now(),
            time: json!({"hourFmt": 0, "timeFmt": "DD/MM/YYYY", "timeZone": 28800}),
            dst: json!({"enable":0,"endHour":2,"endMin":0,"endMon":10,"endSec":0,"endWeek":5,"endWeekday":0,"offset":1,
                        "startHour":2,"startMin":0,"startMon":3,"startSec":0,"startWeek":2,"startWeekday":0}),
            net_port: json!({"httpEnable":0,"httpPort":80,"httpsEnable":1,"httpsPort":443,"mediaPort":9000,
                             "onvifEnable":0,"onvifPort":8000,"rtmpEnable":0,"rtmpPort":1935,"rtspEnable":1,"rtspPort":554}),
            local_link: json!({"activeLink":"LAN","dns":{"auto":1,"dns1":"10.0.0.1","dns2":"10.0.0.1"},"mac":"02:00:00:00:00:01",
                               "static":{"gateway":"10.0.0.1","ip":"10.0.0.7","mask":"255.255.255.0"},"type":"DHCP"}),
            upnp: 1,
            p2p: 1,
            p2p_sets: vec![],
            cmds: vec![],
            modify_users: vec![],
            prepared: None,
            chunks: vec![],
            reboots_http: 0,
            reboots_baichuan: 0,
            restores: 0,
            http_reboot_fails: false,
            link_drops: false,
            check_answer: json!({"newFirmware": 1}),
            // As the E1 Pro answers it (fw 3.1.0.4417), names made up.
            wifi: json!({"freq": 2, "freqPolicy": 1, "password": "old-network-pass", "protocol": 3, "ssid": "Home-5G"}),
            around: vec![
                ("Home-5G".into(), "old-network-pass".into()),
                ("Upstairs".into(), "upstairs-pass-1".into()),
                ("Cafe".into(), String::new()),
            ],
            wifi_tests: vec![],
            wifi_sets: vec![],
            wifi_drops: false,
            no_wifi: false,
        }));
        let c = Arc::clone(&cam);
        tokio::spawn(async move {
            while let Ok((stream, _)) = bc.accept().await {
                tokio::spawn(serve_baichuan(stream, Arc::clone(&c)));
            }
        });
        let acceptor = tls_acceptor();
        let c = Arc::clone(&cam);
        tokio::spawn(async move {
            while let Ok((stream, _)) = https.accept().await {
                let (acceptor, c) = (acceptor.clone(), Arc::clone(&c));
                tokio::spawn(async move {
                    if let Ok(tls) = acceptor.accept(stream).await {
                        serve_https(tls, &c).await;
                    }
                });
            }
        });
        Self { bc_port, cam }
    }

    fn factory(&self) -> ReolinkFactory {
        ReolinkFactory::with_baichuan_port(self.bc_port)
    }

    fn with<T>(&self, f: impl FnOnce(&mut Cam) -> T) -> T {
        f(&mut self.cam.lock().unwrap())
    }

    async fn connect(&self, user: &str, password: &str) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let req = ConnectRequest {
            host: "127.0.0.1".into(),
            username: user.into(),
            password: password.into(),
            options: json!({ "mainUrl": null, "subUrl": null, "channel": null }),
        };
        self.factory().connect(&req).await.map(|(d, _)| d)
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

// ------------------------------------------------------------- Baichuan

fn frame(cmd: u32, mess_id: u32, status: u16, xml: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&cmd.to_le_bytes());
    out.extend_from_slice(&(xml.len() as u32).to_le_bytes());
    out.extend_from_slice(&mess_id.to_le_bytes());
    out.extend_from_slice(&status.to_le_bytes());
    out.extend_from_slice(&[0x14, 0x64]);
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(xml);
    out
}

struct Msg {
    cmd: u32,
    mess_id: u32,
    legacy: bool,
    body: Vec<u8>,
}

async fn read_msg(rd: &mut (impl AsyncRead + Unpin)) -> Option<Msg> {
    let mut head = [0u8; 20];
    rd.read_exact(&mut head).await.ok()?;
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
        body: data[ext_len.min(len)..].to_vec(),
    })
}

fn text_of(xml: &str, tag: &str) -> Option<String> {
    let start = xml.find(&format!("<{tag}>"))? + tag.len() + 2;
    let end = xml[start..].find('<')? + start;
    Some(xml[start..end].trim().to_string())
}

/// Logs in a user whose hashes match one of the camera's, then answers its
/// port switches (cmd 37) and reboot (cmd 23).
async fn serve_baichuan(stream: tokio::net::TcpStream, cam: Shared) {
    let (mut rd, mut wr) = stream.into_split();
    let mut key: Option<AesKey> = None;
    while let Some(msg) = read_msg(&mut rd).await {
        let reply = if msg.cmd == 1 && msg.legacy {
            let xml =
                format!("{XML}<body>\n<Encryption version=\"1.1\">\n<type>md5</type>\n<nonce>{NONCE}</nonce>\n</Encryption>\n</body>\n");
            frame(1, msg.mess_id, 200, &bc_xor(xml.as_bytes(), 250))
        } else if msg.cmd == 1 {
            let login = String::from_utf8_lossy(&bc_xor(&msg.body, 250)).to_string();
            let (user, pass) = (text_of(&login, "userName"), text_of(&login, "password"));
            let found = cam
                .lock()
                .unwrap()
                .users
                .iter()
                .find(|(n, p, _)| Some(md5_modern(&format!("{n}{NONCE}"))) == user && Some(md5_modern(&format!("{p}{NONCE}"))) == pass)
                .map(|(_, p, _)| p.clone());
            match found {
                Some(password) => {
                    key = Some(AesKey::derive(NONCE, &password));
                    let xml = format!(
                        "{XML}<body>\n<DeviceInfo version=\"1.1\">\n<type>IPC</type>\n<channelNum>1</channelNum>\n</DeviceInfo>\n</body>\n"
                    );
                    frame(1, msg.mess_id, 200, &bc_xor(xml.as_bytes(), 250))
                }
                None => frame(1, msg.mess_id, 401, &[]),
            }
        } else if let Some(k) = &key {
            match msg.cmd {
                37 => {
                    let https = cam.lock().unwrap().https_port;
                    let xml = format!(
                        "{XML}<body><HttpsPort version=\"1.1\"><httpsPort>{https}</httpsPort><enable>1</enable></HttpsPort><RtspPort version=\"1.1\"><rtspPort>554</rtspPort><enable>1</enable></RtspPort></body>"
                    );
                    frame(37, msg.mess_id, 200, &k.encrypt(xml.as_bytes()))
                }
                23 => {
                    cam.lock().unwrap().reboots_baichuan += 1;
                    frame(23, msg.mess_id, 200, &[])
                }
                // The Wi-Fi signal in dBm (the E1 Pro said -29, 2026-10-17).
                115 => {
                    let xml = format!("{XML}<body><WifiSignal version=\"1.1\"><signal>-29</signal></WifiSignal></body>");
                    frame(115, msg.mess_id, 200, &k.encrypt(xml.as_bytes()))
                }
                other => frame(other, msg.mess_id, 400, &[]),
            }
        } else {
            frame(msg.cmd, msg.mess_id, 401, &[])
        };
        if wr.write_all(&reply).await.is_err() {
            return;
        }
    }
}

// ---------------------------------------------------------------- HTTPS

fn ok(cmd: &str, value: Value) -> Value {
    json!({ "cmd": cmd, "code": 0, "value": value })
}

fn err(cmd: &str, code: i64, detail: &str) -> Value {
    json!({ "cmd": cmd, "code": 1, "error": { "rspCode": code, "detail": detail } })
}

/// Its local time: the instant it holds in its zone (DST, when on, as
/// one hour all year: the tests run in July).
fn local(c: &Cam) -> chrono::NaiveDateTime {
    let west = c.time["timeZone"].as_i64().unwrap();
    let dst = if c.dst["enable"] == 1 {
        c.dst["offset"].as_i64().unwrap() * 3600
    } else {
        0
    };
    c.utc.naive_utc() - Duration::seconds(west) + Duration::seconds(dst)
}

fn answer(c: &mut Cam, cmd: &str, param: &Value, token: Option<&str>) -> Value {
    if cmd == "Login" {
        let (u, p) = (
            param["User"]["userName"].as_str().unwrap_or(""),
            param["User"]["password"].as_str().unwrap_or(""),
        );
        if !c.users.iter().any(|(n, pw, _)| n == u && pw == p) {
            return err(cmd, -7, "login failed");
        }
        let token = format!("tok-{u}-{}", c.tokens.len());
        c.tokens.insert(token.clone(), u.to_string());
        return ok(cmd, json!({ "Token": { "leaseTime": 3600, "name": token } }));
    }
    let Some(user) = token.and_then(|t| c.tokens.get(t)).cloned() else {
        return err(cmd, -6, "please login first");
    };
    c.cmds.push(cmd.to_string());
    if c.no_wifi && cmd.contains("Wifi") {
        return err(cmd, -9, "not support");
    }
    match cmd {
        "Logout" => ok(cmd, json!({ "rspCode": 200 })),
        "GetDevInfo" => ok(
            cmd,
            json!({ "DevInfo": { "channelNum": 1, "type": "IPC", "exactType": "IPC", "firmVer": "v3.1.0.4417_2412122130",
                "buildDay": "build 2412122130", "hardVer": "IPC_NT1NA45MP", "model": "E1 Pro", "name": "Fake", "serial": "FAKE0001",
                "pakSuffix": "pak,paks" } }),
        ),
        "GetAbility" => ok(
            cmd,
            json!({ "Ability": { "user": {"permit":6,"ver":1}, "time": {"permit":6,"ver":6}, "reboot": {"permit":1,"ver":1},
                "restore": {"permit":1,"ver":1}, "localLink": {"permit":6,"ver":1}, "upgrade": {"permit":1,"ver":2},
                "wifi": {"permit":6,"ver":1}, "wifiTest": {"permit":6,"ver":1},
                "abilityChn": [{ "snap": {"permit":6,"ver":1} }] } }),
        ),
        "GetEnc" => ok(
            cmd,
            json!({ "Enc": { "mainStream": {"size":"2880*1616","frameRate":20,"bitRate":3072}, "subStream": {"size":"896*512","frameRate":10,"bitRate":1024} } }),
        ),
        "GetUser" => {
            let list: Vec<Value> = c.users.iter().map(|(n, _, l)| json!({ "userName": n, "level": l })).collect();
            json!({ "cmd": cmd, "code": 0, "value": { "User": list },
                    "range": { "User": { "level": ["guest","admin"], "password": {"maxLen":31,"minLen":6}, "userName": {"maxLen":31,"minLen":1} } } })
        }
        "AddUser" => {
            let u = &param["User"];
            let name = u["userName"].as_str().unwrap_or("").to_string();
            if c.users.iter().any(|(n, ..)| n.eq_ignore_ascii_case(&name)) {
                return err(cmd, -27, "user exists");
            }
            c.users.push((
                name,
                u["password"].as_str().unwrap_or("").into(),
                u["level"].as_str().unwrap_or("guest").into(),
            ));
            ok(cmd, json!({ "rspCode": 200 }))
        }
        "ModifyUser" => {
            let u = &param["User"];
            // As the E1 Pro: `newPassword`, never `password`.
            let Some(new) = u["newPassword"].as_str().filter(|_| u.get("password").is_none()) else {
                return err(cmd, -4, "param error");
            };
            let name = u["userName"].as_str().unwrap_or("");
            // Someone else's needs an admin; one's own needs the old one when given.
            let level = c
                .users
                .iter()
                .find(|(n, ..)| *n == user)
                .map(|(_, _, l)| l.clone())
                .unwrap_or_default();
            let mut keys: Vec<&str> = u.as_object().unwrap().keys().map(String::as_str).collect();
            keys.sort();
            c.modify_users.push(json!(keys));
            let Some(target) = c.users.iter_mut().find(|(n, ..)| n == name) else {
                return err(cmd, -28, "no user");
            };
            if name != user && level != "admin" {
                return err(cmd, -26, "no permission");
            }
            if let Some(old) = u["oldPassword"].as_str()
                && old != target.1
            {
                return err(cmd, -7, "wrong password");
            }
            target.1 = new.to_string();
            ok(cmd, json!({ "rspCode": 200 }))
        }
        "DelUser" => {
            let name = param["User"]["userName"].as_str().unwrap_or("");
            c.users.retain(|(n, ..)| n != name);
            c.tokens.retain(|_, u| u != name);
            ok(cmd, json!({ "rspCode": 200 }))
        }
        "GetTime" => {
            let l = local(c);
            let mut t = c.time.clone();
            for (k, v) in [
                ("year", l.format("%Y").to_string()),
                ("mon", l.format("%m").to_string()),
                ("day", l.format("%d").to_string()),
                ("hour", l.format("%H").to_string()),
                ("min", l.format("%M").to_string()),
                ("sec", l.format("%S").to_string()),
            ] {
                t[k] = json!(v.parse::<u32>().unwrap());
            }
            t["isDst"] = json!(c.dst["enable"]);
            json!({ "cmd": cmd, "code": 0, "value": { "Time": t, "Dst": c.dst },
                    "range": { "Time": { "hourFmt": {"max":1,"min":0}, "timeFmt": ["MM/DD/YYYY","YYYY/MM/DD","DD/MM/YYYY"],
                                         "timeZone": {"max":43200,"min":-46800} },
                               "Dst": { "offset": {"max":2,"min":1} } } })
        }
        "GetNtp" => ok(
            cmd,
            json!({ "Ntp": { "enable": 1, "server": "pool.ntp.org", "port": 123, "interval": 1440 } }),
        ),
        "SetTime" => {
            let t = &param["Time"];
            let n = |k: &str| t[k].as_u64().unwrap() as u32;
            let fields = NaiveDate::from_ymd_opt(n("year") as i32, n("mon"), n("day"))
                .unwrap()
                .and_hms_opt(n("hour"), n("min"), n("sec"))
                .unwrap();
            // As the E1 Pro: the fields are read in the zone it had before
            // the write, and the instant is kept.
            let shift = local(c) - c.utc.naive_utc();
            c.utc = (fields - shift).and_utc();
            for k in ["timeZone", "hourFmt", "timeFmt"] {
                c.time[k] = t[k].clone();
            }
            if param["Dst"].is_object() {
                c.dst = param["Dst"].clone();
            }
            ok(cmd, json!({ "rspCode": 200 }))
        }
        "CheckFirmware" => ok(cmd, c.check_answer.clone()),
        "UpgradePrepare" => {
            c.prepared = param["fileName"].as_str().map(str::to_string);
            ok(cmd, json!({ "rspCode": 200 }))
        }
        "Reboot" if c.http_reboot_fails => err(cmd, -1, "busy"),
        "Reboot" => {
            c.reboots_http += 1;
            ok(cmd, json!({ "rspCode": 200 }))
        }
        "Restore" => {
            c.restores += 1;
            ok(cmd, json!({ "rspCode": 200 }))
        }
        "GetLocalLink" => ok(cmd, json!({ "LocalLink": c.local_link })),
        "GetNetPort" => ok(cmd, json!({ "NetPort": c.net_port })),
        "GetUpnp" => ok(cmd, json!({ "Upnp": { "enable": c.upnp } })),
        "GetP2p" => ok(cmd, json!({ "P2p": { "enable": c.p2p, "uid": "NOT-A-UID" } })),
        "SetP2p" => {
            c.p2p_sets.push(param.clone());
            c.p2p = param["P2p"]["enable"].as_i64().unwrap_or(1);
            ok(cmd, json!({ "rspCode": 200 }))
        }
        "SetNetPort" => {
            c.net_port = param["NetPort"].clone();
            ok(cmd, json!({ "rspCode": 200 }))
        }
        "SetUpnp" => {
            c.upnp = param["Upnp"]["enable"].as_i64().unwrap_or(1);
            ok(cmd, json!({ "rspCode": 200 }))
        }
        // The Wi-Fi (guide v8, 3.3.21 to 3.3.25; GetWifi as the E1 Pro's).
        "GetWifi" => {
            let mut w = c.wifi.clone();
            w["password"] = json!("***********");
            json!({ "cmd": cmd, "code": 0, "value": { "Wifi": w },
                    "range": { "Wifi": { "password": {"maxLen":127}, "ssid": {"maxLen":127} } } })
        }
        "GetWifiSignal" => ok(cmd, json!({ "wifiSignal": 4 })),
        "ScanWifi" => {
            let list: Vec<Value> = c
                .around
                .iter()
                .enumerate()
                .map(|(i, (ssid, pass))| json!({ "bencrypt": u8::from(!pass.is_empty()), "signal": 4 - i, "ssid": ssid }))
                .collect();
            ok(cmd, json!({ "Wifi": list }))
        }
        "TestWifi" | "SetWifi" => {
            let w = &param["Wifi"];
            let (ssid, pass) = (w["ssid"].as_str().unwrap_or(""), w["password"].as_str().unwrap_or(""));
            let joins = c.around.iter().any(|(s, p)| s == ssid && p == pass);
            if cmd == "TestWifi" {
                c.wifi_tests.push(param.clone());
                return if joins {
                    ok(cmd, json!({ "rspCode": 200 }))
                } else {
                    err(cmd, -100, "test failed")
                };
            }
            c.wifi_sets.push(param.clone());
            c.wifi["ssid"] = json!(ssid);
            c.wifi["password"] = json!(pass);
            ok(cmd, json!({ "rspCode": 200 }))
        }
        "SetLocalLink" => {
            let mut l = param["LocalLink"].clone();
            l["mac"] = c.local_link["mac"].clone();
            l["activeLink"] = c.local_link["activeLink"].clone();
            c.local_link = l;
            ok(cmd, json!({ "rspCode": 200 }))
        }
        _ => err(cmd, -9, "not support"),
    }
}

async fn serve_https(mut tls: tokio_rustls::server::TlsStream<tokio::net::TcpStream>, c: &Shared) {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 16384];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        match tls.read(&mut chunk).await {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let len: usize = head
        .lines()
        .find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().to_string()))
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    while buf.len() < head_end + len {
        match tls.read(&mut chunk).await {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
    let target = head.lines().next().unwrap_or("").split(' ').nth(1).unwrap_or("").to_string();
    let query: HashMap<String, String> = url::Url::parse(&format!("https://x{target}"))
        .map(|u| u.query_pairs().map(|(k, v)| (k.to_string(), v.to_string())).collect())
        .unwrap_or_default();
    let body = &buf[head_end..head_end + len];
    let reply = if query.get("cmd").map(String::as_str) == Some("Upgrade") {
        upgrade_chunk(c, &head, body, query.get("token").map(String::as_str))
    } else {
        let request: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
        let mut out = vec![];
        let mut drop_now = false;
        for r in request.as_array().cloned().unwrap_or_default() {
            let cmd = r["cmd"].as_str().unwrap_or("");
            let mut cam = c.lock().unwrap();
            if (cmd == "SetLocalLink" && cam.link_drops) || (cmd == "SetWifi" && cam.wifi_drops) {
                // It applies the change and drops the connection at once.
                answer(&mut cam, cmd, &r["param"], query.get("token").map(String::as_str));
                drop_now = true;
                break;
            }
            out.push(answer(&mut cam, cmd, &r["param"], query.get("token").map(String::as_str)));
        }
        if drop_now {
            let _ = tls.shutdown().await;
            return;
        }
        Value::Array(out)
    };
    let body = reply.to_string();
    let reply = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = tls.write_all(reply.as_bytes()).await;
    let _ = tls.shutdown().await;
}

/// One multipart chunk of `Upgrade`: its part's file name and bytes.
fn upgrade_chunk(c: &Shared, head: &str, body: &[u8], token: Option<&str>) -> Value {
    let mut cam = c.lock().unwrap();
    if token.is_none_or(|t| !cam.tokens.contains_key(t)) {
        return json!([err("Upgrade", -6, "please login first")]);
    }
    cam.cmds.push("Upgrade".into());
    let boundary = head
        .lines()
        .find_map(|l| {
            l.to_lowercase()
                .starts_with("content-type:")
                .then(|| l.split("boundary=").nth(1).map(str::trim))
        })
        .flatten()
        .unwrap_or("")
        .to_string();
    let text_end = body.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
    let part_head = String::from_utf8_lossy(&body[..text_end]).to_string();
    let name = part_head
        .split("filename=\"")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .unwrap_or("")
        .to_string();
    let tail = format!("\r\n--{boundary}--\r\n");
    let data = body[text_end..body.len() - tail.len()].to_vec();
    assert!(part_head.contains("name=\"upgrade-package\""), "{part_head}");
    cam.chunks.push((name, data));
    json!([ok("Upgrade", json!({ "rspCode": 200 }))])
}

// ---------------------------------------------------------------- tests

#[tokio::test]
async fn users_are_added_given_passwords_and_deleted_but_the_login_stays() {
    let cam = FakeCamera::start().await;
    let driver = cam.connect("admin", "").await.unwrap();
    let users = driver.camera_users().await.unwrap();
    assert_eq!(users.users.len(), 1);
    assert!(users.users[0].hub && users.users[0].level == UserLevel::Admin);

    let kid = NewCameraUser {
        name: "kid".into(),
        password: "first-pw1".into(),
        level: UserLevel::Guest,
    };
    let users = driver.add_camera_user(&kid).await.unwrap();
    assert_eq!(users.user("kid").map(|u| (u.level, u.hub)), Some((UserLevel::Guest, false)));
    // The same name twice, a short password: checked before the camera.
    assert!(matches!(driver.add_camera_user(&kid).await, Err(DriverError::InvalidSetting(_))));
    let short = NewCameraUser {
        name: "other".into(),
        password: "abc".into(),
        level: UserLevel::Guest,
    };
    assert!(matches!(driver.add_camera_user(&short).await, Err(DriverError::InvalidSetting(_))));

    // Another user's password: newPassword alone, from the admin's session.
    driver.set_camera_user_password("kid", "second-pw2").await.unwrap();
    assert_eq!(
        cam.with(|c| c.modify_users.last().cloned()),
        Some(json!(["newPassword", "userName"]))
    );
    assert!(matches!(cam.connect("kid", "first-pw1").await, Err(DriverError::AuthFailed)));
    let as_kid = cam.connect("kid", "second-pw2").await.unwrap();
    as_kid.close().await;
    // The login's own password never goes this way, nor is it deleted.
    assert!(matches!(
        driver.set_camera_user_password("admin", "whatever-1").await,
        Err(DriverError::InvalidSetting(_))
    ));
    assert!(matches!(
        driver.delete_camera_user("admin").await,
        Err(DriverError::InvalidSetting(_))
    ));
    let users = driver.delete_camera_user("kid").await.unwrap();
    assert!(users.user("kid").is_none());
    assert_eq!(cam.with(|c| c.users.len()), 1);
    driver.close().await;
}

#[tokio::test]
async fn the_login_changes_its_own_password_and_only_the_new_one_works() {
    let cam = FakeCamera::start().await;
    let req = |password: &str| ConnectRequest {
        host: "127.0.0.1".into(),
        username: "admin".into(),
        password: password.into(),
        options: json!({ "mainUrl": null, "subUrl": null, "channel": null }),
    };
    let factory = cam.factory();
    let (driver, _) = factory.connect(&req("")).await.unwrap();
    driver.change_login_password("Strong0Password1abcdefgh").await.unwrap();
    // Its old (empty) password went with it.
    assert_eq!(
        cam.with(|c| c.modify_users.last().cloned()),
        Some(json!(["newPassword", "oldPassword", "userName"]))
    );
    // The hub's check is a fresh login, not the session still open with the
    // old password (the factory shares one per device and login).
    let (shared, _) = factory.connect(&req("")).await.expect("the open session is shared");
    assert!(matches!(factory.check_login(&req("")).await, Err(DriverError::AuthFailed)));
    let info = factory.check_login(&req("Strong0Password1abcdefgh")).await.unwrap();
    assert_eq!(info.serial.as_deref(), Some("FAKE0001"));
    shared.close().await;
    driver.close().await;
    // Fresh logins over Baichuan and HTTPS: what the hub checks before it
    // keeps the new one.
    assert!(matches!(cam.connect("admin", "").await, Err(DriverError::AuthFailed)));
    let fresh = cam.connect("admin", "Strong0Password1abcdefgh").await.unwrap();
    assert_eq!(fresh.camera_users().await.unwrap().users.len(), 1);
    fresh.close().await;
}

#[tokio::test]
async fn a_new_zone_keeps_the_cameras_clock_right() {
    let cam = FakeCamera::start().await;
    let driver = cam.connect("admin", "").await.unwrap();
    let before = driver.camera_time().await.unwrap();
    assert_eq!(before.utc_offset_minutes, -480);
    assert_eq!(before.drift_at(now()), 0);
    let ny = CameraTimePatch {
        revision: before.revision.clone(),
        zone: Some("America/New_York".into()),
        utc_offset_minutes: None,
        dst: None,
        hour_format: Some(HourFormat::H12),
        date_format: Some(DateFormat::Mdy),
    }
    .resolve(&before, now())
    .unwrap();
    let after = driver.set_camera_time(&ny, now()).await.unwrap();
    assert_eq!(after.utc_offset_minutes, -300);
    assert!(after.dst.unwrap().enabled);
    assert_eq!(
        (after.hour_format, after.date_format),
        (Some(HourFormat::H12), Some(DateFormat::Mdy))
    );
    // 16:00 UTC in July is noon in New York, and the camera says so.
    assert_eq!(after.local_time.format("%H:%M").to_string(), "12:00");
    assert_eq!(after.drift_at(now()), 0);
    // A stale revision changes nothing.
    assert_eq!(driver.set_camera_time(&ny, now()).await, Err(DriverError::SettingChanged));
    driver.close().await;
}

#[tokio::test]
async fn firmware_is_checked_and_sent_in_chunks_after_prepare() {
    let cam = FakeCamera::start().await;
    let driver = cam.connect("admin", "").await.unwrap();
    let f = driver.firmware().await.unwrap();
    assert!(f.online_check && f.upload);
    assert_eq!(f.file_types, vec!["pak", "paks"]);
    assert_eq!(driver.check_firmware().await.unwrap(), (Some(true), None));
    cam.with(|c| c.check_answer = json!({"newFirmware": 0}));
    assert_eq!(driver.check_firmware().await.unwrap(), (Some(false), None));

    let file: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
    driver.install_firmware("fw.pak", Bytes::from(file.clone())).await.unwrap();
    let (prepared, chunks) = cam.with(|c| (c.prepared.clone(), c.chunks.clone()));
    assert_eq!(prepared.as_deref(), Some("fw.pak"));
    assert_eq!(chunks.len(), 3);
    let id = chunks[0].0.split('&').nth(1).unwrap().to_string();
    for (i, (name, _)) in chunks.iter().enumerate() {
        assert_eq!(name, &format!("fw.pak&{id}&{i}&100000"));
    }
    let joined: Vec<u8> = chunks.iter().flat_map(|(_, d)| d.clone()).collect();
    assert_eq!(joined, file);
    driver.close().await;
}

#[tokio::test]
async fn restart_tries_https_then_baichuan_and_reset_restores() {
    let cam = FakeCamera::start().await;
    let driver = cam.connect("admin", "").await.unwrap();
    driver.restart().await.unwrap();
    assert_eq!(cam.with(|c| (c.reboots_http, c.reboots_baichuan)), (1, 0));
    cam.with(|c| c.http_reboot_fails = true);
    driver.restart().await.unwrap();
    assert_eq!(cam.with(|c| (c.reboots_http, c.reboots_baichuan)), (1, 1));
    driver.factory_reset().await.unwrap();
    assert_eq!(cam.with(|c| c.restores), 1);
    driver.close().await;
}

#[tokio::test]
async fn network_writes_go_services_first_and_the_link_last() {
    let cam = FakeCamera::start().await;
    let driver = cam.connect("admin", "").await.unwrap();
    let current = driver.network().await.unwrap();
    assert_eq!(current.mode, AddressMode::Dhcp);
    assert_eq!(current.upnp, Some(true));
    // UPnP goes off; ONVIF on another port: no move, read back.
    let next = current
        .after(&NetworkPatch {
            revision: current.revision.clone(),
            mode: None,
            address: None,
            mask: None,
            gateway: None,
            dns_auto: None,
            dns_primary: None,
            dns_secondary: None,
            services: Some(vec![ServicePatch {
                kind: ServiceKind::Onvif,
                enabled: Some(true),
                port: Some(8001),
            }]),
            upnp: Some(false),
            p2p: None,
        })
        .unwrap();
    let after = driver.set_network(&current, &next).await.unwrap().expect("read back");
    assert_eq!(after.upnp, Some(false));
    assert_eq!(after.service(ServiceKind::Onvif).map(|s| (s.enabled, s.port)), Some((true, 8001)));
    let cmds = cam.with(|c| c.cmds.clone());
    let set: Vec<&String> = cmds.iter().filter(|c| c.starts_with("Set")).collect();
    assert_eq!(set, ["SetNetPort", "SetUpnp"]);
    // A fixed address: the link last; the camera drops the connection as it
    // moves, and the driver says it can't read it there.
    cam.with(|c| c.link_drops = true);
    let fixed = after
        .after(&NetworkPatch {
            revision: after.revision.clone(),
            mode: Some(AddressMode::Static),
            address: Some("10.0.0.60".into()),
            mask: None,
            gateway: None,
            dns_auto: Some(false),
            dns_primary: None,
            dns_secondary: None,
            services: None,
            upnp: None,
            p2p: None,
        })
        .unwrap();
    assert_eq!(driver.set_network(&after, &fixed).await.unwrap(), None);
    assert_eq!(cam.with(|c| c.local_link["static"]["ip"].clone()), json!("10.0.0.60"));
    assert_eq!(cam.with(|c| c.local_link["type"].clone()), json!("Static"));
    // A stale read is refused before anything is written.
    assert_eq!(driver.set_network(&current, &next).await, Err(DriverError::SettingChanged));
    driver.close().await;
}

// The maker's cloud connection (2026-10-17, ADR 0043).
#[tokio::test]
async fn the_cloud_connection_goes_off_alone_and_is_read_back() {
    let cam = FakeCamera::start().await;
    let driver = cam.connect("admin", "").await.unwrap();
    let current = driver.network().await.unwrap();
    assert_eq!(current.p2p, Some(true));
    let patch = |s: &camstead_core::network::NetworkSettings, on: bool| NetworkPatch {
        revision: s.revision.clone(),
        mode: None,
        address: None,
        mask: None,
        gateway: None,
        dns_auto: None,
        dns_primary: None,
        dns_secondary: None,
        services: None,
        upnp: None,
        p2p: Some(on),
    };
    let off = current.after(&patch(&current, false)).unwrap();
    let after = driver.set_network(&current, &off).await.unwrap().expect("read back");
    assert_eq!(after.p2p, Some(false));
    // Only the switch went out: no UID, nothing else set.
    assert_eq!(cam.with(|c| c.p2p_sets.clone()), vec![json!({ "P2p": { "enable": 0 } })]);
    let cmds = cam.with(|c| c.cmds.clone());
    let set: Vec<&String> = cmds.iter().filter(|c| c.starts_with("Set")).collect();
    assert_eq!(set, ["SetP2p"]);
    // The UID never reaches the API type.
    assert!(!serde_json::to_string(&after).unwrap().contains("NOT-A-UID"));
    // Back on, if the owner wants it.
    let on = after.after(&patch(&after, true)).unwrap();
    assert_eq!(driver.set_network(&after, &on).await.unwrap().and_then(|n| n.p2p), Some(true));
    driver.close().await;
}

// The camera's Wi-Fi (2026-10-18, ADR 0045).

static LINES: Mutex<Vec<u8>> = Mutex::new(Vec::new());

struct LogSink;

impl std::io::Write for LogSink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        LINES.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Every log line of this test binary, every crate (reqwest, hyper, rustls
/// too), every level, from every thread: the process's own subscriber (a
/// scoped one misses events whose callsite another test thread cached).
fn logs() -> &'static Mutex<Vec<u8>> {
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    let lines = &LINES;
    INSTALLED.call_once(|| {
        let _ = tracing::subscriber::set_global_default(
            tracing_subscriber::fmt()
                .with_max_level(tracing::Level::TRACE)
                .with_ansi(false)
                .with_writer(|| LogSink)
                .finish(),
        );
    });
    lines
}

#[tokio::test]
async fn wifi_is_read_scanned_tested_and_switched_and_the_password_never_logged() {
    let lines = logs();
    let cam = FakeCamera::start().await;
    // On Wi-Fi, as the E1 Pro says it (`activeLink` "Wifi").
    cam.with(|c| c.local_link["activeLink"] = json!("Wifi"));
    let driver = cam.connect("admin", "").await.unwrap();
    let w = driver.camera_wifi().await.unwrap();
    assert_eq!(
        (w.ssid.as_str(), w.link, w.band),
        ("Home-5G", Some(Link::Wifi), Some(WifiBand::Ghz5))
    );
    // Its level from HTTPS, its dBm from Baichuan.
    assert_eq!(
        w.signal,
        Some(WifiSignal {
            bars: 4,
            raw: 4,
            dbm: Some(-29)
        })
    );
    assert!(w.can_test && w.can_scan);
    // The masked password never reaches the API type.
    assert!(!serde_json::to_string(&w).unwrap().contains('*'));

    let seen = driver.scan_wifi().await.unwrap();
    let names: Vec<(&str, u8, bool)> = seen.networks.iter().map(|n| (n.ssid.as_str(), n.bars, n.secured)).collect();
    assert_eq!(names, [("Home-5G", 4, true), ("Upstairs", 3, true), ("Cafe", 2, false)]);

    // Its own test: a wrong password can't join, and nothing changes.
    assert!(!driver.test_wifi("Upstairs", "wrong-pass-123").await.unwrap());
    assert!(driver.test_wifi("Upstairs", "upstairs-pass-1").await.unwrap());
    assert!(driver.test_wifi("Cafe", "").await.unwrap());
    assert_eq!(cam.with(|c| (c.wifi["ssid"].clone(), c.wifi_sets.len())), (json!("Home-5G"), 0));
    assert_eq!(
        cam.with(|c| c.wifi_tests[1].clone()),
        json!({ "Wifi": { "ssid": "Upstairs", "password": "upstairs-pass-1" } })
    );

    driver.set_camera_wifi("Upstairs", "upstairs-pass-1").await.unwrap();
    assert_eq!(
        cam.with(|c| c.wifi_sets.clone()),
        vec![json!({ "Wifi": { "ssid": "Upstairs", "password": "upstairs-pass-1" } })]
    );
    let after = driver.camera_wifi().await.unwrap();
    assert_eq!(after.ssid, "Upstairs");
    assert_ne!(after.revision, w.revision);

    // It left at once and never answered: maybe switched.
    cam.with(|c| c.wifi_drops = true);
    assert!(matches!(
        driver.set_camera_wifi("Home-5G", "old-network-pass").await,
        Err(DriverError::Offline(_))
    ));
    driver.close().await;
    let logged = String::from_utf8_lossy(&lines.lock().unwrap()).into_owned();
    assert!(logged.contains("camera Wi-Fi written"), "nothing captured");
    for secret in ["upstairs-pass-1", "wrong-pass-123", "old-network-pass", "Upstairs"] {
        assert!(!logged.contains(secret), "{secret} logged");
    }
}

#[tokio::test]
async fn a_camera_without_wifi_commands_says_unsupported() {
    let cam = FakeCamera::start().await;
    cam.with(|c| c.no_wifi = true);
    let driver = cam.connect("admin", "").await.unwrap();
    assert!(matches!(driver.camera_wifi().await, Err(DriverError::Unsupported(_))));
    assert!(matches!(driver.scan_wifi().await, Err(DriverError::Unsupported(_))));
    assert!(matches!(
        driver.test_wifi("Home", "a-password-1").await,
        Err(DriverError::Unsupported(_))
    ));
    assert!(matches!(
        driver.set_camera_wifi("Home", "a-password-1").await,
        Err(DriverError::Unsupported(_))
    ));
    driver.close().await;
}
