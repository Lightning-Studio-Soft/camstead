//! A fake Xiongmai DVRIP device for the driver's tests and the QA script
//! (`examples/fake_dvrip.rs`): TCP with DVRIP's 20-byte header written out
//! here byte by byte (not with the driver's code), JSON bodies shaped like
//! python-dvr's samples and the protocol's documents, the Sofia hash
//! checked, a lock after wrong logins, sessions that end without
//! keepalives, alarms pushed to the sessions that asked. No real serials or
//! MACs: everything here is made up.

pub mod rtsp;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, mpsc};

/// How the fake behaves.
#[derive(Debug, Clone)]
pub struct Config {
    pub username: String,
    pub password: String,
    /// The login's `DeviceType `: `IPC`, `NVR`.
    pub device_type: String,
    pub hardware: String,
    pub serial: String,
    pub firmware: String,
    /// `VideoInChannel` and `DigChannel`.
    pub analog: u32,
    pub digital: u32,
    pub titles: Vec<String>,
    /// Network channels that are connected (the rest `NoConfig`).
    pub online: usize,
    pub main_codec: String,
    pub sub_codec: String,
    pub extra_enabled: bool,
    /// `EncodeCapability`'s masks (main, extra); `None`: it doesn't answer.
    pub masks: Option<(u32, u32)>,
    /// Takes `Simplify.Encode` writes and changes nothing.
    pub ignore_codec_writes: bool,
    /// `NetWork.RTSP`'s port; `None`: no such configuration.
    pub rtsp_port: Option<u16>,
    /// It turns (`SupportPTZTour`).
    pub ptz: bool,
    /// `Uart.PTZPreset` answers.
    pub presets_list: bool,
    /// `HumanDection` in `SystemFunction`.
    pub human: bool,
    /// `OPSNAP`'s picture, in this many packets; `None`: `Ret` 605.
    pub snapshot: Option<Vec<u8>>,
    pub snapshot_parts: u8,
    pub alive_interval: u32,
    /// Wrong logins before it locks (`Ret` 205 from then on).
    pub lock_after: Option<u32>,
    /// A session that sends nothing for this long is closed.
    pub session_timeout: Option<Duration>,
    pub port: u16,
}

/// A small, well-formed JPEG shape (not a picture).
pub fn test_jpeg() -> Vec<u8> {
    let mut v = vec![
        0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0,
    ];
    v.extend_from_slice(&[0xff, 0xfe, 0x00, 0x0c]);
    v.extend_from_slice(b"fake dvrip");
    v.extend(std::iter::repeat_n(0x55u8, 300));
    v.extend_from_slice(&[0xff, 0xd9]);
    v
}

impl Default for Config {
    fn default() -> Self {
        Self {
            username: "admin".into(),
            password: "fake-xm-pass".into(),
            device_type: "IPC".into(),
            hardware: "XM530_50H20L_FAKE".into(),
            serial: "FAKE0XM0000000001".into(),
            firmware: "V5.00.R02.000529B2.10010.040600.0000000".into(),
            analog: 1,
            digital: 0,
            titles: vec!["Porch".into()],
            online: usize::MAX,
            main_codec: "H.265".into(),
            sub_codec: "H.264".into(),
            extra_enabled: true,
            masks: Some((0x180, 0x180)),
            ignore_codec_writes: false,
            rtsp_port: Some(554),
            ptz: true,
            presets_list: true,
            human: true,
            snapshot: Some(test_jpeg()),
            snapshot_parts: 3,
            alive_interval: 20,
            lock_after: None,
            session_timeout: None,
            port: 0,
        }
    }
}

/// What the fake saw.
#[derive(Debug, Clone, Default)]
pub struct Stats {
    pub connections: u32,
    pub good_logins: u32,
    pub failed_logins: u32,
    /// Requests on a connection that hadn't logged in (the probe must send none).
    pub before_login: u32,
    pub logouts: u32,
    pub keepalives: u32,
    pub guards: u32,
    pub open_sessions: usize,
    pub guarded_sessions: usize,
    pub locked: bool,
    pub snaps: u32,
    /// `Command channel preset step`.
    pub ptz: Vec<String>,
    /// `(channel, id)` → name.
    pub presets: BTreeMap<(u8, u32), String>,
    pub main_codec: String,
    pub sub_codec: String,
    /// What each request asked for (`Name`, or the message id).
    pub requests: Vec<String>,
    /// The last `Simplify.Encode` written, as it came.
    pub encode_written: Option<Value>,
}

