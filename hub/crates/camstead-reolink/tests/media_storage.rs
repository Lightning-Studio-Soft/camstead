//! The camera's card, sounds and picture (2026-10-17) against a fake
//! Reolink camera that keeps state: an HTTPS API with a card, recording
//! settings, audio settings, chimes, an encoder with the E1 Pro's modes,
//! the picture and the image processor, and a Baichuan server for the
//! login and the chimes' tunes (486 / 487).
//!
//! **The format is tested here only**: never on the owner's card. Every
//! test also checks that nothing that plays a sound was sent
//! (`AudioAlarmPlay`, `QuickReplyPlay`, a chime's `DingDongOpt` option 4).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use camstead_core::api::Detection;
use camstead_core::card::{CardPatch, CardState, FormatRequest};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverFactory};
use camstead_core::settings::SettingPatch;
use camstead_core::sounds::{ChimePatch, ChimeTune, SoundsPatch, Tune, VolumeKind};
use camstead_reolink::ReolinkFactory;
use camstead_reolink::baichuan::codec::MAGIC;
use camstead_reolink::baichuan::crypto::{AesKey, bc_xor, md5_modern};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const NONCE: &str = "0-FAKENONCE00000000000";
const XML: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" ?>\n";

/// One chime's state: (volume, led, name) and its tunes by type
/// (switch, music).
#[derive(Clone)]
struct FakeChime {
    id: i64,
    online: bool,
    volume: i64,
    led: i64,
    name: String,
    types: BTreeMap<String, (i64, i64)>,
}

struct Cam {
    https_port: u16,
    doorbell: bool,
    hdd: Value,
    rec: Value,
    audio: Value,
    audio_range: Value,
    chimes: Vec<FakeChime>,
    enc: Value,
    image: Value,
    isp: Value,
    /// Commands sent over HTTPS, with their params.
    cmds: Vec<(String, Value)>,
    /// Baichuan commands after the login.
    bc_cmds: Vec<u32>,
    /// A format fills nothing back in: the card answers as empty after it.
    formats: Vec<Value>,
}

type Shared = Arc<Mutex<Cam>>;

fn e1_enc_range() -> Value {
    let sub = json!({"bitRate":[128,256,384,512,768,1024,1228],"default":{"bitRate":1024,"frameRate":10,"gop":4},"frameRate":[15,10,7,4],"gop":{"max":4,"min":1},"height":512,"profile":["Base","Main","High"],"size":"896*512","width":896});
    json!([
        {"audio":"boolean","chnBit":1,"mainStream":{"bitRate":[2048,3072,4096,5120],"default":{"bitRate":3072,"frameRate":20,"gop":2},"frameRate":[20,18,16,15,12,10,8,6,4,2],"gop":{"max":2,"min":1},"height":1616,"profile":["Base","Main","High"],"size":"2880*1616","vType":"h264","width":2880},"subStream":sub},
        {"audio":"boolean","chnBit":1,"mainStream":{"bitRate":[2048,3072,4096],"default":{"bitRate":3072,"frameRate":20,"gop":2},"frameRate":[25,22,20,18,16,15,12,10,8,6,4,2],"gop":{"max":2,"min":1},"height":1440,"profile":["Base","Main","High"],"size":"2560*1440","vType":"h264","width":2560},"subStream":sub},
        {"audio":"boolean","chnBit":1,"mainStream":{"bitRate":[1024,1536,2048,2560,3072,4096],"default":{"bitRate":2560,"frameRate":15,"gop":2},"frameRate":[20,18,16,15,12,10,8,6,4,2],"gop":{"max":2,"min":1},"height":1296,"profile":["Base","Main","High"],"size":"2304*1296","vType":"h264","width":2304},"subStream":sub}
    ])
}

struct FakeCamera {
    bc_port: u16,
    cam: Shared,
}

