//! The camera's own FTP upload (cloud recording without a hub, ADR 0034):
//! the camera streams its video to Camstead cloud's FTPS ingest by itself.
//!
//! Checked on the E1 Pro (fw 3.1.0.4417), 2026-10-14
//! (`docs/qa/2026-10-14-recording-without-hub`):
//! - `GetFtpV20`/`SetFtpV20`/`TestFtp` (`{"Ftp": …}`); FTPS only
//!   (`onlyFtps` 1, fixed), passive with `mode` 2, `streamType` 0 main or
//!   1 sub. It uploads each file as one long STOR while recording, cut at
//!   `maxSize` MB, as a fragmented MP4 (pictures too, every `picInterval`).
//! - The schedule's weeks (168 hours each): `TIMING` uploads all the time,
//!   `MD`, `AI_PEOPLE` and `AI_DOG_CAT` each event.
//! - The user name and password read back masked: they're written every
//!   time, never read and written back.
//!
//! The same settings are also the owner's own FTP server ([`get`], [`set`],
//! [`test`]), checked on the E1 Pro on 2026-10-17
//! (`docs/qa/2026-10-17-email-ftp`):
//! - `userName` reads back masked (`ca**ra`), `password` as `***********`;
//!   a `SetFtpV20` without them keeps them.
//! - `TestFtp` needs the login, and with the masked one it logs in with the
//!   saved one; it also uses the saved folder, so the test checks what's
//!   saved. It uploads `<camera>_00_<time>.txt` into `remoteDir`.
//! - `onlyFtps` 0 is kept (plain FTP allowed); 1 is FTPS only.
//! - `streamType`: 1 uploaded the sub stream's video and pictures, 3
//!   pictures only, 5 the sub stream's video only (an hour around the
//!   clock each); so 0 is main's video and pictures and 4 main's video
//!   only (2 and 6 the "ext" stream the E1 Pro doesn't have).

use camstead_core::api::StreamId;
use camstead_core::delivery::{CameraFtp, CameraFtpPatch, FtpContent, FtpSecurity, FtpTransfer, TestOutcome};
use camstead_core::driver::{DriverError, SelfUpload};
use serde_json::{Map, Value, json};

use crate::camera::ReolinkCamera;
use crate::error::{Error, Result};
use crate::http::HttpApi;
use crate::settings::safe_error;

/// The longest picture interval the camera takes (s): it can't stop sending
/// pictures, which the ingest drops.
const PICTURE_EVERY: u64 = 1800;

fn week(on: impl Fn(usize) -> bool, hours: usize) -> String {
    (0..hours).map(|h| if on(h) { '1' } else { '0' }).collect()
}

/// The camera's `Ftp` settings with `up`'s, everything else as it was.
pub(crate) fn edited(ftp: &Value, up: &SelfUpload) -> Value {
    let mut ftp = ftp.clone();
    let set = |ftp: &mut Value, key: &str, value: Value| {
        if let Some(o) = ftp.as_object_mut() {
            o.insert(key.into(), value);
        }
    };
    set(&mut ftp, "enable", json!(1));
    set(&mut ftp, "server", json!(up.host));
    set(&mut ftp, "port", json!(up.port));
    set(&mut ftp, "userName", json!(up.user));
    set(&mut ftp, "password", json!(up.password));
    set(&mut ftp, "anonymous", json!(0));
    set(&mut ftp, "mode", json!(2));
    set(&mut ftp, "streamType", json!(if up.stream == StreamId::Main { 0 } else { 1 }));
    set(&mut ftp, "maxSize", json!(up.max_mb.clamp(10, 1024)));
    set(&mut ftp, "autoDir", json!(0));
    set(&mut ftp, "remoteDir", json!(""));
    set(&mut ftp, "bvideoSingle", json!(0));
    set(&mut ftp, "bpicSingle", json!(0));
    set(&mut ftp, "picInterval", json!(PICTURE_EVERY));
    if let Some(table) = ftp.pointer_mut("/schedule/table").and_then(Value::as_object_mut) {
        for (kind, hours) in table.iter_mut() {
            let n = hours.as_str().map_or(168, |w| w.chars().count());
            *hours = json!(if kind == "TIMING" {
                week(|h| up.continuous.get(h).copied().unwrap_or(false), n)
            } else {
                week(|_| up.events, n)
            });
        }
    }
    ftp
}