struct State {
    cfg: Config,
    stats: Stats,
    next_session: u32,
    /// Sessions that ended on the device's side (answered `Ret` 105).
    forgotten: Vec<u32>,
}

#[derive(Debug, Clone)]
enum Push {
    Alarm(Value),
    Drop,
}

pub struct Fake {
    port: u16,
    state: Arc<Mutex<State>>,
    push: broadcast::Sender<Push>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.task.abort();
    }
}

// ---------------------------------------------------------------- framing, by hand

/// `struct.pack("BB2xII BB H I")`: 0xFF, version 0, session, sequence,
/// packets and index, message, length; then the payload.
fn frame(session: u32, seq: u32, msg: u16, total: u8, index: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0xFF, 0, 0, 0];
    out.extend_from_slice(&session.to_le_bytes());
    out.extend_from_slice(&seq.to_le_bytes());
    out.extend_from_slice(&[total, index]);
    out.extend_from_slice(&msg.to_le_bytes());
    out.extend_from_slice(&u32::try_from(payload.len()).unwrap().to_le_bytes());
    out.extend_from_slice(payload);
    out
}

fn json_frame(session: u32, msg: u16, v: &Value) -> Vec<u8> {
    let mut p = serde_json::to_vec_pretty(v).unwrap();
    p.extend_from_slice(b"\n\0");
    frame(session, 0, msg, 0, 0, &p)
}

async fn read_one(rd: &mut tokio::net::tcp::OwnedReadHalf) -> std::io::Result<(u32, u16, Vec<u8>)> {
    let mut h = [0u8; 20];
    rd.read_exact(&mut h).await?;
    if h[0] != 0xFF {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "not DVRIP"));
    }
    let session = u32::from_le_bytes(h[4..8].try_into().unwrap());
    let msg = u16::from_le_bytes([h[14], h[15]]);
    let len = u32::from_le_bytes(h[16..20].try_into().unwrap()) as usize;
    let mut p = vec![0u8; len];
    rd.read_exact(&mut p).await?;
    Ok((session, msg, p))
}

fn body(p: &[u8]) -> Value {
    let end = p.iter().rposition(|b| !matches!(b, 0 | b'\n')).map_or(0, |i| i + 1);
    serde_json::from_slice(&p[..end]).unwrap_or(Value::Null)
}

fn hex(id: u32) -> String {
    format!("0x{id:08X}")
}

// ---------------------------------------------------------------- the device's answers

fn channels(cfg: &Config) -> u32 {
    (cfg.analog + cfg.digital).max(1)
}

fn encode_row(main: &str, sub: &str, extra: bool) -> Value {
    json!({
        "ExtraFormat": { "AudioEnable": false, "VideoEnable": extra,
            "Video": { "BitRate": 552, "BitRateControl": "VBR", "Compression": sub, "FPS": 10, "GOP": 2, "Quality": 3, "Resolution": "D1" } },
        "MainFormat": { "AudioEnable": true, "VideoEnable": true,
            "Video": { "BitRate": 2662, "BitRateControl": "VBR", "Compression": main, "FPS": 15, "GOP": 2, "Quality": 4, "Resolution": "1080P" } }
    })
}

fn config(s: &State, name: &str) -> Option<Value> {
    let cfg = &s.cfg;
    let n = channels(cfg) as usize;
    Some(match name {
        // Local encoders only: an NVR's network channels aren't in it.
        "Simplify.Encode" => Value::Array(
            (0..cfg.analog)
                .map(|_| encode_row(&s.stats.main_codec, &s.stats.sub_codec, cfg.extra_enabled))
                .collect(),
        ),
        "NetWork.RTSP" => json!({ "Client": { "Port": 0 }, "IsClient": false, "IsServer": true,
                                   "Server": { "Anonymity": false, "Port": cfg.rtsp_port? } }),
        "Uart.PTZ" => Value::Array(
            (0..n)
                .map(|_| json!({ "Attribute": [9600, 8, "None", 1], "DeviceNo": 1, "ProtocolName": "NONE" }))
                .collect(),
        ),
        "Uart.PTZPreset" if cfg.presets_list => Value::Array(
            (0..n)
                .map(|ch| {
                    Value::Array(
                        s.stats
                            .presets
                            .iter()
                            .filter(|((c, _), _)| usize::from(*c) == ch)
                            .map(|((_, id), name)| json!({ "Id": id, "PresetName": name }))
                            .collect(),
                    )
                })
                .collect(),
        ),
        "NetWork.ChnStatus" => Value::Array(
            (0..cfg.digital as usize)
                .map(|i| {
                    let title = cfg.titles.get(cfg.analog as usize + i).cloned().unwrap_or_default();
                    let status = if i < cfg.online { "Connected" } else { "NoConfig" };
                    json!({ "ChnName": title, "CurRes": "1080P", "MaxRes": "1080P", "Status": status })
                })
                .collect(),
        ),
        _ => return None,
    })
}

