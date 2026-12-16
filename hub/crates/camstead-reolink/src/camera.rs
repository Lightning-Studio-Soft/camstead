//! A Reolink camera as the hub sees it: one channel of a [`ReolinkDevice`]
//! (channel 0 of a camera on its own, or one camera of an NVR or Home Hub).
//! Baichuan for login, port switches, events, privacy mode, the siren and
//! PTZ; HTTPS for info and settings; RTSP for video (consumed by the media
//! engine).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bytes::Bytes;
use camstead_core::api::{
    Capabilities, Detection, DeviceKind, LightRequest, LightState, PtzCaps, PtzDirection, PtzRequest, StreamId, StreamInfo,
};
use serde_json::{Value, json};
use tokio::sync::broadcast;
use tracing::debug;

use crate::baichuan::{BaichuanClient, Credentials, DEFAULT_PORT, Push};
use crate::device::{ChannelStatus, ReolinkDevice, channel_name, parse_channel_status};
use crate::error::{Error, Result};
use crate::http::HttpApi;

/// What the hub stores and shows about a camera.
#[derive(Debug, Clone, PartialEq)]
pub struct CameraInfo {
    pub name: String,
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub serial: Option<String>,
    pub capabilities: Capabilities,
    pub streams: Vec<StreamInfo>,
    pub rtsp_port: u16,
}

pub struct ReolinkCamera {
    device: Arc<ReolinkDevice>,
    channel: u8,
    /// Set for a channel of an NVR or Home Hub.
    kind: Option<DeviceKind>,
    closed: AtomicBool,
    /// A doorbell, as its last read said (its sounds: button, chimes).
    doorbell: AtomicBool,
    /// Its main stream is H.265 (`mainEncType` 1): RTSP serves it at
    /// `h265Preview_…` (ADR 0049; reolink_aio does the same).
    main_h265: AtomicBool,
}

impl Drop for ReolinkCamera {
    fn drop(&mut self) {
        if !self.closed.swap(true, Ordering::SeqCst) {
            self.device.release();
        }
    }
}

impl ReolinkCamera {
    /// `channel` of `device`; holds the device until closed or dropped.
    pub fn on(device: Arc<ReolinkDevice>, channel: u8, kind: Option<DeviceKind>) -> Self {
        device.hold();
        Self {
            device,
            channel,
            kind,
            closed: AtomicBool::new(false),
            doorbell: AtomicBool::new(false),
            main_h265: AtomicBool::new(false),
        }
    }