/// The camera's `Ftp` settings with the upload off and the login gone.
pub(crate) fn cleared(ftp: &Value) -> Value {
    let mut ftp = ftp.clone();
    if let Some(o) = ftp.as_object_mut() {
        o.insert("enable".into(), json!(0));
        o.insert("server".into(), json!(""));
        o.insert("userName".into(), json!(""));
        o.insert("password".into(), json!(""));
    }
    if let Some(table) = ftp.pointer_mut("/schedule/table").and_then(Value::as_object_mut) {
        for hours in table.values_mut() {
            let n = hours.as_str().map_or(168, |w| w.chars().count());
            *hours = json!("0".repeat(n));
        }
    }
    ftp
}

impl ReolinkCamera {
    async fn ftp(&self) -> Result<Value> {
        let reply = self.http().cmd("GetFtpV20", 0, json!({"channel": self.channel()})).await?;
        reply.get("Ftp").cloned().ok_or_else(|| Error::Unsupported("FTP upload".into()))
    }

    /// The camera uploads as `up` says.
    pub async fn set_self_upload(&self, up: &SelfUpload) -> Result<()> {
        let _turn = self.device().settings_lock.lock().await;
        let ftp = edited(&self.ftp().await?, up);
        self.http().cmd("SetFtpV20", 0, json!({"Ftp": ftp})).await?;
        Ok(())
    }

    /// The camera stops uploading.
    pub async fn clear_self_upload(&self) -> Result<()> {
        let _turn = self.device().settings_lock.lock().await;
        let ftp = cleared(&self.ftp().await?);
        self.http().cmd("SetFtpV20", 0, json!({"Ftp": ftp})).await?;
        Ok(())
    }

    /// The camera sends its test file with `up`'s settings (a small text
    /// file, which the ingest takes and drops): true when the server took it.
    pub async fn test_self_upload(&self, up: &SelfUpload) -> Result<bool> {
        let _turn = self.device().settings_lock.lock().await;
        let ftp = edited(&self.ftp().await?, up);
        match self.http().cmd("TestFtp", 0, json!({"Ftp": ftp})).await {
            Ok(_) => Ok(true),
            Err(Error::Api { .. }) => Ok(false),
            Err(e) => Err(e),
        }
    }
}

// ---- the owner's own FTP server ----------------------------------------------

/// A test upload waits as long as the camera tries the server.
const TEST_WAIT: std::time::Duration = std::time::Duration::from_secs(45);

/// `streamType` as (stream, content), and back.
fn stream_content(code: i64) -> (StreamId, FtpContent) {
    match code {
        1 => (StreamId::Sub, FtpContent::VideoAndPictures),
        3 => (StreamId::Main, FtpContent::Pictures),
        4 | 6 => (StreamId::Main, FtpContent::Video),
        5 => (StreamId::Sub, FtpContent::Video),
        // 0, and 2 (the "ext" stream, read as main).
        _ => (StreamId::Main, FtpContent::VideoAndPictures),
    }
}

fn stream_type(stream: StreamId, content: FtpContent) -> i64 {
    match (content, stream) {
        (FtpContent::Pictures, _) => 3,
        (FtpContent::VideoAndPictures, StreamId::Main) => 0,
        (FtpContent::VideoAndPictures, StreamId::Sub) => 1,
        (FtpContent::Video, StreamId::Main) => 4,
        (FtpContent::Video, StreamId::Sub) => 5,
    }
}

/// The typed settings from a `GetFtpV20` reply with ranges.
pub(crate) fn parse(reply: &Value) -> Option<CameraFtp> {
    let v = reply["value"].get("Ftp")?;
    let r = &reply["range"]["Ftp"];
    let text = |k: &str| v[k].as_str().unwrap_or_default().to_string();
    let (stream, content) = stream_content(v["streamType"].as_i64().unwrap_or(0));
    let max_type = r["streamType"]["max"].as_i64().unwrap_or(0);
    let mut streams = vec![StreamId::Main];
    if max_type >= 1 {
        streams.push(StreamId::Sub);
    }
    let mut contents = vec![FtpContent::VideoAndPictures];
    if max_type >= 5 {
        contents.push(FtpContent::Video);
    }
    if max_type >= 3 {
        contents.push(FtpContent::Pictures);
    }
    let securities = if v.get("onlyFtps").is_some() {
        vec![FtpSecurity::Ftp, FtpSecurity::Ftps]
    } else {
        vec![FtpSecurity::Ftp]
    };
    Some(
        CameraFtp {
            revision: String::new(),
            enabled: v["enable"].as_i64() == Some(1),
            server: text("server"),
            port: v["port"].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(21),
            security: if v["onlyFtps"].as_i64() == Some(1) {
                FtpSecurity::Ftps
            } else {
                FtpSecurity::Ftp
            },
            securities,
            transfer: match v["mode"].as_i64() {
                Some(1) => FtpTransfer::Active,
                Some(2) => FtpTransfer::Passive,
                _ => FtpTransfer::Auto,
            },
            anonymous: v["anonymous"].as_i64() == Some(1),
            username: text("userName"),
            has_password: !text("password").is_empty(),
            folder: text("remoteDir"),
            stream,
            streams,
            content,
            contents,
            picture_interval_seconds: v["picInterval"].as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(0),
            picture_intervals: r["picInterval"]
                .as_array()
                .map(|l| l.iter().filter_map(|n| n.as_u64().and_then(|n| u32::try_from(n).ok())).collect())
                .unwrap_or_default(),
            schedule: crate::weeks::read(&v["schedule"]["table"], true),
            masked: true,
            cloud_recording: false,
        }
        .sealed(),
    )
}