fn ability(s: &State, name: &str) -> Option<Value> {
    let cfg = &s.cfg;
    Some(match name {
        "SystemFunction" => json!({
            "AlarmFunction": { "BlindDetect": true, "HumanDection": cfg.human, "LossDetect": true, "MotionDetect": true, "NetAbort": true },
            "OtherFunction": { "SupportPTZTour": cfg.ptz, "SupportPtzIdleState": true, "SupportWIFI": true },
        }),
        "EncodeCapability" => {
            let (main, extra) = cfg.masks?;
            json!({ "ChannelMaxSetSync": 0, "EncodeInfo": [
                { "CompressionMask": format!("0x{main:08X}"), "Enable": true, "HaveAudio": true, "StreamType": "MainStream" },
                { "CompressionMask": format!("0x{extra:08X}"), "Enable": true, "HaveAudio": false, "StreamType": "ExtraStream" } ] })
        }
        _ => return None,
    })
}

fn ret(code: i64, session: u32, name: &str) -> Value {
    json!({ "Name": name, "Ret": code, "SessionID": hex(session) })
}

/// What a connection that logged in gets for one request.
fn answer(s: &mut State, session: u32, msg: u16, b: &Value) -> Vec<Vec<u8>> {
    let name = b["Name"].as_str().unwrap_or("").to_string();
    s.stats.requests.push(if name.is_empty() { msg.to_string() } else { name.clone() });
    let one = |v: Value| vec![json_frame(session, msg + 1, &v)];
    let named = |value: Value| {
        let mut v = ret(100, session, &name);
        v[name.as_str()] = value;
        v
    };
    match msg {
        1002 => {
            s.stats.logouts += 1;
            one(ret(100, session, ""))
        }
        1006 => {
            s.stats.keepalives += 1;
            one(ret(100, session, "KeepAlive"))
        }
        1020 => {
            let c = &s.cfg;
            one(named(json!({
                "AlarmInChannel": 1, "AlarmOutChannel": 1, "AudioInChannel": 1, "BuildTime": "2024-03-01 10:20:30",
                "CombineSwitch": 0, "DeviceModel": c.hardware, "DeviceRunTime": "0x0000AC54", "DeviceType": 7,
                "DigChannel": c.digital, "EncryptVersion": "Unknown", "ExtraChannel": 0, "HardWare": c.hardware,
                "HardWareVersion": "Unknown", "SerialNo": c.serial, "SoftWareVersion": c.firmware, "TalkInChannel": 1,
                "TalkOutChannel": 1, "UpdataTime": "", "UpdataType": "0x00000000", "VideoInChannel": c.analog, "VideoOutChannel": 1
            })))
        }
        1042 => match config(s, &name) {
            Some(v) => one(named(v)),
            None => one(ret(607, session, &name)),
        },
        1048 => one(named(json!(s.cfg.titles))),
        1360 => match ability(s, &name) {
            Some(v) => one(named(v)),
            None => one(ret(607, session, &name)),
        },
        1040 => {
            let value = &b[name.as_str()];
            match name.as_str() {
                "Simplify.Encode" => {
                    s.stats.encode_written = Some(value.clone());
                    if !s.cfg.ignore_codec_writes {
                        if let Some(c) = value[0]["MainFormat"]["Video"]["Compression"].as_str() {
                            s.stats.main_codec = c.to_string();
                        }
                        if let Some(c) = value[0]["ExtraFormat"]["Video"]["Compression"].as_str() {
                            s.stats.sub_codec = c.to_string();
                        }
                    }
                    one(ret(100, session, &name))
                }
                "Uart.PTZPreset" if s.cfg.presets_list => {
                    s.stats.presets.clear();
                    for (ch, list) in value.as_array().into_iter().flatten().enumerate() {
                        for p in list.as_array().into_iter().flatten() {
                            let id = p["Id"].as_u64().unwrap() as u32;
                            let name = p["PresetName"].as_str().unwrap_or("").to_string();
                            s.stats.presets.insert((ch as u8, id), name);
                        }
                    }
                    one(ret(100, session, &name))
                }
                _ => one(ret(607, session, &name)),
            }
        }
        1400 => {
            if !s.cfg.ptz {
                return one(ret(118, session, &name));
            }
            let c = &b["OPPTZControl"];
            let p = &c["Parameter"];
            let (cmd, ch, preset, step) = (
                c["Command"].as_str().unwrap_or(""),
                p["Channel"].as_u64().unwrap_or(0) as u8,
                p["Preset"].as_i64().unwrap_or(0),
                p["Step"].as_u64().unwrap_or(0),
            );
            s.stats.ptz.push(format!("{cmd} {ch} {preset} {step}"));
            let id = u32::try_from(preset).unwrap_or(0);
            match cmd {
                "SetPreset" => {
                    s.stats.presets.entry((ch, id)).or_default();
                }
                "ClearPreset" => {
                    s.stats.presets.remove(&(ch, id));
                }
                _ => {}
            }
            one(ret(100, session, &name))
        }
        1500 => {
            s.stats.guards += 1;
            one(ret(100, session, ""))
        }
        1560 => {
            s.stats.snaps += 1;
            match s.cfg.snapshot.clone() {
                Some(jpeg) => {
                    let parts = s.cfg.snapshot_parts.max(1);
                    let size = jpeg.len().div_ceil(usize::from(parts));
                    jpeg.chunks(size)
                        .enumerate()
                        .map(|(i, c)| frame(session, 0, 1561, parts, i as u8, c))
                        .collect()
                }
                None => one(ret(605, session, "OPSNAP")),
            }
        }
        _ => one(ret(502, session, &name)),
    }
}