impl FakeCamera {
    async fn start(doorbell: bool) -> Self {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let bc = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let https = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (bc_port, https_port) = (bc.local_addr().unwrap().port(), https.local_addr().unwrap().port());
        let week = "1".repeat(168);
        let cam = Arc::new(Mutex::new(Cam {
            https_port,
            doorbell,
            hdd: json!([{"capacity":488095,"format":1,"mount":1,"number":0,"size":304570,"storageType":2}]),
            rec: json!({"bSmartRec":0,"enable":1,"overwrite":1,"packTime":"","postRec":"15 Seconds","preRec":1,
                        "schedule":{"table":{"MD":week,"AI_PEOPLE":week,"TIMING":"0".repeat(168)}}}),
            audio: if doorbell {
                json!({"volume":90,"talkAndReplyVolume":80,"visitorVolume":70,"visitorLoudspeaker":1})
            } else {
                json!({"volume":90})
            },
            audio_range: json!({"volume":{"max":100,"min":0}}),
            chimes: if doorbell {
                vec![
                    FakeChime {
                        id: 3,
                        online: true,
                        volume: 3,
                        led: 1,
                        name: "Hall".into(),
                        types: BTreeMap::from([("visitor".into(), (1, 2)), ("md".into(), (0, 4)), ("people".into(), (1, 8))]),
                    },
                    FakeChime {
                        id: 5,
                        online: false,
                        volume: 2,
                        led: 0,
                        name: "Kitchen".into(),
                        types: BTreeMap::new(),
                    },
                ]
            } else {
                vec![]
            },
            enc: json!({"audio":1,"channel":0,
                "mainStream":{"bitRate":4096,"frameRate":20,"gop":2,"height":1616,"profile":"High","size":"2880*1616","width":2880},
                "subStream":{"bitRate":1024,"frameRate":10,"gop":4,"height":512,"profile":"High","size":"896*512","width":896}}),
            image: json!({"bright":128,"channel":0,"contrast":128,"hue":128,"saturation":128,"sharpen":128}),
            isp: json!({"antiFlicker":"Off","backLight":"Off","blc":128,"drc":128,"channel":0,"constantFrameRate":0,"dayNight":"Auto",
                        "dayNightThreshold":50,"exposure":"Auto","gain":{"max":62,"min":1},"shutter":{"max":125,"min":0},"whiteBalance":"Auto",
                        "redGain":128,"blueGain":128,"mirroring":0,"rotation":0,"nr3d":1,"hdr":0,"encType":"CBR",
                        "bd_day":{"bright":128,"dark":128,"mode":"Auto"}}),
            cmds: vec![],
            bc_cmds: vec![],
            formats: vec![],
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

    async fn connect(&self) -> Arc<dyn CameraDriver> {
        let req = ConnectRequest {
            host: "127.0.0.1".into(),
            username: "admin".into(),
            password: String::new(),
            options: json!({ "mainUrl": null, "subUrl": null, "channel": null }),
        };
        ReolinkFactory::with_baichuan_port(self.bc_port).connect(&req).await.unwrap().0
    }

    fn with<T>(&self, f: impl FnOnce(&mut Cam) -> T) -> T {
        f(&mut self.cam.lock().unwrap())
    }

    fn sent(&self, cmd: &str) -> Vec<Value> {
        self.with(|c| c.cmds.iter().filter(|(n, _)| n == cmd).map(|(_, p)| p.clone()).collect())
    }

    /// Nothing that makes a sound reached the camera.
    fn silent(&self) {
        self.with(|c| {
            for (cmd, param) in &c.cmds {
                assert!(cmd != "AudioAlarmPlay" && cmd != "QuickReplyPlay", "{cmd} was sent");
                assert!(!(cmd == "DingDongOpt" && param["DingDong"]["option"] == 4), "a chime was rung");
            }
            assert!(!c.bc_cmds.contains(&263), "the siren was sounded");
        });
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

/// `GetDingDongCfg`'s XML: each online chime's tunes by type.
fn ding_dong_cfg(c: &Cam) -> String {
    let mut xml = format!("{XML}<body>\n<dingdongCfg version=\"1.1\">\n");
    for ch in c.chimes.iter().filter(|ch| ch.online) {
        xml.push_str(&format!("<deviceCfg>\n<id>{}</id>\n<version>v1.0</version>\n", ch.id));
        for (t, (on, music)) in &ch.types {
            xml.push_str(&format!(
                "<alarminCfg>\n<type>{t}</type>\n<valid>{on}</valid>\n<musicId>{music}</musicId>\n</alarminCfg>\n"
            ));
        }
        xml.push_str("</deviceCfg>\n");
    }
    xml.push_str("</dingdongCfg>\n</body>\n");
    xml
}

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
            let ok = text_of(&login, "userName") == Some(md5_modern(&format!("admin{NONCE}")))
                && text_of(&login, "password") == Some(md5_modern(NONCE));
            if ok {
                key = Some(AesKey::derive(NONCE, ""));
                let xml = format!(
                    "{XML}<body>\n<DeviceInfo version=\"1.1\">\n<type>IPC</type>\n<channelNum>1</channelNum>\n</DeviceInfo>\n</body>\n"
                );
                frame(1, msg.mess_id, 200, &bc_xor(xml.as_bytes(), 250))
            } else {
                frame(1, msg.mess_id, 401, &[])
            }
        } else if let Some(k) = &key {
            cam.lock().unwrap().bc_cmds.push(msg.cmd);
            match msg.cmd {
                37 => {
                    let https = cam.lock().unwrap().https_port;
                    let xml = format!(
                        "{XML}<body><HttpsPort version=\"1.1\"><httpsPort>{https}</httpsPort><enable>1</enable></HttpsPort><RtspPort version=\"1.1\"><rtspPort>554</rtspPort><enable>1</enable></RtspPort></body>"
                    );
                    frame(37, msg.mess_id, 200, &k.encrypt(xml.as_bytes()))
                }
                486 => {
                    let xml = ding_dong_cfg(&cam.lock().unwrap());
                    frame(486, msg.mess_id, 200, &k.encrypt(xml.as_bytes()))
                }
                487 => {
                    let body = String::from_utf8_lossy(&k.decrypt(&msg.body)).to_string();
                    let (id, t) = (text_of(&body, "id"), text_of(&body, "type"));
                    let (on, music) = (text_of(&body, "valid"), text_of(&body, "musicId"));
                    let mut c = cam.lock().unwrap();
                    if let (Some(id), Some(t), Some(on), Some(music)) = (id, t, on, music)
                        && let Some(ch) = c.chimes.iter_mut().find(|ch| ch.id.to_string() == id)
                    {
                        ch.types.insert(t, (on.parse().unwrap(), music.parse().unwrap()));
                    }
                    frame(487, msg.mess_id, 200, &[])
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

fn ranged(cmd: &str, value: Value, range: Value) -> Value {
    json!({ "cmd": cmd, "code": 0, "value": value, "range": range })
}

fn err(cmd: &str, code: i64, detail: &str) -> Value {
    json!({ "cmd": cmd, "code": 1, "error": { "rspCode": code, "detail": detail } })
}

fn answer(c: &mut Cam, cmd: &str, param: &Value) -> Value {
    if cmd == "Login" {
        return ok(cmd, json!({ "Token": { "leaseTime": 3600, "name": "tok" } }));
    }
    c.cmds.push((cmd.to_string(), param.clone()));
    let done = |cmd: &str| ok(cmd, json!({ "rspCode": 200 }));
    match cmd {
        "Logout" => done(cmd),
        "GetDevInfo" => ok(
            cmd,
            json!({ "DevInfo": { "channelNum": 1, "type": "IPC", "firmVer": "v3.1.0.4417", "model": if c.doorbell { "Video Doorbell WiFi" } else { "E1 Pro" },
                                 "name": "Fake", "serial": "FAKE0001" } }),
        ),
        "GetAbility" => ok(
            cmd,
            json!({ "Ability": { "sdCard": {"permit":6,"ver":1},
                "abilityChn": [{ "snap": {"permit":6,"ver":1}, "supportAoAdjust": {"permit":6,"ver":1}, "supportGop": {"permit":6,"ver":1},
                                 "ispBright": {"permit":6,"ver":1}, "ispContrast": {"permit":6,"ver":1}, "ispSatruation": {"permit":6,"ver":1},
                                 "ispSharpen": {"permit":6,"ver":1}, "ispHue": {"permit":0,"ver":0} }] } }),
        ),
        "GetAiState" => ok(cmd, json!({ "visitor": { "support": i64::from(c.doorbell), "alarm_state": 0 } })),
        "GetHddInfo" => ok(cmd, json!({ "HddInfo": c.hdd })),
        "GetRecV20" => ranged(
            cmd,
            json!({ "Rec": c.rec }),
            json!({ "Rec": { "enable": "boolean", "overwrite": "boolean", "preRec": "boolean", "postRec": ["15 Seconds","30 Seconds","1 Minute"] } }),
        ),
        "SetRecV20" => {
            c.rec = param["Rec"].clone();
            done(cmd)
        }
        "Format" => {
            c.formats.push(param.clone());
            for d in c.hdd.as_array_mut().unwrap() {
                d["format"] = json!(1);
                d["mount"] = json!(1);
                d["size"] = d["capacity"].clone();
            }
            done(cmd)
        }
        "GetAudioCfg" => ranged(cmd, json!({ "AudioCfg": c.audio }), json!({ "AudioCfg": c.audio_range })),
        "SetAudioCfg" => {
            let mut a = param["AudioCfg"].clone();
            a.as_object_mut().unwrap().remove("channel");
            c.audio = a;
            done(cmd)
        }
        "GetDingDongList" if c.doorbell => {
            let list: Vec<Value> = c
                .chimes
                .iter()
                .map(|ch| json!({ "deviceId": ch.id, "deviceName": ch.name, "netState": if ch.online { 2 } else { 0 } }))
                .collect();
            ok(cmd, json!({ "DingDongList": { "pairedlist": list } }))
        }
        "DingDongOpt" => {
            let p = &param["DingDong"];
            let Some(ch) = c.chimes.iter_mut().find(|ch| Some(ch.id) == p["id"].as_i64()) else {
                return err(cmd, -1, "no chime");
            };
            match p["option"].as_i64() {
                Some(2) => ok(
                    cmd,
                    json!({ "DingDong": { "name": ch.name, "volLevel": ch.volume, "ledState": ch.led } }),
                ),
                Some(3) => {
                    ch.volume = p["volLevel"].as_i64().unwrap();
                    ch.led = p["ledState"].as_i64().unwrap();
                    done(cmd)
                }
                _ => err(cmd, -4, "param error"),
            }
        }
        "GetEnc" => ranged(cmd, json!({ "Enc": c.enc }), json!({ "Enc": e1_enc_range() })),
        "SetEnc" => {
            c.enc = param["Enc"].clone();
            done(cmd)
        }
        "GetImage" => ranged(
            cmd,
            json!({ "Image": c.image }),
            json!({ "Image": { "bright": {"max":255,"min":0}, "contrast": {"max":255,"min":0}, "hue": {"max":255,"min":0},
                               "saturation": {"max":255,"min":0}, "sharpen": {"max":255,"min":0} } }),
        ),
        "SetImage" => {
            c.image = param["Image"].clone();
            done(cmd)
        }
        "GetIsp" => ranged(
            cmd,
            json!({ "Isp": c.isp }),
            json!({ "Isp": { "antiFlicker": ["Other","50HZ","60HZ","Off"], "backLight": ["Off","BackLightControl","DynamicRangeControl"],
                             "blc": {"max":255,"min":0}, "drc": {"max":255,"min":0}, "constantFrameRate": [0,1],
                             "dayNight": ["Auto","Color","Black&White"], "dayNightThreshold": {"max":100,"min":0},
                             "exposure": ["Auto","LowNoise","Anti-Smearing","Manual"], "gain": {"max":100,"min":1}, "shutter": {"max":125,"min":0},
                             "whiteBalance": ["Auto","Manual"], "redGain": {"max":255,"min":0}, "blueGain": {"max":255,"min":0},
                             "mirroring": "boolean", "rotation": "boolean", "nr3d": "boolean" } }),
        ),
        "SetIsp" => {
            c.isp = param["Isp"].clone();
            done(cmd)
        }
        "GetOsd" => ok(cmd, json!({ "Osd": {} })),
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
    let request: Value = serde_json::from_slice(&buf[head_end..head_end + len]).unwrap_or(Value::Null);
    let mut out = vec![];
    for r in request.as_array().cloned().unwrap_or_default() {
        let cmd = r["cmd"].as_str().unwrap_or("");
        out.push(answer(&mut c.lock().unwrap(), cmd, &r["param"]));
    }
    let body = Value::Array(out).to_string();
    let reply = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = tls.write_all(reply.as_bytes()).await;
    let _ = tls.shutdown().await;
}

// ---------------------------------------------------------------- tests

#[tokio::test]
async fn the_card_reads_and_overwrite_changes_alone() {
    let cam = FakeCamera::start(false).await;
    let driver = cam.connect().await;
    let card = driver.camera_card().await.unwrap();
    assert_eq!(card.state, CardState::Ready);
    assert_eq!(
        (card.capacity_mib, card.free_mib, card.overwrite),
        (Some(488_095), Some(304_570), Some(true))
    );
    let before = cam.with(|c| c.rec.clone());
    let off = driver
        .set_camera_card(&CardPatch {
            revision: card.revision.clone(),
            overwrite: Some(false),
        })
        .await
        .unwrap();
    assert_eq!(off.overwrite, Some(false));
    // Only `overwrite` changed: the schedule and the rest as they were.
    let after = cam.with(|c| c.rec.clone());
    let mut expected = before.clone();
    expected["overwrite"] = json!(0);
    expected["schedule"]["channel"] = json!(0);
    assert_eq!(after, expected);
    // A stale revision changes nothing.
    let n = cam.sent("SetRecV20").len();
    let stale = driver
        .set_camera_card(&CardPatch {
            revision: card.revision,
            overwrite: Some(true),
        })
        .await;
    assert_eq!(stale, Err(DriverError::SettingChanged));
    assert_eq!(cam.sent("SetRecV20").len(), n);
    cam.silent();
}

#[tokio::test]
async fn a_format_needs_the_card_the_owner_saw_and_names_its_disk() {
    let cam = FakeCamera::start(false).await;
    let driver = cam.connect().await;
    let card = driver.camera_card().await.unwrap();
    // Another card went in meanwhile (another size): refused, nothing sent.
    cam.with(|c| c.hdd = json!([{"capacity":30436,"format":0,"mount":0,"number":0,"size":0,"storageType":2}]));
    let refused = driver
        .format_card(&FormatRequest {
            revision: card.revision.clone(),
        })
        .await;
    assert_eq!(refused, Err(DriverError::SettingChanged));
    assert!(cam.sent("Format").is_empty());
    // The new card, as the owner sees it now: unformatted.
    let fresh = driver.camera_card().await.unwrap();
    assert_eq!(fresh.state, CardState::Unformatted);
    let done = driver.format_card(&FormatRequest { revision: fresh.revision }).await.unwrap();
    assert_eq!(cam.sent("Format"), vec![json!({ "HddInfo": { "id": [0] } })]);
    assert_eq!(done.state, CardState::Ready);
    assert_eq!(done.free_mib, Some(30_436));
    // No card: nothing to format.
    cam.with(|c| c.hdd = json!([]));
    let none = driver.camera_card().await.unwrap();
    assert_eq!(none.state, CardState::None);
    assert!(matches!(
        driver.format_card(&FormatRequest { revision: none.revision }).await,
        Err(DriverError::Unsupported(_))
    ));
    assert_eq!(cam.sent("Format").len(), 1);
    cam.silent();
}

#[tokio::test]
async fn the_e1_pro_s_speaker_volume_changes_without_a_sound() {
    let cam = FakeCamera::start(false).await;
    let driver = cam.connect().await;
    let sounds = driver.sounds().await.unwrap();
    assert_eq!(sounds.volumes.len(), 1);
    assert_eq!(sounds.volume(VolumeKind::Speaker).unwrap().value, 90);
    assert!(sounds.doorbell_button.is_none() && sounds.chimes.is_empty() && sounds.tunes.is_empty());
    let after = driver
        .set_sounds(&SoundsPatch {
            revision: sounds.revision.clone(),
            volumes: Some(BTreeMap::from([(VolumeKind::Speaker, 55)])),
            doorbell_button: None,
            tunes: None,
            chimes: None,
        })
        .await
        .unwrap();
    assert_eq!(after.volume(VolumeKind::Speaker).unwrap().value, 55);
    assert_eq!(cam.sent("SetAudioCfg"), vec![json!({ "AudioCfg": { "volume": 55, "channel": 0 } })]);
    // A level it hasn't got is refused before anything is sent.
    let talk = driver
        .set_sounds(&SoundsPatch {
            revision: after.revision,
            volumes: Some(BTreeMap::from([(VolumeKind::Talk, 10)])),
            doorbell_button: None,
            tunes: None,
            chimes: None,
        })
        .await;
    assert!(matches!(talk, Err(DriverError::Unsupported(_))));
    assert_eq!(cam.sent("SetAudioCfg").len(), 1);
    cam.silent();
}

#[tokio::test]
async fn a_doorbell_s_levels_button_and_chimes_change_silently() {
    let cam = FakeCamera::start(true).await;
    let driver = cam.connect().await;
    let sounds = driver.sounds().await.unwrap();
    let kinds: Vec<VolumeKind> = sounds.volumes.iter().map(|v| v.kind).collect();
    assert_eq!(kinds, [VolumeKind::Speaker, VolumeKind::Talk, VolumeKind::Doorbell]);
    assert_eq!(sounds.doorbell_button, Some(true));
    assert_eq!(sounds.chimes.len(), 2);
    let hall = sounds.chime(3).unwrap();
    assert!(hall.online && hall.led == Some(true));
    assert_eq!(hall.volume.map(|l| (l.value, l.max)), Some((3, 4)));
    assert_eq!(
        hall.tunes,
        vec![
            ChimeTune {
                kind: Detection::Motion,
                tune: None
            },
            ChimeTune {
                kind: Detection::Person,
                tune: Some(Tune::Moonlight)
            },
            ChimeTune {
                kind: Detection::Visitor,
                tune: Some(Tune::Pianokey)
            },
        ]
    );
    // An offline chime is listed, with nothing to change.
    let kitchen = sounds.chime(5).unwrap();
    assert!(!kitchen.online && kitchen.volume.is_none());

    let patch = SoundsPatch {
        revision: sounds.revision.clone(),
        volumes: Some(BTreeMap::from([(VolumeKind::Talk, 60), (VolumeKind::Doorbell, 40)])),
        doorbell_button: Some(false),
        tunes: None,
        chimes: Some(vec![ChimePatch {
            id: 3,
            volume: Some(1),
            led: None,
            tunes: Some(vec![
                ChimeTune {
                    kind: Detection::Motion,
                    tune: Some(Tune::Loop),
                },
                ChimeTune {
                    kind: Detection::Visitor,
                    tune: None,
                },
            ]),
        }]),
    };
    let after = driver.set_sounds(&patch).await.unwrap();
    assert!(after.shows(&patch));
    // The camera's AudioCfg, whole, with the two levels and the button changed.
    assert_eq!(
        cam.sent("SetAudioCfg"),
        vec![json!({ "AudioCfg": { "volume": 90, "talkAndReplyVolume": 60, "visitorVolume": 40, "visitorLoudspeaker": 0, "channel": 0 } })]
    );
    // Volume and light together (option 3), the light as it was.
    let opts: Vec<Value> = cam
        .sent("DingDongOpt")
        .into_iter()
        .filter(|p| p["DingDong"]["option"] == 3)
        .collect();
    assert_eq!(opts.len(), 1);
    assert_eq!(
        (opts[0]["DingDong"]["volLevel"].clone(), opts[0]["DingDong"]["ledState"].clone()),
        (json!(1), json!(1))
    );
    // Motion's tune switched on as loop; the doorbell's off, keeping its tune.
    cam.with(|c| {
        let hall = &c.chimes[0];
        assert_eq!(hall.types["md"], (1, 3));
        assert_eq!(hall.types["visitor"], (0, 2));
        assert_eq!(hall.types["people"], (1, 8));
        assert_eq!(c.bc_cmds.iter().filter(|n| **n == 487).count(), 2);
    });
    // An offline chime can't change.
    let offline = driver
        .set_sounds(&SoundsPatch {
            revision: after.revision,
            volumes: None,
            doorbell_button: None,
            tunes: None,
            chimes: Some(vec![ChimePatch {
                id: 5,
                volume: Some(2),
                led: None,
                tunes: None,
            }]),
        })
        .await;
    assert!(matches!(offline, Err(DriverError::InvalidSetting(_))));
    cam.silent();
}

#[tokio::test]
async fn a_new_resolution_is_written_with_its_own_ranges() {
    let cam = FakeCamera::start(false).await;
    let driver = cam.connect().await;
    let display = driver.settings("display").await.unwrap();
    let ids: Vec<&str> = display.fields.iter().map(|f| f.id.as_str()).collect();
    // The encoder first, the picture where GetAbility lists it (no hue),
    // ISP levels only for their mode, `bd_day` and `encType` never.
    assert_eq!(
        &ids[..12],
        [
            "hdResolution",
            "hdFps",
            "hdBitrate",
            "hdKeyframe",
            "sdResolution",
            "sdFps",
            "sdBitrate",
            "sdKeyframe",
            "brightness",
            "contrast",
            "saturation",
            "sharpness"
        ]
    );
    for absent in ["hue", "backlightLevel", "dynamicRangeLevel", "gainMin", "redGain"] {
        assert!(!ids.contains(&absent), "{absent} shown");
    }
    assert!(ids.contains(&"constantFrameRate"));
    // 2880*1616 at 4096 kbps → 2560*1440: 4096 is 1440's too, kept.
    let after = driver
        .set_setting(
            "display",
            &SettingPatch {
                field: "hdResolution".into(),
                value: json!("2560*1440"),
                expected: json!("2880*1616"),
            },
        )
        .await
        .unwrap();
    let value = |id: &str| after.fields.iter().find(|f| f.id == id).unwrap().value.clone();
    assert_eq!(
        (value("hdResolution"), value("hdBitrate"), value("hdFps")),
        (json!("2560*1440"), json!(4096), json!(20))
    );
    let set = cam.sent("SetEnc");
    assert_eq!(set.len(), 1);
    let main = &set[0]["Enc"]["mainStream"];
    assert_eq!(
        (main["width"].clone(), main["height"].clone(), main["profile"].clone()),
        (json!(2560), json!(1440), json!("High"))
    );
    // A sub-stream frame rate: only that changes.
    let sub = driver
        .set_setting(
            "display",
            &SettingPatch {
                field: "sdFps".into(),
                value: json!(7),
                expected: json!(10),
            },
        )
        .await
        .unwrap();
    assert_eq!(sub.fields.iter().find(|f| f.id == "sdFps").unwrap().value, json!(7));
    assert_eq!(cam.with(|c| c.enc["mainStream"]["size"].clone()), json!("2560*1440"));
    // Backlight control brings its level into the answer.
    let blc = driver
        .set_setting(
            "display",
            &SettingPatch {
                field: "backlight".into(),
                value: json!("BackLightControl"),
                expected: json!("Off"),
            },
        )
        .await
        .unwrap();
    assert!(blc.fields.iter().any(|f| f.id == "backlightLevel" && f.value == 128));
    // Hue isn't this camera's (ispHue 0): refused before anything is sent.
    let n = cam.sent("SetImage").len();
    let hue = driver
        .set_setting(
            "display",
            &SettingPatch {
                field: "hue".into(),
                value: json!(100),
                expected: json!(128),
            },
        )
        .await;
    assert!(matches!(hue, Err(DriverError::Unsupported(_))));
    assert_eq!(cam.sent("SetImage").len(), n);
    cam.silent();
}

#[tokio::test]
async fn a_doorbell_lists_its_presses_and_both_cameras_have_their_pages() {
    let bell = FakeCamera::start(true).await;
    let req = ConnectRequest {
        host: "127.0.0.1".into(),
        username: "admin".into(),
        password: String::new(),
        options: json!({ "mainUrl": null, "subUrl": null, "channel": null }),
    };
    let (_, info) = ReolinkFactory::with_baichuan_port(bell.bc_port).connect(&req).await.unwrap();
    assert!(info.capabilities.detections.contains(&Detection::Visitor));
    assert!(info.capabilities.card && info.capabilities.sounds);
    let cam = FakeCamera::start(false).await;
    let (_, info) = ReolinkFactory::with_baichuan_port(cam.bc_port).connect(&req).await.unwrap();
    assert!(!info.capabilities.detections.contains(&Detection::Visitor));
    assert!(info.capabilities.card && info.capabilities.sounds);
}