    /// A camera on its own, with a session of its own (probes): log in over
    /// Baichuan, switch on HTTPS and RTSP if they're off, read its details.
    pub async fn connect(host: &str, creds: Credentials) -> Result<(Self, CameraInfo)> {
        let (device, switched) = ReolinkDevice::connect(host, DEFAULT_PORT, creds).await?;
        let cam = Self::on(Arc::new(device), 0, None);
        // A freshly switched-on web server takes a few seconds to start.
        let attempts = if switched { 12 } else { 1 };
        let mut last_err = None;
        for i in 0..attempts {
            match cam.info().await {
                Ok(info) => return Ok((cam, info)),
                Err(e @ Error::AuthFailed) => return Err(e),
                Err(e) => last_err = Some(e),
            }
            if i + 1 < attempts {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
        Err(last_err.unwrap_or(Error::Disconnected))
    }

    /// A known camera on its own, without contacting it or touching its ports.
    pub fn known(host: &str, creds: Credentials, https_port: u16, rtsp_port: u16) -> Result<Self> {
        let device = ReolinkDevice::known(host, DEFAULT_PORT, creds, https_port, rtsp_port)?;
        Ok(Self::on(Arc::new(device), 0, None))
    }

    pub fn device(&self) -> &Arc<ReolinkDevice> {
        &self.device
    }

    pub fn channel(&self) -> u8 {
        self.channel
    }

    /// `Some` for a channel of an NVR or Home Hub.
    pub fn kind(&self) -> Option<DeviceKind> {
        self.kind
    }

    /// Users, time, firmware, restarts and the network are a device's, not
    /// one channel's: only a camera on its own has them here.
    pub(crate) fn own_device(&self) -> std::result::Result<(), camstead_core::driver::DriverError> {
        match self.kind {
            None => Ok(()),
            Some(_) => Err(camstead_core::driver::DriverError::Unsupported(
                "this is the recorder's, not one camera's".into(),
            )),
        }
    }

    pub fn host(&self) -> &str {
        self.device.host()
    }

    /// What reading its sounds needs to know (crate::sounds).
    pub(crate) fn sound_camera(&self) -> crate::sounds::Camera {
        crate::sounds::Camera {
            channel: self.channel,
            on_hub: self.kind.is_some(),
            doorbell: self.doorbell.load(Ordering::Relaxed),
        }
    }

    pub fn credentials(&self) -> &Credentials {
        self.device.credentials()
    }

    pub fn https_port(&self) -> u16 {
        self.device.https_port()
    }

    pub(crate) fn http(&self) -> &HttpApi {
        &self.device.http
    }

    /// RTSP URL without credentials (pass them to the RTSP client
    /// separately). RTSP numbers channels from 1 (`_02_` is channel 1),
    /// NVRs and Home Hubs included.
    pub fn rtsp_url(&self, stream: StreamId) -> String {
        let h265 = stream == StreamId::Main && self.main_h265.load(Ordering::Relaxed);
        rtsp_url_of(self.host(), self.device.rtsp_port(), self.channel, stream, h265)
    }

    /// Its main stream is H.265 (from a restore's `extra`, before `info`).
    pub fn set_main_h265(&self, h265: bool) {
        self.main_h265.store(h265, Ordering::Relaxed);
    }

    /// What the driver keeps to reconnect (`DriverInfo::extra`).
    pub fn extra(&self) -> Value {
        let mut extra = json!({ "httpsPort": self.https_port(), "rtspPort": self.device.rtsp_port() });
        if let Some(kind) = self.kind {
            extra["channel"] = json!(self.channel);
            extra["kind"] = serde_json::to_value(kind).unwrap_or(Value::Null);
        }
        if self.main_h265.load(Ordering::Relaxed) {
            extra["mainH265"] = json!(true);
        }
        extra
    }

    pub async fn info(&self) -> Result<CameraInfo> {
        let http = self.http();
        let dev = http.cmd("GetDevInfo", 0, json!({})).await?;
        let ability = http
            .cmd("GetAbility", 0, json!({ "User": { "userName": self.credentials().username } }))
            .await?;
        let enc = http.cmd("GetEnc", 0, json!({ "channel": self.channel })).await?;
        let ai = http.cmd("GetAiState", 0, json!({ "channel": self.channel })).await.ok();
        let rtsp_port = self.device.rtsp_port();
        let mut info = if self.kind.is_some() {
            let status = http
                .cmd("GetChannelstatus", 0, json!({}))
                .await
                .map(|v| parse_channel_status(&v))
                .unwrap_or_default();
            build_channel_info(&status, &ability, &enc, ai.as_ref(), rtsp_port, self.channel)
        } else {
            let hdd = http.cmd("GetHddInfo", 0, json!({})).await.ok();
            let mut info = build_info(&dev, &ability, &enc, ai.as_ref(), rtsp_port);
            info.capabilities.sd_card = hdd.as_ref().is_some_and(crate::sd::card_mounted);
            // A slot with a card in, even one to format first (2026-10-17).
            info.capabilities.card |= hdd.as_ref().is_some_and(|h| h["HddInfo"].as_array().is_some_and(|d| !d.is_empty()));
            info
        };
        self.doorbell
            .store(info.capabilities.detections.contains(&Detection::Visitor), Ordering::Relaxed);
        self.main_h265.store(
            info.streams.iter().any(|s| s.id == StreamId::Main && s.codec == "h265"),
            Ordering::Relaxed,
        );
        // A guard position: no ability flag of its own, so (as reolink_aio)
        // a pan/tilt camera with presets whose GetPtzGuard answers with a
        // ranged return time (2026-10-17).
        if let Some(ptz) = info.capabilities.ptz.as_mut()
            && ptz.presets
            && (ptz.pan || ptz.tilt)
        {
            ptz.guard = http
                .cmd_full("GetPtzGuard", 1, json!({ "channel": self.channel }))
                .await
                .ok()
                .is_some_and(|reply| crate::ptz::parse_guard(&reply).is_some());
        }
        Ok(info)
    }

    /// Days of a month with recordings of `stream` on the SD card.
    pub async fn sd_days(&self, year: i32, month: u32, stream: StreamId) -> Result<Vec<u32>> {
        let from = chrono::NaiveDate::from_ymd_opt(year, month, 1).ok_or_else(|| Error::Protocol("bad month".into()))?;
        let to = from
            .checked_add_months(chrono::Months::new(1))
            .and_then(|d| d.pred_opt())
            .ok_or_else(|| Error::Protocol("bad month".into()))?;
        let param = crate::sd::search_param(
            from.and_hms_opt(0, 0, 0).expect("midnight"),
            to.and_hms_opt(23, 59, 59).expect("end of day"),
            true,
            stream,
        );
        let _turn = self.device.sd_turn.acquire().await.map_err(|_| Error::Disconnected)?;
        let value = self.http().query_slow("Search", param).await?;
        Ok(crate::sd::parse_days(&value, year, month))
    }

    /// A day's recordings of `stream` (the card holds both: HD and
    /// Standard files of the same moments), and the camera's clock.
    pub async fn sd_files(
        &self,
        date: chrono::NaiveDate,
        stream: StreamId,
    ) -> Result<(Vec<camstead_core::driver::SdFile>, chrono::NaiveDateTime, i64)> {
        let param = crate::sd::search_param(
            date.and_hms_opt(0, 0, 0).expect("midnight"),
            date.and_hms_opt(23, 59, 59).expect("end of day"),
            false,
            stream,
        );
        let _turn = self.device.sd_turn.acquire().await.map_err(|_| Error::Disconnected)?;
        let value = self.http().query_slow("Search", param).await?;
        // Its clock as read a moment ago, mostly: one request, not two.
        let (now, dst) = self.device.clock_now().await?;
        Ok((crate::sd::parse_files(&value), now, dst))
    }

    /// The file's response, and the turn to hold until its body is read.
    pub async fn sd_download(
        &self,
        name: &str,
        range: Option<(u64, u64)>,
    ) -> Result<(reqwest::Response, tokio::sync::OwnedSemaphorePermit)> {
        if !crate::sd::valid_name(name) {
            return Err(Error::Protocol("not an SD card file".into()));
        }
        let turn = Arc::clone(&self.device.sd_turn)
            .acquire_owned()
            .await
            .map_err(|_| Error::Disconnected)?;
        Ok((self.http().download(name, range).await?, turn))
    }

    /// `small`: the camera scales it down to its sub-stream size (~30 KB instead of ~160 KB).
    pub async fn snapshot(&self, small: bool) -> Result<Bytes> {
        // Baichuan first: an HTTPS `Snap` costs the E1 Pro a TLS handshake,
        // and under load its video stalls for seconds (2026-10-09).
        match self.baichuan().await {
            Ok(bc) => {
                let _turn = self.device.snap_turn.lock().await;
                match bc.snapshot(self.channel, !small).await {
                    Ok(jpeg) => return Ok(jpeg),
                    Err(e) => debug!("snapshot over baichuan failed ({e}); using HTTPS"),
                }
            }
            Err(e) => debug!("snapshot: no baichuan session ({e}); using HTTPS"),
        }
        let size = small.then_some((640, 360));
        match self.http().snapshot(self.channel, size).await {
            Err(Error::Protocol(_)) => self.http().snapshot(self.channel, size).await,
            other => other,
        }
    }

    /// Pan/tilt over Baichuan, else HTTPS. A stop must land now: the E1
    /// Pro's HTTPS API can take seconds per TLS handshake (2026-10-09:
    /// 1–10 s, some requests timing out), Baichuan is already connected.
    pub async fn ptz(&self, req: &PtzRequest) -> Result<()> {
        let bc = match self.baichuan().await {
            Ok(bc) => Some(bc),
            Err(e) => {
                debug!("ptz: no baichuan session ({e}); using HTTPS");
                None
            }
        };
        let channel = self.channel;
        if let Some(bc) = bc {
            let sent = match req {
                PtzRequest::Move { direction, speed } => bc.ptz(channel, ptz_op(*direction), Some(speed.unwrap_or(32).clamp(1, 64))).await,
                PtzRequest::Stop => bc.ptz(channel, "Stop", None).await,
                PtzRequest::Preset { preset } => bc.ptz_preset(channel, *preset).await,
                // The guard position is the HTTPS API's (`SetPtzGuard`).
                PtzRequest::Guard => return self.ptz_http(req).await,
            };
            match sent {
                Ok(()) => return Ok(()),
                // The camera is there but busy (it refused, or didn't answer
                // in time): HTTPS would only be slower. Fail fast so the hub
                // tries the stop again over Baichuan (2026-10-10: a stop that
                // went the HTTPS way took 21 s and the camera turned to its
                // end).
                Err(e @ (Error::Status { .. } | Error::Timeout(_))) => {
                    debug!("ptz over baichuan failed ({e})");
                    return Err(e);
                }
                Err(e) => debug!("ptz over baichuan failed ({e}); using HTTPS"),
            }
        }
        self.ptz_http(req).await
    }

    async fn ptz_http(&self, req: &PtzRequest) -> Result<()> {
        let channel = self.channel;
        let (cmd, param) = match req {
            PtzRequest::Move { direction, speed } => (
                "PtzCtrl",
                json!({ "channel": channel, "op": ptz_op(*direction), "speed": speed.unwrap_or(32).clamp(1, 64) }),
            ),
            PtzRequest::Stop => ("PtzCtrl", json!({ "channel": channel, "op": "Stop" })),
            PtzRequest::Preset { preset } => ("PtzCtrl", json!({ "channel": channel, "op": "ToPos", "id": preset, "speed": 32 })),
            // reolink_aio's `set_ptz_guard(command="toPos")`.
            PtzRequest::Guard => ("SetPtzGuard", json!({ "PtzGuard": { "channel": channel, "cmdStr": "toPos" } })),
        };
        self.http().cmd(cmd, 0, param).await.map(|_| ())
    }

    /// The pan and tilt motor positions, over Baichuan.
    pub async fn ptz_position(&self) -> Result<(i64, i64)> {
        self.baichuan().await?.ptz_position(self.channel).await
    }

    /// The camera's Wi-Fi signal (Baichuan), as the camera reports it.
    pub async fn wifi_signal(&self) -> Result<i64> {
        self.baichuan().await?.wifi_signal(self.channel).await
    }

    /// Siren over Baichuan (never HTTP, see the module docs of [`crate::http`]).
    pub async fn siren(&self, on: bool, duration_seconds: Option<u32>) -> Result<()> {
        let bc = self.baichuan().await?;
        // Reolink plays the alarm sound in ~5 s loops; convert seconds to plays.
        let times = duration_seconds.map(|s| s.div_ceil(5).max(1));
        bc.siren(self.channel, on, if on { times } else { None }).await
    }

    /// The floodlight (`WhiteLed`), as reolink_aio's `GetWhiteLed`.
    pub async fn light(&self) -> Result<LightState> {
        let value = self.http().cmd("GetWhiteLed", 0, json!({ "channel": self.channel })).await?;
        Ok(parse_white_led(&value))
    }

    /// Switch or dim the floodlight (reolink_aio's `set_whiteled`), then read it back.
    pub async fn set_light(&self, req: &LightRequest) -> Result<LightState> {
        let mut led = json!({ "channel": self.channel, "state": u8::from(req.on) });
        if let Some(bright) = req.brightness {
            led["bright"] = json!(bright.min(100));
        }
        self.http().cmd("SetWhiteLed", 0, json!({ "WhiteLed": led })).await?;
        self.light().await
    }

    /// Privacy mode over Baichuan (the HTTP `GetPrivacyMode` probe is unavailable on the E1 Pro).
    pub async fn privacy(&self) -> Result<bool> {
        self.baichuan().await?.privacy(self.channel).await
    }

    /// Switch privacy mode; returns the state read back from the camera.
    pub async fn set_privacy(&self, on: bool) -> Result<bool> {
        self.baichuan().await?.set_privacy(self.channel, on).await
    }

    // ---- the camera's own rules (crate::rules, ADR 0042)

    /// Whether Baichuan's abilities (199) give this channel rules.
    pub async fn has_linkages(&self) -> bool {
        match self.baichuan().await {
            Ok(bc) => bc
                .request(crate::rules::ABILITIES, None, "")
                .await
                .is_ok_and(|reply| crate::rules::has_linkages(&reply, self.channel)),
            Err(_) => false,
        }
    }

    /// The camera's own rules, read fresh.
    pub async fn camera_rules(&self) -> Result<camstead_core::camera_rules::CameraRules> {
        let _guard = self.device.settings_lock.lock().await;
        crate::rules::list(&self.baichuan().await?, self.channel).await
    }

    /// Switch one of them; every rule read back after.
    pub async fn set_camera_rule(&self, id: u32, enabled: bool) -> Result<camstead_core::camera_rules::CameraRules> {
        let _guard = self.device.settings_lock.lock().await;
        crate::rules::set(&self.baichuan().await?, self.channel, id, enabled).await
    }

    /// Pushes from the device (every channel's: filter on
    /// [`Self::channel`]). Each call returns a fresh receiver on a live
    /// subscription; a [`Push::Disconnected`] means call this again.
    pub async fn events(&self) -> Result<broadcast::Receiver<Push>> {
        self.device.events().await
    }

    pub(crate) async fn baichuan(&self) -> Result<BaichuanClient> {
        self.device.baichuan().await
    }

    /// Lets go of the device; the last channel closed logs out.
    pub async fn close(&self) {
        if !self.closed.swap(true, Ordering::SeqCst) && self.device.release() {
            self.device.shutdown().await;
        }
    }
}

/// `rtsp://host[:port]/h264Preview_NN_stream`, `NN` = channel + 1.
pub fn rtsp_url(host: &str, port: u16, channel: u8, stream: StreamId) -> String {
    rtsp_url_of(host, port, channel, stream, false)
}

/// The same, `h265Preview_…` for a stream the camera sends in H.265 (its
/// main stream when `mainEncType` is 1, as reolink_aio names it). Not yet
/// seen on hardware: the test E1 Pro is H.264 (ADR 0049).
pub fn rtsp_url_of(host: &str, port: u16, channel: u8, stream: StreamId, h265: bool) -> String {
    let port = if port == 554 { String::new() } else { format!(":{port}") };
    let codec = if h265 { "h265" } else { "h264" };
    format!(
        "rtsp://{host}{port}/{codec}Preview_{:02}_{}",
        u16::from(channel) + 1,
        stream.as_str()
    )
}

fn parse_white_led(value: &Value) -> LightState {
    let led = &value["WhiteLed"];
    LightState {
        on: led["state"].as_u64() == Some(1),
        brightness: led["bright"].as_u64().map(|b| b.min(100) as u8),
    }
}

fn ptz_op(d: PtzDirection) -> &'static str {
    match d {
        PtzDirection::Left => "Left",
        PtzDirection::Right => "Right",
        PtzDirection::Up => "Up",
        PtzDirection::Down => "Down",
        PtzDirection::LeftUp => "LeftUp",
        PtzDirection::LeftDown => "LeftDown",
        PtzDirection::RightUp => "RightUp",
        PtzDirection::RightDown => "RightDown",
    }
}

/// Where `GetAbility` keeps a camera's abilities: `abilityChn[channel]`,
/// and for a camera on its own the top level too (its host abilities).
#[derive(Clone, Copy)]
pub(crate) struct Abilities<'a> {
    root: &'a Value,
    channel: usize,
    /// A camera on its own: a key missing from `abilityChn[0]` is read
    /// from the top level. An NVR's top level is the recorder's own.
    host_fallback: bool,
}