struct FakePaths(Arc<Mutex<State>>);

impl rtsp::Paths for FakePaths {
    fn login_ok(&self, user: &str, password: &str) -> bool {
        let s = self.0.lock().unwrap();
        user == s.cfg.username && password == s.cfg.password
    }

    fn upstream(&self, channel: u32, stream: u32) -> Option<String> {
        let s = self.0.lock().unwrap();
        if channel < 1 || channel > channels(&s.cfg) {
            return None;
        }
        match stream {
            0 if s.stats.main_codec.contains("265") => Some("xm_main265".into()),
            0 => Some("xm_main".into()),
            1 => Some("xm_sub".into()),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------- connections

/// One request on a connection: the replies, and whether it closes.
fn handle(state: &Mutex<State>, session: &mut Option<u32>, guarded: &mut bool, msg: u16, b: &Value) -> (Vec<Vec<u8>>, bool) {
    let mut s = state.lock().unwrap();
    if msg == 1000 {
        let cfg = &s.cfg;
        let good = b["UserName"] == cfg.username.as_str()
            && b["PassWord"] == camstead_dvrip::sofia::hash(&cfg.password).as_str()
            && b["LoginType"] == "DVRIP-Web";
        if s.stats.locked {
            return (vec![json_frame(0, 1001, &json!({ "Ret": 205, "SessionID": "0x00000000" }))], false);
        }
        if !good {
            s.stats.failed_logins += 1;
            if s.cfg.lock_after.is_some_and(|n| s.stats.failed_logins >= n) {
                s.stats.locked = true;
            }
            return (vec![json_frame(0, 1001, &json!({ "Ret": 203, "SessionID": "0x00000000" }))], false);
        }
        s.stats.good_logins += 1;
        s.next_session += 1;
        let id = s.next_session;
        if session.is_none() {
            s.stats.open_sessions += 1;
        }
        *session = Some(id);
        let v = json!({ "AliveInterval": s.cfg.alive_interval, "ChannelNum": channels(&s.cfg), "DeviceType ": s.cfg.device_type,
                        "ExtraChannel": 0, "Ret": 100, "SessionID": hex(id) });
        return (vec![json_frame(id, 1001, &v)], false);
    }
    match *session {
        Some(id) if !s.forgotten.contains(&id) => {
            if msg == 1500 && !*guarded {
                *guarded = true;
                s.stats.guarded_sessions += 1;
            }
            (answer(&mut s, id, msg, b), msg == 1002)
        }
        _ => {
            s.stats.before_login += 1;
            (
                vec![json_frame(0, msg + 1, &json!({ "Ret": 105, "SessionID": "0x00000000" }))],
                false,
            )
        }
    }
}

async fn serve(sock: TcpStream, state: Arc<Mutex<State>>, mut push: broadcast::Receiver<Push>) {
    let (mut rd, mut wr) = sock.into_split();
    let (tx, mut frames) = mpsc::channel(16);
    let reader = tokio::spawn(async move {
        while let Ok(f) = read_one(&mut rd).await {
            if tx.send(f).await.is_err() {
                break;
            }
        }
    });
    let mut session: Option<u32> = None;
    let mut guarded = false;
    let timeout = state.lock().unwrap().cfg.session_timeout;
    loop {
        let idle = async {
            match (timeout, session) {
                (Some(t), Some(_)) => tokio::time::sleep(t).await,
                _ => std::future::pending().await,
            }
        };
        let (replies, close) = tokio::select! {
            f = frames.recv() => {
                let Some((_, msg, p)) = f else { break };
                handle(&state, &mut session, &mut guarded, msg, &body(&p))
            }
            p = push.recv() => match p {
                Ok(Push::Alarm(info)) if guarded => {
                    let id = session.unwrap_or(0);
                    (vec![json_frame(id, 1504, &json!({ "AlarmInfo": info, "Name": "AlarmInfo", "SessionID": hex(id) }))], false)
                }
                Ok(Push::Alarm(_)) | Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Ok(Push::Drop) | Err(broadcast::error::RecvError::Closed) => break,
            },
            () = idle => break,
        };
        let mut failed = false;
        for r in replies {
            if wr.write_all(&r).await.is_err() {
                failed = true;
                break;
            }
        }
        if close || failed {
            break;
        }
    }
    reader.abort();
    let mut s = state.lock().unwrap();
    if session.is_some() {
        s.stats.open_sessions -= 1;
    }
    if guarded {
        s.stats.guarded_sessions -= 1;
    }
}

impl Fake {
    pub async fn start(cfg: Config) -> Fake {
        let listener = TcpListener::bind(("127.0.0.1", cfg.port)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let stats = Stats {
            main_codec: cfg.main_codec.clone(),
            sub_codec: cfg.sub_codec.clone(),
            ..Stats::default()
        };
        let state = Arc::new(Mutex::new(State {
            cfg,
            stats,
            next_session: 0x10,
            forgotten: Vec::new(),
        }));
        let (push, _) = broadcast::channel(64);
        let task = {
            let state = Arc::clone(&state);
            let push = push.clone();
            tokio::spawn(async move {
                while let Ok((sock, _)) = listener.accept().await {
                    state.lock().unwrap().stats.connections += 1;
                    tokio::spawn(serve(sock, Arc::clone(&state), push.subscribe()));
                }
            })
        };
        Fake { port, state, push, task }
    }

    pub fn host(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn stats(&self) -> Stats {
        self.state.lock().unwrap().stats.clone()
    }

    pub fn config(&self) -> Config {
        self.state.lock().unwrap().cfg.clone()
    }

    /// An alarm to every session that asked for them (`status` `None`: no
    /// `Status` field).
    pub fn alarm(&self, channel: u8, event: &str, status: Option<&str>) {
        let mut info = json!({ "Channel": channel, "Event": event, "StartTime": "2026-10-19 10:00:00" });
        if let Some(s) = status {
            info["Status"] = json!(s);
        }
        let _ = self.push.send(Push::Alarm(info));
    }

    /// Closes every connection (a reboot, Wi-Fi gone).
    pub fn drop_sessions(&self) {
        let _ = self.push.send(Push::Drop);
    }

    /// Its RTSP server (QA): the path's login checked, the session relayed
    /// to mediamtx on `upstream` (`xm_main`, or `xm_main265` while main is
    /// H.265, and `xm_sub`).
    pub async fn rtsp_front(&self, port: u16, upstream: u16) -> rtsp::Front {
        rtsp::start(port, upstream, Arc::new(FakePaths(Arc::clone(&self.state)))).await
    }

    /// The device forgets its sessions: their next request answers `Ret` 105.
    pub fn forget_sessions(&self) {
        let mut s = self.state.lock().unwrap();
        let upto = s.next_session;
        s.forgotten.extend(0..=upto);
    }
}