async fn read(http: &HttpApi, channel: u8) -> std::result::Result<(CameraFtp, Value), DriverError> {
    let reply = http
        .cmd_full("GetFtpV20", 1, json!({ "channel": channel }))
        .await
        .map_err(safe_error)?;
    let ftp = parse(&reply).ok_or_else(|| DriverError::Unsupported("camera FTP".into()))?;
    Ok((ftp, reply))
}

pub async fn get(http: &HttpApi, channel: u8) -> std::result::Result<CameraFtp, DriverError> {
    Ok(read(http, channel).await?.0)
}

/// The fields of `SetFtpV20` that make `patch` so; `None` when nothing
/// changes. The login only when replaced (it reads back masked).
pub(crate) fn edit(reply: &Value, current: &CameraFtp, channel: u8, patch: &CameraFtpPatch) -> Option<Value> {
    let v = &reply["value"]["Ftp"];
    let mut out = Map::new();
    let mut put = |k: &str, value: Value| {
        if v[k] != value {
            out.insert(k.to_string(), value);
        }
    };
    if let Some(on) = patch.enabled {
        put("enable", json!(u8::from(on)));
    }
    if let Some(s) = &patch.server {
        put("server", json!(s));
    }
    if let Some(p) = patch.port {
        put("port", json!(p));
    }
    if let Some(s) = patch.security {
        put("onlyFtps", json!(u8::from(s == FtpSecurity::Ftps)));
    }
    if let Some(t) = patch.transfer {
        let mode = match t {
            FtpTransfer::Auto => 0,
            FtpTransfer::Active => 1,
            FtpTransfer::Passive => 2,
        };
        put("mode", json!(mode));
    }
    if let Some(a) = patch.anonymous {
        put("anonymous", json!(u8::from(a)));
    }
    if let Some(f) = &patch.folder {
        put("remoteDir", json!(f));
    }
    if patch.stream.is_some() || patch.content.is_some() {
        let content = patch.content.unwrap_or(current.content);
        let stream = patch.stream.unwrap_or(current.stream);
        // Pictures alone have no stream: a new one changes nothing.
        if !(content == FtpContent::Pictures && current.content == FtpContent::Pictures) {
            put("streamType", json!(stream_type(stream, content)));
        }
    }
    if let Some(s) = patch.picture_interval_seconds {
        put("picInterval", json!(s));
    }
    if let Some(u) = &patch.username {
        out.insert("userName".into(), json!(u));
    }
    if let Some(p) = &patch.password {
        out.insert("password".into(), json!(p));
    }
    if let Some(weeks) = &patch.schedule {
        let after = crate::weeks::edited(&v["schedule"], channel, weeks);
        if after["table"] != v["schedule"]["table"] {
            out.insert("schedule".into(), after);
        }
    }
    (!out.is_empty()).then_some(Value::Object(out))
}

pub async fn set(http: &HttpApi, channel: u8, patch: &CameraFtpPatch) -> std::result::Result<CameraFtp, DriverError> {
    let (current, reply) = read(http, channel).await?;
    current.check(patch)?;
    if let Some(changes) = edit(&reply, &current, channel, patch) {
        http.cmd("SetFtpV20", 0, json!({ "Ftp": changes })).await.map_err(safe_error)?;
    }
    let (after, _) = read(http, channel).await?;
    if !after.shows(patch) {
        return Err(DriverError::SettingChanged);
    }
    Ok(after)
}

/// What the camera has, masked login included (it logs in with its own):
/// without the schedule.
pub(crate) fn test_param(reply: &Value) -> Value {
    let mut v = reply["value"]["Ftp"].as_object().cloned().unwrap_or_default();
    v.retain(|k, _| k != "schedule");
    json!({ "Ftp": v })
}