impl<'a> Abilities<'a> {
    pub(crate) fn camera(ability: &'a Value) -> Self {
        Self {
            root: ability,
            channel: 0,
            host_fallback: true,
        }
    }

    pub(crate) fn channel(ability: &'a Value, channel: u8) -> Self {
        Self {
            root: ability,
            channel: usize::from(channel),
            host_fallback: false,
        }
    }

    fn entry(&self, key: &str) -> Option<&'a Value> {
        let chn = &self.root["Ability"]["abilityChn"][self.channel][key];
        if chn.is_object() {
            return Some(chn);
        }
        let host = &self.root["Ability"][key];
        (self.host_fallback && host.is_object()).then_some(host)
    }

    pub(crate) fn ver(&self, key: &str) -> u64 {
        self.entry(key).and_then(|e| e["ver"].as_u64()).unwrap_or(0)
    }

    fn permitted(&self, key: &str) -> bool {
        self.entry(key)
            .is_some_and(|e| e["permit"].as_u64().unwrap_or(0) > 0 && e["ver"].as_u64().unwrap_or(0) > 0)
    }
}

/// What a camera can do, from its abilities (and, when read, its encoder
/// and AI state).
pub(crate) fn capabilities(ab: Abilities<'_>, enc: Option<&Value>, ai: Option<&Value>) -> Capabilities {
    let ptz = ab.permitted("ptzCtrl").then(|| {
        let ptz_type = ab.ver("ptzType");
        let tilt = ab.ver("supportPt") > 0 || matches!(ptz_type, 2..=5);
        let presets = ab.permitted("ptzPreset");
        PtzCaps {
            pan: true,
            tilt,
            // ptzType 1 = zoom-only lens, 2/4 = full PTZ; 3 = pan/tilt (E1 Pro).
            zoom: matches!(ptz_type, 1 | 2 | 4),
            presets,
            // Read from GetPtzGuard in `info`.
            guard: false,
            // The flag, not GetPtzPatrol: the E1 Pro (`ptzPatrol` ver 0)
            // answers it with placeholder patrols (2026-10-05).
            patrol: presets && ab.ver("ptzPatrol") > 0,
            // GetAiCfg's `bSmartTrack` (the `tracking` settings section).
            tracking: ab.ver("aiTrack") > 0,
            // PtzCheck (reolink_aio's `ptz_callibrate`).
            calibrate: ab.ver("supportPtzCalibration") > 0 || ab.ver("supportPtzCheck") > 0,
        }
    });

    let mut detections = Vec::new();
    if ab.permitted("alarmMd") || ab.permitted("supportMd") {
        detections.push(Detection::Motion);
    }
    let ai_support = |key: &str| ai.is_some_and(|a| a[key]["support"].as_u64() == Some(1));
    if ai_support("people") || ab.ver("supportAiPeople") > 0 {
        detections.push(Detection::Person);
    }
    if ai_support("vehicle") || ab.ver("supportAiVehicle") > 0 {
        detections.push(Detection::Vehicle);
    }
    if ai_support("dog_cat") || ab.ver("supportAiDogCat") > 0 || ab.ver("supportAiAnimal") > 0 {
        detections.push(Detection::Pet);
    }

    // A doorbell (GetAiState's `visitor`, as reolink_aio): its presses are
    // `visitor` detections, and it has sounds of its own (2026-10-17). The
    // Video Doorbell WiFi (D340W, v3.0.0.6460) has neither: no `visitor` in
    // GetAiState, no `doorbellVersion`; its doorbell abilities say it
    // (2026-12-05, `tests/fixtures/doorbell_ability.json`).
    let doorbell = ai_support("visitor")
        || ab.ver("doorbellVersion") > 0
        || ab.ver("supportVisitorLoudspeaker") > 0
        || ab.ver("supportDoorbellLight") > 0;
    if doorbell {
        detections.push(Detection::Visitor);
    }

    let siren = ab.permitted("alarmAudio") || ab.ver("supportAudioAlarm") > 0;
    let light = ab.ver("floodLight") > 0 || ab.ver("supportFLswitch") > 0;
    Capabilities {
        ptz,
        siren,
        light,
        talk: false, // read over RTSP in refresh_info
        audio: enc.is_some_and(|e| e["Enc"]["audio"].as_u64() == Some(1)),
        snapshot: ab.permitted("snap"),
        detections,
        privacy: false, // read over Baichuan in refresh_info
        sd_card: false, // GetHddInfo, in info()
        // Checked on cameras on their own; Reolink says NVRs don't post webhooks.
        alert_webhook: ab.host_fallback && ab.ver("supportWebhook") > 0,
        // FTPS upload (checked on the E1 Pro: `supportFtpsEncrypt` 1).
        self_upload: ab.host_fallback && ab.ver("supportFtpsEncrypt") > 0,
        battery: ab.ver("battery") > 0,
        // GetMdAlarm / GetAiAlarm (crate::detection).
        detection_settings: ab.permitted("alarmMd")
            || ab.ver("supportMd") > 0
            || ab.ver("supportAiSensitivity") > 0
            || ab.ver("supportAiDetectConfig") > 0,
        // GetMask (`mask` 1 on the E1 Pro, maxAreas 4).
        privacy_masks: ab.ver("mask") > 0,
        // GetEmailV20 / GetFtpV20 (crate::mail, crate::ftp), on a camera on
        // its own. As reolink_aio: not where Reolink's smart linking
        // (`supportIfttt`) runs them. The E1 Pro: `email` ver 3, `ftp` ver 6.
        camera_email: ab.host_fallback && ab.permitted("email") && ab.ver("supportIfttt") == 0,
        camera_ftp: ab.host_fallback && ab.permitted("ftp") && ab.ver("supportIfttt") == 0,
        // GetAudioAlarm(V20): every Reolink siren has its alarm switch
        // (reolink_aio's `siren` needs that reply); crate::siren.
        siren_settings: siren,
        // GetWhiteLed and the floodlight task (crate::light).
        light_settings: light,
        // Users, time, firmware, restart, reset and network (crate::admin,
        // crate::network): a camera on its own; an NVR's are the
        // recorder's. The E1 Pro: `user` 1, `time` 6, `reboot` 1,
        // `restore` 1, `localLink` 1, `upgrade` 2.
        admin: if ab.host_fallback {
            camstead_core::admin::AdminCaps {
                users: ab.ver("user") > 0,
                time: ab.ver("time") > 0,
                firmware: true,
                // HTTPS `Reboot`, else Baichuan's (every Reolink has one).
                restart: true,
                factory_reset: ab.ver("restore") > 0,
                network: ab.ver("localLink") > 0,
                // GetWifi / SetWifi / ScanWifi (crate::wifi, ADR 0045): the
                // E1 Pro has `wifi` ver 1 and `wifiTest` ver 1.
                wifi: ab.ver("wifi") > 0,
            }
        } else {
            camstead_core::admin::AdminCaps::default()
        },
        // The camera's own rules (crate::rules, ADR 0042): `supportIfttt`
        // here, or Baichuan's `linkages`, read in refresh_info. The E1 Pro:
        // `supportIfttt` ver 0.
        camera_rules: ab.ver("supportIfttt") > 0,
        // The card's page (crate::card): a camera on its own with a slot
        // (`sdCard` 1 on the E1 Pro; GetHddInfo listing a disk also counts,
        // in info()). An NVR's disks are the recorder's.
        card: ab.host_fallback && ab.ver("sdCard") > 0,
        // Its sounds (crate::sounds): a speaker whose level it reports
        // (`supportAoAdjust` 1 on the E1 Pro, or a siren, which plays on
        // it) or a doorbell. A Home Hub's channel adds the hub's tunes.
        sounds: siren || ab.ver("supportAoAdjust") > 0 || doorbell,
        // The ONVIF driver's H.265 to H.264 switch (ADR 0051); Reolink's
        // encoder is the `display` settings section.
        codec_switch: false,
        // Its video is local (Reolink's P2P is never used, rule 2).
        cloud_video: None,
        local_video: false,
    }
}