/// The camera uploads its test file with what it has saved.
pub async fn test(http: &HttpApi, channel: u8) -> std::result::Result<TestOutcome, DriverError> {
    let (current, reply) = read(http, channel).await?;
    if current.server.is_empty() {
        return Err(DriverError::InvalidSetting("a server first".into()));
    }
    match http.cmd_within("TestFtp", 0, test_param(&reply), TEST_WAIT).await {
        Ok(_) => Ok(TestOutcome::sent()),
        Err(Error::Api { .. }) => Ok(TestOutcome::failed("failed")),
        Err(e) => Err(safe_error(e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The E1 Pro's `GetFtpV20` value after a reset (fw 3.1.0.4417).
    fn factory() -> Value {
        let (on, off) = ("1".repeat(168), "0".repeat(168));
        json!({"anonymous":0,"autoDir":1,"bpicSingle":0,"bvideoSingle":0,"enable":1,"interval":15,"maxSize":100,
               "mode":0,"onlyFtps":1,"password":"","picCaptureMode":0,"picHeight":1616,"picInterval":60,"picName":"",
               "picWidth":2880,"port":21,"remoteDir":"","server":"","streamType":0,"userName":"","videoName":"",
               "schedule":{"channel":0,"table":{"AI_DOG_CAT":off,"AI_PEOPLE":off,"MD":on,"TIMING":off}}})
    }

    fn upload(continuous: bool, events: bool) -> SelfUpload {
        SelfUpload {
            host: "ftps.mycamstead.com".into(),
            port: 21,
            user: "c0123456789abcd".into(),
            password: "f".repeat(32),
            stream: StreamId::Sub,
            continuous: vec![continuous; 168],
            events,
            max_mb: 20,
        }
    }

    #[test]
    fn around_the_clock_on_the_sub_stream() {
        let ftp = edited(&factory(), &upload(true, false));
        assert_eq!(ftp["server"], "ftps.mycamstead.com");
        assert_eq!(
            (ftp["port"].as_u64(), ftp["mode"].as_u64(), ftp["streamType"].as_u64()),
            (Some(21), Some(2), Some(1))
        );
        assert_eq!(
            (ftp["userName"].as_str(), ftp["password"].as_str().map(str::len)),
            (Some("c0123456789abcd"), Some(32))
        );
        assert_eq!(
            (ftp["enable"].as_u64(), ftp["maxSize"].as_u64(), ftp["picInterval"].as_u64()),
            (Some(1), Some(20), Some(1800))
        );
        let table = &ftp["schedule"]["table"];
        assert_eq!(table["TIMING"], "1".repeat(168));
        for kind in ["MD", "AI_PEOPLE", "AI_DOG_CAT"] {
            assert_eq!(table[kind], "0".repeat(168), "{kind}");
        }
        // What we don't set stays the camera's.
        assert_eq!((ftp["onlyFtps"].as_u64(), ftp["interval"].as_u64()), (Some(1), Some(15)));
        assert_eq!(ftp["schedule"]["channel"], 0);
    }

    #[test]
    fn events_on_main_and_a_cleared_camera() {
        let mut up = upload(false, true);
        up.stream = StreamId::Main;
        up.max_mb = 5000;
        let ftp = edited(&factory(), &up);
        assert_eq!((ftp["streamType"].as_u64(), ftp["maxSize"].as_u64()), (Some(0), Some(1024)));
        let table = &ftp["schedule"]["table"];
        assert_eq!(table["TIMING"], "0".repeat(168));
        assert_eq!(
            (table["MD"].as_str(), table["AI_PEOPLE"].as_str()),
            (Some("1".repeat(168).as_str()), Some("1".repeat(168).as_str()))
        );

        let off = cleared(&ftp);
        assert_eq!(
            (off["enable"].as_u64(), off["server"].as_str(), off["password"].as_str()),
            (Some(0), Some(""), Some(""))
        );
        assert!(
            ["MD", "AI_PEOPLE", "AI_DOG_CAT", "TIMING"]
                .iter()
                .all(|k| off["schedule"]["table"][k] == "0".repeat(168))
        );
    }

    #[test]
    fn the_password_never_shows_in_logs() {
        assert!(!format!("{:?}", upload(true, false)).contains(&"f".repeat(32)));
    }

    /// `GetFtpV20` (action 1) after a test login was set on the E1 Pro
    /// (2026-10-17), with test values.
    fn owners() -> Value {
        let (on, off) = ("1".repeat(168), "0".repeat(168));
        json!({
            "range": {"Ftp": {"anonymous": "boolean", "autoDir": [0, 1, 2, 3], "bpicSingle": [0, 1, 2], "bvideoSingle": [0, 1, 2],
                "enable": "boolean", "interval": [5, 10, 15, 30, 60], "maxSize": {"max": 1024, "min": 10}, "mode": {"max": 2, "min": 0},
                "password": {"maxLen": 127}, "picCaptureMode": [0, 1, 2, 3], "picInterval": [2, 5, 10, 15, 30, 60, 300, 600, 1800],
                "port": {"max": 65535, "min": 1}, "remoteDir": {"maxLen": 255}, "server": {"maxLen": 127},
                "streamType": {"max": 6, "min": 0}, "userName": {"maxLen": 127}}},
            "value": {"Ftp": {"anonymous": 0, "autoDir": 0, "bpicSingle": 0, "bvideoSingle": 0, "enable": 1, "interval": 15,
                "maxSize": 100, "mode": 2, "onlyFtps": 1, "password": "***********", "picCaptureMode": 0, "picHeight": 1616,
                "picInterval": 60, "picName": "", "picWidth": 2880, "port": 18921, "remoteDir": "porch",
                "schedule": {"channel": 0, "table": {"AI_DOG_CAT": off, "AI_PEOPLE": off, "MD": on, "TIMING": off}},
                "server": "192.168.1.223", "streamType": 1, "userName": "ca**ra", "videoName": ""}}
        })
    }

    fn untouched(f: &CameraFtp) -> CameraFtpPatch {
        CameraFtpPatch {
            enabled: None,
            ..CameraFtpPatch::off(&f.revision)
        }
    }

    #[test]
    fn reads_the_owners_ftp() {
        let f = parse(&owners()).unwrap();
        assert!(f.enabled && f.in_use() && f.has_password && f.masked);
        assert_eq!((f.server.as_str(), f.port, f.folder.as_str()), ("192.168.1.223", 18921, "porch"));
        assert_eq!((f.security, f.transfer), (FtpSecurity::Ftps, FtpTransfer::Passive));
        assert_eq!((f.stream, f.content), (StreamId::Sub, FtpContent::VideoAndPictures));
        assert_eq!(f.streams, vec![StreamId::Main, StreamId::Sub]);
        assert_eq!(
            f.contents,
            vec![FtpContent::VideoAndPictures, FtpContent::Video, FtpContent::Pictures]
        );
        assert_eq!(f.picture_intervals.len(), 9);
        assert_eq!(f.schedule.len(), 4, "with the timer");
        // A reset camera: on, but nowhere to upload.
        let reset = parse(&json!({"range": {}, "value": {"Ftp": factory()}})).unwrap();
        assert!(reset.enabled && !reset.in_use() && !reset.has_password);
        assert_eq!(reset.content, FtpContent::VideoAndPictures);
    }

    #[test]
    fn stream_types_round_trip() {
        for code in [0, 1, 3, 4, 5] {
            let (s, c) = stream_content(code);
            assert_eq!(stream_type(s, c), code);
        }
    }

    #[test]
    fn the_owners_edit_sends_only_changes() {
        let reply = owners();
        let f = parse(&reply).unwrap();
        assert_eq!(edit(&reply, &f, 0, &untouched(&f)), None);
        let mut p = untouched(&f);
        p.content = Some(FtpContent::Video);
        p.folder = Some("porch".into());
        p.security = Some(FtpSecurity::Ftp);
        p.schedule = Some(vec![camstead_core::delivery::AlarmWeek::always(
            camstead_core::delivery::Trigger::Timer,
        )]);
        let out = edit(&reply, &f, 0, &p).unwrap();
        let mut keys: Vec<&str> = out.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, vec!["onlyFtps", "schedule", "streamType"]);
        assert_eq!((out["streamType"].as_i64(), out["onlyFtps"].as_i64()), (Some(5), Some(0)));
        assert_eq!(out["schedule"]["table"]["TIMING"], "1".repeat(168));
        assert_eq!(out["schedule"]["table"]["MD"], "1".repeat(168));
        // Pictures: a stream change alone does nothing.
        let mut pics = reply.clone();
        pics["value"]["Ftp"]["streamType"] = json!(3);
        let f = parse(&pics).unwrap();
        let mut p = untouched(&f);
        p.stream = Some(StreamId::Sub);
        assert_eq!(edit(&pics, &f, 0, &p), None);
        p.content = Some(FtpContent::VideoAndPictures);
        assert_eq!(edit(&pics, &f, 0, &p).unwrap()["streamType"], 1);
    }

    #[test]
    fn the_owners_test_sends_the_masked_login() {
        let param = test_param(&owners());
        assert_eq!(param["Ftp"]["password"], "***********");
        assert_eq!(param["Ftp"]["userName"], "ca**ra");
        assert!(param["Ftp"].get("schedule").is_none());
    }
}