fn streams(ab: Abilities<'_>, enc: &Value) -> Vec<StreamInfo> {
    let main_codec = if ab.ver("mainEncType") == 1 { "h265" } else { "h264" };
    let stream = |id: StreamId, v: &Value, codec: &str| -> Option<StreamInfo> {
        let (w, h) = v["size"].as_str()?.split_once('*')?;
        Some(StreamInfo {
            id,
            codec: codec.to_string(),
            width: w.trim().parse().ok()?,
            height: h.trim().parse().ok()?,
            fps: v["frameRate"].as_u64().unwrap_or(0) as u32,
            bitrate_kbps: v["bitRate"].as_u64().unwrap_or(0) as u32,
        })
    };
    let e = &enc["Enc"];
    [
        stream(StreamId::Main, &e["mainStream"], main_codec),
        stream(StreamId::Sub, &e["subStream"], "h264"),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The streams `GetEnc` describes, with no abilities at hand: the codec
/// is the hub's to keep (it doesn't change with the encoder's settings).
pub(crate) fn encoder_streams(enc: &Value) -> Vec<StreamInfo> {
    streams(Abilities::camera(&Value::Null), enc)
}

/// A camera on its own.
pub(crate) fn build_info(dev: &Value, ability: &Value, enc: &Value, ai: Option<&Value>, rtsp_port: u16) -> CameraInfo {
    let d = &dev["DevInfo"];
    let s = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let ab = Abilities::camera(ability);
    CameraInfo {
        name: s(&d["name"]).unwrap_or_else(|| "Camera".to_string()),
        model: s(&d["model"]),
        firmware: s(&d["firmVer"]),
        serial: s(&d["serial"]),
        capabilities: capabilities(ab, Some(enc), ai),
        streams: streams(ab, enc),
        rtsp_port,
    }
}

/// One channel of an NVR or Home Hub: its name and model come from
/// `GetChannelstatus`, its abilities from `abilityChn[channel]`. The
/// recorder's firmware and serial aren't the camera's, and its disk isn't
/// an SD card (`sd_card` stays off).
pub(crate) fn build_channel_info(
    status: &[ChannelStatus],
    ability: &Value,
    enc: &Value,
    ai: Option<&Value>,
    rtsp_port: u16,
    channel: u8,
) -> CameraInfo {
    let ab = Abilities::channel(ability, channel);
    let st = status.iter().find(|s| s.channel == channel).cloned().unwrap_or(ChannelStatus {
        channel,
        name: None,
        online: true,
        model: None,
    });
    let mut capabilities = capabilities(ab, Some(enc), ai);
    capabilities.snapshot = true;
    CameraInfo {
        name: channel_name(&st),
        model: st.model,
        firmware: None,
        serial: None,
        capabilities,
        streams: streams(ab, enc),
        rtsp_port,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shapes recorded from the test E1 Pro on 2026-10-04 (trimmed).
    #[test]
    fn builds_e1_pro_info() {
        let dev = json!({ "DevInfo": { "name": "Living Room", "model": "E1 Pro", "firmVer": "v3.1.0.4417_2412122130", "serial": "000000000000000" } });
        let ability = json!({ "Ability": {
            "abilityChn": [{
                "ptzCtrl": { "permit": 6, "ver": 1 }, "ptzType": { "permit": 6, "ver": 3 }, "ptzPreset": { "permit": 6, "ver": 1 },
                "supportPt": { "permit": 6, "ver": 1 }, "alarmMd": { "permit": 6, "ver": 1 }, "alarmAudio": { "permit": 6, "ver": 1 },
                "snap": { "permit": 6, "ver": 1 }, "mask": { "permit": 6, "ver": 1 }, "supportAiPeople": { "permit": 6, "ver": 1 }, "supportAiDogCat": { "permit": 6, "ver": 1 },
                "mainEncType": { "permit": 0, "ver": 0 }, "ftp": { "permit": 6, "ver": 6 },
                "ptzPatrol": { "permit": 7, "ver": 0 }, "aiTrack": { "permit": 6, "ver": 1 },
                "supportPtzCalibration": { "permit": 6, "ver": 1 }, "supportPtzCheck": { "permit": 7, "ver": 1 },
                "floodLight": { "permit": 0, "ver": 0 }, "supportFLswitch": { "permit": 0, "ver": 0 }
            }],
            "email": { "permit": 6, "ver": 3 }, "supportIfttt": { "permit": 0, "ver": 0 },
            "user": { "permit": 6, "ver": 1 }, "time": { "permit": 6, "ver": 6 }, "reboot": { "permit": 1, "ver": 1 },
            "restore": { "permit": 1, "ver": 1 }, "localLink": { "permit": 6, "ver": 1 }, "upgrade": { "permit": 1, "ver": 2 },
            "sdCard": { "permit": 6, "ver": 1 },
            "wifi": { "permit": 6, "ver": 1 }, "wifiTest": { "permit": 6, "ver": 1 }
        }});
        let enc = json!({ "Enc": {
            "mainStream": { "bitRate": 3072, "frameRate": 20, "size": "2880*1616" },
            "subStream": { "bitRate": 1024, "frameRate": 10, "size": "896*512" }
        }});
        let ai = json!({ "people": { "support": 1 }, "dog_cat": { "support": 1 }, "vehicle": { "support": 0 } });
        let info = build_info(&dev, &ability, &enc, Some(&ai), 554);

        assert_eq!(info.name, "Living Room");
        assert_eq!(info.model.as_deref(), Some("E1 Pro"));
        assert_eq!(
            info.capabilities.ptz,
            Some(PtzCaps {
                pan: true,
                tilt: true,
                zoom: false,
                presets: true,
                // The guard comes from GetPtzGuard, read in `info`.
                guard: false,
                // ptzPatrol ver 0: the placeholder patrols don't count.
                patrol: false,
                tracking: true,
                calibrate: true,
            })
        );
        assert!(info.capabilities.siren && info.capabilities.snapshot);
        // Siren settings, but no floodlight (the placeholder WhiteLed doesn't count).
        assert!(info.capabilities.siren_settings);
        assert!(!info.capabilities.light && !info.capabilities.light_settings);
        assert!(!info.capabilities.battery);
        assert!(info.capabilities.detection_settings && info.capabilities.privacy_masks);
        assert!(info.capabilities.camera_email && info.capabilities.camera_ftp);
        // Its users, time, firmware, restart, reset and network.
        let admin = info.capabilities.admin;
        assert!(admin.users && admin.time && admin.firmware && admin.restart && admin.factory_reset && admin.network);
        // Its Wi-Fi (`wifi` ver 1 on the E1 Pro, 2026-10-18, ADR 0045).
        assert!(admin.wifi);
        // Its card's page and its sounds (2026-10-17); not a doorbell.
        assert!(info.capabilities.card && info.capabilities.sounds);
        assert_eq!(
            info.capabilities.detections,
            vec![Detection::Motion, Detection::Person, Detection::Pet]
        );
        assert_eq!(info.streams.len(), 2);
        assert_eq!(
            (info.streams[0].width, info.streams[0].height, info.streams[0].codec.as_str()),
            (2880, 1616, "h264")
        );
        assert_eq!(info.streams[1].fps, 10);
    }

    /// The owner's Video Doorbell WiFi (D340W, firmware v3.0.0.6460): no
    /// `visitor` in GetAiState and no `doorbellVersion`, still a doorbell.
    #[test]
    fn the_video_doorbell_wifi_is_a_doorbell() {
        let ability: Value = serde_json::from_str(include_str!("../tests/fixtures/doorbell_ability.json")).unwrap();
        let ai: Value = serde_json::from_str(include_str!("../tests/fixtures/doorbell_ai_state.json")).unwrap();
        let caps = capabilities(Abilities::camera(&ability), None, Some(&ai));
        assert_eq!(
            caps.detections,
            vec![
                Detection::Motion,
                Detection::Person,
                Detection::Vehicle,
                Detection::Pet,
                Detection::Visitor
            ]
        );
        assert!(caps.sounds);
        // A camera that isn't one stays as it was.
        let e1 = json!({ "Ability": { "abilityChn": [{ "alarmMd": { "permit": 6, "ver": 1 } }] } });
        assert!(
            !capabilities(Abilities::camera(&e1), None, None)
                .detections
                .contains(&Detection::Visitor)
        );
    }

    #[test]
    fn a_camera_on_its_own_reads_host_abilities_an_nvr_channel_does_not() {
        // The top level of an NVR's GetAbility is the recorder's own.
        let ability = json!({ "Ability": {
            "supportAudioAlarm": { "permit": 6, "ver": 1 },
            "abilityChn": [{ "snap": { "permit": 6, "ver": 1 } }, { "battery": { "permit": 6, "ver": 1 } }]
        }});
        assert!(capabilities(Abilities::camera(&ability), None, None).siren);
        assert!(!capabilities(Abilities::channel(&ability, 0), None, None).siren);
        assert!(capabilities(Abilities::channel(&ability, 1), None, None).battery);
        // No motion, AI or mask abilities: nothing to set.
        let none = capabilities(Abilities::channel(&ability, 1), None, None);
        assert!(!none.detection_settings && !none.privacy_masks);
        // An NVR's channel: the recorder mails and uploads, not the camera.
        assert!(!none.camera_email && !none.camera_ftp);
        assert!(!capabilities(Abilities::channel(&ability, 0), None, None).battery);
        // A channel past the end of abilityChn has nothing.
        assert_eq!(capabilities(Abilities::channel(&ability, 7), None, None), Capabilities::default());
    }

    #[test]
    fn reads_white_led_state() {
        // GetWhiteLed shape as reolink_aio parses it (state 0/1, bright 0-100).
        let v = json!({ "WhiteLed": { "bright": 85, "channel": 0, "mode": 1, "state": 1 } });
        assert_eq!(
            parse_white_led(&v),
            LightState {
                on: true,
                brightness: Some(85)
            }
        );
        let off = json!({ "WhiteLed": { "channel": 0, "state": 0 } });
        assert_eq!(
            parse_white_led(&off),
            LightState {
                on: false,
                brightness: None
            }
        );
    }

    #[test]
    fn rtsp_urls_have_no_credentials() {
        let cam = ReolinkCamera::known(
            "192.0.2.157",
            Credentials {
                username: "admin".into(),
                password: "pw".into(),
            },
            443,
            554,
        )
        .unwrap();
        assert_eq!(cam.rtsp_url(StreamId::Sub), "rtsp://192.0.2.157/h264Preview_01_sub");
        assert!(!cam.rtsp_url(StreamId::Main).contains("pw"));
        assert!(cam.extra().get("mainH265").is_none());
        // An H.265 main (`mainEncType` 1, ADR 0049): its own path, kept in
        // `extra` for a restore; sub stays H.264.
        cam.set_main_h265(true);
        assert_eq!(cam.rtsp_url(StreamId::Main), "rtsp://192.0.2.157/h265Preview_01_main");
        assert_eq!(cam.rtsp_url(StreamId::Sub), "rtsp://192.0.2.157/h264Preview_01_sub");
        assert_eq!(cam.extra()["mainH265"], true);
    }

    #[test]
    fn an_h265_main_is_said_from_its_abilities() {
        let enc = json!({ "Enc": {
            "mainStream": { "size": "3840*2160", "frameRate": 20, "bitRate": 6144 },
            "subStream": { "size": "640*360", "frameRate": 10, "bitRate": 256 },
        } });
        let ability = json!({ "Ability": { "abilityChn": [ { "mainEncType": { "permit": 0, "ver": 1 } } ] } });
        let s = streams(Abilities::camera(&ability), &enc);
        assert_eq!((s[0].id, s[0].codec.as_str()), (StreamId::Main, "h265"));
        assert_eq!((s[1].id, s[1].codec.as_str()), (StreamId::Sub, "h264"));
    }

    #[test]
    fn rtsp_numbers_channels_from_one() {
        // reolink_aio's `get_rtsp_stream_source`: `Preview_{channel + 1:02d}`.
        assert_eq!(rtsp_url("10.0.0.5", 554, 0, StreamId::Main), "rtsp://10.0.0.5/h264Preview_01_main");
        assert_eq!(rtsp_url("10.0.0.5", 554, 1, StreamId::Sub), "rtsp://10.0.0.5/h264Preview_02_sub");
        assert_eq!(
            rtsp_url("10.0.0.5", 8554, 11, StreamId::Sub),
            "rtsp://10.0.0.5:8554/h264Preview_12_sub"
        );
    }
}
