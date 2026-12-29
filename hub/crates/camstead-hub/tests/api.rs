//! The hub API end to end (router + store + camera manager + media engine),
//! with a fake camera driver instead of a real camera.

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use camstead_core::api::*;
use camstead_core::clock::{Clock, FakeClock, SystemClock};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource};
use camstead_hub::cameras::Notifier;
use camstead_hub::net::Interfaces;
use camstead_hub::reach::Turn;
use camstead_hub::state::AppState;
use camstead_hub::{HubOptions, api};
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::sync::broadcast;
use tower::ServiceExt;

const JPEG: &[u8] = &[0xff, 0xd8, 0xff, 0xe0, 0, 0x10, b'J', b'F', b'I', b'F', 0xff, 0xd9];
/// A recording on the fake camera's SD card.
const SD_FILE: &[u8] = b"\0\0\0\x14ftypmp42\0\0\0\0isommp42 fake sd recording";

#[derive(Default)]
struct FakeCalls {
    ptz: Vec<PtzRequest>,
    siren: Vec<bool>,
    privacy: Vec<bool>,
    /// What the fake camera reports for privacy mode.
    private: bool,
    light: LightState,
    lights: Vec<LightRequest>,
    /// Where the camera posts its own alerts (cloud alerts), and its tests.
    webhook: Option<String>,
    webhook_tests: Vec<String>,
    webhook_test_fails: bool,
    /// The camera's own push, which its webhook needs (Reolink).
    push_on: bool,
    /// What the camera was set to upload itself (Phone only), and its tests.
    self_upload: Option<camstead_core::driver::SelfUpload>,
    self_upload_tests: u32,
    self_upload_cleared: u32,
    /// The camera's detection settings and masks (None: it has none), and
    /// the writes that reached it.
    detection: Option<camstead_core::detection::DetectionSettings>,
    detection_writes: Vec<camstead_core::detection::DetectionPatch>,
    masks: Option<camstead_core::detection::PrivacyMasks>,
    mask_writes: Vec<camstead_core::detection::PrivacyMasksPatch>,
    /// PTZ presets, guard, patrol, calibration; siren and light settings
    /// (2026-10-17).
    controls: FakeControls,
    /// The card's week (None: the camera has none), and the writes.
    sd_schedule: Option<camstead_core::recordings::SdSchedule>,
    sd_schedule_writes: Vec<camstead_core::recordings::SdSchedulePatch>,
    /// The camera's own Record audio (None: it has no such setting).
    record_audio: Option<bool>,
    /// Drivers made for cameras the hub already had (each one logs in).
    restores: u32,
}

fn sounds(on: bool) -> camstead_core::settings::CameraSettings {
    camstead_core::settings::CameraSettings {
        section: "sounds".into(),
        fields: vec![camstead_core::settings::CameraSetting {
            id: "recordAudio".into(),
            kind: camstead_core::settings::SettingKind::Toggle,
            value: json!(on),
            writable: true,
            options: vec![],
            min: None,
            max: None,
            max_length: None,
        }],
    }
}

struct FakeDriver {
    host: String,
    events: broadcast::Sender<DriverEvent>,
    calls: Arc<Mutex<FakeCalls>>,
}

#[async_trait]
impl CameraDriver for FakeDriver {
    fn host(&self) -> &str {
        &self.host
    }
    fn stream_source(&self, stream: StreamId) -> StreamSource {
        // Nothing listens on port 9: the media source just keeps retrying.
        StreamSource {
            url: format!("rtsp://127.0.0.1:9/{}", stream.as_str()),
            username: "u".into(),
            password: "p".into(),
        }
    }
    async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        Ok(bytes::Bytes::from_static(JPEG))
    }
    async fn ptz(&self, req: &PtzRequest) -> Result<(), DriverError> {
        self.calls.lock().unwrap().ptz.push(req.clone());
        Ok(())
    }
    async fn siren(&self, on: bool, duration: Option<u32>) -> Result<(), DriverError> {
        let mut calls = self.calls.lock().unwrap();
        calls.siren.push(on);
        calls.controls.siren_seconds.push(duration);
        Ok(())
    }
    async fn privacy(&self) -> Result<bool, DriverError> {
        Ok(self.calls.lock().unwrap().private)
    }
    async fn light(&self) -> Result<LightState, DriverError> {
        Ok(self.calls.lock().unwrap().light)
    }
    async fn sd_days(&self, year: i32, month: u32, _stream: StreamId) -> Result<Vec<u32>, DriverError> {
        Ok(if (year, month) == (2026, 10) { vec![4, 8] } else { vec![] })
    }
    fn records_audio_setting(&self) -> bool {
        self.calls.lock().unwrap().record_audio.is_some()
    }
    async fn record_audio(&self) -> Result<bool, DriverError> {
        self.calls
            .lock()
            .unwrap()
            .record_audio
            .ok_or(DriverError::Unsupported("record audio".into()))
    }
    async fn settings(&self, section: &str) -> Result<camstead_core::settings::CameraSettings, DriverError> {
        match (section, self.calls.lock().unwrap().record_audio) {
            ("sounds", Some(on)) => Ok(sounds(on)),
            _ => Err(DriverError::Unsupported("camera settings".into())),
        }
    }
    async fn set_setting(
        &self,
        section: &str,
        patch: &camstead_core::settings::SettingPatch,
    ) -> Result<camstead_core::settings::CameraSettings, DriverError> {
        let mut calls = self.calls.lock().unwrap();
        match (section, patch.field.as_str(), calls.record_audio, patch.value.as_bool()) {
            ("sounds", "recordAudio", Some(_), Some(on)) => {
                calls.record_audio = Some(on);
                Ok(sounds(on))
            }
            _ => Err(DriverError::Unsupported("camera settings".into())),
        }
    }
    async fn sd_schedule(&self) -> Result<camstead_core::recordings::SdSchedule, DriverError> {
        let calls = self.calls.lock().unwrap();
        calls.sd_schedule.clone().ok_or(DriverError::Unsupported("card schedule".into()))
    }
    async fn set_sd_schedule(
        &self,
        patch: &camstead_core::recordings::SdSchedulePatch,
    ) -> Result<camstead_core::recordings::SdSchedule, DriverError> {
        let mut calls = self.calls.lock().unwrap();
        let current = calls.sd_schedule.clone().ok_or(DriverError::Unsupported("card schedule".into()))?;
        current.check(patch)?;
        let mut next = current;
        for w in &patch.schedule {
            if let Some(slot) = next.schedule.iter_mut().find(|s| s.trigger == w.trigger) {
                *slot = w.clone();
            }
        }
        let next = next.sealed();
        calls.sd_schedule = Some(next.clone());
        calls.sd_schedule_writes.push(patch.clone());
        Ok(next)
    }
    async fn sd_files(
        &self,
        date: chrono::NaiveDate,
        stream: StreamId,
    ) -> Result<(Vec<camstead_core::driver::SdFile>, camstead_core::driver::CameraClock), DriverError> {
        let file = |h: u32, m: u32, s: u32, secs: i64, dst: bool, tag: &str| camstead_core::driver::SdFile {
            // The card's HD file of the same moment (Reolink keeps both).
            name: if stream == StreamId::Main {
                format!("Mp4Record/{date}/Rec_{tag}_main.mp4")
            } else {
                format!("Mp4Record/{date}/Rec_{tag}.mp4")
            },
            start: date.and_hms_opt(h, m, s).unwrap(),
            end: date.and_hms_opt(h, m, s).unwrap() + chrono::Duration::seconds(secs),
            size_bytes: SD_FILE.len() as u64,
            stream,
            dst,
        };
        // A camera in New York in summer time (UTC-4), 20 s fast.
        let clock = camstead_core::driver::CameraClock {
            local_now: (chrono::Utc::now() - chrono::Duration::hours(4) + chrono::Duration::seconds(20)).naive_utc(),
            dst_offset_secs: 3600,
            dst_now: true,
        };
        Ok((
            vec![file(6, 51, 52, 29, true, "summer"), file(23, 35, 13, 26, false, "winter")],
            clock,
        ))
    }
    async fn sd_download(&self, name: &str, range: Option<(u64, u64)>) -> Result<camstead_core::driver::SdBody, DriverError> {
        if !name.starts_with("Mp4Record/") {
            return Err(DriverError::Other("not an SD card file".into()));
        }
        let total = SD_FILE.len() as u64;
        let (range, bytes) = match range {
            Some((a, b)) => {
                let b = b.min(total - 1);
                (Some((a, b)), SD_FILE[a as usize..=b as usize].to_vec())
            }
            None => (None, SD_FILE.to_vec()),
        };
        Ok(camstead_core::driver::SdBody {
            total,
            range,
            stream: futures::stream::once(async move { Ok(bytes::Bytes::from(bytes)) }).boxed(),
        })
    }
    async fn set_light(&self, req: &LightRequest) -> Result<LightState, DriverError> {
        let mut calls = self.calls.lock().unwrap();
        calls.lights.push(*req);
        calls.light = LightState {
            on: req.on,
            brightness: req.brightness.or(calls.light.brightness),
        };
        Ok(calls.light)
    }
    async fn set_privacy(&self, on: bool) -> Result<bool, DriverError> {
        let mut calls = self.calls.lock().unwrap();
        calls.privacy.push(on);
        if self.host != "192.168.1.66" {
            calls.private = on; // .66 is a camera that ignores the request
        }
        Ok(calls.private)
    }
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let rx = self.events.subscribe();
        Ok(futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.ok().map(|e| (e, rx)) }).boxed())
    }
    async fn close(&self) {}
    async fn set_alert_webhook(&self, url: &str) -> Result<bool, DriverError> {
        let mut calls = self.calls.lock().unwrap();
        calls.webhook = Some(url.to_string());
        Ok(!std::mem::replace(&mut calls.push_on, true))
    }
    async fn clear_alert_webhook(&self, restore: bool) -> Result<(), DriverError> {
        let mut calls = self.calls.lock().unwrap();
        calls.webhook = None;
        if restore {
            calls.push_on = false;
        }
        Ok(())
    }
    async fn test_alert_webhook(&self, url: &str) -> Result<bool, DriverError> {
        let mut calls = self.calls.lock().unwrap();
        calls.webhook_tests.push(url.to_string());
        Ok(!calls.webhook_test_fails)
    }
    async fn set_self_upload(&self, upload: &camstead_core::driver::SelfUpload) -> Result<(), DriverError> {
        self.calls.lock().unwrap().self_upload = Some(upload.clone());
        Ok(())
    }
    async fn clear_self_upload(&self) -> Result<(), DriverError> {
        let mut calls = self.calls.lock().unwrap();
        calls.self_upload = None;
        calls.self_upload_cleared += 1;
        Ok(())
    }
    async fn test_self_upload(&self, _upload: &camstead_core::driver::SelfUpload) -> Result<bool, DriverError> {
        self.calls.lock().unwrap().self_upload_tests += 1;
        Ok(true)
    }
    async fn detection(&self) -> Result<camstead_core::detection::DetectionSettings, DriverError> {
        let calls = self.calls.lock().unwrap();
        calls.detection.clone().ok_or_else(|| DriverError::Unsupported("detection".into()))
    }
    async fn set_detection(
        &self,
        patch: &camstead_core::detection::DetectionPatch,
    ) -> Result<camstead_core::detection::DetectionSettings, DriverError> {
        let mut calls = self.calls.lock().unwrap();
        let settings = calls
            .detection
            .as_mut()
            .ok_or_else(|| DriverError::Unsupported("detection".into()))?;
        let t = settings
            .types
            .iter_mut()
            .find(|t| t.kind == patch.kind)
            .ok_or_else(|| DriverError::Unsupported("kind".into()))?;
        t.check(patch)?;
        if let Some(v) = patch.sensitivity {
            t.sensitivity.as_mut().unwrap().value = v;
        }
        if let Some(cells) = &patch.zone {
            t.zone.as_mut().unwrap().cells = cells.clone();
        }
        if patch.enabled.is_some() {
            t.enabled = patch.enabled;
        }
        *t = t.clone().sealed();
        let after = settings.clone();
        calls.detection_writes.push(patch.clone());
        Ok(after)
    }
    async fn privacy_masks(&self) -> Result<camstead_core::detection::PrivacyMasks, DriverError> {
        let calls = self.calls.lock().unwrap();
        calls.masks.clone().ok_or_else(|| DriverError::Unsupported("masks".into()))
    }
    async fn set_privacy_masks(
        &self,
        patch: &camstead_core::detection::PrivacyMasksPatch,
    ) -> Result<camstead_core::detection::PrivacyMasks, DriverError> {
        let mut calls = self.calls.lock().unwrap();
        let masks = calls.masks.as_mut().ok_or_else(|| DriverError::Unsupported("masks".into()))?;
        masks.check(patch)?;
        masks.enabled = patch.enabled;
        masks.areas = patch.areas.clone();
        *masks = masks.clone().sealed();
        let after = masks.clone();
        calls.mask_writes.push(patch.clone());
        Ok(after)
    }

    // ---- PTZ presets, guard, patrol, calibration; siren and light settings
    // (2026-10-17): FakeControls below.
    async fn ptz_presets(&self) -> Result<camstead_core::ptz::PtzPresets, DriverError> {
        Ok(self.calls.lock().unwrap().controls.presets())
    }
    async fn save_ptz_preset(&self, name: &str) -> Result<camstead_core::ptz::PtzPreset, DriverError> {
        let mut calls = self.calls.lock().unwrap();
        let c = &mut calls.controls;
        let name = c.presets().name(name)?;
        if c.presets().full() {
            return Err(DriverError::InvalidSetting("full".into()));
        }
        let id = (0..).find(|id| c.saved.iter().all(|p| p.id != *id)).unwrap();
        let preset = camstead_core::ptz::PtzPreset { id, name };
        c.saved.push(preset.clone());
        c.saved.sort_by_key(|p| p.id);
        Ok(preset)
    }
    async fn rename_ptz_preset(&self, id: u32, name: &str) -> Result<camstead_core::ptz::PtzPreset, DriverError> {
        let mut calls = self.calls.lock().unwrap();
        let c = &mut calls.controls;
        let name = c.presets().name(name)?;
        let preset = c
            .saved
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or_else(|| DriverError::InvalidSetting("no such preset".into()))?;
        preset.name = name;
        Ok(preset.clone())
    }
    async fn delete_ptz_preset(&self, id: u32) -> Result<(), DriverError> {
        let mut calls = self.calls.lock().unwrap();
        let before = calls.controls.saved.len();
        calls.controls.saved.retain(|p| p.id != id);
        if calls.controls.saved.len() == before {
            return Err(DriverError::InvalidSetting("no such preset".into()));
        }
        Ok(())
    }
    async fn ptz_guard(&self) -> Result<camstead_core::ptz::PtzGuard, DriverError> {
        Ok(self.calls.lock().unwrap().controls.guard.clone())
    }
    async fn set_ptz_guard(&self, patch: &camstead_core::ptz::GuardPatch) -> Result<camstead_core::ptz::PtzGuard, DriverError> {
        let mut calls = self.calls.lock().unwrap();
        let g = &mut calls.controls.guard;
        g.check(patch)?;
        g.enabled = patch.enabled.unwrap_or(g.enabled);
        g.return_after.value = patch.return_after.unwrap_or(g.return_after.value);
        g.set |= patch.set_here;
        *g = g.clone().sealed();
        Ok(g.clone())
    }
    async fn ptz_patrol(&self) -> Result<camstead_core::ptz::PtzPatrol, DriverError> {
        Ok(self.calls.lock().unwrap().controls.patrol.clone())
    }
    async fn set_ptz_patrol(&self, patch: &camstead_core::ptz::PatrolPatch) -> Result<camstead_core::ptz::PtzPatrol, DriverError> {
        let mut calls = self.calls.lock().unwrap();
        let presets = calls.controls.presets();
        let p = &mut calls.controls.patrol;
        p.check(patch, &presets)?;
        if let Some(stops) = &patch.stops {
            p.stops = stops.clone();
        }
        p.running = patch.running.unwrap_or(p.running);
        *p = p.clone().sealed();
        Ok(p.clone())
    }
    async fn ptz_calibrate(&self) -> Result<(), DriverError> {
        self.calls.lock().unwrap().controls.calibrations += 1;
        Ok(())
    }
    async fn siren_settings(&self) -> Result<camstead_core::siren::SirenSettings, DriverError> {
        Ok(self.calls.lock().unwrap().controls.siren.clone())
    }
    async fn set_siren_settings(
        &self,
        patch: &camstead_core::siren::SirenPatch,
    ) -> Result<camstead_core::siren::SirenSettings, DriverError> {
        let mut calls = self.calls.lock().unwrap();
        let c = &mut calls.controls;
        c.siren.check(patch)?;
        assert!(patch.plays.is_none(), "plays are the hub's");
        let s = &mut c.siren;
        s.enabled = patch.enabled.or(s.enabled);
        if let (Some(v), Some(level)) = (patch.volume, s.volume.as_mut()) {
            level.value = v;
        }
        for change in patch.schedule.iter().flatten() {
            if let Some(slot) = s.schedule.iter_mut().find(|x| x.kind == change.kind) {
                slot.hours = change.hours.clone();
            }
        }
        *s = s.clone().sealed();
        c.siren_writes.push(patch.clone());
        Ok(c.siren.clone())
    }
    async fn light_settings(&self) -> Result<camstead_core::light::LightSettings, DriverError> {
        Ok(self.calls.lock().unwrap().controls.light.clone())
    }
    async fn set_light_settings(
        &self,
        patch: &camstead_core::light::LightSettingsPatch,
    ) -> Result<camstead_core::light::LightSettings, DriverError> {
        let mut calls = self.calls.lock().unwrap();
        let c = &mut calls.controls;
        c.light.check(patch)?;
        let l = &mut c.light;
        if let (Some(b), Some(level)) = (patch.brightness, l.brightness.as_mut()) {
            level.value = b;
        }
        l.mode = patch.mode.unwrap_or(l.mode);
        if let Some(w) = &patch.schedule {
            l.schedule = Some(w.clone());
        }
        for t in patch.triggers.iter().flatten() {
            if let Some(slot) = l.triggers.iter_mut().find(|x| x.kind == t.kind) {
                slot.on = t.on;
            }
        }
        if let (Some(d), Some(level)) = (patch.duration, l.duration.as_mut()) {
            level.value = d;
        }
        *l = l.clone().sealed();
        c.light_writes.push(patch.clone());
        Ok(c.light.clone())
    }
}

/// The fake camera's presets, guard, patrol, siren and light settings, as
/// a Reolink E1 Pro with a floodlight would have them (2026-10-17).
struct FakeControls {
    saved: Vec<camstead_core::ptz::PtzPreset>,
    guard: camstead_core::ptz::PtzGuard,
    patrol: camstead_core::ptz::PtzPatrol,
    calibrations: u32,
    siren: camstead_core::siren::SirenSettings,
    siren_writes: Vec<camstead_core::siren::SirenPatch>,
    /// What each siren call asked for (seconds).
    siren_seconds: Vec<Option<u32>>,
    light: camstead_core::light::LightSettings,
    light_writes: Vec<camstead_core::light::LightSettingsPatch>,
}

impl FakeControls {
    fn presets(&self) -> camstead_core::ptz::PtzPresets {
        camstead_core::ptz::PtzPresets {
            presets: self.saved.clone(),
            max_presets: 3,
            max_name_length: 31,
        }
    }
}

impl Default for FakeControls {
    fn default() -> Self {
        use camstead_core::detection::Level;
        use camstead_core::light::{LightMode, LightSettings, LightTrigger, LightWindow};
        use camstead_core::siren::{PLAYS, SirenSchedule, SirenSettings};
        Self {
            saved: vec![],
            guard: camstead_core::ptz::PtzGuard {
                revision: String::new(),
                enabled: false,
                set: false,
                return_after: Level {
                    value: 60,
                    min: 10,
                    max: 300,
                },
            }
            .sealed(),
            patrol: camstead_core::ptz::PtzPatrol {
                revision: String::new(),
                running: false,
                stops: vec![],
                dwell: camstead_core::ptz::Bounds { min: 1, max: 300 },
                speed: camstead_core::ptz::Bounds { min: 1, max: 64 },
            }
            .sealed(),
            calibrations: 0,
            siren: SirenSettings {
                revision: String::new(),
                enabled: Some(false),
                volume: Some(Level {
                    value: 90,
                    min: 0,
                    max: 100,
                }),
                schedule: [Detection::Motion, Detection::Person]
                    .into_iter()
                    .map(|kind| SirenSchedule {
                        kind,
                        hours: "1".repeat(168),
                    })
                    .collect(),
                plays: PLAYS,
            }
            .sealed(),
            siren_writes: vec![],
            siren_seconds: vec![],
            light: LightSettings {
                revision: String::new(),
                brightness: Some(Level {
                    value: 85,
                    min: 0,
                    max: 100,
                }),
                mode: LightMode::Motion,
                modes: vec![LightMode::Off, LightMode::Motion, LightMode::Night, LightMode::Schedule],
                schedule: Some(LightWindow {
                    start: "18:00".into(),
                    end: "06:00".into(),
                }),
                triggers: vec![LightTrigger {
                    kind: Detection::Person,
                    on: true,
                }],
                duration: Some(Level {
                    value: 180,
                    min: 30,
                    max: 900,
                }),
            }
            .sealed(),
            light_writes: vec![],
        }
    }
}

struct FakeFactory {
    events: broadcast::Sender<DriverEvent>,
    calls: Arc<Mutex<FakeCalls>>,
}

/// A fake Home Hub: channel 0 a doorbell, 1 a battery camera, 2 offline.
const FAKE_NVR: &str = "10.0.0.50";

fn fake_nvr_listing() -> DeviceChannels {
    let channel = |channel: u8, name: &str, online: bool, battery: bool| DeviceChannel {
        channel,
        name: name.into(),
        online,
        model: online.then(|| "Fake Cam".to_string()),
        added: false,
        capabilities: Capabilities {
            snapshot: online,
            battery,
            detections: if online { vec![Detection::Motion] } else { vec![] },
            ..Capabilities::default()
        },
    };
    DeviceChannels {
        kind: DeviceKind::Hub,
        name: "Home Hub".into(),
        model: Some("Fake Hub".into()),
        channels: vec![
            channel(0, "Porch", true, false),
            channel(1, "Side Gate", true, true),
            channel(2, "Channel 3", false, false),
        ],
    }
}

/// What the fake hub answers: its listing without a channel, else that camera.
fn fake_nvr_channel(channel: Option<u64>) -> Result<DriverInfo, DriverError> {
    let listing = fake_nvr_listing();
    let Some(n) = channel else {
        return Err(DriverError::ChooseChannel(Box::new(listing)));
    };
    let c = listing
        .channels
        .into_iter()
        .find(|c| u64::from(c.channel) == n)
        .ok_or_else(|| DriverError::Unsupported(format!("no channel {n}")))?;
    Ok(DriverInfo {
        name: c.name,
        model: c.model,
        firmware: None,
        serial: None,
        capabilities: c.capabilities,
        streams: vec![StreamInfo {
            id: StreamId::Sub,
            codec: "h264".into(),
            width: 640,
            height: 360,
            fps: 10,
            bitrate_kbps: 512,
        }],
        channel: Some(c.channel),
        extra: json!({ "channel": c.channel }),
        factory_login: false,
    })
}

#[async_trait]
impl DriverFactory for FakeFactory {
    fn brand(&self) -> &'static str {
        "fake"
    }
    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let (host, password) = (req.host.as_str(), req.password.as_str());
        if password == "wrong" {
            return Err(DriverError::AuthFailed);
        }
        if host == "10.255.255.1" {
            return Err(DriverError::Offline("no answer".into()));
        }
        if host == FAKE_NVR {
            return fake_nvr_channel(req.options["channel"].as_u64())
                .map(|info| (self.restore(host, "", "", &info.extra).expect("fake driver"), info));
        }
        let mut info = DriverInfo {
            name: "Front Door".into(),
            model: Some("Fake 1".into()),
            firmware: Some("1.0".into()),
            serial: None,
            capabilities: Capabilities {
                ptz: Some(PtzCaps {
                    pan: true,
                    tilt: true,
                    zoom: false,
                    presets: true,
                    guard: true,
                    patrol: true,
                    tracking: false,
                    calibrate: true,
                }),
                siren: true,
                light: true,
                talk: false,
                audio: false,
                snapshot: true,
                detections: vec![Detection::Motion, Detection::Person],
                privacy: true,
                sd_card: true,
                alert_webhook: true,
                self_upload: true,
                battery: false,
                detection_settings: true,
                privacy_masks: true,
                // Email and FTP have their own tests (tests/delivery.rs).
                camera_email: false,
                camera_ftp: false,
                siren_settings: true,
                light_settings: true,
                // Camera administration has its own tests (tests/admin.rs).
                admin: Default::default(),
                // The camera's own rules: tests/automations.rs (ADR 0042).
                camera_rules: false,
                // The camera's card and sounds have their own tests (tests/media.rs).
                card: false,
                sounds: false,
                // The codec switch has its own test (tests/codec.rs).
                codec_switch: false,
                // Video through a maker's cloud: tests/ring.rs (ADR 0061).
                cloud_video: None,
                local_video: false,
            },
            streams: vec![StreamInfo {
                id: StreamId::Sub,
                codec: "h264".into(),
                width: 640,
                height: 360,
                fps: 10,
                bitrate_kbps: 512,
            }],
            channel: None,
            extra: json!({}),
            factory_login: false,
        };
        // H.265 cameras (ADR 0049): an H.265 main with an H.264 sub, or
        // H.265 on both.
        if let Some(sub_codec) = h265_camera(host) {
            info.streams = vec![
                StreamInfo {
                    id: StreamId::Main,
                    codec: "h265".into(),
                    width: 2688,
                    height: 1520,
                    fps: 20,
                    bitrate_kbps: 4096,
                },
                StreamInfo {
                    id: StreamId::Sub,
                    codec: sub_codec.into(),
                    width: 640,
                    height: 360,
                    fps: 10,
                    bitrate_kbps: 512,
                },
            ];
        }
        Ok((self.restore(host, "", "", &json!({}))?, info))
    }
    fn restore(&self, host: &str, _u: &str, _p: &str, _x: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        self.calls.lock().unwrap().restores += 1;
        Ok(Arc::new(FakeDriver {
            host: host.into(),
            events: self.events.clone(),
            calls: Arc::clone(&self.calls),
        }))
    }
}

struct Harness {
    state: AppState,
    app: Router,
    events: broadcast::Sender<DriverEvent>,
    calls: Arc<Mutex<FakeCalls>>,
    notified: Arc<Mutex<Vec<Detection>>>,
    _dir: TempDir,
}

struct TempDir(std::path::PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn harness() -> Harness {
    harness_with_clock(Arc::new(SystemClock)).await
}

/// Long enough for the harness's alert moments to close.
const MOMENT_CLOSED: Duration = Duration::from_millis(200);

async fn harness_with_clock(clock: Arc<dyn Clock>) -> Harness {
    harness_with(clock, |_| {}).await
}

/// A hub that starts in Home, with no one's change, as these tests were
/// written for: a new hub starts in Away (ADR 0023 amendment 2026-12-04;
/// `a_new_hub_starts_away`).
async fn harness_with(clock: Arc<dyn Clock>, configure: impl FnOnce(&mut HubOptions)) -> Harness {
    let h = new_hub(clock, configure).await;
    h.state
        .store
        .set_mode(&camstead_store::ModeRecord {
            mode: ModeKind::Home,
            since: h.state.clock.now(),
            changed_by: None,
        })
        .unwrap();
    h
}

/// A hub as it first starts.
async fn new_hub(clock: Arc<dyn Clock>, configure: impl FnOnce(&mut HubOptions)) -> Harness {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let dir = std::env::temp_dir().join(format!("camstead-hub-test-{}", camstead_core::ids::new_id()));
    let (events, _) = broadcast::channel(16);
    let calls = Arc::new(Mutex::new(FakeCalls::default()));
    let notified = Arc::new(Mutex::new(Vec::new()));
    let n = Arc::clone(&notified);
    let notifier: Notifier = Arc::new(move |_cam: &Camera, ev: &Event| n.lock().unwrap().push(ev.kind));
    let mut opts = HubOptions {
        data_dir: dir.clone(),
        interfaces: Interfaces {
            lan: vec![IpAddr::V4(Ipv4Addr::LOCALHOST)],
            ..Default::default()
        },
        watch_network: false,
        watch_disk: false,
        advertise: Vec::new(),
        api_port: 8443,
        udp_port: 0,
        clock,
        factories: vec![Arc::new(FakeFactory {
            events: events.clone(),
            calls: Arc::clone(&calls),
        })],
        notifier,
        cloud_url: None,
        no_cloud: false,
        this_phone: false,
        hosted_cloud_url: camstead_hub::cloud::CAMSTEAD_CLOUD_URL.into(),
        stun_servers: Vec::new(),
        turn: None,
        relay_status_ttl: camstead_hub::relay::DEFAULT_STATUS_TTL,
        home_networks: Vec::new(),
        can_restart: false,
        random: Arc::new(camstead_core::random::FakeRandom::new(7)),
        secrets_key: None,
    };
    configure(&mut opts);
    let state = camstead_hub::start(opts).await.unwrap();
    // Alert moments close quickly here (ADR 0019, 2026-12-10); tests that
    // wait for one use [`MOMENT_CLOSED`].
    state.cameras.set_moment_window(Duration::from_millis(30));
    let app = api::router(state.clone());
    Harness {
        state,
        app,
        events,
        calls,
        notified,
        _dir: TempDir(dir),
    }
}

impl Harness {
    async fn call(&self, method: Method, path: &str, token: Option<&str>, body: Option<Value>) -> (StatusCode, Value, Vec<u8>) {
        let mut req = Request::builder().method(method).uri(path);
        if let Some(t) = token {
            req = req.header("authorization", format!("Bearer {t}"));
        }
        let req = match body {
            Some(b) => req
                .header("content-type", "application/json")
                .body(Body::from(b.to_string()))
                .unwrap(),
            None => req.body(Body::empty()).unwrap(),
        };
        let resp = self.app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap().to_vec();
        let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, json, bytes)
    }

    /// A console code for the first phone (the owner), then a member's
    /// invite: a console code on a hub with an owner asks for access now
    /// (ADR 0107, `tests/pair_requests.rs`).
    fn pairing_code(&self) -> String {
        code_of(&api::next_pairing_code(&self.state).unwrap().uri)
    }

    async fn pair(&self, name: &str) -> (String, Value) {
        let code = self.pairing_code();
        let (status, body, _) = self
            .call(
                Method::POST,
                "/v1/pair",
                None,
                Some(json!({ "code": code, "deviceName": name, "platform": "android" })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        (body["token"].as_str().unwrap().to_string(), body)
    }

    async fn add_camera(&self, token: &str) -> Value {
        let (status, cam, _) = self
            .call(
                Method::POST,
                "/v1/cameras",
                Some(token),
                Some(json!({ "host": "192.168.1.50", "username": "admin", "password": "pw" })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{cam}");
        cam
    }
}

/// A pairing link's `c=` (the code).
fn code_of(uri: &str) -> String {
    uri.split("&c=").nth(1).unwrap().split('&').next().unwrap().to_string()
}

async fn eventually<F: Fn() -> bool>(what: &str, f: F) {
    for _ in 0..100 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("timed out waiting for {what}");
}

#[tokio::test]
async fn pairing_roles_and_auth() {
    let h = harness().await;
    let (status, hub, _) = h.call(Method::GET, "/v1/hub", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(hub["cameraCount"], 0);

    let (status, _, _) = h.call(Method::GET, "/v1/cameras", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, err, _) = h.call(Method::GET, "/v1/cameras", Some("not-a-token"), None).await;
    assert_eq!(
        (status, err["error"]["code"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("unauthorized"))
    );

    let (owner, body) = h.pair("Owner phone").await;
    assert_eq!(body["role"], "owner");
    assert_eq!(body["hub"]["publicKey"].as_str().unwrap().len(), 43);
    let (member, body) = h.pair("Kid tablet").await;
    assert_eq!(body["role"], "member");

    // A code works once.
    let code = h.pairing_code();
    let req = json!({ "code": code, "deviceName": "x", "platform": "ios" });
    assert_eq!(h.call(Method::POST, "/v1/pair", None, Some(req.clone())).await.0, StatusCode::OK);
    let (status, err, _) = h.call(Method::POST, "/v1/pair", None, Some(req)).await;
    assert_eq!(
        (status, err["error"]["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("pairing_code_invalid"))
    );

    // Only the owner invites, adds cameras and renames the hub.
    assert_eq!(
        h.call(Method::POST, "/v1/pairing-codes", Some(&member), None).await.0,
        StatusCode::FORBIDDEN
    );
    let (status, link, _) = h.call(Method::POST, "/v1/pairing-codes", Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(link["uri"].as_str().unwrap().starts_with("camstead://pair?v=1&h="));
    let (status, hub, _) = h
        .call(Method::PATCH, "/v1/hub", Some(&owner), Some(json!({ "name": "Beach house" })))
        .await;
    assert_eq!((status, hub["name"].as_str()), (StatusCode::OK, Some("Beach house")));
    assert_eq!(
        h.call(Method::PATCH, "/v1/hub", Some(&member), Some(json!({ "name": "x" })))
            .await
            .0,
        StatusCode::FORBIDDEN
    );

    // Devices: the caller is marked current; a member sees only itself, the
    // owner everyone. The owner can remove others, a member only itself.
    let (_, mine, _) = h.call(Method::GET, "/v1/devices", Some(&member), None).await;
    let mine = mine["devices"].as_array().unwrap();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0]["current"], true);
    let (_, devs, _) = h.call(Method::GET, "/v1/devices", Some(&owner), None).await;
    let devs = devs["devices"].as_array().unwrap();
    assert_eq!(devs.len(), 3);
    assert_eq!(devs.iter().filter(|d| d["current"] == true).count(), 1);
    let owner_id = devs.iter().find(|d| d["role"] == "owner").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        h.call(Method::DELETE, &format!("/v1/devices/{owner_id}"), Some(&member), None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let member_id = mine[0]["id"].as_str().unwrap().to_string();
    assert_eq!(
        h.call(Method::DELETE, &format!("/v1/devices/{member_id}"), Some(&owner), None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        h.call(Method::GET, "/v1/cameras", Some(&member), None).await.0,
        StatusCode::UNAUTHORIZED,
        "removed device is locked out"
    );

    // Push registration round-trips into the store.
    let (status, _, _) = h
        .call(
            Method::PUT,
            "/v1/devices/current/push",
            Some(&owner),
            Some(json!({ "provider": "fcm", "token": "t", "publicKey": "k" })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let stored = h.state.store.devices().unwrap().into_iter().find(|d| d.id == owner_id).unwrap();
    assert_eq!(stored.push.unwrap().token.as_deref(), Some("t"));
}

/// An NVR or Home Hub: adding its address lists its cameras
/// (`choose_channel`), each chosen channel becomes a camera, and "already
/// added" is per channel.
#[tokio::test]
async fn an_nvr_is_added_one_channel_at_a_time() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let add = |channel: Option<u8>| {
        let mut body = json!({ "host": FAKE_NVR, "username": "admin", "password": "pw" });
        if let Some(n) = channel {
            body["channel"] = json!(n);
        }
        h.call(Method::POST, "/v1/cameras", Some(&owner), Some(body))
    };

    let (status, err, _) = add(None).await;
    assert_eq!(
        (status, err["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("choose_channel"))
    );
    let listing: DeviceChannels = serde_json::from_value(err["error"]["device"].clone()).unwrap();
    assert_eq!(listing.kind, DeviceKind::Hub);
    assert_eq!(listing.channels.len(), 3);
    assert!(listing.channels.iter().all(|c| !c.added));

    let (status, porch, _) = add(Some(0)).await;
    assert_eq!(status, StatusCode::CREATED, "{porch}");
    assert_eq!(porch["name"], "Porch");
    let (status, gate, _) = add(Some(1)).await;
    assert_eq!(status, StatusCode::CREATED, "{gate}");
    assert_eq!(gate["capabilities"]["battery"], true);
    assert_eq!(gate["host"], FAKE_NVR);

    // A battery camera's stream opens only while watched (it would never
    // sleep); the doorbell's sub stream stays warm as usual.
    let running = |id: &Value| {
        h.state
            .engine
            .source(&camstead_media::SourceKey::new(id.as_str().unwrap(), StreamId::Sub))
            .is_some_and(|s| s.is_running())
    };
    assert!(running(&porch["id"]));
    assert!(!running(&gate["id"]));

    let (_, err, _) = add(Some(1)).await;
    assert_eq!(err["error"]["code"], "already_added");
    let (_, err, _) = add(Some(7)).await;
    assert_eq!(err["error"]["code"], "unsupported");

    // The listing now says which are here.
    let (_, err, _) = add(None).await;
    let added: Vec<bool> = err["error"]["device"]["channels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["added"].as_bool().unwrap())
        .collect();
    assert_eq!(added, [true, true, false]);

    // Removing one channel frees just that one.
    let id = porch["id"].as_str().unwrap();
    assert_eq!(
        h.call(Method::DELETE, &format!("/v1/cameras/{id}"), Some(&owner), None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(add(Some(0)).await.0, StatusCode::CREATED);
    let (_, list, _) = h.call(Method::GET, "/v1/cameras", Some(&owner), None).await;
    assert_eq!(list["cameras"].as_array().unwrap().len(), 2);
    // Each keeps its channel after a restart (stored with the camera).
    let stored: Vec<Value> = h
        .state
        .store
        .cameras()
        .unwrap()
        .iter()
        .map(|c| serde_json::from_str::<Value>(&c.info_json).unwrap()["channel"].clone())
        .collect();
    assert!(stored.contains(&json!(0)) && stored.contains(&json!(1)), "{stored:?}");
}

/// "Move to a hub" (ADR 0018): a camera moves with what the hub inside the
/// app stored of it and is kept from that, without connecting first: one
/// that's turned off moves, as does one whose login would be checked later.
/// Added the usual way, the off one is refused; moved twice, it's already
/// here; details this hub can't read are added the usual way.
#[tokio::test]
async fn a_moved_camera_is_kept_without_connecting() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    // What a hub stores of a camera, as the hub inside the app exports it.
    h.add_camera(&owner).await;
    let info: Value = serde_json::from_str(&h.state.store.cameras().unwrap()[0].info_json).unwrap();
    let off = json!({ "host": "10.255.255.1", "username": "admin", "password": "pw", "name": "C100", "brand": "fake" });
    let (_, err, _) = h.call(Method::POST, "/v1/cameras", Some(&owner), Some(off.clone())).await;
    assert_eq!(err["error"]["code"], "camera_offline");

    let mut unreadable = off.clone();
    unreadable["moved"] = json!({ "id": "phone-camera", "info": "not stored details" });
    let (_, err, _) = h.call(Method::POST, "/v1/cameras", Some(&owner), Some(unreadable)).await;
    assert_eq!(err["error"]["code"], "camera_offline", "added the usual way");

    let mut moved = off;
    moved["moved"] = json!({ "id": "phone-camera", "info": info });
    let (status, cam, _) = h.call(Method::POST, "/v1/cameras", Some(&owner), Some(moved.clone())).await;
    assert_eq!(status, StatusCode::CREATED, "{cam}");
    assert_eq!((cam["name"].as_str(), cam["brand"].as_str()), (Some("C100"), Some("fake")));
    let kept = h.state.store.cameras().unwrap().into_iter().find(|c| c.name == "C100").unwrap();
    assert_eq!((kept.host.as_str(), kept.password.as_str()), ("10.255.255.1", "pw"));
    assert_eq!(
        serde_json::from_str::<Value>(&kept.info_json).unwrap()["model"],
        info["model"],
        "kept from the other hub's details"
    );
    let (_, err, _) = h.call(Method::POST, "/v1/cameras", Some(&owner), Some(moved)).await;
    assert_eq!(err["error"]["code"], "already_added");

    // The usual add would refuse this login; a moved camera's is checked
    // once the hub connects, and shows on the camera.
    let changed = json!({
        "host": "192.168.1.60", "username": "admin", "password": "wrong", "name": "Porch", "brand": "fake",
        "moved": { "id": "porch-on-phone", "info": info },
    });
    let (status, cam, _) = h.call(Method::POST, "/v1/cameras", Some(&owner), Some(changed)).await;
    assert_eq!(status, StatusCode::CREATED, "{cam}");
}

#[tokio::test]
async fn cameras_crud_and_errors() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let (member, _) = h.pair("Member").await;

    let (status, err, _) = h
        .call(
            Method::POST,
            "/v1/cameras",
            Some(&owner),
            Some(json!({ "host": "192.168.1.50", "username": "admin", "password": "wrong" })),
        )
        .await;
    assert_eq!(
        (status, err["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("camera_auth_failed"))
    );
    let (_, err, _) = h
        .call(
            Method::POST,
            "/v1/cameras",
            Some(&owner),
            Some(json!({ "host": "10.255.255.1", "username": "admin", "password": "pw" })),
        )
        .await;
    assert_eq!(err["error"]["code"], "camera_offline");
    let (status, _, _) = h
        .call(
            Method::POST,
            "/v1/cameras",
            Some(&owner),
            Some(json!({ "host": "bad/host", "username": "admin", "password": "pw" })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _, _) = h.call(Method::POST, "/v1/cameras", Some(&owner), Some(json!({ "nope": 1 }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "malformed JSON gets our error format");
    assert_eq!(
        h.call(
            Method::POST,
            "/v1/cameras",
            Some(&member),
            Some(json!({ "host": "1.2.3.4", "username": "a", "password": "b" }))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );

    let cam = h.add_camera(&owner).await;
    assert_eq!(cam["name"], "Front Door");
    assert_eq!(cam["brand"], "fake");
    assert_eq!(cam["activity"], json!({ "motion": false, "person": false }));
    let id = cam["id"].as_str().unwrap().to_string();
    let (_, err, _) = h
        .call(
            Method::POST,
            "/v1/cameras",
            Some(&owner),
            Some(json!({ "host": "192.168.1.50", "username": "admin", "password": "pw" })),
        )
        .await;
    assert_eq!(err["error"]["code"], "already_added");

    let (_, list, _) = h.call(Method::GET, "/v1/cameras", Some(&member), None).await;
    assert_eq!(list["cameras"].as_array().unwrap().len(), 1);
    let (_, renamed, _) = h
        .call(
            Method::PATCH,
            &format!("/v1/cameras/{id}"),
            Some(&owner),
            Some(json!({ "name": "  Porch  " })),
        )
        .await;
    assert_eq!(renamed["name"], "Porch");

    let (status, _, bytes) = h
        .call(Method::GET, &format!("/v1/cameras/{id}/snapshot"), Some(&member), None)
        .await;
    assert_eq!((status, bytes.as_slice()), (StatusCode::OK, JPEG));

    // An offer that isn't SDP is a 400, not a crash.
    let (status, _, _) = h
        .call(
            Method::POST,
            &format!("/v1/cameras/{id}/live"),
            Some(&member),
            Some(json!({ "stream": "sub", "sdp": "hello" })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (_, err, _) = h
        .call(
            Method::POST,
            &format!("/v1/cameras/{id}/live"),
            Some(&member),
            Some(json!({ "stream": "main", "sdp": "v=0" })),
        )
        .await;
    assert_eq!(err["error"]["code"], "unsupported", "this fake camera has no main stream");

    assert_eq!(
        h.call(Method::DELETE, &format!("/v1/cameras/{id}"), Some(&member), None).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        h.call(Method::DELETE, &format!("/v1/cameras/{id}"), Some(&owner), None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        h.call(Method::GET, &format!("/v1/cameras/{id}"), Some(&owner), None).await.0,
        StatusCode::NOT_FOUND
    );
}

/// Phone only after the phone's key was lost (ADR 0044): the camera is
/// listed as needing its password, and nothing logs in to it (a wrong
/// login counts toward the camera's lockout). A wrong password changes
/// nothing; the right one is kept, sealed with the new key, and the camera
/// starts. Viewers can't give one.
#[tokio::test]
async fn a_camera_whose_password_was_lost_waits_for_it() {
    let dir = std::env::temp_dir().join(format!("camstead-hub-lost-{}", camstead_core::ids::new_id()));
    std::fs::create_dir_all(&dir).unwrap();
    let info = json!({
        "model": "Fake 1", "firmware": null, "serial": null,
        "capabilities": Capabilities { snapshot: true, ..Capabilities::default() },
        "streams": [{ "id": "sub", "codec": "h264", "width": 640, "height": 360, "fps": 10, "bitrateKbps": 512 }],
        "extra": {},
    });
    camstead_store::Store::open_with(&dir.join("hub.db"), Some(&camstead_store::SecretsKey::generate()))
        .unwrap()
        .insert_camera(&camstead_store::CameraRecord {
            id: "c1".into(),
            name: "Porch".into(),
            brand: "fake".into(),
            host: "192.168.1.60".into(),
            username: "admin".into(),
            password: "the-old-one".into(),
            https_port: 443,
            rtsp_port: 554,
            info_json: info.to_string(),
            created_at: "2026-10-17T12:00:00Z".parse().unwrap(),
            password_lost: false,
            cloud_password: None,
        })
        .unwrap();
    // The phone came back without its key: a new one.
    let key = camstead_store::SecretsKey::generate();
    let h = harness_with(Arc::new(SystemClock), |o| {
        o.data_dir = dir.clone();
        o.this_phone = true;
        o.secrets_key = Some(key.clone());
    })
    .await;
    let (owner, _) = h.pair("Owner").await;
    let (member, _) = h.pair("Member").await;

    let (_, cam, _) = h.call(Method::GET, "/v1/cameras/c1", Some(&owner), None).await;
    assert_eq!(
        (cam["needsPassword"].clone(), cam["status"].clone()),
        (json!(true), json!("auth_failed")),
        "{cam}"
    );
    assert_eq!(h.calls.lock().unwrap().restores, 0, "no driver logs in");
    let (status, _, _) = h.call(Method::GET, "/v1/cameras/c1/snapshot", Some(&owner), None).await;
    assert!(!status.is_success());

    async fn put(h: &Harness, token: &str, password: &str) -> (StatusCode, Value, Vec<u8>) {
        h.call(
            Method::PUT,
            "/v1/cameras/c1/password",
            Some(token),
            Some(json!({ "password": password })),
        )
        .await
    }
    assert_eq!(put(&h, &member, "right-one").await.0, StatusCode::FORBIDDEN);
    let (status, err, _) = put(&h, &owner, "wrong").await;
    assert_eq!(
        (status, err["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("camera_auth_failed"))
    );
    assert!(h.state.store.camera("c1").unwrap().unwrap().password_lost, "nothing changed");
    let (status, _, _) = h
        .call(Method::PUT, "/v1/cameras/c1/password", Some(&owner), Some(json!({ "nope": 1 })))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, cam, _) = put(&h, &owner, "right-one").await;
    assert_eq!(status, StatusCode::OK, "{cam}");
    assert_eq!(cam["needsPassword"], Value::Null, "omitted once the hub has it");
    assert_ne!(cam["status"], "auth_failed");
    let record = h.state.store.camera("c1").unwrap().unwrap();
    assert_eq!((record.password.as_str(), record.password_lost), ("right-one", false));
    assert!(h.calls.lock().unwrap().restores >= 1, "the camera starts with it");
    let (status, _, _) = h.call(Method::GET, "/v1/cameras/c1/snapshot", Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK);
    // Activity log: who gave it.
    let (_, log, _) = h.call(Method::GET, "/v1/audit", Some(&owner), None).await;
    assert!(log.to_string().contains("\"detail\":\"password\""), "{log}");

    // An ordinary hub takes it too (a camera whose password changed).
    let other = harness().await;
    let (o, _) = other.pair("Owner").await;
    let (_, added, _) = other
        .call(
            Method::POST,
            "/v1/cameras",
            Some(&o),
            Some(json!({ "host": "192.168.1.61", "username": "admin", "password": "pw" })),
        )
        .await;
    let id = added["id"].as_str().unwrap();
    let (status, cam, _) = other
        .call(
            Method::PUT,
            &format!("/v1/cameras/{id}/password"),
            Some(&o),
            Some(json!({ "password": "pw2" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{cam}");
    assert_eq!(other.state.store.camera(id).unwrap().unwrap().password, "pw2");
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn detections_become_events_with_snapshots() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let cam = h.add_camera(&owner).await;
    let id = cam["id"].as_str().unwrap().to_string();
    eventually("event subscription", || h.events.receiver_count() > 0).await;

    // Away mode: new events reach the notifier.
    let (_, mode, _) = h.call(Method::PUT, "/v1/mode", Some(&owner), Some(json!({ "mode": "away" }))).await;
    assert_eq!((mode["mode"].as_str(), mode["changedBy"].as_str()), (Some("away"), Some("Owner")));

    h.events.send(DriverEvent::Detections(BTreeSet::from([Detection::Person]))).unwrap();
    eventually("person event", || h.state.store.events(None, None, None, 10).unwrap().len() == 1).await;
    let (_, page, _) = h.call(Method::GET, "/v1/events", Some(&owner), None).await;
    let ev = &page["events"][0];
    assert_eq!(
        (ev["kind"].as_str(), ev["cameraId"].as_str(), ev["endedAt"].is_null()),
        (Some("person"), Some(id.as_str()), true)
    );
    let (_, live_cam, _) = h.call(Method::GET, &format!("/v1/cameras/{id}"), Some(&owner), None).await;
    assert_eq!(live_cam["activity"]["person"], true);
    // Its alert waits for its moment to close (ADR 0019, 2026-12-10).
    eventually("notified", || h.notified.lock().unwrap().contains(&Detection::Person)).await;

    // The snapshot is captured in the background.
    let ev_id = ev["id"].as_str().unwrap().to_string();
    eventually("event snapshot", || h.state.store.event(&ev_id).unwrap().unwrap().has_snapshot).await;
    let (status, _, bytes) = h
        .call(Method::GET, &format!("/v1/events/{ev_id}/snapshot"), Some(&owner), None)
        .await;
    assert_eq!((status, bytes.as_slice()), (StatusCode::OK, JPEG));

    // All clear ends it.
    h.events.send(DriverEvent::Detections(BTreeSet::new())).unwrap();
    eventually("event end", || h.state.store.event(&ev_id).unwrap().unwrap().ended_at.is_some()).await;

    // One event as it is now: ended, with its picture (an alert carried it
    // as it started).
    let (status, one, _) = h.call(Method::GET, &format!("/v1/events/{ev_id}"), Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{one}");
    assert_eq!(
        (
            one["id"].as_str(),
            one["kind"].as_str(),
            one["endedAt"].is_string(),
            one["hasSnapshot"].as_bool()
        ),
        (Some(ev_id.as_str()), Some("person"), true, Some(true))
    );
    for bad in ["nope", "not-an-id", &camstead_core::ids::new_id()] {
        assert_eq!(
            h.status(Method::GET, &format!("/v1/events/{bad}"), &owner, None).await,
            (StatusCode::NOT_FOUND, Some("not_found".into())),
            "{bad}"
        );
    }

    // Filters and paging.
    h.events.send(DriverEvent::Detections(BTreeSet::from([Detection::Motion]))).unwrap();
    eventually("motion event", || h.state.store.events(None, None, None, 10).unwrap().len() == 2).await;
    let (_, people, _) = h.call(Method::GET, "/v1/events?kind=person", Some(&owner), None).await;
    assert_eq!(people["events"].as_array().unwrap().len(), 1);
    let (_, page1, _) = h.call(Method::GET, "/v1/events?limit=1", Some(&owner), None).await;
    assert_eq!(page1["events"][0]["kind"], "motion");
    let before = page1["nextBefore"].as_str().unwrap();
    let (_, page2, _) = h
        .call(Method::GET, &format!("/v1/events?limit=1&before={before}"), Some(&owner), None)
        .await;
    assert_eq!(page2["events"][0]["kind"], "person");
    assert_eq!(
        h.call(Method::GET, "/v1/events?kind=dragon", Some(&owner), None).await.0,
        StatusCode::BAD_REQUEST
    );

    assert_eq!(
        h.call(Method::DELETE, &format!("/v1/events/{ev_id}"), Some(&owner), None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        h.call(Method::GET, &format!("/v1/events/{ev_id}/snapshot"), Some(&owner), None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        h.call(Method::GET, &format!("/v1/events/{ev_id}"), Some(&owner), None).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn ptz_stops_itself_and_siren_is_forwarded() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let id = h.add_camera(&owner).await["id"].as_str().unwrap().to_string();

    let (status, _, _) = h
        .call(
            Method::POST,
            &format!("/v1/cameras/{id}/ptz"),
            Some(&owner),
            Some(json!({ "action": "move", "direction": "left" })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    tokio::time::sleep(Duration::from_millis(2300)).await;
    let ptz = h.calls.lock().unwrap().ptz.clone();
    assert_eq!(
        ptz,
        vec![
            PtzRequest::Move {
                direction: PtzDirection::Left,
                speed: None
            },
            PtzRequest::Stop
        ],
        "auto-stop after 2 s"
    );

    // A follow-up move postpones the auto-stop.
    h.calls.lock().unwrap().ptz.clear();
    h.call(
        Method::POST,
        &format!("/v1/cameras/{id}/ptz"),
        Some(&owner),
        Some(json!({ "action": "move", "direction": "up" })),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    h.call(
        Method::POST,
        &format!("/v1/cameras/{id}/ptz"),
        Some(&owner),
        Some(json!({ "action": "move", "direction": "up" })),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(h.calls.lock().unwrap().ptz.iter().filter(|r| **r == PtzRequest::Stop).count(), 0);

    let (status, _, _) = h
        .call(
            Method::POST,
            &format!("/v1/cameras/{id}/siren"),
            Some(&owner),
            Some(json!({ "on": false })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(h.calls.lock().unwrap().siren, vec![false]);
}

#[test]
fn range_headers() {
    use camstead_hub::api::parse_range;
    assert_eq!(parse_range("bytes=0-99", 1000), Some((0, 99)));
    assert_eq!(parse_range("bytes=900-", 1000), Some((900, 999)));
    assert_eq!(parse_range("bytes=-100", 1000), Some((900, 999)));
    assert_eq!(parse_range("bytes=0-5000", 1000), Some((0, 999)), "end is clamped");
    assert_eq!(parse_range("bytes=1000-", 1000), None, "starts past the end");
    assert_eq!(parse_range("items=0-1", 1000), None);
}

#[tokio::test]
async fn events_without_video_have_no_clip() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    h.add_camera(&owner).await;
    eventually("event subscription", || h.events.receiver_count() > 0).await;
    h.events.send(DriverEvent::Detections(BTreeSet::from([Detection::Person]))).unwrap();
    eventually("event", || h.state.store.events(None, None, None, 10).unwrap().len() == 1).await;
    // A clip starts (waiting for video), then all clear + post-roll with no frames drops it.
    h.events.send(DriverEvent::Detections(BTreeSet::new())).unwrap();
    for _ in 0..80 {
        if h.state.store.clips(None, None, None, None, 10).unwrap().is_empty() && h.state.store.clip_stats().unwrap().count == 0 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if h.state.store.clips(None, None, None, None, 10).unwrap().is_empty() {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tokio::time::sleep(Duration::from_secs(7)).await;
    assert!(
        h.state.store.clips(None, None, None, None, 10).unwrap().is_empty(),
        "a clip without video is dropped"
    );
    let (_, page, _) = h.call(Method::GET, "/v1/events", Some(&owner), None).await;
    let ev = &page["events"][0];
    assert_eq!(ev["hasClip"], false, "the fake camera sends no video, so no clip");
    let id = ev["id"].as_str().unwrap();
    assert_eq!(
        h.call(Method::GET, &format!("/v1/events/{id}/clip"), Some(&owner), None).await.0,
        StatusCode::NOT_FOUND
    );
}

/// A 10-second synthetic clip (keyframe every second) written straight into the hub.
fn plant_clip(h: &Harness, kept: bool, recording: bool) -> String {
    plant_clip_at(h, kept, recording, chrono::Utc::now())
}

/// A 10 s synthetic clip that started at `at`.
fn plant_clip_at(h: &Harness, kept: bool, recording: bool, at: chrono::DateTime<chrono::Utc>) -> String {
    use camstead_media::mp4::{Fmp4Writer, Sample, VideoConfig, avcc_from_keyframe};
    let nal = |n: &[u8]| [&[0u8, 0, 0, 1][..], n].concat();
    let key = [
        nal(&[0x67, 0x42, 0xc0, 0x1e, 0xda, 0x02, 0x80, 0x2d, 0xd0]),
        nal(&[0x68, 0xce, 0x3c, 0x80]),
        nal(&[0x65, 0x88, 0x84]),
    ]
    .concat();
    let mut w = Fmp4Writer::new();
    let mut data = w.init_segment(&VideoConfig::Avc(avcc_from_keyframe(&key).unwrap()), 640, 480);
    for _ in 0..10 {
        let mut gop = vec![Sample {
            annexb: key.clone(),
            keyframe: true,
            duration: 9000,
        }];
        gop.extend((0..9).map(|_| Sample {
            annexb: nal(&[0x41, 0x9a]),
            keyframe: false,
            duration: 9000,
        }));
        data.extend(w.fragment(&gop));
    }
    let id = camstead_core::ids::new_id();
    let dir = h.state.data_dir.join("clips");
    std::fs::write(dir.join(format!("{id}.mp4")), &data).unwrap();
    std::fs::write(dir.join(format!("{id}.jpg")), JPEG).unwrap();
    h.state
        .store
        .insert_clip(&camstead_store::ClipRecord {
            id: id.clone(),
            camera_id: "cam".into(),
            started_at: at,
            duration_ms: 10_000,
            size_bytes: data.len() as u64,
            kinds: vec![Detection::Person],
            kept,
            title: None,
            recording,
            thumbnail_event_id: None,
            manual: false,
            segment: None,
            timelapse: false,
        })
        .unwrap();
    id
}

/// History's tile for a clip still recording (v1 final pass): it has no
/// thumbnail until it ends, so its first event with a picture stands in;
/// with none, there's none.
#[tokio::test]
async fn a_recording_clip_shows_its_event_picture() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let id = plant_clip(&h, false, true);
    std::fs::remove_file(h.state.data_dir.join("clips").join(format!("{id}.jpg"))).unwrap();
    let thumb = format!("/v1/clips/{id}/thumbnail");
    let listed = |page: &Value| page["clips"][0]["hasThumbnail"].clone();

    // No event yet.
    let (_, page, _) = h.call(Method::GET, "/v1/clips", Some(&owner), None).await;
    assert_eq!(listed(&page), false);
    assert_eq!(h.call(Method::GET, &thumb, Some(&owner), None).await.0, StatusCode::NOT_FOUND);

    // Its first event has no picture, the next one has.
    let blind = camstead_core::ids::new_id();
    h.state
        .store
        .insert_event(&camstead_store::EventRecord {
            id: blind.clone(),
            camera_id: "cam".into(),
            kind: Detection::Motion,
            started_at: h.state.clock.now(),
            ended_at: None,
            has_snapshot: false,
            clip_id: None,
        })
        .unwrap();
    let seen = plant_event(&h, "cam");
    const PICTURE: &[u8] = b"\xff\xd8 the event's picture \xff\xd9";
    std::fs::write(h.state.snapshots_dir().join(format!("{seen}.jpg")), PICTURE).unwrap();
    for (ev, kind) in [(&blind, Detection::Motion), (&seen, Detection::Person)] {
        h.state.store.set_event_clip(ev, &id).unwrap();
        h.state.store.add_clip_kind(&id, kind, ev).unwrap();
    }
    let (_, page, _) = h.call(Method::GET, "/v1/clips", Some(&owner), None).await;
    assert_eq!(listed(&page), true);
    let (status, _, bytes) = h.call(Method::GET, &thumb, Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes.as_slice(), PICTURE);

    // Ended: only its own thumbnail counts (the recorder copies it then).
    h.state.store.update_clip_progress(&id, 10_000, 1, false).unwrap();
    let (_, page, _) = h.call(Method::GET, "/v1/clips", Some(&owner), None).await;
    assert_eq!(listed(&page), false);
}

#[tokio::test]
async fn clips_list_edit_trim_and_delete() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let (member, _) = h.pair("Member").await;
    let id = plant_clip(&h, false, false);

    let (status, page, _) = h.call(Method::GET, "/v1/clips", Some(&member), None).await;
    assert_eq!(status, StatusCode::OK);
    let c = &page["clips"][0];
    assert_eq!(
        (c["id"].as_str(), c["durationMs"].as_u64(), c["kept"].as_bool()),
        (Some(id.as_str()), Some(10_000), Some(false))
    );
    assert!(c["expiresAt"].is_string(), "unkept clips expire");
    assert_eq!(c["hasThumbnail"], true);
    assert_eq!(
        h.call(Method::GET, "/v1/clips?kind=pet", Some(&member), None).await.1["clips"]
            .as_array()
            .unwrap()
            .len(),
        0
    );

    // Video with Range, and the thumbnail.
    let (status, _, bytes) = h.call(Method::GET, &format!("/v1/clips/{id}"), Some(&member), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(&bytes[4..8], b"ftyp");
    let (_, _, jpg) = h.call(Method::GET, &format!("/v1/clips/{id}/thumbnail"), Some(&member), None).await;
    assert_eq!(jpg.as_slice(), JPEG);

    // Any device can keep and rename.
    let (status, c, _) = h
        .call(
            Method::PATCH,
            &format!("/v1/clips/{id}"),
            Some(&member),
            Some(json!({ "title": " Mail came ", "kept": true })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{c}");
    assert_eq!(
        (c["title"].as_str(), c["kept"].as_bool(), c["expiresAt"].is_null()),
        (Some("Mail came"), Some(true), true)
    );
    assert_eq!(
        h.call(Method::GET, "/v1/clips?kept=true", Some(&member), None).await.1["clips"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let (_, c, _) = h
        .call(
            Method::PATCH,
            &format!("/v1/clips/{id}"),
            Some(&member),
            Some(json!({ "title": "" })),
        )
        .await;
    assert!(c["title"].is_null(), "empty title clears it");

    // Trim 2.5–6.2 s as a new clip: keyframe-rounded to 2–7 s (5 s), kept, original untouched.
    let (status, t, _) = h
        .call(
            Method::POST,
            &format!("/v1/clips/{id}/trim"),
            Some(&member),
            Some(json!({ "startMs": 2500, "endMs": 6200, "saveAsNew": true })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{t}");
    assert_ne!(t["id"], json!(id));
    assert_eq!(
        (t["durationMs"].as_u64(), t["kept"].as_bool(), t["hasThumbnail"].as_bool()),
        (Some(5000), Some(true), Some(true))
    );
    assert_eq!(
        h.call(Method::GET, &format!("/v1/clips/{id}/meta"), Some(&member), None).await.1["durationMs"],
        10_000
    );

    // Trim in place.
    let (_, t2, _) = h
        .call(
            Method::POST,
            &format!("/v1/clips/{id}/trim"),
            Some(&member),
            Some(json!({ "startMs": 0, "endMs": 3000, "saveAsNew": false })),
        )
        .await;
    assert_eq!((t2["id"].as_str(), t2["durationMs"].as_u64()), (Some(id.as_str()), Some(3000)));

    // Errors.
    let (status, _, _) = h
        .call(
            Method::POST,
            &format!("/v1/clips/{id}/trim"),
            Some(&member),
            Some(json!({ "startMs": 60000, "endMs": 70000, "saveAsNew": true })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "selection outside the clip");
    let live = plant_clip(&h, false, true);
    let (status, err, _) = h
        .call(
            Method::POST,
            &format!("/v1/clips/{live}/trim"),
            Some(&member),
            Some(json!({ "startMs": 0, "endMs": 1000, "saveAsNew": true })),
        )
        .await;
    assert_eq!(
        (status, err["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("clip_recording"))
    );

    // Storage totals.
    let (_, st, _) = h.call(Method::GET, "/v1/storage", Some(&owner), None).await;
    assert_eq!(st["clipCount"], 3);
    assert_eq!(st["keptCount"], 2);
    assert_eq!(st["retentionDays"], 30);
    assert!(st["diskTotalBytes"].as_u64().unwrap() > 0);

    // Only the owner deletes; files go too.
    assert_eq!(
        h.call(Method::DELETE, &format!("/v1/clips/{id}"), Some(&member), None).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        h.call(Method::DELETE, &format!("/v1/clips/{id}"), Some(&owner), None).await.0,
        StatusCode::NO_CONTENT
    );
    assert!(!h.state.data_dir.join("clips").join(format!("{id}.mp4")).exists());
    assert_eq!(
        h.call(Method::GET, &format!("/v1/clips/{id}/meta"), Some(&owner), None).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn talk_is_bound_to_its_live_device_and_failed_start_releases_the_slot() {
    let h = harness().await;
    let (owner, owner_body) = h.pair("owner").await;
    let (other, _) = h.pair("other").await;
    let camera = h.add_camera(&owner).await;
    let session = camstead_core::ids::new_id();
    h.state.live.lock().unwrap().insert(
        session.clone(),
        camstead_hub::state::LiveSession {
            device_id: owner_body["deviceId"].as_str().unwrap().into(),
            camera_id: camera["id"].as_str().unwrap().into(),
        },
    );
    let path = format!("/v1/live/{session}/talk");
    for method in [Method::POST, Method::PUT, Method::DELETE] {
        assert_eq!(h.call(method, &path, Some(&other), None).await.0, StatusCode::FORBIDDEN);
    }
    for _ in 0..2 {
        let (status, error, _) = h.call(Method::POST, &path, Some(&owner), None).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(
            error["error"]["code"], "unsupported",
            "fake driver has no speaker; the slot must not remain busy"
        );
    }
    let (status, error, _) = h.call(Method::PUT, &path, Some(&owner), None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "talk_expired", "a heartbeat must not open a new session");
    assert_eq!(h.call(Method::DELETE, &path, Some(&owner), None).await.0, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn camera_settings_require_owner_even_through_a_known_camera() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let (member, _) = h.pair("Member").await;
    let camera = h.add_camera(&owner).await;
    let path = format!("/v1/cameras/{}/settings/sounds", camera["id"].as_str().unwrap());
    let patch = json!({"field":"speakerVolume","value":50,"expected":60});
    for method in [Method::GET, Method::PATCH] {
        let body = (method == Method::PATCH).then(|| patch.clone());
        assert_eq!(h.call(method.clone(), &path, None, body.clone()).await.0, StatusCode::UNAUTHORIZED);
        assert_eq!(
            h.call(method.clone(), &path, Some(&member), body.clone()).await.0,
            StatusCode::FORBIDDEN
        );
        let (status, result, _) = h.call(method, &path, Some(&owner), body).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(result["error"]["code"], "unsupported");
    }
}

#[tokio::test]
async fn manual_recording_is_exclusive_owned_and_drops_empty_video() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let (member, _) = h.pair("Member").await;
    let (other, _) = h.pair("Other").await;
    let camera = h.add_camera(&owner).await;
    let id = camera["id"].as_str().unwrap();
    for _ in 0..40 {
        if h.state.cameras.get(id).unwrap().status == CameraStatus::Online {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let path = format!("/v1/cameras/{id}/recording");
    assert_eq!(
        h.call(Method::POST, &path, None, Some(json!({"stream":"sub"}))).await.0,
        StatusCode::UNAUTHORIZED
    );
    let (status, started, _) = h.call(Method::POST, &path, Some(&member), Some(json!({"stream":"sub"}))).await;
    assert_eq!(status, StatusCode::OK, "{started}");
    assert_eq!(started["clip"]["kept"], true);
    assert_eq!(started["clip"]["recording"], true);
    assert_eq!(started["clip"]["manual"], true);
    assert_eq!(
        started["clip"]["capturing"], false,
        "the test camera sends no video: still waiting for a keyframe"
    );
    let clip = started["clip"]["id"].as_str().unwrap();
    let (_, again, _) = h.call(Method::POST, &path, Some(&member), Some(json!({"stream":"sub"}))).await;
    assert_eq!(again["clip"]["id"], clip, "a duplicate start must not create another clip");
    assert_eq!(
        h.call(Method::POST, &path, Some(&other), Some(json!({"stream":"sub"}))).await.1["error"]["code"],
        "recording_busy"
    );
    assert_eq!(h.call(Method::GET, &path, Some(&other), None).await.1["canStop"], false);
    let stop = format!("{path}/{clip}");
    assert_eq!(h.call(Method::DELETE, &stop, Some(&other), None).await.0, StatusCode::FORBIDDEN);
    let (_, ended, _) = h.call(Method::DELETE, &stop, Some(&owner), None).await;
    assert_eq!(ended["error"]["code"], "no_video");
    assert!(h.state.store.clip(clip).unwrap().is_none());
    assert!(!h.state.recorder.clip_path(clip).exists());
    let (_, next, _) = h.call(Method::POST, &path, Some(&member), Some(json!({"stream":"sub"}))).await;
    assert_ne!(next["clip"]["id"], clip);
    assert_eq!(
        h.call(Method::DELETE, &stop, Some(&member), None).await.0,
        StatusCode::NOT_FOUND,
        "a delayed stop must not end a newer recording"
    );
    h.call(
        Method::DELETE,
        &format!("{path}/{}", next["clip"]["id"].as_str().unwrap()),
        Some(&member),
        None,
    )
    .await;
}

/// A browser-like offer for H.264 video, so the hub opens a real viewer session.
fn video_offer() -> String {
    use str0m::media::{Direction, MediaKind};
    let mut rtc = str0m::RtcConfig::new().build(std::time::Instant::now());
    let mut change = rtc.sdp_api();
    change.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None);
    let (offer, _pending) = change.apply().expect("an offer");
    offer.to_sdp_string()
}

/// The fake's H.265 cameras (ADR 0049): the sub stream's codec.
fn h265_camera(host: &str) -> Option<&'static str> {
    match host {
        "10.0.2.65" => Some("h264"),
        "10.0.2.66" => Some("h265"),
        _ => None,
    }
}

/// A phone's video offer with these codecs (and audio, as the app sends).
fn offer_with(h264: bool, h265: bool) -> String {
    use str0m::media::{Direction, MediaKind};
    let mut rtc = str0m::RtcConfig::new()
        .clear_codecs()
        .enable_h264(h264)
        .enable_h265(h265)
        .enable_vp8(true)
        .enable_opus(true, false)
        .build(std::time::Instant::now());
    let mut change = rtc.sdp_api();
    change.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None);
    change.add_media(MediaKind::Audio, Direction::SendRecv, None, None, None);
    let (offer, _pending) = change.apply().expect("an offer");
    offer.to_sdp_string()
}

/// ADR 0049: the hub sends H.265 only to a phone whose offer has it.
/// Without it, HD on an H.265 camera is served from its H.264 sub stream
/// (the answer says which); a camera with no H.264 stream answers
/// `409 codec_unsupported`. What a stream really sent wins over what the
/// camera said.
#[tokio::test]
async fn a_phone_without_h265_gets_the_h264_stream_or_a_reason() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let add = |host: &'static str| {
        let h = &h;
        let owner = owner.clone();
        async move {
            let (status, cam, _) = h
                .call(
                    Method::POST,
                    "/v1/cameras",
                    Some(&owner),
                    Some(json!({ "host": host, "username": "admin", "password": "pw" })),
                )
                .await;
            assert_eq!(status, StatusCode::CREATED, "{cam}");
            cam
        }
    };
    let mixed = add("10.0.2.65").await;
    let mixed_id = mixed["id"].as_str().unwrap().to_string();
    assert_eq!(mixed["streams"][0]["codec"], "h265");
    assert_eq!(mixed["streams"][1]["codec"], "h264");
    let live = |id: String, stream: &'static str, sdp: String| {
        let h = &h;
        let owner = owner.clone();
        async move {
            h.call(
                Method::POST,
                &format!("/v1/cameras/{id}/live"),
                Some(&owner),
                Some(json!({ "stream": stream, "sdp": sdp })),
            )
            .await
        }
    };
    let video_codecs = |sdp: &str| camstead_media::webrtc::offer_codecs(sdp);

    // HD from a phone without H.265: Standard, in H.264.
    let (status, answer, _) = live(mixed_id.clone(), "main", offer_with(true, false)).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!((answer["stream"].as_str(), answer["codec"].as_str()), (Some("sub"), Some("h264")));
    assert_eq!(
        video_codecs(answer["sdp"].as_str().unwrap()),
        vec![camstead_media::VideoCodec::H264]
    );
    // A phone with H.265 gets HD as the camera sends it, and only H.265.
    let (status, answer, _) = live(mixed_id.clone(), "main", offer_with(true, true)).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!((answer["stream"].as_str(), answer["codec"].as_str()), (Some("main"), Some("h265")));
    let sdp = answer["sdp"].as_str().unwrap();
    assert_eq!(video_codecs(sdp), vec![camstead_media::VideoCodec::H265], "{sdp}");
    assert!(
        sdp.lines().any(|l| l.starts_with("m=audio") && l.split_whitespace().count() >= 4),
        "audio has a payload type"
    );
    // Standard stays H.264 for both.
    let (_, answer, _) = live(mixed_id.clone(), "sub", offer_with(true, true)).await;
    assert_eq!((answer["stream"].as_str(), answer["codec"].as_str()), (Some("sub"), Some("h264")));
    assert_eq!(h.state.engine.viewer_count().await, 3);

    // H.265 on both streams: no stream this phone can play.
    let only = add("10.0.2.66").await;
    let only_id = only["id"].as_str().unwrap().to_string();
    let (status, err, _) = live(only_id.clone(), "sub", offer_with(true, false)).await;
    assert_eq!(
        (status, &err["error"]["code"]),
        (StatusCode::CONFLICT, &json!("codec_unsupported")),
        "{err}"
    );
    assert!(err["error"]["message"].as_str().unwrap().contains("H.265"));
    let (status, answer, _) = live(only_id.clone(), "sub", offer_with(false, true)).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["codec"], "h265");

    // The plain camera says H.264, but its stream sent H.265 (an ONVIF
    // camera on Media 1.0 can't say): that's what counts.
    let plain = h.add_camera(&owner).await;
    let plain_id = plain["id"].as_str().unwrap().to_string();
    let key = camstead_media::SourceKey::new(&plain_id, StreamId::Sub);
    h.state
        .engine
        .source(&key)
        .unwrap()
        .set_codec(Some(camstead_media::VideoCodec::H265));
    let (status, err, _) = live(plain_id.clone(), "sub", offer_with(true, false)).await;
    assert_eq!(
        (status, &err["error"]["code"]),
        (StatusCode::CONFLICT, &json!("codec_unsupported")),
        "{err}"
    );
    h.state
        .engine
        .source(&key)
        .unwrap()
        .set_codec(Some(camstead_media::VideoCodec::H264));
    let (status, answer, _) = live(plain_id, "sub", video_offer()).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["codec"], "h264");
}

fn status_of(h: &Harness, id: &str) -> CameraStatus {
    h.state.cameras.get(id).unwrap().status
}

#[tokio::test]
async fn privacy_mode_closes_video_and_follows_the_camera() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let (member, _) = h.pair("Member").await;
    let cam = h.add_camera(&owner).await;
    let id = cam["id"].as_str().unwrap().to_string();
    assert_eq!(cam["capabilities"]["privacy"], true);
    eventually("event subscription", || h.events.receiver_count() > 0).await;
    eventually("online", || status_of(&h, &id) == CameraStatus::Online).await;

    let (status, live, _) = h
        .call(
            Method::POST,
            &format!("/v1/cameras/{id}/live"),
            Some(&member),
            Some(json!({ "stream": "sub", "sdp": video_offer() })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{live}");
    assert_eq!(h.state.engine.viewer_count().await, 1);

    // Any paired phone can switch it, like Home/Away.
    let (status, cam, _) = h
        .call(
            Method::PUT,
            &format!("/v1/cameras/{id}/privacy"),
            Some(&member),
            Some(json!({ "on": true })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{cam}");
    assert_eq!(cam["status"], "privacy");
    assert_eq!(h.calls.lock().unwrap().privacy, vec![true]);
    assert_eq!(h.state.engine.viewer_count().await, 0, "privacy mode closes open viewers");

    let refused = [
        (Method::GET, format!("/v1/cameras/{id}/snapshot"), None),
        (
            Method::POST,
            format!("/v1/cameras/{id}/live"),
            Some(json!({ "stream": "sub", "sdp": video_offer() })),
        ),
        (
            Method::POST,
            format!("/v1/cameras/{id}/ptz"),
            Some(json!({ "action": "move", "direction": "left" })),
        ),
        (
            Method::POST,
            format!("/v1/cameras/{id}/recording"),
            Some(json!({ "stream": "sub" })),
        ),
    ];
    for (method, path, body) in refused {
        let (status, err, _) = h.call(method, &path, Some(&owner), body).await;
        assert_eq!((status, &err["error"]["code"]), (StatusCode::CONFLICT, &json!("privacy")), "{path}");
    }
    assert!(h.calls.lock().unwrap().ptz.is_empty());
    assert_eq!(
        h.call(
            Method::POST,
            &format!("/v1/cameras/{id}/siren"),
            Some(&owner),
            Some(json!({ "on": false }))
        )
        .await
        .0,
        StatusCode::NO_CONTENT,
        "the siren doesn't show anything"
    );

    // A sleeping camera's detections are not events.
    h.events.send(DriverEvent::Detections(BTreeSet::from([Detection::Person]))).unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(h.notified.lock().unwrap().is_empty());
    let (_, page, _) = h.call(Method::GET, "/v1/events", Some(&owner), None).await;
    assert_eq!(page["events"], json!([]));

    // Switched off in another app: the hub follows, and the event loop keeps going.
    h.events.send(DriverEvent::Detections(BTreeSet::new())).unwrap();
    h.events.send(DriverEvent::Privacy(false)).unwrap();
    eventually("privacy off", || status_of(&h, &id) == CameraStatus::Online).await;
    let (status, _, bytes) = h
        .call(Method::GET, &format!("/v1/cameras/{id}/snapshot"), Some(&member), None)
        .await;
    assert_eq!((status, bytes.as_slice()), (StatusCode::OK, JPEG));
    h.events.send(DriverEvent::Detections(BTreeSet::from([Detection::Person]))).unwrap();
    eventually("event after privacy", || {
        h.notified.lock().unwrap().as_slice() == [Detection::Person]
    })
    .await;

    h.events.send(DriverEvent::Privacy(true)).unwrap();
    eventually("privacy on from the camera", || status_of(&h, &id) == CameraStatus::Privacy).await;
}

#[tokio::test]
async fn privacy_is_read_on_connect_and_a_refused_switch_is_an_error() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    h.calls.lock().unwrap().private = true;
    let (status, cam, _) = h
        .call(
            Method::POST,
            "/v1/cameras",
            Some(&owner),
            Some(json!({ "host": "192.168.1.66", "username": "admin", "password": "pw" })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{cam}");
    let id = cam["id"].as_str().unwrap().to_string();
    eventually("privacy read on connect", || status_of(&h, &id) == CameraStatus::Privacy).await;

    // This camera ignores the request: the hub reports what the camera says.
    let (status, err, _) = h
        .call(
            Method::PUT,
            &format!("/v1/cameras/{id}/privacy"),
            Some(&owner),
            Some(json!({ "on": false })),
        )
        .await;
    assert_eq!((status, &err["error"]["code"]), (StatusCode::CONFLICT, &json!("privacy_unchanged")));
    assert_eq!(status_of(&h, &id), CameraStatus::Privacy);
    assert_eq!(
        h.call(Method::PUT, "/v1/cameras/nope/privacy", Some(&owner), Some(json!({ "on": true })))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn hub_console_serves_page_themes_fonts_and_controls() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let cam = h.add_camera(&owner).await;
    let id = cam["id"].as_str().unwrap().to_string();
    eventually("online", || status_of(&h, &id) == CameraStatus::Online).await;
    let dev = camstead_hub::dev::router(h.state.clone());
    let get = |path: &str| {
        let req = Request::builder().uri(path).body(Body::empty()).unwrap();
        dev.clone().oneshot(req)
    };

    for (path, kind) in [
        ("/", "text/html"),
        ("/console.css", "text/css"),
        ("/console.js", "text/javascript"),
        ("/dev/themes/index.json", "application/json"),
        ("/dev/themes/lagoon_night.json", "application/json"),
        ("/dev/fonts/Inter-VariableFont_opsz%2Cwght.ttf", "font/ttf"),
        ("/dev/hub", "application/json"),
    ] {
        let resp = get(path).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "{path}");
        assert!(resp.headers()["content-type"].to_str().unwrap().starts_with(kind), "{path}");
    }
    for path in ["/dev/themes/../Cargo.toml", "/dev/themes/nope.json", "/dev/fonts/secret.key"] {
        assert_eq!(get(path).await.unwrap().status(), StatusCode::NOT_FOUND, "{path}");
    }

    // Privacy from the console goes through the same camera manager.
    let req = Request::builder()
        .method(Method::POST)
        .uri(format!("/dev/cameras/{id}/privacy"))
        .header("content-type", "application/json")
        .body(Body::from(r#"{"on":true}"#))
        .unwrap();
    let resp = dev.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(status_of(&h, &id), CameraStatus::Privacy);
    assert_eq!(
        get(&format!("/dev/cameras/{id}/snapshot?stream=sub")).await.unwrap().status(),
        StatusCode::CONFLICT
    );

    // The console closes only its own live sessions.
    h.state.live.lock().unwrap().insert(
        "phone-session".into(),
        camstead_hub::state::LiveSession {
            device_id: "phone".into(),
            camera_id: id.clone(),
        },
    );
    let req = Request::builder()
        .method(Method::DELETE)
        .uri("/dev/live/phone-session")
        .body(Body::empty())
        .unwrap();
    assert_eq!(dev.clone().oneshot(req).await.unwrap().status(), StatusCode::NOT_FOUND);
    assert!(h.state.live.lock().unwrap().contains_key("phone-session"));
}

#[tokio::test]
async fn floodlight_switches_dims_and_reads_back() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let (member, _) = h.pair("Member").await;
    let cam = h.add_camera(&owner).await;
    let id = cam["id"].as_str().unwrap().to_string();
    let path = format!("/v1/cameras/{id}/light");

    let (status, light, _) = h.call(Method::GET, &path, Some(&member), None).await;
    assert_eq!((status, light), (StatusCode::OK, json!({ "on": false })));

    // Any paired phone can use it, like the siren.
    let (status, light, _) = h
        .call(Method::PUT, &path, Some(&member), Some(json!({ "on": true, "brightness": 70 })))
        .await;
    assert_eq!((status, light), (StatusCode::OK, json!({ "on": true, "brightness": 70 })));
    let (_, light, _) = h.call(Method::PUT, &path, Some(&member), Some(json!({ "on": false }))).await;
    assert_eq!(light, json!({ "on": false, "brightness": 70 }), "brightness is kept");
    assert_eq!(
        h.calls.lock().unwrap().lights,
        vec![
            LightRequest {
                on: true,
                brightness: Some(70)
            },
            LightRequest {
                on: false,
                brightness: None
            }
        ]
    );

    let (status, _, _) = h
        .call(Method::PUT, &path, Some(&owner), Some(json!({ "on": true, "brightness": 101 })))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(h.calls.lock().unwrap().lights.len(), 2, "never sent to the camera");
    assert_eq!(
        h.call(Method::GET, "/v1/cameras/nope/light", Some(&owner), None).await.0,
        StatusCode::NOT_FOUND
    );
}

fn fake_detection() -> camstead_core::detection::DetectionSettings {
    use camstead_core::detection::{DetectionSettings, DetectionType, Level, Zone};
    let t = |kind, enabled| {
        DetectionType {
            kind,
            revision: String::new(),
            enabled,
            sensitivity: Some(Level {
                value: 41,
                min: 1,
                max: 50,
            }),
            delay: None,
            zone: Some(Zone {
                cols: 4,
                rows: 2,
                cells: "11111111".into(),
            }),
            target_size: None,
            periods: vec![],
        }
        .sealed()
    };
    DetectionSettings {
        types: vec![t(Detection::Motion, None), t(Detection::Person, Some(true))],
    }
}

#[tokio::test]
async fn detection_settings_and_masks_are_read_by_managers_and_changed_by_the_owner() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let (admin, _) = h.invite(&owner, json!({ "role": "admin" }), "Admin").await;
    let (member, _) = h.invite(&owner, json!({ "role": "member" }), "Member").await;
    let cam = h.add_camera(&owner).await;
    assert_eq!(cam["capabilities"]["detectionSettings"], true);
    assert_eq!(cam["capabilities"]["privacyMasks"], true);
    let id = cam["id"].as_str().unwrap().to_string();
    let detection = format!("/v1/cameras/{id}/detection");
    let masks = format!("/v1/cameras/{id}/privacy-masks");

    // A camera without them: `unsupported`.
    let (status, body, _) = h.call(Method::GET, &detection, Some(&owner), None).await;
    assert_eq!(
        (status, body["error"]["code"].clone()),
        (StatusCode::CONFLICT, json!("unsupported"))
    );

    h.calls.lock().unwrap().detection = Some(fake_detection());
    h.calls.lock().unwrap().masks = Some(
        camstead_core::detection::PrivacyMasks {
            revision: String::new(),
            enabled: false,
            max_areas: 4,
            areas: vec![],
        }
        .sealed(),
    );
    for path in [&detection, &masks] {
        assert_eq!(h.call(Method::GET, path, None, None).await.0, StatusCode::UNAUTHORIZED);
        assert_eq!(h.call(Method::GET, path, Some(&member), None).await.0, StatusCode::FORBIDDEN);
        assert_eq!(h.call(Method::GET, path, Some(&admin), None).await.0, StatusCode::OK);
    }
    let (status, read, _) = h.call(Method::GET, &detection, Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(read, serde_json::to_value(fake_detection()).unwrap());
    let person = read["types"][1].clone();
    assert_eq!(person["kind"], "person");
    let revision = person["revision"].as_str().unwrap().to_string();

    // Admins read, only the owner writes.
    let change = json!({ "kind": "person", "revision": revision, "sensitivity": 30, "zone": "00001111" });
    assert_eq!(
        h.call(Method::PUT, &detection, Some(&admin), Some(change.clone())).await.0,
        StatusCode::FORBIDDEN
    );
    // Stale, out of range, a setting the kind lacks, unknown fields: nothing written.
    for (body, status, code) in [
        (
            json!({ "kind": "person", "revision": "0000", "sensitivity": 30 }),
            StatusCode::CONFLICT,
            "setting_changed",
        ),
        (
            json!({ "kind": "person", "revision": revision, "sensitivity": 51 }),
            StatusCode::BAD_REQUEST,
            "invalid_request",
        ),
        (
            json!({ "kind": "person", "revision": revision, "zone": "0101" }),
            StatusCode::BAD_REQUEST,
            "invalid_request",
        ),
        (
            json!({ "kind": "person", "revision": revision, "delay": 2 }),
            StatusCode::CONFLICT,
            "unsupported",
        ),
        (
            json!({ "kind": "vehicle", "revision": revision }),
            StatusCode::CONFLICT,
            "unsupported",
        ),
        (
            json!({ "kind": "person", "revision": revision, "raw": { "AiAlarm": {} } }),
            StatusCode::BAD_REQUEST,
            "invalid_request",
        ),
    ] {
        let (got, err, _) = h.call(Method::PUT, &detection, Some(&owner), Some(body.clone())).await;
        assert_eq!((got, err["error"]["code"].as_str()), (status, Some(code)), "{body}");
    }
    assert!(h.calls.lock().unwrap().detection_writes.is_empty());

    let (status, after, _) = h.call(Method::PUT, &detection, Some(&owner), Some(change)).await;
    assert_eq!(status, StatusCode::OK, "{after}");
    assert_eq!(after["types"][1]["sensitivity"]["value"], 30);
    assert_eq!(after["types"][1]["zone"]["cells"], "00001111");
    assert_ne!(after["types"][1]["revision"], json!(revision), "a new revision");
    assert_eq!(after["types"][0], read["types"][0], "motion untouched");
    assert_eq!(h.calls.lock().unwrap().detection_writes.len(), 1);

    // Masks: the whole list, as many as the camera keeps.
    let (_, current, _) = h.call(Method::GET, &masks, Some(&owner), None).await;
    let area = json!({ "x": 0.1, "y": 0.2, "width": 0.3, "height": 0.25 });
    let revision = current["revision"].clone();
    let too_many = json!({ "revision": revision, "enabled": true, "areas": [area, area, area, area, area] });
    assert_eq!(
        h.call(Method::PUT, &masks, Some(&owner), Some(too_many)).await.0,
        StatusCode::BAD_REQUEST
    );
    let outside = json!({ "revision": revision, "enabled": true, "areas": [{ "x": 0.9, "y": 0.0, "width": 0.2, "height": 0.1 }] });
    assert_eq!(
        h.call(Method::PUT, &masks, Some(&owner), Some(outside)).await.0,
        StatusCode::BAD_REQUEST
    );
    let one = json!({ "revision": revision, "enabled": true, "areas": [area] });
    assert_eq!(
        h.call(Method::PUT, &masks, Some(&admin), Some(one.clone())).await.0,
        StatusCode::FORBIDDEN
    );
    let (status, after, _) = h.call(Method::PUT, &masks, Some(&owner), Some(one)).await;
    assert_eq!(status, StatusCode::OK, "{after}");
    assert_eq!((after["enabled"].clone(), after["areas"].clone()), (json!(true), json!([area])));
    assert_eq!(h.calls.lock().unwrap().mask_writes.len(), 1);

    // The activity log names what changed.
    let (_, log, _) = h.call(Method::GET, "/v1/audit", Some(&owner), None).await;
    let details: Vec<_> = log["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["action"] == "cameraSettings")
        .map(|e| e["detail"].clone())
        .collect();
    assert_eq!(details, vec![json!("privacyMasks"), json!("detection")]);
    assert_eq!(
        h.call(Method::GET, "/v1/cameras/nope/detection", Some(&owner), None).await.0,
        StatusCode::NOT_FOUND
    );
}

// ------------- PTZ presets, guard, patrol, calibration; siren and light
// settings (2026-10-17)

/// The `detail`s of the activity log's camera settings entries, newest first.
async fn settings_details(h: &Harness, owner: &str) -> Vec<Value> {
    let (_, log, _) = h.call(Method::GET, "/v1/audit", Some(owner), None).await;
    log["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["action"] == "cameraSettings")
        .map(|e| e["detail"].clone())
        .collect()
}

#[tokio::test]
async fn ptz_presets_guard_and_patrol_are_managed_by_owners_and_admins() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let (admin, _) = h.invite(&owner, json!({ "role": "admin" }), "Admin").await;
    let (member, _) = h.invite(&owner, json!({ "role": "member" }), "Member").await;
    let cam = h.add_camera(&owner).await;
    assert_eq!(
        cam["capabilities"]["ptz"],
        json!({ "pan": true, "tilt": true, "zoom": false, "presets": true, "guard": true, "patrol": true, "calibrate": true })
    );
    let id = cam["id"].as_str().unwrap().to_string();
    let presets = format!("/v1/cameras/{id}/ptz/presets");

    // Members read the presets (to go to one); only owners and admins change them.
    let (status, list, _) = h.call(Method::GET, &presets, Some(&member), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list, json!({ "presets": [], "maxPresets": 3, "maxNameLength": 31 }));
    assert_eq!(
        h.call(Method::POST, &presets, Some(&member), Some(json!({ "name": "Door" })))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    for bad in [
        json!({ "name": "   " }),
        json!({ "name": "x".repeat(32) }),
        json!({ "name": "Door", "id": 3 }),
    ] {
        let (status, err, _) = h.call(Method::POST, &presets, Some(&admin), Some(bad.clone())).await;
        assert_eq!(
            (status, err["error"]["code"].as_str()),
            (StatusCode::BAD_REQUEST, Some("invalid_request")),
            "{bad}"
        );
    }
    let (status, door, _) = h
        .call(Method::POST, &presets, Some(&admin), Some(json!({ "name": " Door " })))
        .await;
    assert_eq!((status, door), (StatusCode::CREATED, json!({ "id": 0, "name": "Door" })));
    let (status, sofa, _) = h.call(Method::POST, &presets, Some(&owner), Some(json!({ "name": "Sofa" }))).await;
    assert_eq!((status, sofa["id"].clone()), (StatusCode::CREATED, json!(1)));
    let (status, renamed, _) = h
        .call(
            Method::PATCH,
            &format!("{presets}/0"),
            Some(&admin),
            Some(json!({ "name": "Front door" })),
        )
        .await;
    assert_eq!((status, renamed), (StatusCode::OK, json!({ "id": 0, "name": "Front door" })));
    assert_eq!(
        h.call(Method::PATCH, &format!("{presets}/9"), Some(&admin), Some(json!({ "name": "x" })))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );

    // Going there is a PTZ command, for anyone who can turn the camera.
    for req in [json!({ "action": "preset", "preset": 1 }), json!({ "action": "guard" })] {
        let (status, _, _) = h
            .call(Method::POST, &format!("/v1/cameras/{id}/ptz"), Some(&member), Some(req))
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
    assert_eq!(
        h.calls.lock().unwrap().ptz,
        vec![PtzRequest::Preset { preset: 1 }, PtzRequest::Guard]
    );

    // The guard position: it needs one saved before it can go back to it.
    let guard = format!("/v1/cameras/{id}/ptz/guard");
    assert_eq!(h.call(Method::GET, &guard, Some(&member), None).await.0, StatusCode::FORBIDDEN);
    let (_, g, _) = h.call(Method::GET, &guard, Some(&admin), None).await;
    assert_eq!(
        (g["enabled"].clone(), g["set"].clone(), g["returnAfter"].clone()),
        (json!(false), json!(false), json!({ "value": 60, "min": 10, "max": 300 }))
    );
    let rev = g["revision"].clone();
    for (body, status) in [
        (json!({ "revision": rev, "enabled": true }), StatusCode::BAD_REQUEST),
        (json!({ "revision": rev, "returnAfter": 5 }), StatusCode::BAD_REQUEST),
        (json!({ "revision": "stale", "returnAfter": 30 }), StatusCode::CONFLICT),
    ] {
        assert_eq!(
            h.call(Method::PUT, &guard, Some(&admin), Some(body.clone())).await.0,
            status,
            "{body}"
        );
    }
    let (status, g, _) = h
        .call(
            Method::PUT,
            &guard,
            Some(&admin),
            Some(json!({ "revision": rev, "enabled": true, "returnAfter": 120, "setHere": true })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{g}");
    assert_eq!(
        (g["enabled"].clone(), g["set"].clone(), g["returnAfter"]["value"].clone()),
        (json!(true), json!(true), json!(120))
    );

    // A patrol tours saved presets.
    let patrol = format!("/v1/cameras/{id}/ptz/patrol");
    let (_, p, _) = h.call(Method::GET, &patrol, Some(&owner), None).await;
    let stop = |preset: u32| json!({ "preset": preset, "dwellSeconds": 10, "speed": 32 });
    let bad = json!({ "revision": p["revision"], "stops": [stop(0), stop(7)] });
    assert_eq!(
        h.call(Method::PUT, &patrol, Some(&owner), Some(bad)).await.0,
        StatusCode::BAD_REQUEST
    );
    let tour = json!({ "revision": p["revision"], "stops": [stop(0), stop(1)], "running": true });
    assert_eq!(
        h.call(Method::PUT, &patrol, Some(&member), Some(tour.clone())).await.0,
        StatusCode::FORBIDDEN
    );
    let (status, p, _) = h.call(Method::PUT, &patrol, Some(&owner), Some(tour)).await;
    assert_eq!(status, StatusCode::OK, "{p}");
    assert_eq!((p["running"].clone(), p["stops"].clone()), (json!(true), json!([stop(0), stop(1)])));

    // Calibration turns the camera to its limits: owners and admins only.
    let calibrate = format!("/v1/cameras/{id}/ptz/calibrate");
    assert_eq!(h.call(Method::POST, &calibrate, Some(&member), None).await.0, StatusCode::FORBIDDEN);
    assert_eq!(h.call(Method::POST, &calibrate, Some(&admin), None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(h.calls.lock().unwrap().controls.calibrations, 1);

    assert_eq!(
        h.call(Method::DELETE, &format!("{presets}/0"), Some(&member), None).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        h.call(Method::DELETE, &format!("{presets}/0"), Some(&owner), None).await.0,
        StatusCode::NO_CONTENT
    );
    let (_, list, _) = h.call(Method::GET, &presets, Some(&owner), None).await;
    assert_eq!(list["presets"], json!([{ "id": 1, "name": "Sofa" }]));
    assert_eq!(
        settings_details(&h, &owner).await,
        [
            "ptzPresets",
            "ptzCalibrate",
            "ptzPatrol",
            "ptzGuard",
            "ptzPresets",
            "ptzPresets",
            "ptzPresets"
        ]
        .map(|d| json!(d))
    );
    // Not one of this phone's cameras, or not a camera.
    assert_eq!(
        h.call(Method::GET, "/v1/cameras/nope/ptz/presets", Some(&owner), None).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn siren_and_light_settings_change_without_a_sound() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let (admin, _) = h.invite(&owner, json!({ "role": "admin" }), "Admin").await;
    let (member, _) = h.invite(&owner, json!({ "role": "member" }), "Member").await;
    let cam = h.add_camera(&owner).await;
    assert_eq!(
        (
            cam["capabilities"]["sirenSettings"].clone(),
            cam["capabilities"]["lightSettings"].clone()
        ),
        (json!(true), json!(true))
    );
    let id = cam["id"].as_str().unwrap().to_string();
    let siren = format!("/v1/cameras/{id}/siren-settings");

    assert_eq!(h.call(Method::GET, &siren, Some(&member), None).await.0, StatusCode::FORBIDDEN);
    let (status, s, _) = h.call(Method::GET, &siren, Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (s["enabled"].clone(), s["volume"].clone(), s["plays"].clone()),
        (
            json!(false),
            json!({ "value": 90, "min": 0, "max": 100 }),
            json!({ "value": 2, "min": 1, "max": 10 })
        )
    );
    assert_eq!(s["schedule"].as_array().unwrap().len(), 2);

    // The plays are the hub's: the camera isn't asked.
    let (status, s, _) = h
        .call(
            Method::PUT,
            &siren,
            Some(&admin),
            Some(json!({ "revision": s["revision"], "plays": 4 })),
        )
        .await;
    assert_eq!((status, s["plays"]["value"].clone()), (StatusCode::OK, json!(4)));
    assert!(h.calls.lock().unwrap().controls.siren_writes.is_empty());
    let nights = format!("{}{}", "0".repeat(162), "1".repeat(6));
    for (body, status) in [
        (json!({ "revision": "stale", "volume": 50 }), StatusCode::CONFLICT),
        (json!({ "revision": s["revision"], "plays": 11 }), StatusCode::BAD_REQUEST),
        (json!({ "revision": s["revision"], "volume": 101 }), StatusCode::BAD_REQUEST),
        (
            json!({ "revision": s["revision"], "schedule": [{ "kind": "pet", "hours": nights }] }),
            StatusCode::CONFLICT,
        ),
        (
            json!({ "revision": s["revision"], "schedule": [{ "kind": "person", "hours": "1" }] }),
            StatusCode::BAD_REQUEST,
        ),
    ] {
        assert_eq!(
            h.call(Method::PUT, &siren, Some(&owner), Some(body.clone())).await.0,
            status,
            "{body}"
        );
    }
    let change = json!({ "revision": s["revision"], "enabled": true, "volume": 50, "schedule": [{ "kind": "person", "hours": nights }] });
    assert_eq!(
        h.call(Method::PUT, &siren, Some(&member), Some(change.clone())).await.0,
        StatusCode::FORBIDDEN
    );
    let (status, after, _) = h.call(Method::PUT, &siren, Some(&owner), Some(change)).await;
    assert_eq!(status, StatusCode::OK, "{after}");
    assert_eq!(
        (after["enabled"].clone(), after["volume"]["value"].clone()),
        (json!(true), json!(50))
    );
    assert_eq!(after["schedule"][1], json!({ "kind": "person", "hours": nights }));
    assert_eq!(after["plays"]["value"], 4, "kept");
    {
        let calls = h.calls.lock().unwrap();
        assert_eq!(calls.controls.siren_writes.len(), 1);
        // Settings never sound it.
        assert!(calls.siren.is_empty());
    }
    // Sounded without a duration, it plays that many times (5 s each).
    for req in [
        json!({ "on": true }),
        json!({ "on": true, "durationSeconds": 10 }),
        json!({ "on": false }),
    ] {
        assert_eq!(
            h.call(Method::POST, &format!("/v1/cameras/{id}/siren"), Some(&member), Some(req))
                .await
                .0,
            StatusCode::NO_CONTENT
        );
    }
    assert_eq!(h.calls.lock().unwrap().controls.siren_seconds, vec![Some(20), Some(10), None]);

    // The floodlight: modes, schedule, triggers, duration.
    let light = format!("/v1/cameras/{id}/light-settings");
    assert_eq!(h.call(Method::GET, &light, Some(&member), None).await.0, StatusCode::FORBIDDEN);
    let (_, l, _) = h.call(Method::GET, &light, Some(&admin), None).await;
    assert_eq!(l["mode"], "motion");
    assert_eq!(l["modes"], json!(["off", "motion", "night", "schedule"]));
    let rev = l["revision"].clone();
    for (body, status) in [
        (json!({ "revision": rev, "mode": "other" }), StatusCode::CONFLICT),
        (json!({ "revision": rev, "brightness": 101 }), StatusCode::BAD_REQUEST),
        (json!({ "revision": rev, "duration": 5 }), StatusCode::BAD_REQUEST),
        (
            json!({ "revision": rev, "schedule": { "start": "22:00", "end": "22:00" } }),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({ "revision": rev, "triggers": [{ "kind": "vehicle", "on": true }] }),
            StatusCode::CONFLICT,
        ),
    ] {
        assert_eq!(
            h.call(Method::PUT, &light, Some(&admin), Some(body.clone())).await.0,
            status,
            "{body}"
        );
    }
    let change = json!({ "revision": rev, "mode": "schedule", "brightness": 60, "duration": 300,
                         "schedule": { "start": "22:00", "end": "05:00" }, "triggers": [{ "kind": "person", "on": false }] });
    let (status, l, _) = h.call(Method::PUT, &light, Some(&admin), Some(change)).await;
    assert_eq!(status, StatusCode::OK, "{l}");
    assert_eq!(
        (
            l["mode"].clone(),
            l["brightness"]["value"].clone(),
            l["duration"]["value"].clone(),
            l["triggers"].clone()
        ),
        (json!("schedule"), json!(60), json!(300), json!([{ "kind": "person", "on": false }]))
    );
    assert_eq!(
        settings_details(&h, &owner).await,
        ["lightSettings", "sirenSettings", "sirenSettings"].map(|d| json!(d))
    );
}

async fn mode(h: &Harness, token: &str) -> (String, String) {
    let (_, m, _) = h.call(Method::GET, "/v1/mode", Some(token), None).await;
    (
        m["mode"].as_str().unwrap().into(),
        m["changedBy"].as_str().unwrap_or_default().into(),
    )
}

async fn report(h: &Harness, token: &str, home: bool) {
    let (status, body, _) = h
        .call(
            Method::PUT,
            "/v1/devices/current/presence",
            Some(token),
            Some(json!({ "home": home })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
}

#[tokio::test]
async fn a_new_hub_starts_away() {
    let h = new_hub(Arc::new(SystemClock), |_| {}).await;
    let (owner, _) = h.pair("Owner").await;
    let (_, m, _) = h.call(Method::GET, "/v1/mode", Some(&owner), None).await;
    assert_eq!(m["mode"], "away", "alerts on from the start");
}

#[tokio::test]
async fn household_presence_switches_home_and_away() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let (member, _) = h.pair("Sam").await;

    let (status, auto, _) = h.call(Method::GET, "/v1/mode/automation", Some(&member), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(auto, json!({ "presence": false, "schedule": [], "timeZone": "UTC" }));

    // Reports are kept while presence is off, but change nothing.
    report(&h, &owner, false).await;
    assert_eq!(mode(&h, &owner).await.0, "home");

    let on = json!({ "presence": true, "schedule": [], "timeZone": "Europe/Lisbon" });
    let (status, _, _) = h.call(Method::PUT, "/v1/mode/automation", Some(&member), Some(on.clone())).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "only the owner sets automation");
    let (status, saved, _) = h.call(Method::PUT, "/v1/mode/automation", Some(&owner), Some(on.clone())).await;
    assert_eq!((status, &saved), (StatusCode::OK, &on));
    // Switching it on applies at once: the only phone sharing is away.
    assert_eq!(mode(&h, &owner).await, ("away".into(), "Everyone left".into()));

    report(&h, &member, true).await;
    assert_eq!(mode(&h, &owner).await, ("home".into(), "Sam is home".into()));
    report(&h, &member, false).await;
    assert_eq!(mode(&h, &owner).await, ("away".into(), "Everyone left".into()));

    // A manual change lasts until the household changes.
    h.call(Method::PUT, "/v1/mode", Some(&owner), Some(json!({ "mode": "home" }))).await;
    report(&h, &member, false).await;
    h.state.apply_automation(None).unwrap();
    assert_eq!(mode(&h, &owner).await, ("home".into(), "Owner".into()));
    report(&h, &owner, true).await;
    report(&h, &owner, false).await;
    assert_eq!(mode(&h, &owner).await, ("away".into(), "Everyone left".into()));

    let (_, devs, _) = h.call(Method::GET, "/v1/devices", Some(&owner), None).await;
    let devs = devs["devices"].as_array().unwrap();
    assert!(
        devs.iter()
            .all(|d| d["presence"]["home"] == false && d["presence"]["at"].is_string())
    );

    // A phone that stops sharing no longer counts.
    report(&h, &member, true).await;
    let (status, _, _) = h.call(Method::DELETE, "/v1/devices/current/presence", Some(&member), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(mode(&h, &owner).await, ("away".into(), "Everyone left".into()));
    let (_, devs, _) = h.call(Method::GET, "/v1/devices", Some(&owner), None).await;
    let sam = devs["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["name"] == "Sam")
        .unwrap()
        .clone();
    assert!(sam.get("presence").is_none(), "{sam}");

    let bad = json!({ "presence": true, "schedule": [], "timeZone": "Mars/Olympus" });
    let (status, err, _) = h.call(Method::PUT, "/v1/mode/automation", Some(&owner), Some(bad)).await;
    assert_eq!(
        (status, err["error"]["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_request"))
    );
}

#[tokio::test]
async fn schedule_switches_at_its_boundaries() {
    // 2026-10-05 is a Monday.
    let start = chrono::DateTime::parse_from_rfc3339("2026-10-05T08:00:00Z").unwrap().to_utc();
    let clock = Arc::new(FakeClock::new(start));
    let h = harness_with_clock(clock.clone()).await;
    let (owner, _) = h.pair("Owner").await;
    let at = |hhmm: &str| {
        clock.set(
            chrono::DateTime::parse_from_rfc3339(&format!("2026-10-05T{hhmm}:00Z"))
                .unwrap()
                .to_utc(),
        );
        h.state.apply_automation(None).unwrap();
    };

    let auto = json!({
        "presence": false,
        "timeZone": "UTC",
        "schedule": [{ "days": ["mon", "tue"], "start": "09:00", "end": "17:00", "mode": "away" }],
    });
    let (status, _, _) = h.call(Method::PUT, "/v1/mode/automation", Some(&owner), Some(auto)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(mode(&h, &owner).await.0, "home");

    at("09:00");
    assert_eq!(mode(&h, &owner).await, ("away".into(), "Schedule".into()));
    // A manual change lasts until the rule ends.
    h.call(Method::PUT, "/v1/mode", Some(&owner), Some(json!({ "mode": "home" }))).await;
    at("12:00");
    assert_eq!(mode(&h, &owner).await, ("home".into(), "Owner".into()));
    h.call(Method::PUT, "/v1/mode", Some(&owner), Some(json!({ "mode": "away" }))).await;
    at("17:00");
    assert_eq!(mode(&h, &owner).await, ("home".into(), "Schedule".into()));

    // When a rule ends, the household decides.
    let auto = json!({
        "presence": true,
        "timeZone": "UTC",
        "schedule": [{ "days": ["mon"], "start": "18:00", "end": "19:00", "mode": "home" }],
    });
    h.call(Method::PUT, "/v1/mode/automation", Some(&owner), Some(auto)).await;
    report(&h, &owner, false).await;
    assert_eq!(mode(&h, &owner).await.0, "away");
    at("18:00");
    assert_eq!(mode(&h, &owner).await, ("home".into(), "Schedule".into()));
    at("19:00");
    assert_eq!(mode(&h, &owner).await, ("away".into(), "Schedule".into()));
}

/// A phone paired with its own Ed25519 key (as the app pairs).
async fn pair_with_key(h: &Harness, name: &str) -> (String, String, aws_lc_rs::signature::Ed25519KeyPair) {
    use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
    use base64::Engine;
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&aws_lc_rs::rand::SystemRandom::new()).unwrap();
    let key = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
    let public = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(key.public_key().as_ref());
    let code = h.pairing_code();
    let (status, body, _) = h
        .call(
            Method::POST,
            "/v1/pair",
            None,
            Some(json!({ "code": code, "deviceName": name, "platform": "ios", "publicKey": public })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    (
        body["token"].as_str().unwrap().into(),
        body["deviceId"].as_str().unwrap().into(),
        key,
    )
}

/// A `connect` frame as the rendezvous forwards it, signed by the device.
fn signed_connect(
    key: &aws_lc_rs::signature::Ed25519KeyPair,
    device_id: &str,
    session: &str,
    body: Value,
    sent_at: chrono::DateTime<chrono::Utc>,
) -> Value {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let body = b64.encode(body.to_string());
    let signature = b64.encode(key.sign(camstead_hub::remote::envelope_message(session, 1, &body).as_bytes()));
    json!({
        "type": "connect",
        "sessionId": session,
        "envelope": {
            "from": device_id,
            "seq": 1,
            "sentAt": camstead_core::time::format(&sent_at),
            "body": body,
            "signature": signature,
        },
    })
}

#[tokio::test]
async fn presence_through_the_rendezvous_is_signed_acknowledged_and_not_replayed() {
    use base64::Engine;
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let (_, phone_id, key) = pair_with_key(&h, "Sam").await;
    h.call(
        Method::PUT,
        "/v1/mode/automation",
        Some(&owner),
        Some(json!({ "presence": true, "schedule": [], "timeZone": "UTC" })),
    )
    .await;
    let now = h.state.clock.now();
    let (tx, mut rx) = tokio::sync::mpsc::channel(4);

    let session = camstead_core::ids::new_id();
    let frame = signed_connect(&key, &phone_id, &session, json!({ "kind": "presence", "home": false }), now);
    camstead_hub::remote::handle_connect(&h.state, &frame, &tx).await.unwrap();
    let (_, mode, _) = h.call(Method::GET, "/v1/mode", Some(&owner), None).await;
    assert_eq!(
        (mode["mode"].as_str(), mode["changedBy"].as_str()),
        (Some("away"), Some("Everyone left"))
    );

    // The hub answers with an ack it signed.
    let reply = rx.recv().await.unwrap();
    assert_eq!(
        (reply["type"].as_str(), reply["sessionId"].as_str()),
        (Some("signal"), Some(session.as_str()))
    );
    let env = &reply["envelope"];
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let body: Value = serde_json::from_slice(&b64.decode(env["body"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(body, json!({ "kind": "ack" }));
    aws_lc_rs::signature::UnparsedPublicKey::new(&aws_lc_rs::signature::ED25519, b64.decode(&h.state.identity.public_key).unwrap())
        .verify(
            camstead_hub::remote::envelope_message(&session, 1, env["body"].as_str().unwrap()).as_bytes(),
            &b64.decode(env["signature"].as_str().unwrap()).unwrap(),
        )
        .expect("signed by the hub");

    // The same frame again is refused, and changes nothing.
    h.call(Method::PUT, "/v1/mode", Some(&owner), Some(json!({ "mode": "home" }))).await;
    assert!(camstead_hub::remote::handle_connect(&h.state, &frame, &tx).await.is_err());

    // Coming home through the rendezvous.
    let home = signed_connect(
        &key,
        &phone_id,
        &camstead_core::ids::new_id(),
        json!({ "kind": "presence", "home": true }),
        now,
    );
    camstead_hub::remote::handle_connect(&h.state, &home, &tx).await.unwrap();
    let (_, devs, _) = h.call(Method::GET, "/v1/devices", Some(&owner), None).await;
    let sam = devs["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["name"] == "Sam")
        .unwrap()
        .clone();
    assert_eq!(sam["presence"]["home"], true);

    // Stale, forged and unknown-device reports are refused.
    let stale = signed_connect(
        &key,
        &phone_id,
        &camstead_core::ids::new_id(),
        json!({ "kind": "presence", "home": false }),
        now - chrono::Duration::minutes(5),
    );
    assert!(camstead_hub::remote::handle_connect(&h.state, &stale, &tx).await.is_err());
    let (_, other_id, other) = pair_with_key(&h, "Other").await;
    let forged = signed_connect(
        &other,
        &phone_id,
        &camstead_core::ids::new_id(),
        json!({ "kind": "presence", "home": false }),
        now,
    );
    assert!(camstead_hub::remote::handle_connect(&h.state, &forged, &tx).await.is_err());
    h.call(Method::DELETE, &format!("/v1/devices/{other_id}"), Some(&owner), None).await;
    let gone = signed_connect(
        &other,
        &other_id,
        &camstead_core::ids::new_id(),
        json!({ "kind": "presence", "home": false }),
        now,
    );
    assert!(camstead_hub::remote::handle_connect(&h.state, &gone, &tx).await.is_err());
    let (_, devs, _) = h.call(Method::GET, "/v1/devices", Some(&owner), None).await;
    let sam = devs["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["name"] == "Sam")
        .unwrap()
        .clone();
    assert_eq!(sam["presence"]["home"], true, "nothing refused was applied");
}

/// Where a planted clip lands on a target.
fn copy_path(root: &std::path::Path, h: &Harness, id: &str, ext: &str) -> std::path::PathBuf {
    use chrono::Datelike;
    let c = h.state.store.clip(id).unwrap().unwrap();
    let d = c.started_at;
    root.join(format!(
        "camstead/{}/{:04}/{:02}/{:02}/{id}.{ext}",
        c.camera_id,
        d.year(),
        d.month(),
        d.day()
    ))
}

/// The owner's choice for a full disk (`disk.rs`) is saved, read back,
/// checked, and shows up in `GET /v1/storage`.
#[tokio::test]
async fn the_full_disk_choice_is_saved_and_checked() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let put = |body: Value| h.call(Method::PUT, "/v1/storage/target", Some(&owner), Some(body));
    let (status, t, _) = put(json!({
        "target": { "kind": "hub" }, "retentionDays": 30, "hubDays": 2,
        "whenFull": "stop_recording", "keepFreePercent": 20
    }))
    .await;
    assert_eq!(status, StatusCode::OK, "{t}");
    assert_eq!(
        (t["whenFull"].as_str(), t["keepFreePercent"].as_u64()),
        (Some("stop_recording"), Some(20))
    );
    let (_, t, _) = h.call(Method::GET, "/v1/storage/target", Some(&owner), None).await;
    assert_eq!(t["whenFull"], "stop_recording");
    for bad in [0, 51] {
        let (status, _, _) = put(json!({
            "target": { "kind": "hub" }, "retentionDays": 30, "hubDays": 2,
            "whenFull": "delete_oldest", "keepFreePercent": bad
        }))
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "keepFreePercent {bad}");
    }
    // An older app leaves the new fields out: the defaults apply.
    let (status, t, _) = put(json!({ "target": { "kind": "hub" }, "retentionDays": 30, "hubDays": 2 })).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (t["whenFull"].as_str(), t["keepFreePercent"].as_u64()),
        (Some("delete_oldest"), Some(10))
    );

    let (_, storage, _) = h.call(Method::GET, "/v1/storage", Some(&owner), None).await;
    assert_eq!(storage["recordingPaused"], false);
    h.state.recorder.set_paused(true);
    let (_, storage, _) = h.call(Method::GET, "/v1/storage", Some(&owner), None).await;
    assert_eq!(storage["recordingPaused"], true);
}

#[tokio::test]
async fn clips_copy_to_a_folder_and_play_back_from_it() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let (member, _) = h.pair("Member").await;
    let nas = TempDir(std::env::temp_dir().join(format!("camstead-nas-{}", camstead_core::ids::new_id())));
    std::fs::create_dir_all(&nas.0).unwrap();
    let put = |body: Value| h.call(Method::PUT, "/v1/storage/target", Some(&owner), Some(body));

    let (status, t, _) = h.call(Method::GET, "/v1/storage/target", Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        t,
        json!({ "target": { "kind": "hub" }, "retentionDays": 30, "hubDays": 2, "whenFull": "delete_oldest", "keepFreePercent": 10 })
    );
    assert_eq!(
        h.call(Method::GET, "/v1/storage/target", Some(&member), None).await.0,
        StatusCode::FORBIDDEN
    );

    // A folder that isn't there, or a relative path, is refused (absolute
    // on every platform: Windows' needs a drive).
    let missing = nas.0.join("nonexistent").join("camstead");
    let (status, err, _) =
        put(json!({ "target": { "kind": "folder", "path": missing.to_str().unwrap() }, "retentionDays": 14, "hubDays": 0 })).await;
    assert_eq!(
        (status, err["error"]["code"].as_str()),
        (StatusCode::BAD_GATEWAY, Some("storage_unreachable"))
    );
    let (status, _, _) = put(json!({ "target": { "kind": "folder", "path": "nas" }, "retentionDays": 14, "hubDays": 0 })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        h.call(Method::GET, "/v1/storage/target", Some(&owner), None).await.1["target"]["kind"],
        "hub"
    );

    let id = plant_clip(&h, false, false);
    let _recording = plant_clip(&h, false, true);
    let original = std::fs::read(h.state.recorder.clip_path(&id)).unwrap();
    let path = nas.0.to_str().unwrap();
    let (status, t, _) = put(json!({ "target": { "kind": "folder", "path": path }, "retentionDays": 14, "hubDays": 0 })).await;
    assert_eq!(status, StatusCode::OK, "{t}");
    assert_eq!(t["target"], json!({ "kind": "folder", "path": path }));
    assert_eq!(t["status"]["pending"], 1, "a clip still recording waits");

    // The copier puts video and thumbnail on the NAS, by camera and day.
    h.state.archive.run_once().await;
    assert_eq!(std::fs::read(copy_path(&nas.0, &h, &id, "mp4")).unwrap(), original);
    assert_eq!(std::fs::read(copy_path(&nas.0, &h, &id, "jpg")).unwrap(), JPEG);
    let (_, t, _) = h.call(Method::GET, "/v1/storage/target", Some(&owner), None).await;
    assert_eq!(
        (t["status"]["pending"].as_u64(), t["status"]["copied"].as_u64()),
        (Some(0), Some(1))
    );
    assert!(t["status"]["lastCopyAt"].is_string() && t["status"]["lastError"].is_null(), "{t}");

    // hubDays 0: the hub drops its video and plays the NAS copy, with Range.
    tokio::time::sleep(Duration::from_millis(5)).await;
    h.state.archive.run_once().await;
    assert!(!h.state.recorder.clip_path(&id).exists());
    let (status, err, bytes) = h.call(Method::GET, &format!("/v1/clips/{id}"), Some(&member), None).await;
    assert_eq!(status, StatusCode::OK, "{err}");
    assert!(bytes == original, "the copy plays back unchanged");
    let req = Request::builder()
        .uri(format!("/v1/clips/{id}"))
        .header("authorization", format!("Bearer {member}"))
        .header("range", "bytes=4-7")
        .body(Body::empty())
        .unwrap();
    let resp = h.app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(resp.headers()["content-range"], format!("bytes 4-7/{}", original.len()).as_str());
    let part = axum::body::to_bytes(resp.into_body(), 64).await.unwrap();
    assert_eq!(&part[..], b"ftyp");
    // Thumbnails stay on the hub.
    let (_, page, _) = h.call(Method::GET, "/v1/clips", Some(&member), None).await;
    assert!(page["clips"].as_array().unwrap().iter().all(|c| c["hasThumbnail"] == true));

    // A trim brings the video back; trimmed in place, it's copied again.
    let (status, t, _) = h
        .call(
            Method::POST,
            &format!("/v1/clips/{id}/trim"),
            Some(&member),
            Some(json!({ "startMs": 0, "endMs": 3000, "saveAsNew": false })),
        )
        .await;
    assert_eq!((status, t["durationMs"].as_u64()), (StatusCode::OK, Some(3000)), "{t}");
    let trimmed = std::fs::read(h.state.recorder.clip_path(&id)).unwrap();
    assert!(trimmed.len() < original.len());
    h.state.archive.run_once().await;
    assert_eq!(std::fs::read(copy_path(&nas.0, &h, &id, "mp4")).unwrap(), trimmed);

    // Deleting removes the NAS copy as well.
    let (mp4, jpg) = (copy_path(&nas.0, &h, &id, "mp4"), copy_path(&nas.0, &h, &id, "jpg"));
    let (status, _, _) = h.call(Method::DELETE, &format!("/v1/clips/{id}"), Some(&owner), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    h.state.archive.run_once().await;
    assert!(!mp4.exists() && !jpg.exists());

    // Retention follows the setting; back to the hub only.
    assert_eq!(h.call(Method::GET, "/v1/storage", Some(&owner), None).await.1["retentionDays"], 14);
    let (status, t, _) = put(json!({ "target": { "kind": "hub" }, "retentionDays": 7, "hubDays": 2 })).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        t,
        json!({ "target": { "kind": "hub" }, "retentionDays": 7, "hubDays": 2, "whenFull": "delete_oldest", "keepFreePercent": 10 })
    );
}

#[tokio::test]
async fn bucket_targets_need_a_secret_and_never_return_it() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let bucket = |secret: Option<&str>| {
        let mut t = json!({
            "kind": "s3",
            "endpoint": "http://127.0.0.1:9",
            "region": "eu-west-1",
            "bucket": "clips",
            "accessKeyId": "AKIDQA",
        });
        if let Some(s) = secret {
            t["secretAccessKey"] = json!(s);
        }
        json!({ "target": t, "retentionDays": 30, "hubDays": 2 })
    };
    let (status, err, _) = h.call(Method::PUT, "/v1/storage/target", Some(&owner), Some(bucket(None))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");
    // Nothing listens there: refused before saving, and the secret isn't echoed.
    let (status, err, raw) = h
        .call(
            Method::PUT,
            "/v1/storage/target",
            Some(&owner),
            Some(bucket(Some("s3cr3t-QA-value"))),
        )
        .await;
    assert_eq!(
        (status, err["error"]["code"].as_str()),
        (StatusCode::BAD_GATEWAY, Some("storage_unreachable"))
    );
    assert!(!String::from_utf8_lossy(&raw).contains("s3cr3t-QA-value"));
    assert_eq!(
        h.call(Method::GET, "/v1/storage/target", Some(&owner), None).await.1["target"]["kind"],
        "hub"
    );
}

/// Against a real S3-compatible server; see
/// `docs/qa/2026-10-09-clip-storage/README.md` (`rclone serve s3`). Reads
/// CAMSTEAD_S3_ENDPOINT, CAMSTEAD_S3_BUCKET, CAMSTEAD_S3_KEY, CAMSTEAD_S3_SECRET.
#[tokio::test]
#[ignore = "needs an S3-compatible server"]
async fn clips_copy_to_a_bucket_and_play_back_from_it() {
    use chrono::Datelike;
    use object_store::ObjectStoreExt;
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("set {k}"));
    let (endpoint, bucket, key, secret) = (
        env("CAMSTEAD_S3_ENDPOINT"),
        env("CAMSTEAD_S3_BUCKET"),
        env("CAMSTEAD_S3_KEY"),
        env("CAMSTEAD_S3_SECRET"),
    );
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let (member, _) = h.pair("Member").await;
    let id = plant_clip(&h, false, false);
    let original = std::fs::read(h.state.recorder.clip_path(&id)).unwrap();
    let target = |with_secret: bool| {
        let mut t = json!({
            "kind": "s3", "endpoint": endpoint, "region": "us-east-1",
            "bucket": bucket, "prefix": "qa", "accessKeyId": key,
        });
        if with_secret {
            t["secretAccessKey"] = json!(secret);
        }
        json!({ "target": t, "retentionDays": 30, "hubDays": 0 })
    };
    let (status, t, raw) = h.call(Method::PUT, "/v1/storage/target", Some(&owner), Some(target(true))).await;
    assert_eq!(status, StatusCode::OK, "{t}");
    assert_eq!(t["target"]["hasSecret"], true);
    assert!(!String::from_utf8_lossy(&raw).contains(&secret), "the secret never comes back");
    // Left out, the saved secret is kept (the probe passes again).
    let (status, t, _) = h.call(Method::PUT, "/v1/storage/target", Some(&owner), Some(target(false))).await;
    assert_eq!(status, StatusCode::OK, "{t}");

    h.state.archive.run_once().await;
    let objects = camstead_hub::archive::open(&ClipTarget::S3 {
        endpoint: endpoint.clone(),
        region: "us-east-1".into(),
        bucket: bucket.clone(),
        prefix: "qa".into(),
        access_key_id: key.clone(),
        secret_access_key: Some(secret.clone()),
        has_secret: true,
    })
    .unwrap();
    let c = h.state.store.clip(&id).unwrap().unwrap();
    let d = c.started_at;
    let object = |ext: &str| {
        object_store::path::Path::from(format!(
            "camstead/{}/{:04}/{:02}/{:02}/{id}.{ext}",
            c.camera_id,
            d.year(),
            d.month(),
            d.day()
        ))
    };
    let got = objects.get(&object("mp4")).await.unwrap().bytes().await.unwrap();
    assert_eq!(got.as_ref(), original.as_slice());
    assert!(objects.head(&object("jpg")).await.is_ok());

    tokio::time::sleep(Duration::from_millis(5)).await;
    h.state.archive.run_once().await;
    assert!(!h.state.recorder.clip_path(&id).exists(), "hubDays 0");
    let (status, err, bytes) = h.call(Method::GET, &format!("/v1/clips/{id}"), Some(&member), None).await;
    assert_eq!(status, StatusCode::OK, "{err}");
    assert!(bytes == original, "the copy plays back unchanged");
    let req = Request::builder()
        .uri(format!("/v1/clips/{id}"))
        .header("authorization", format!("Bearer {member}"))
        .header("range", "bytes=4-7")
        .body(Body::empty())
        .unwrap();
    let resp = h.app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let part = axum::body::to_bytes(resp.into_body(), 4096).await.unwrap();
    assert_eq!(status, StatusCode::PARTIAL_CONTENT, "{}", String::from_utf8_lossy(&part));
    assert_eq!(&part[..], b"ftyp");

    let (status, _, _) = h
        .call(
            Method::POST,
            &format!("/v1/clips/{id}/trim"),
            Some(&member),
            Some(json!({ "startMs": 0, "endMs": 3000, "saveAsNew": false })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let trimmed = std::fs::read(h.state.recorder.clip_path(&id)).unwrap();
    h.state.archive.run_once().await;
    let got = objects.get(&object("mp4")).await.unwrap().bytes().await.unwrap();
    assert_eq!(got.as_ref(), trimmed.as_slice());

    let (status, _, _) = h.call(Method::DELETE, &format!("/v1/clips/{id}"), Some(&owner), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    h.state.archive.run_once().await;
    assert!(matches!(
        objects.head(&object("mp4")).await,
        Err(object_store::Error::NotFound { .. })
    ));
    assert!(matches!(
        objects.head(&object("jpg")).await,
        Err(object_store::Error::NotFound { .. })
    ));
}

#[tokio::test]
async fn a_kind_the_camera_does_not_list_still_ends() {
    // The fake camera lists motion and person; generic RTSP cameras list none.
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    h.add_camera(&owner).await;
    eventually("event subscription", || h.events.receiver_count() > 0).await;
    h.events.send(DriverEvent::Detections(BTreeSet::from([Detection::Pet]))).unwrap();
    eventually("pet event", || h.state.store.events(None, None, None, 10).unwrap().len() == 1).await;
    let id = h.state.store.events(None, None, None, 10).unwrap()[0].id.clone();
    h.events.send(DriverEvent::Detections(BTreeSet::new())).unwrap();
    eventually("pet event end", || h.state.store.event(&id).unwrap().unwrap().ended_at.is_some()).await;
    // And the next one is a new event.
    h.events.send(DriverEvent::Detections(BTreeSet::from([Detection::Pet]))).unwrap();
    eventually("second pet event", || {
        h.state.store.events(None, None, None, 10).unwrap().len() == 2
    })
    .await;
}

#[tokio::test]
async fn the_activity_log_says_who_did_what() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let (member, _) = h.pair("Sam").await;
    let cam = h.add_camera(&owner).await;
    let id = cam["id"].as_str().unwrap();
    let name = cam["name"].as_str().unwrap();
    h.call(Method::PUT, "/v1/mode", Some(&member), Some(json!({ "mode": "away" })))
        .await;
    let (status, _, _) = h
        .call(
            Method::POST,
            &format!("/v1/cameras/{id}/siren"),
            Some(&member),
            Some(json!({ "on": false })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    h.call(
        Method::PUT,
        "/v1/mode/automation",
        Some(&owner),
        Some(json!({ "presence": true, "schedule": [], "timeZone": "UTC" })),
    )
    .await;
    // The household turns the hub Home: the hub itself did that.
    report(&h, &member, true).await;

    assert_eq!(h.call(Method::GET, "/v1/audit", Some(&member), None).await.0, StatusCode::FORBIDDEN);
    let (status, page, _) = h.call(Method::GET, "/v1/audit", Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let rows: Vec<(String, String, Option<String>, Option<String>)> = page["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["actor"].as_str().unwrap().into(),
                e["action"].as_str().unwrap().into(),
                e["subject"].as_str().map(Into::into),
                e["detail"].as_str().map(Into::into),
            )
        })
        .collect();
    let row = |a: &str, act: &str, s: Option<&str>, d: Option<&str>| (a.into(), act.into(), s.map(Into::into), d.map(Into::into));
    assert_eq!(
        rows,
        vec![
            row("Sam is home", "mode", None, Some("home")),
            row("Owner", "automationSaved", None, None),
            row("Sam", "siren", Some(name), Some("off")),
            row("Sam", "mode", None, Some("away")),
            row("Owner", "cameraAdded", Some(name), None),
            row("Sam", "paired", None, Some("member")),
            row("Owner", "paired", None, Some("owner")),
        ]
    );
    let first = &page["entries"][0];
    assert!(first["deviceId"].is_null(), "the hub did it");
    assert!(page["entries"][1]["deviceId"].is_string());

    // Paging, newest first.
    let (_, p1, _) = h.call(Method::GET, "/v1/audit?limit=3", Some(&owner), None).await;
    let before = p1["nextBefore"].as_str().unwrap();
    let (_, p2, _) = h
        .call(Method::GET, &format!("/v1/audit?limit=3&before={before}"), Some(&owner), None)
        .await;
    assert_eq!(p2["entries"][0]["action"], "mode");
    assert_eq!(p2["entries"][0]["actor"], "Sam");
}

#[tokio::test]
async fn sd_card_recordings_list_in_utc_and_play_with_range() {
    use base64::Engine;
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let (member, _) = h.pair("Sam").await;
    let cam = h.add_camera(&owner).await;
    let id = cam["id"].as_str().unwrap();
    assert_eq!(cam["capabilities"]["sdCard"], true);

    let (status, days, _) = h
        .call(
            Method::GET,
            &format!("/v1/cameras/{id}/recordings/days?month=2026-10"),
            Some(&member),
            None,
        )
        .await;
    assert_eq!((status, days), (StatusCode::OK, json!({ "days": [4, 8] })));
    assert_eq!(
        h.call(
            Method::GET,
            &format!("/v1/cameras/{id}/recordings/days?month=10-2026"),
            Some(&member),
            None
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );

    let (status, list, _) = h
        .call(
            Method::GET,
            &format!("/v1/cameras/{id}/recordings?date=2026-10-08"),
            Some(&member),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let recs = list["recordings"].as_array().unwrap();
    // EDT (UTC-4) for the summer file; EST (UTC-5) for the one made without DST.
    assert_eq!(recs[0]["start"], "2026-10-08T10:51:52.000Z");
    assert_eq!(recs[0]["end"], "2026-10-08T10:52:21.000Z");
    assert_eq!(recs[1]["start"], "2026-10-09T04:35:13.000Z");
    assert_eq!(
        (recs[0]["stream"].as_str(), recs[0]["sizeBytes"].as_u64()),
        (Some("sub"), Some(SD_FILE.len() as u64))
    );
    let rid = recs[0]["id"].as_str().unwrap();
    assert_eq!(
        base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(rid).unwrap(),
        b"Mp4Record/2026-10-08/Rec_summer.mp4"
    );

    let (status, _, bytes) = h
        .call(Method::GET, &format!("/v1/cameras/{id}/recordings/{rid}"), Some(&member), None)
        .await;
    assert_eq!((status, bytes.as_slice()), (StatusCode::OK, SD_FILE));
    let req = Request::builder()
        .uri(format!("/v1/cameras/{id}/recordings/{rid}"))
        .header("authorization", format!("Bearer {member}"))
        .header("range", "bytes=4-")
        .body(Body::empty())
        .unwrap();
    let resp = h.app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        resp.headers()["content-range"],
        format!("bytes 4-{}/{}", SD_FILE.len() - 1, SD_FILE.len()).as_str()
    );
    let part = axum::body::to_bytes(resp.into_body(), 1024).await.unwrap();
    assert_eq!(&part[..], &SD_FILE[4..]);

    // Anything but a camera path, or not base64, is not found.
    let bad = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode("../../etc/passwd");
    for rid in [bad.as_str(), "not*base64"] {
        assert_eq!(
            h.call(Method::GET, &format!("/v1/cameras/{id}/recordings/{rid}"), Some(&member), None)
                .await
                .0,
            StatusCode::NOT_FOUND,
            "{rid}"
        );
    }
    // Watching from the SD card is in the activity log.
    let (_, log, _) = h.call(Method::GET, "/v1/audit?limit=1", Some(&owner), None).await;
    assert_eq!(
        (log["entries"][0]["action"].as_str(), log["entries"][0]["detail"].as_str()),
        (Some("watched"), Some("sd"))
    );
}

/// A week of event clips on a target as the days go by: each day's clip is
/// copied, the hub drops its own copy after `hubDays`, retention deletes
/// the clip that turns eight days old (and its copy), and every clip of the
/// week plays back, the older ones from the target.
async fn a_week_on(target: Value, objects: Arc<dyn object_store::ObjectStore>, prefix: &str) {
    use chrono::Datelike;
    use object_store::ObjectStoreExt;
    let start = chrono::DateTime::parse_from_rfc3339("2026-10-01T12:00:00Z").unwrap().to_utc();
    let clock = Arc::new(FakeClock::new(start));
    let h = harness_with_clock(clock.clone()).await;
    let (owner, _) = h.pair("Owner").await;
    let (status, t, _) = h
        .call(
            Method::PUT,
            "/v1/storage/target",
            Some(&owner),
            Some(json!({ "target": target, "retentionDays": 7, "hubDays": 2 })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{t}");
    let key = |id: &str, at: chrono::DateTime<chrono::Utc>| {
        object_store::path::Path::from(format!(
            "{prefix}camstead/cam/{:04}/{:02}/{:02}/{id}.mp4",
            at.year(),
            at.month(),
            at.day()
        ))
    };

    // Nine days, a clip at noon each day, maintenance after each.
    let mut clips = Vec::new();
    for day in 0..9 {
        let now = start + chrono::Duration::days(day);
        clock.set(now);
        let id = plant_clip_at(&h, false, false, now);
        let bytes = std::fs::read(h.state.recorder.clip_path(&id)).unwrap();
        clips.push((id, now, bytes));
        h.state.recorder.prune();
        h.state.archive.run_once().await;
        // One more pass: copies of pruned clips go, hub videos past hubDays go.
        clock.set(now + chrono::Duration::minutes(1));
        h.state.archive.run_once().await;
    }

    // Day 0 turned eight days old: gone from the hub and the target.
    let (first, first_at, _) = &clips[0];
    assert!(h.state.store.clip(first).unwrap().is_none());
    assert!(matches!(
        objects.head(&key(first, *first_at)).await,
        Err(object_store::Error::NotFound { .. })
    ));
    // The week (days 1–8) is listed and on the target; days 1–6 only there.
    let (_, page, _) = h.call(Method::GET, "/v1/clips?limit=50", Some(&owner), None).await;
    assert_eq!(page["clips"].as_array().unwrap().len(), 8);
    for (day, (id, at, bytes)) in clips.iter().enumerate().skip(1) {
        let on_target = objects.get(&key(id, *at)).await.unwrap().bytes().await.unwrap();
        assert_eq!(on_target.as_ref(), bytes.as_slice(), "day {day} on the target");
        let on_hub = h.state.recorder.clip_path(id).exists();
        assert_eq!(on_hub, day >= 7, "day {day}: the hub keeps two days");
        let (status, err, played) = h.call(Method::GET, &format!("/v1/clips/{id}"), Some(&owner), None).await;
        assert_eq!(status, StatusCode::OK, "day {day}: {err}");
        assert!(played == *bytes, "day {day} plays back unchanged");
    }
    let (_, t, _) = h.call(Method::GET, "/v1/storage/target", Some(&owner), None).await;
    assert_eq!(
        (t["status"]["copied"].as_u64(), t["status"]["pending"].as_u64()),
        (Some(8), Some(0)),
        "{t}"
    );
}

#[tokio::test]
async fn a_week_of_clips_plays_back_from_a_folder() {
    let nas = TempDir(std::env::temp_dir().join(format!("camstead-nas-{}", camstead_core::ids::new_id())));
    std::fs::create_dir_all(&nas.0).unwrap();
    let objects: Arc<dyn object_store::ObjectStore> = Arc::new(object_store::local::LocalFileSystem::new_with_prefix(&nas.0).unwrap());
    a_week_on(json!({ "kind": "folder", "path": nas.0.to_str().unwrap() }), objects, "").await;
}

/// The same against a real S3-compatible server (see the bucket test above).
#[tokio::test]
#[ignore = "needs an S3-compatible server"]
async fn a_week_of_clips_plays_back_from_a_bucket() {
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("set {k}"));
    let (endpoint, bucket, key, secret) = (
        env("CAMSTEAD_S3_ENDPOINT"),
        env("CAMSTEAD_S3_BUCKET"),
        env("CAMSTEAD_S3_KEY"),
        env("CAMSTEAD_S3_SECRET"),
    );
    let prefix = format!("week-{}", camstead_core::ids::new_id());
    let objects = camstead_hub::archive::open(&ClipTarget::S3 {
        endpoint: endpoint.clone(),
        region: "us-east-1".into(),
        bucket: bucket.clone(),
        prefix: String::new(),
        access_key_id: key.clone(),
        secret_access_key: Some(secret.clone()),
        has_secret: true,
    })
    .unwrap();
    a_week_on(
        json!({
            "kind": "s3", "endpoint": endpoint, "region": "us-east-1", "bucket": bucket,
            "prefix": prefix, "accessKeyId": key, "secretAccessKey": secret,
        }),
        objects,
        &format!("{prefix}/"),
    )
    .await;
}

#[tokio::test]
async fn hub_info_and_pairing_links_carry_vpn_addresses_and_the_helper() {
    let h = harness_with(Arc::new(SystemClock), |o| {
        o.interfaces.vpn = vec!["100.101.102.103".parse().unwrap()];
        o.advertise = vec!["hub.tail1234.ts.net:8443".into()];
        // Nothing listens there: the hub keeps retrying in the background.
        o.cloud_url = Some("http://127.0.0.1:9".into());
        o.stun_servers = vec!["helper.example.net:3478".into()];
        o.turn = Some(Turn {
            urls: vec!["helper.example.net:3478".into()],
            secret: "s3cret".into(),
        });
    })
    .await;
    let (status, hub, _) = h.call(Method::GET, "/v1/hub", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(hub["lanAddresses"], json!(["127.0.0.1:8443"]));
    assert_eq!(hub["vpnAddresses"], json!(["100.101.102.103:8443", "hub.tail1234.ts.net:8443"]));
    assert_eq!(hub["helperUrl"], "http://127.0.0.1:9");

    let (owner, body) = h.pair("Owner phone").await;
    assert_eq!(body["hub"]["vpnAddresses"], hub["vpnAddresses"]);
    let (_, link, _) = h.call(Method::POST, "/v1/pairing-codes", Some(&owner), None).await;
    let uri = link["uri"].as_str().unwrap();
    assert!(
        uri.contains("&a=127.0.0.1:8443&x=100.101.102.103:8443,hub.tail1234.ts.net:8443&fp="),
        "{uri}"
    );
    // The hub's key and its helper, to pair away from home.
    assert!(
        uri.ends_with(&format!("&k={}&r=http%3A%2F%2F127.0.0.1%3A9", hub["publicKey"].as_str().unwrap())),
        "{uri}"
    );

    // TURN credentials only for paired devices, named after the device.
    assert_eq!(h.call(Method::GET, "/v1/ice", None, None).await.0, StatusCode::UNAUTHORIZED);
    let device = body["deviceId"].as_str().unwrap();
    let (status, ice, _) = h.call(Method::GET, "/v1/ice", Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{ice}");
    assert_eq!(ice["iceServers"][0], json!({ "urls": ["stun:helper.example.net:3478"] }));
    let turn = &ice["iceServers"][1];
    assert_eq!(
        turn["urls"],
        json!([
            "turn:helper.example.net:3478?transport=udp",
            "turn:helper.example.net:3478?transport=tcp"
        ])
    );
    let username = turn["username"].as_str().unwrap();
    let (expiry, who) = username.split_once(':').unwrap();
    assert_eq!(who, device);
    let expires: chrono::DateTime<chrono::Utc> = ice["expiresAt"].as_str().unwrap().parse().unwrap();
    assert_eq!(expiry.parse::<i64>().unwrap(), expires.timestamp());
    let (_, credential) = camstead_hub::reach::turn_credentials("s3cret", device, expires);
    assert_eq!(turn["credential"], credential.as_str());
}

#[tokio::test]
async fn a_lan_only_hub_has_no_vpn_helper_or_turn() {
    let h = harness().await;
    let (_, hub, _) = h.call(Method::GET, "/v1/hub", None, None).await;
    assert_eq!(hub["vpnAddresses"], json!([]));
    assert!(hub.get("helperUrl").is_none(), "{hub}");
    let (owner, _) = h.pair("Owner phone").await;
    let (_, link, _) = h.call(Method::POST, "/v1/pairing-codes", Some(&owner), None).await;
    let uri = link["uri"].as_str().unwrap();
    assert!(!uri.contains("&x="));
    assert!(uri.contains(&format!("&k={}", hub["publicKey"].as_str().unwrap())), "{uri}");
    assert!(!uri.contains("&r="), "no helper while away access is off: {uri}");
    let (status, ice, _) = h.call(Method::GET, "/v1/ice", Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ice["iceServers"], json!([]));
}

/// A stand-in UnifiedPush distributor: records what the hub POSTs and
/// answers with `status`.
type Posts = Arc<Mutex<Vec<(axum::http::HeaderMap, Vec<u8>)>>>;

async fn distributor(status: StatusCode) -> (String, Posts) {
    let seen: Posts = Arc::default();
    let s = Arc::clone(&seen);
    let app = axum::Router::new().route(
        "/up",
        axum::routing::post(move |headers: axum::http::HeaderMap, body: axum::body::Bytes| {
            let s = Arc::clone(&s);
            async move {
                s.lock().unwrap().push((headers, body.to_vec()));
                status
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}/up?up=1"), seen)
}

#[tokio::test]
async fn unifiedpush_goes_straight_to_the_distributor_without_a_helper() {
    use aws_lc_rs::agreement::{ECDH_P256, PrivateKey, X25519};
    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
    let h = harness().await;
    let (token, _) = h.pair("Owner phone").await;
    let device_key = PrivateKey::generate(&X25519).unwrap();
    let web_key = PrivateKey::generate(&ECDH_P256).unwrap();
    let auth = [7u8; 16];
    let (endpoint, seen) = distributor(StatusCode::CREATED).await;
    let reg = |token_url: &str| {
        json!({
            "provider": "unifiedpush",
            "token": token_url,
            "publicKey": B64.encode(device_key.compute_public_key().unwrap().as_ref()),
            "webPush": {
                "p256dh": B64.encode(web_key.compute_public_key().unwrap().as_ref()),
                "auth": B64.encode(auth),
            },
        })
    };

    // Public http, or no keys: refused.
    for bad in [
        reg("http://203.0.113.9/up"),
        json!({ "provider": "unifiedpush", "token": endpoint }),
    ] {
        let (status, _, _) = h.call(Method::PUT, "/v1/devices/current/push", Some(&token), Some(bad)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    let (status, _, _) = h
        .call(Method::PUT, "/v1/devices/current/push", Some(&token), Some(reg(&endpoint)))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let camera: Camera = serde_json::from_str(include_str!("../../../../contracts/fixtures/hub/camera.json")).unwrap();
    let event: Event = serde_json::from_str(include_str!("../../../../contracts/fixtures/hub/event.json")).unwrap();
    let client = camstead_hub::push::PushClient::new(
        None,
        Arc::clone(&h.state.identity),
        Arc::clone(&h.state.store),
        Arc::clone(&h.state.clock),
    )
    .unwrap();
    assert_eq!(client.send(&camera, &event).await.unwrap(), 1);
    let (headers, body) = seen.lock().unwrap()[0].clone();
    assert_eq!(headers["content-encoding"], "aes128gcm");
    assert_eq!(headers["ttl"], "600");
    assert_eq!(headers["urgency"], "high");
    let content = camstead_hub::webpush::decrypt(&web_key, &auth, &body).unwrap();
    let data: Value = serde_json::from_slice(&content).unwrap();
    assert_eq!(data["v"], "1");
    // The same ciphertext an FCM data message carries (contracts/push.md).
    assert!(B64.decode(data["ciphertext"].as_str().unwrap()).unwrap().len() > 60);

    // A gone endpoint drops the registration.
    let (gone, _) = distributor(StatusCode::GONE).await;
    let (status, _, _) = h
        .call(Method::PUT, "/v1/devices/current/push", Some(&token), Some(reg(&gone)))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(client.send(&camera, &event).await.unwrap(), 0);
    let device = h.state.store.devices().unwrap().into_iter().next().unwrap();
    assert!(device.push.is_none());
}

/// A stand-in helper: `GET /v1/helper` names its rendezvous, which sends a
/// challenge and answers any hello with `ready`. Counts open hub sockets.
async fn fake_helper() -> (String, Arc<std::sync::atomic::AtomicI32>) {
    use axum::extract::ws::{Message, WebSocketUpgrade};
    use std::sync::atomic::{AtomicI32, Ordering};
    let open = Arc::new(AtomicI32::new(0));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let rv = format!("ws://{}/somewhere/rv", listener.local_addr().unwrap());
    let o = Arc::clone(&open);
    let app = axum::Router::new()
        .route(
            "/v1/helper",
            axum::routing::get(move || {
                let rv = rv.clone();
                async move { axum::Json(json!({ "rendezvousUrl": rv })) }
            }),
        )
        .route(
            "/somewhere/rv",
            axum::routing::get(
                move |q: axum::extract::Query<std::collections::HashMap<String, String>>, ws: WebSocketUpgrade| {
                    let o = Arc::clone(&o);
                    async move {
                        assert_eq!(q.get("role").map(String::as_str), Some("hub"));
                        ws.on_upgrade(move |mut socket| async move {
                            o.fetch_add(1, Ordering::SeqCst);
                            let _ = socket
                                .send(Message::Text(json!({ "type": "challenge", "nonce": "n1" }).to_string().into()))
                                .await;
                            while let Some(Ok(msg)) = socket.recv().await {
                                if let Message::Text(t) = msg {
                                    let v: Value = serde_json::from_str(&t).unwrap_or_default();
                                    if v["type"] == "hello" {
                                        let _ = socket.send(Message::Text(json!({ "type": "ready" }).to_string().into())).await;
                                    }
                                }
                            }
                            o.fetch_sub(1, Ordering::SeqCst);
                        })
                    }
                },
            ),
        );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (base, open)
}

async fn cloud_status(h: &Harness, token: &str) -> Value {
    h.call(Method::GET, "/v1/hub/cloud", Some(token), None).await.1
}

#[tokio::test]
async fn the_owner_chooses_camstead_cloud_and_it_connects_at_once() {
    use std::sync::atomic::Ordering;
    let (helper, open) = fake_helper().await;
    let hosted = helper.clone();
    let h = harness_with(Arc::new(SystemClock), move |o| o.hosted_cloud_url = hosted).await;
    let (owner, _) = h.pair("Owner phone").await;
    let (member, _) = h.pair("Kid tablet").await;

    // A fresh hub is home only and says so.
    let s = cloud_status(&h, &owner).await;
    assert_eq!(s, json!({ "mode": "off", "chosen": false, "locked": false, "status": "off" }));
    let (_, hub, _) = h.call(Method::GET, "/v1/hub", None, None).await;
    assert!(hub.get("helperUrl").is_none());
    assert_eq!(
        h.call(Method::GET, "/v1/hub/cloud", Some(&member), None).await.0,
        StatusCode::FORBIDDEN
    );
    let camstead = json!({ "mode": "camstead" });
    assert_eq!(
        h.call(Method::PUT, "/v1/hub/cloud", Some(&member), Some(camstead.clone())).await.0,
        StatusCode::FORBIDDEN
    );

    // Camstead cloud: discovered rendezvous, online, reported to phones.
    let (status, s, _) = h.call(Method::PUT, "/v1/hub/cloud", Some(&owner), Some(camstead)).await;
    assert_eq!(status, StatusCode::OK, "{s}");
    assert_eq!((s["mode"].as_str(), s["chosen"].as_bool()), (Some("camstead"), Some(true)));
    assert_eq!(s["url"], helper.as_str());
    eventually("online through the helper", || open.load(Ordering::SeqCst) == 1).await;
    let mut online = false;
    for _ in 0..50 {
        if cloud_status(&h, &owner).await["status"] == "online" {
            online = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(online, "{}", cloud_status(&h, &owner).await);
    let (_, hub, _) = h.call(Method::GET, "/v1/hub", None, None).await;
    assert_eq!(hub["helperUrl"], helper.as_str());

    // A bad custom URL is refused; home only disconnects.
    let (status, _, _) = h
        .call(
            Method::PUT,
            "/v1/hub/cloud",
            Some(&owner),
            Some(json!({ "mode": "custom", "url": "ftp://x" })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (_, s, _) = h
        .call(Method::PUT, "/v1/hub/cloud", Some(&owner), Some(json!({ "mode": "off" })))
        .await;
    assert_eq!((s["mode"].as_str(), s["status"].as_str()), (Some("off"), Some("off")));
    eventually("disconnected", || open.load(Ordering::SeqCst) == 0).await;
    let (_, hub, _) = h.call(Method::GET, "/v1/hub", None, None).await;
    assert!(hub.get("helperUrl").is_none());

    let (_, page, _) = h.call(Method::GET, "/v1/audit", Some(&owner), None).await;
    let details: Vec<_> = page["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["action"] == "cloudChanged")
        .map(|e| e["detail"].as_str().unwrap_or_default().to_string())
        .collect();
    assert_eq!(details, vec!["off", "camstead"]);
}

#[tokio::test]
async fn a_cloud_set_on_the_hub_is_locked() {
    let h = harness_with(Arc::new(SystemClock), |o| o.no_cloud = true).await;
    let (owner, _) = h.pair("Owner phone").await;
    let s = cloud_status(&h, &owner).await;
    assert_eq!((s["mode"].as_str(), s["locked"].as_bool()), (Some("off"), Some(true)));
    let (status, err, _) = h
        .call(Method::PUT, "/v1/hub/cloud", Some(&owner), Some(json!({ "mode": "camstead" })))
        .await;
    assert_eq!((status, err["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("locked")));
}

// ---------------------------------------------------------------- people, scopes and groups (ADR 0009)

impl Harness {
    async fn camera_at(&self, token: &str, host: &str) -> String {
        let (status, cam, _) = self
            .call(
                Method::POST,
                "/v1/cameras",
                Some(token),
                Some(json!({ "host": host, "username": "admin", "password": "pw" })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{cam}");
        cam["id"].as_str().unwrap().into()
    }

    /// An invite made by `by`: its code.
    async fn invite_code(&self, by: &str, invite: Value) -> String {
        let (status, link, _) = self.call(Method::POST, "/v1/invites", Some(by), Some(invite)).await;
        assert_eq!(status, StatusCode::OK, "{link}");
        code_of(link["uri"].as_str().unwrap())
    }

    /// Pair a phone with a code: (token, device id).
    async fn pair_code(&self, code: &str, name: &str) -> (String, String) {
        let (status, body, _) = self
            .call(
                Method::POST,
                "/v1/pair",
                None,
                Some(json!({ "code": code, "deviceName": name, "platform": "android" })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        (body["token"].as_str().unwrap().into(), body["deviceId"].as_str().unwrap().into())
    }

    /// Pair a phone with an invite made by `by`: (token, device id).
    async fn invite(&self, by: &str, invite: Value, name: &str) -> (String, String) {
        let code = self.invite_code(by, invite).await;
        self.pair_code(&code, name).await
    }

    async fn group(&self, token: &str, name: &str, cameras: &[&str]) -> String {
        let (status, g, _) = self
            .call(
                Method::POST,
                "/v1/groups",
                Some(token),
                Some(json!({ "name": name, "cameraIds": cameras })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{g}");
        g["id"].as_str().unwrap().into()
    }

    /// The `id`s of the `key` list at `path`.
    async fn ids(&self, token: &str, path: &str, key: &str) -> Vec<String> {
        let (status, body, _) = self.call(Method::GET, path, Some(token), None).await;
        assert_eq!(status, StatusCode::OK, "{path}: {body}");
        let mut ids: Vec<String> = body[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["id"].as_str().unwrap().to_string())
            .collect();
        ids.sort();
        ids
    }

    async fn status(&self, method: Method, path: &str, token: &str, body: Option<Value>) -> (StatusCode, Option<String>) {
        let (status, body, _) = self.call(method, path, Some(token), body).await;
        (status, body["error"]["code"].as_str().map(str::to_string))
    }
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

fn ts(t: chrono::DateTime<chrono::Utc>) -> String {
    camstead_core::time::format(&t)
}

fn utc(s: &str) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::parse_from_rfc3339(s).unwrap().to_utc()
}

/// An event on `camera`, with its snapshot.
fn plant_event(h: &Harness, camera: &str) -> String {
    let id = camstead_core::ids::new_id();
    h.state
        .store
        .insert_event(&camstead_store::EventRecord {
            id: id.clone(),
            camera_id: camera.into(),
            kind: Detection::Person,
            started_at: h.state.clock.now(),
            ended_at: None,
            has_snapshot: true,
            clip_id: None,
        })
        .unwrap();
    std::fs::write(h.state.snapshots_dir().join(format!("{id}.jpg")), JPEG).unwrap();
    id
}

/// A finished clip row on `camera`, with a thumbnail (no video file).
fn plant_clip_row(h: &Harness, camera: &str) -> String {
    let id = camstead_core::ids::new_id();
    h.state
        .store
        .insert_clip(&camstead_store::ClipRecord {
            id: id.clone(),
            camera_id: camera.into(),
            started_at: h.state.clock.now(),
            duration_ms: 1000,
            size_bytes: 10,
            kinds: vec![Detection::Person],
            kept: false,
            title: None,
            recording: false,
            thumbnail_event_id: None,
            manual: false,
            segment: None,
            timelapse: false,
        })
        .unwrap();
    std::fs::write(h.state.recorder.thumb_path(&id), JPEG).unwrap();
    id
}

const ALL: &[&str] = &["owner", "admin", "member", "viewer", "guest"];
const CONTROLS: &[&str] = &["owner", "admin", "member"];
const MANAGES: &[&str] = &["owner", "admin"];
const OWNER: &[&str] = &["owner"];

/// The permission table of `contracts/hub-api.md` ("People"), route by
/// route: allowed roles never get 401/403, the others get `403 forbidden`.
#[tokio::test]
async fn each_role_gets_its_routes_and_no_more() {
    let h = harness().await;
    let (owner, _) = h.pair("owner").await;
    let cam = h.camera_at(&owner, "192.168.1.50").await;
    let mut tokens = vec![("owner", owner.clone())];
    for role in ["admin", "member", "viewer"] {
        let (token, _) = h.invite(&owner, json!({ "role": role }), role).await;
        tokens.push((role, token));
    }
    let until = ts(h.state.clock.now() + chrono::Duration::days(7));
    let (guest, _) = h
        .invite(&owner, json!({ "role": "guest", "guest": { "until": until } }), "guest")
        .await;
    tokens.push(("guest", guest));
    let clip = plant_clip_row(&h, &cam);
    let missing = camstead_core::ids::new_id();
    let c = format!("/v1/cameras/{cam}");

    let routes: Vec<(Method, String, Option<Value>, &[&str])> = vec![
        (Method::GET, "/v1/hub/cloud".into(), None, OWNER),
        (
            Method::PUT,
            "/v1/hub/cloud".into(),
            Some(json!({ "mode": "custom", "url": "nope" })),
            OWNER,
        ),
        (Method::PATCH, "/v1/hub".into(), Some(json!({ "name": "Home" })), OWNER),
        (Method::GET, "/v1/ice".into(), None, ALL),
        (Method::POST, "/v1/pairing-codes".into(), None, MANAGES),
        (Method::POST, "/v1/invites".into(), Some(json!({ "role": "viewer" })), MANAGES),
        (Method::GET, "/v1/cameras".into(), None, ALL),
        (
            Method::POST,
            "/v1/cameras".into(),
            Some(json!({ "host": "10.255.255.1", "username": "a", "password": "p" })),
            MANAGES,
        ),
        (Method::GET, c.clone(), None, ALL),
        (Method::PATCH, c.clone(), Some(json!({ "name": "Front Door" })), MANAGES),
        (Method::DELETE, format!("/v1/cameras/{missing}"), None, MANAGES),
        (Method::GET, format!("{c}/snapshot"), None, ALL),
        (Method::POST, format!("{c}/ptz"), Some(json!({ "action": "stop" })), CONTROLS),
        (Method::POST, format!("{c}/siren"), Some(json!({ "on": false })), CONTROLS),
        (Method::PUT, format!("{c}/privacy"), Some(json!({ "on": false })), CONTROLS),
        (Method::GET, format!("{c}/light"), None, CONTROLS),
        (Method::PUT, format!("{c}/light"), Some(json!({ "on": false })), CONTROLS),
        (
            Method::POST,
            format!("{c}/live"),
            Some(json!({ "stream": "sub", "sdp": "v=0" })),
            ALL,
        ),
        (Method::GET, format!("{c}/recordings/days?month=2026-10"), None, ALL),
        (Method::GET, format!("{c}/recordings?date=2026-10-08"), None, ALL),
        (Method::GET, format!("{c}/recording"), None, CONTROLS),
        (Method::POST, format!("{c}/recording"), Some(json!({ "stream": "main" })), CONTROLS),
        (Method::DELETE, format!("{c}/recording/{missing}"), None, CONTROLS),
        (Method::GET, format!("{c}/settings/sounds"), None, MANAGES),
        // The brand presets (ADR 0052): for those who add cameras.
        (Method::GET, "/v1/catalog".into(), None, MANAGES),
        // An RTSPS camera's new certificate (ADR 0055).
        (
            Method::POST,
            format!("{c}/certificate"),
            Some(json!({ "fingerprint": "ab".repeat(32) })),
            OWNER,
        ),
        (Method::DELETE, format!("/v1/live/{missing}"), None, ALL),
        (Method::GET, "/v1/events".into(), None, ALL),
        (Method::GET, format!("/v1/events/{missing}"), None, ALL),
        (Method::DELETE, format!("/v1/events/{missing}"), None, MANAGES),
        (Method::GET, "/v1/clips".into(), None, ALL),
        (Method::GET, format!("/v1/clips/{clip}/meta"), None, ALL),
        (Method::GET, format!("/v1/clips/{clip}/thumbnail"), None, ALL),
        (
            Method::PATCH,
            format!("/v1/clips/{clip}"),
            Some(json!({ "title": "Porch" })),
            CONTROLS,
        ),
        (
            Method::POST,
            format!("/v1/clips/{clip}/trim"),
            Some(json!({ "startMs": 5000, "endMs": 1000, "saveAsNew": true })),
            CONTROLS,
        ),
        (Method::DELETE, format!("/v1/clips/{missing}"), None, MANAGES),
        (Method::GET, "/v1/storage".into(), None, MANAGES),
        (Method::GET, "/v1/storage/target".into(), None, MANAGES),
        (
            Method::PUT,
            "/v1/storage/target".into(),
            Some(json!({ "target": { "kind": "folder", "path": "/nonexistent/camstead" }, "retentionDays": 30, "hubDays": 2 })),
            MANAGES,
        ),
        (Method::GET, "/v1/mode".into(), None, CONTROLS),
        (Method::PUT, "/v1/mode".into(), Some(json!({ "mode": "home" })), CONTROLS),
        (Method::GET, "/v1/mode/automation".into(), None, CONTROLS),
        (
            Method::PUT,
            "/v1/mode/automation".into(),
            Some(json!({ "presence": false, "schedule": [], "timeZone": "Mars/Olympus" })),
            MANAGES,
        ),
        (
            Method::PUT,
            "/v1/devices/current/presence".into(),
            Some(json!({ "home": true })),
            CONTROLS,
        ),
        (Method::DELETE, "/v1/devices/current/presence".into(), None, ALL),
        (Method::GET, "/v1/audit".into(), None, MANAGES),
        (Method::GET, "/v1/ai/cloud".into(), None, ALL),
        (Method::PUT, "/v1/ai/cloud".into(), Some(json!({ "on": false })), OWNER),
        (Method::GET, "/v1/devices".into(), None, ALL),
        (Method::GET, "/v1/devices/current".into(), None, ALL),
        (
            Method::PATCH,
            format!("/v1/devices/{missing}"),
            Some(json!({ "role": "viewer" })),
            MANAGES,
        ),
        (Method::DELETE, format!("/v1/devices/{missing}"), None, MANAGES),
        (
            Method::PUT,
            "/v1/devices/current/push".into(),
            Some(json!({ "provider": null })),
            ALL,
        ),
        (Method::GET, "/v1/groups".into(), None, ALL),
        (Method::POST, "/v1/groups".into(), Some(json!({ "name": "" })), MANAGES),
        (Method::PUT, format!("/v1/groups/{missing}"), Some(json!({ "name": "x" })), MANAGES),
        (Method::DELETE, format!("/v1/groups/{missing}"), None, MANAGES),
        (Method::PUT, "/v1/groups/order".into(), Some(json!({ "ids": ["x"] })), MANAGES),
    ];
    for (method, path, body, allowed) in &routes {
        for (role, token) in &tokens {
            let (status, resp, _) = h.call(method.clone(), path, Some(token), body.clone()).await;
            if allowed.contains(role) {
                assert!(
                    status != StatusCode::FORBIDDEN && status != StatusCode::UNAUTHORIZED,
                    "{role} {method} {path}: {status} {resp}"
                );
            } else {
                assert_eq!(
                    (status, resp["error"]["code"].as_str()),
                    (StatusCode::FORBIDDEN, Some("forbidden")),
                    "{role} {method} {path}"
                );
            }
        }
    }
    // Discovery scans the network: only the refusals here.
    for (role, token) in &tokens[2..] {
        assert_eq!(
            h.status(Method::GET, "/v1/discovery", token, None).await.0,
            StatusCode::FORBIDDEN,
            "{role}"
        );
    }
}

#[tokio::test]
async fn a_scoped_viewer_sees_only_its_cameras_and_groups_follow() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let front = h.camera_at(&owner, "192.168.1.51").await;
    let garden = h.camera_at(&owner, "192.168.1.52").await;
    let kitchen = h.camera_at(&owner, "192.168.1.53").await;
    let outside = h.group(&owner, "Outside", &[&front]).await;
    let inside = h.group(&owner, "Inside", &[&kitchen]).await;
    let (viewer, _) = h
        .invite(
            &owner,
            json!({ "role": "viewer", "scope": { "all": false, "groups": [outside] } }),
            "Mum",
        )
        .await;
    let (ev_front, ev_kitchen) = (plant_event(&h, &front), plant_event(&h, &kitchen));
    let (clip_front, clip_kitchen) = (plant_clip_row(&h, &front), plant_clip_row(&h, &kitchen));

    assert_eq!(h.ids(&viewer, "/v1/cameras", "cameras").await, [front.as_str()]);
    assert_eq!(
        h.ids(&owner, "/v1/cameras", "cameras").await,
        sorted(vec![front.clone(), garden.clone(), kitchen.clone()])
    );
    // Out of scope is invisible: 404, as if it didn't exist.
    for (method, path, body) in [
        (Method::GET, format!("/v1/cameras/{kitchen}"), None),
        (Method::GET, format!("/v1/cameras/{kitchen}/snapshot"), None),
        (Method::GET, format!("/v1/cameras/{kitchen}/recordings/days?month=2026-10"), None),
        (
            Method::POST,
            format!("/v1/cameras/{kitchen}/live"),
            Some(json!({ "stream": "sub", "sdp": video_offer() })),
        ),
        (Method::GET, format!("/v1/events/{ev_kitchen}"), None),
        (Method::GET, format!("/v1/events/{ev_kitchen}/snapshot"), None),
        (Method::GET, format!("/v1/events/{ev_kitchen}/clip"), None),
        (Method::GET, format!("/v1/clips/{clip_kitchen}/meta"), None),
        (Method::GET, format!("/v1/clips/{clip_kitchen}/thumbnail"), None),
    ] {
        assert_eq!(
            h.status(method, &path, &viewer, body).await,
            (StatusCode::NOT_FOUND, Some("not_found".into())),
            "{path}"
        );
    }
    // In scope works; controls are still the role's.
    let (status, _, bytes) = h
        .call(Method::GET, &format!("/v1/events/{ev_front}/snapshot"), Some(&viewer), None)
        .await;
    assert_eq!((status, bytes.as_slice()), (StatusCode::OK, JPEG));
    assert_eq!(
        h.status(
            Method::POST,
            &format!("/v1/cameras/{front}/ptz"),
            &viewer,
            Some(json!({ "action": "stop" }))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(h.ids(&viewer, "/v1/events", "events").await, [ev_front.as_str()]);
    assert_eq!(
        h.ids(&viewer, &format!("/v1/events?cameraId={kitchen}"), "events").await,
        Vec::<String>::new()
    );
    assert_eq!(h.ids(&viewer, "/v1/clips", "clips").await, [clip_front.as_str()]);
    assert_eq!(h.ids(&owner, "/v1/events", "events").await.len(), 2);

    // Groups: only those with a camera the viewer sees, cut down.
    let (_, groups, _) = h.call(Method::GET, "/v1/groups", Some(&viewer), None).await;
    assert_eq!(
        groups,
        json!({ "groups": [{ "id": outside, "name": "Outside", "cameraIds": [front] }] })
    );
    assert_eq!(
        h.ids(&owner, "/v1/groups", "groups").await,
        sorted(vec![outside.clone(), inside.clone()])
    );
    let (_, me, _) = h.call(Method::GET, "/v1/devices/current", Some(&viewer), None).await;
    assert_eq!(
        (me["role"].as_str(), &me["scope"], me["access"].as_str()),
        (
            Some("viewer"),
            &json!({ "all": false, "groups": [outside], "cameras": [] }),
            Some("active")
        )
    );

    // A camera added to the shared group is shared; one taken out isn't.
    assert_eq!(
        put_group(&h, &owner, &outside, "Outside", &[&front, &garden]).await.0,
        StatusCode::OK
    );
    assert_eq!(
        h.ids(&viewer, "/v1/cameras", "cameras").await,
        sorted(vec![front.clone(), garden.clone()])
    );
    assert_eq!(put_group(&h, &owner, &outside, "Outside", &[&garden]).await.0, StatusCode::OK);
    assert_eq!(h.ids(&viewer, "/v1/cameras", "cameras").await, [garden.as_str()]);
    assert_eq!(
        h.status(Method::GET, &format!("/v1/cameras/{front}"), &viewer, None).await.0,
        StatusCode::NOT_FOUND
    );

    // A deleted camera leaves its groups; a deleted group leaves the scope,
    // and a scope left with nothing sees nothing.
    assert_eq!(
        h.status(Method::DELETE, &format!("/v1/cameras/{garden}"), &owner, None).await.0,
        StatusCode::NO_CONTENT
    );
    let (_, groups, _) = h.call(Method::GET, "/v1/groups", Some(&owner), None).await;
    assert_eq!(groups["groups"][0]["cameraIds"], json!([]));
    assert_eq!(
        h.status(Method::DELETE, &format!("/v1/groups/{outside}"), &owner, None).await.0,
        StatusCode::NO_CONTENT
    );
    assert!(h.ids(&viewer, "/v1/cameras", "cameras").await.is_empty());
    assert!(h.ids(&viewer, "/v1/groups", "groups").await.is_empty());
    assert!(h.ids(&viewer, "/v1/events", "events").await.is_empty());
    let (_, me, _) = h.call(Method::GET, "/v1/devices/current", Some(&viewer), None).await;
    assert_eq!(me["scope"], json!({ "all": false, "groups": [], "cameras": [] }));

    // The activity log names the groups.
    let (_, audit, _) = h.call(Method::GET, "/v1/audit?limit=200", Some(&owner), None).await;
    let actions: Vec<(&str, &str)> = audit["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["action"].as_str().unwrap().starts_with("group"))
        .map(|e| (e["action"].as_str().unwrap(), e["subject"].as_str().unwrap()))
        .collect();
    assert_eq!(
        actions,
        [
            ("groupDeleted", "Outside"),
            ("groupChanged", "Outside"),
            ("groupChanged", "Outside"),
            ("groupCreated", "Inside"),
            ("groupCreated", "Outside"),
        ]
    );
}

#[tokio::test]
async fn groups_validate_names_cameras_and_order() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let cam = h.camera_at(&owner, "192.168.1.51").await;
    let a = h.group(&owner, "  Outside ", &[&cam, &cam]).await;
    let (_, g, _) = h.call(Method::GET, "/v1/groups", Some(&owner), None).await;
    assert_eq!(
        g["groups"][0],
        json!({ "id": a, "name": "Outside", "cameraIds": [cam] }),
        "trimmed, once each"
    );
    let post = |body: Value| h.status(Method::POST, "/v1/groups", &owner, Some(body));
    assert_eq!(
        post(json!({ "name": "outside" })).await,
        (StatusCode::CONFLICT, Some("name_taken".into()))
    );
    assert_eq!(post(json!({ "name": "x".repeat(33) })).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(post(json!({ "name": "  " })).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(
        post(json!({ "name": "Ghost", "cameraIds": ["nope"] })).await.0,
        StatusCode::BAD_REQUEST
    );
    let b = h.group(&owner, "Inside", &[]).await;
    // Renaming to its own name (any case) is fine; to another's isn't.
    assert_eq!(put_group(&h, &owner, &b, "INSIDE", &[]).await.0, StatusCode::OK);
    assert_eq!(
        put_group(&h, &owner, &b, "Outside", &[]).await,
        (StatusCode::CONFLICT, Some("name_taken".into()))
    );
    let order = |ids: Value| h.call(Method::PUT, "/v1/groups/order", Some(&owner), Some(json!({ "ids": ids })));
    assert_eq!(order(json!([b])).await.0, StatusCode::BAD_REQUEST, "every group");
    assert_eq!(order(json!([b, b])).await.0, StatusCode::BAD_REQUEST, "each once");
    let (status, list, _) = order(json!([b, a])).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (list["groups"][0]["id"].as_str(), list["groups"][1]["id"].as_str()),
        (Some(b.as_str()), Some(a.as_str()))
    );
    for i in 0..48 {
        h.group(&owner, &format!("G{i}"), &[]).await;
    }
    assert_eq!(
        post(json!({ "name": "One too many" })).await,
        (StatusCode::CONFLICT, Some("too_many_groups".into()))
    );
}

async fn put_group(h: &Harness, token: &str, id: &str, name: &str, cameras: &[&str]) -> (StatusCode, Option<String>) {
    let body = json!({ "name": name, "cameraIds": cameras });
    h.status(Method::PUT, &format!("/v1/groups/{id}"), token, Some(body)).await
}

async fn patch_device(h: &Harness, token: &str, id: &str, body: Value) -> (StatusCode, Option<String>) {
    h.status(Method::PATCH, &format!("/v1/devices/{id}"), token, Some(body)).await
}

/// A real server for WebSocket clients (plain HTTP on loopback).
async fn serve(h: &Harness) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = h.app.clone();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("ws://{addr}/v1/ws")
}

type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn socket(h: &Harness, url: &str, token: &str) -> Socket {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let before = h.state.ws.receiver_count();
    let mut req = url.into_client_request().unwrap();
    req.headers_mut()
        .insert("authorization", format!("Bearer {token}").parse().unwrap());
    let ws = tokio_tungstenite::connect_async(req).await.unwrap().0;
    eventually("socket subscribed", || h.state.ws.receiver_count() > before).await;
    ws
}

/// The next update other than pings and camera status (cameras come and go
/// on their own), or None after 2 s; Err when the socket closed.
async fn next_update(ws: &mut Socket) -> Result<Option<Value>, ()> {
    use tokio_tungstenite::tungstenite::Message as M;
    loop {
        match tokio::time::timeout(Duration::from_secs(2), ws.next()).await {
            Err(_) => return Ok(None),
            Ok(Some(Ok(M::Text(t)))) => {
                let v: Value = serde_json::from_str(&t).unwrap();
                if v["type"] != "ping" && v["type"] != "camera" {
                    return Ok(Some(v));
                }
            }
            Ok(Some(Ok(M::Close(_)))) | Ok(None) | Ok(Some(Err(_))) => return Err(()),
            Ok(Some(Ok(_))) => {}
        }
    }
}

fn event_on(camera: &str) -> WsMessage {
    let mut event: Event = serde_json::from_str(include_str!("../../../../contracts/fixtures/hub/event.json")).unwrap();
    event.camera_id = camera.into();
    event.id = camstead_core::ids::new_id();
    WsMessage::Event { event, notify: false }
}

#[tokio::test]
async fn live_updates_and_live_sessions_follow_each_devices_access() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let front = h.camera_at(&owner, "192.168.1.51").await;
    let kitchen = h.camera_at(&owner, "192.168.1.53").await;
    let (viewer, viewer_id) = h
        .invite(
            &owner,
            json!({ "role": "viewer", "scope": { "all": false, "cameras": [front] } }),
            "Mum",
        )
        .await;
    let url = serve(&h).await;
    let mut ws = socket(&h, &url, &viewer).await;
    let mut ows = socket(&h, &url, &owner).await;

    // The kitchen's event reaches the owner only.
    h.state.ws.send(event_on(&kitchen)).unwrap();
    h.state.ws.send(event_on(&front)).unwrap();
    assert_eq!(next_update(&mut ows).await.unwrap().unwrap()["event"]["cameraId"], kitchen.as_str());
    assert_eq!(next_update(&mut ows).await.unwrap().unwrap()["event"]["cameraId"], front.as_str());
    assert_eq!(next_update(&mut ws).await.unwrap().unwrap()["event"]["cameraId"], front.as_str());
    // Home/Away isn't a viewer's; deleted clips name their camera.
    h.call(Method::PUT, "/v1/mode", Some(&owner), Some(json!({ "mode": "away" }))).await;
    assert_eq!(next_update(&mut ows).await.unwrap().unwrap()["type"], "mode");
    let deleted = |camera: &str| WsMessage::ClipDeleted {
        clip_id: camstead_core::ids::new_id(),
        camera_id: Some(camera.into()),
    };
    h.state.ws.send(deleted(&kitchen)).unwrap();
    h.state.ws.send(deleted(&front)).unwrap();
    assert_eq!(next_update(&mut ws).await.unwrap().unwrap()["cameraId"], front.as_str());
    for camera in [&kitchen, &front] {
        let gone = next_update(&mut ows).await.unwrap().unwrap();
        assert_eq!(
            (gone["type"].as_str(), gone["cameraId"].as_str()),
            (Some("clipDeleted"), Some(camera.as_str()))
        );
    }

    // A live session on the front camera...
    eventually("online", || status_of(&h, &front) == CameraStatus::Online).await;
    let (status, live, _) = h
        .call(
            Method::POST,
            &format!("/v1/cameras/{front}/live"),
            Some(&viewer),
            Some(json!({ "stream": "sub", "sdp": video_offer() })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{live}");
    assert_eq!(h.state.engine.viewer_count().await, 1);

    // ...closes when the front camera leaves the viewer's scope, and the
    // viewer hears about its new access at once.
    let (status, dev, _) = h
        .call(
            Method::PATCH,
            &format!("/v1/devices/{viewer_id}"),
            Some(&owner),
            Some(json!({ "scope": { "all": false, "cameras": [kitchen] } })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{dev}");
    assert_eq!(dev["scope"], json!({ "all": false, "groups": [], "cameras": [kitchen] }));
    assert!(h.state.live.lock().unwrap().is_empty());
    assert_eq!(h.state.engine.viewer_count().await, 0);
    let access = next_update(&mut ws).await.unwrap().unwrap();
    assert_eq!(access["type"], "access");
    assert_eq!(
        (access["device"]["id"].as_str(), access["device"]["current"].as_bool()),
        (Some(viewer_id.as_str()), Some(true))
    );
    assert_eq!(access["device"]["scope"]["cameras"], json!([kitchen]));
    h.state.ws.send(event_on(&front)).unwrap();
    h.state.ws.send(event_on(&kitchen)).unwrap();
    assert_eq!(next_update(&mut ws).await.unwrap().unwrap()["event"]["cameraId"], kitchen.as_str());
    // The owner hears no one else's access message.
    for _ in 0..2 {
        assert_eq!(next_update(&mut ows).await.unwrap().unwrap()["type"], "event");
    }

    // Groups: each socket gets its own view.
    h.group(&owner, "Inside", &[&kitchen]).await;
    h.group(&owner, "Outside", &[&front]).await;
    let mine = next_update(&mut ws).await.unwrap().unwrap();
    assert_eq!(mine["groups"].as_array().unwrap().len(), 1);
    let mine = next_update(&mut ws).await.unwrap().unwrap();
    assert_eq!(
        mine["groups"],
        json!([{ "id": mine["groups"][0]["id"], "name": "Inside", "cameraIds": [kitchen] }])
    );
    let all = next_update(&mut ows).await.unwrap().unwrap();
    assert_eq!(all["groups"].as_array().unwrap().len(), 1);
    assert_eq!(next_update(&mut ows).await.unwrap().unwrap()["groups"].as_array().unwrap().len(), 2);

    // Removed: the socket closes and the token is refused.
    h.call(Method::DELETE, &format!("/v1/devices/{viewer_id}"), Some(&owner), None)
        .await;
    assert!(next_update(&mut ws).await.is_err(), "closed");
    assert_eq!(
        h.status(Method::GET, "/v1/cameras", &viewer, None).await.0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn admins_have_limits_and_owners_hand_over() {
    let h = harness().await;
    let (owner, body) = h.pair("Owner").await;
    let owner_id = body["deviceId"].as_str().unwrap().to_string();
    let (admin, admin_id) = h.invite(&owner, json!({ "role": "admin" }), "Admin").await;
    let (_, admin2_id) = h.invite(&owner, json!({ "role": "admin" }), "Admin 2").await;
    let (member, member_id) = h.invite(&admin, json!({ "role": "member" }), "Member").await;
    let forbidden = (StatusCode::FORBIDDEN, Some("forbidden".to_string()));

    // Admins edit members, viewers and guests, and give only those roles.
    assert_eq!(patch_device(&h, &admin, &admin2_id, json!({ "role": "member" })).await, forbidden);
    assert_eq!(patch_device(&h, &admin, &owner_id, json!({ "role": "member" })).await, forbidden);
    assert_eq!(patch_device(&h, &admin, &member_id, json!({ "role": "admin" })).await, forbidden);
    assert_eq!(patch_device(&h, &admin, &member_id, json!({ "role": "owner" })).await, forbidden);
    assert_eq!(
        patch_device(&h, &admin, &member_id, json!({ "role": "viewer" })).await.0,
        StatusCode::OK
    );
    for role in ["admin", "owner"] {
        assert_eq!(
            h.status(Method::POST, "/v1/invites", &admin, Some(json!({ "role": role }))).await,
            forbidden,
            "{role}"
        );
    }
    assert_eq!(
        h.status(Method::POST, "/v1/invites", &owner, Some(json!({ "role": "owner" })))
            .await,
        forbidden
    );
    // Nobody edits themselves.
    assert_eq!(patch_device(&h, &owner, &owner_id, json!({ "role": "admin" })).await, forbidden);
    assert_eq!(
        patch_device(&h, &admin, &admin_id, json!({ "scope": { "all": true } })).await,
        forbidden
    );
    assert_eq!(patch_device(&h, &member, &member_id, json!({ "role": "member" })).await, forbidden);
    // Unknown ids and invalid guest access.
    let bad = StatusCode::BAD_REQUEST;
    assert_eq!(
        patch_device(&h, &owner, &member_id, json!({ "scope": { "all": false, "groups": ["nope"] } }))
            .await
            .0,
        bad
    );
    assert_eq!(
        patch_device(&h, &owner, &member_id, json!({ "scope": { "all": false, "cameras": ["nope"] } }))
            .await
            .0,
        bad
    );
    assert_eq!(
        patch_device(&h, &owner, &member_id, json!({ "role": "guest" })).await.0,
        bad,
        "guests need an end date"
    );
    let past = ts(h.state.clock.now() - chrono::Duration::hours(1));
    assert_eq!(
        patch_device(&h, &owner, &member_id, json!({ "role": "guest", "guest": { "until": past } }))
            .await
            .0,
        bad
    );
    // Scope is ignored for admins.
    let (_, dev, _) = h
        .call(
            Method::PATCH,
            &format!("/v1/devices/{admin2_id}"),
            Some(&owner),
            Some(json!({ "scope": { "all": false, "cameras": [] } })),
        )
        .await;
    assert_eq!(dev["scope"], json!({ "all": true, "groups": [], "cameras": [] }));
    // Admins see every device and can't remove the owner or other admins.
    assert_eq!(h.ids(&admin, "/v1/devices", "devices").await.len(), 4);
    assert_eq!(
        h.status(Method::DELETE, &format!("/v1/devices/{owner_id}"), &admin, None).await,
        forbidden
    );
    assert_eq!(
        h.status(Method::DELETE, &format!("/v1/devices/{admin2_id}"), &admin, None).await,
        forbidden
    );

    // Handing over: the other device becomes the owner, the caller an admin.
    let (status, dev, _) = h
        .call(
            Method::PATCH,
            &format!("/v1/devices/{admin_id}"),
            Some(&owner),
            Some(json!({ "role": "owner" })),
        )
        .await;
    assert_eq!((status, dev["role"].as_str()), (StatusCode::OK, Some("owner")));
    let (_, me, _) = h.call(Method::GET, "/v1/devices/current", Some(&owner), None).await;
    assert_eq!(me["role"], "admin");
    assert_eq!(h.status(Method::GET, "/v1/hub/cloud", &owner, None).await, forbidden);
    assert_eq!(h.status(Method::GET, "/v1/hub/cloud", &admin, None).await.0, StatusCode::OK);
    let roles: Vec<String> = h
        .state
        .store
        .devices()
        .unwrap()
        .into_iter()
        .filter(|d| d.role == Role::Owner)
        .map(|d| d.id)
        .collect();
    assert_eq!(roles, [admin_id.as_str()], "one owner");
    let (_, audit, _) = h.call(Method::GET, "/v1/audit?limit=50", Some(&admin), None).await;
    let rows: Vec<(String, String, String)> = audit["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["action"] == "roleChanged")
        .map(|e| {
            (
                e["actor"].as_str().unwrap().into(),
                e["subject"].as_str().unwrap().into(),
                e["detail"].as_str().unwrap().into(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("Owner".to_string(), "Owner".to_string(), "admin".to_string()),
            ("Owner".into(), "Admin".into(), "owner".into()),
            ("Admin".into(), "Member".into(), "viewer".into()),
        ]
    );
}

#[tokio::test]
async fn an_owner_hands_over_before_leaving() {
    let h = harness().await;
    let (owner, body) = h.pair("Owner").await;
    let owner_id = body["deviceId"].as_str().unwrap().to_string();
    let (admin, admin_id) = h.invite(&owner, json!({ "role": "admin" }), "Admin").await;
    let (member, member_id) = h.invite(&owner, json!({ "role": "member" }), "Member").await;
    let me = format!("/v1/devices/{owner_id}");
    assert_eq!(
        h.status(Method::DELETE, &me, &owner, None).await,
        (StatusCode::CONFLICT, Some("owner_must_hand_over".into()))
    );
    // Admins remove members; members remove themselves.
    assert_eq!(
        h.status(Method::DELETE, &format!("/v1/devices/{member_id}"), &admin, None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        h.status(Method::GET, "/v1/devices/current", &member, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    let (_, viewer_id) = h.invite(&owner, json!({ "role": "viewer" }), "Viewer").await;
    assert_eq!(
        h.status(Method::DELETE, &format!("/v1/devices/{viewer_id}"), &owner, None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        h.status(Method::DELETE, &format!("/v1/devices/{admin_id}"), &owner, None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(h.status(Method::GET, "/v1/cameras", &admin, None).await.0, StatusCode::UNAUTHORIZED);
    // Alone, the owner may leave; the next phone becomes the owner.
    assert_eq!(h.status(Method::DELETE, &me, &owner, None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(h.status(Method::GET, "/v1/cameras", &owner, None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(h.pair("Next").await.1["role"], "owner");
}

#[tokio::test]
async fn invites_give_their_access_once_and_expire() {
    let clock = Arc::new(FakeClock::new(utc("2026-10-09T12:00:00Z")));
    let h = harness_with_clock(clock.clone()).await;
    let (owner, _) = h.pair("Owner").await;
    let front = h.camera_at(&owner, "192.168.1.51").await;
    let outside = h.group(&owner, "Outside", &[&front]).await;
    let invite = |body: Value| h.status(Method::POST, "/v1/invites", &owner, Some(body));
    let bad = StatusCode::BAD_REQUEST;
    assert_eq!(invite(json!({ "role": "viewer", "expiresInMinutes": 9 })).await.0, bad);
    assert_eq!(invite(json!({ "role": "viewer", "expiresInMinutes": 10081 })).await.0, bad);
    assert_eq!(invite(json!({ "role": "guest" })).await.0, bad, "guests need an end date");
    assert_eq!(
        invite(json!({ "role": "guest", "guest": { "until": "2027-12-01T00:00:00.000Z" } }))
            .await
            .0,
        bad,
        "at most 366 days"
    );
    assert_eq!(
        invite(json!({ "role": "viewer", "scope": { "all": false, "groups": ["nope"] } }))
            .await
            .0,
        bad
    );

    // The link carries the hub's key; the code gives its role and scope, once.
    let (status, link, _) = h
        .call(
            Method::POST,
            "/v1/invites",
            Some(&owner),
            Some(json!({ "role": "viewer", "scope": { "all": false, "groups": [outside] }, "expiresInMinutes": 30 })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let uri = link["uri"].as_str().unwrap();
    assert!(uri.contains(&format!("&k={}", h.state.identity.public_key)), "{uri}");
    assert_eq!(link["expiresAt"], "2026-10-09T12:30:00.000Z");
    let code = code_of(uri);
    let (status, paired, _) = h
        .call(
            Method::POST,
            "/v1/pair",
            None,
            Some(json!({ "code": code, "deviceName": "Mum", "platform": "ios" })),
        )
        .await;
    assert_eq!((status, paired["role"].as_str()), (StatusCode::OK, Some("viewer")));
    let viewer = paired["token"].as_str().unwrap();
    let (_, me, _) = h.call(Method::GET, "/v1/devices/current", Some(viewer), None).await;
    assert_eq!(me["scope"], json!({ "all": false, "groups": [outside], "cameras": [] }));
    let again = json!({ "code": code, "deviceName": "Again", "platform": "ios" });
    let (status, err, _) = h.call(Method::POST, "/v1/pair", None, Some(again)).await;
    assert_eq!(
        (status, err["error"]["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("pairing_code_invalid"))
    );

    // A day by default.
    let code = h.invite_code(&owner, json!({ "role": "member" })).await;
    clock.advance(chrono::Duration::minutes(1441));
    let late = json!({ "code": code, "deviceName": "Late", "platform": "ios" });
    assert_eq!(h.call(Method::POST, "/v1/pair", None, Some(late)).await.0, StatusCode::BAD_REQUEST);

    // Guests get their end date and hours.
    let guest = json!({ "until": "2026-10-31T00:00:00.000Z",
        "hours": { "days": ["sat"], "start": "10:00", "end": "12:00", "timeZone": "Europe/Lisbon" } });
    let (token, _) = h
        .invite(&owner, json!({ "role": "guest", "guest": guest, "expiresInMinutes": 60 }), "Walker")
        .await;
    let (_, me, _) = h.call(Method::GET, "/v1/devices/current", Some(&token), None).await;
    assert_eq!((me["role"].as_str(), &me["guest"]), (Some("guest"), &guest));
    assert_eq!(me["scope"]["all"], true);

    // pairing-codes: a 10-minute member link (older apps).
    let (_, link, _) = h.call(Method::POST, "/v1/pairing-codes", Some(&owner), None).await;
    let (token, _) = h.pair_code(&code_of(link["uri"].as_str().unwrap()), "Old app").await;
    let (_, me, _) = h.call(Method::GET, "/v1/devices/current", Some(&token), None).await;
    assert_eq!((me["role"].as_str(), me["scope"]["all"].as_bool()), (Some("member"), Some(true)));
    let (_, audit, _) = h.call(Method::GET, "/v1/audit?limit=200", Some(&owner), None).await;
    let invites: Vec<&str> = audit["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["action"] == "inviteCreated")
        .map(|e| e["detail"].as_str().unwrap())
        .collect();
    assert_eq!(invites, ["member", "guest", "member", "viewer"]);
}

#[tokio::test]
async fn guests_keep_to_their_hours_and_end_date() {
    // 2026-10-09 is a Friday.
    let clock = Arc::new(FakeClock::new(utc("2026-10-09T12:00:00Z")));
    let h = harness_with_clock(clock.clone()).await;
    let (owner, _) = h.pair("Owner").await;
    let front = h.camera_at(&owner, "192.168.1.51").await;
    let guest = json!({ "until": "2026-10-20T00:00:00.000Z",
        "hours": { "days": ["mon", "tue", "wed", "thu", "fri"], "start": "09:00", "end": "17:00", "timeZone": "UTC" } });
    let (walker, walker_id) = h
        .invite(
            &owner,
            json!({ "role": "guest", "scope": { "all": false, "cameras": [front] }, "guest": guest }),
            "Walker",
        )
        .await;
    let (other, _) = h
        .invite(
            &owner,
            json!({ "role": "guest", "guest": { "until": "2026-10-10T00:00:00.000Z" } }),
            "Weekend",
        )
        .await;
    assert_eq!(h.ids(&walker, "/v1/cameras", "cameras").await, [front.as_str()]);
    let url = serve(&h).await;
    let mut ws = socket(&h, &url, &walker).await;
    h.state.check_guests().await;
    eventually("online", || status_of(&h, &front) == CameraStatus::Online).await;
    let (status, live, _) = h
        .call(
            Method::POST,
            &format!("/v1/cameras/{front}/live"),
            Some(&walker),
            Some(json!({ "stream": "sub", "sdp": video_offer() })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{live}");

    // After hours: camera routes say so; its own device still answers.
    clock.set(utc("2026-10-09T18:00:00Z"));
    let outside = (StatusCode::FORBIDDEN, Some("outside_hours".to_string()));
    for path in [
        "/v1/cameras".to_string(),
        format!("/v1/cameras/{front}"),
        format!("/v1/cameras/{front}/snapshot"),
        "/v1/events".into(),
        "/v1/clips".into(),
        "/v1/groups".into(),
    ] {
        assert_eq!(h.status(Method::GET, &path, &walker, None).await, outside, "{path}");
    }
    let (_, err, _) = h.call(Method::GET, "/v1/cameras", Some(&walker), None).await;
    assert_eq!(err["error"]["message"], "guest access starts at 2026-10-12T09:00:00.000Z");
    let (status, me, _) = h.call(Method::GET, "/v1/devices/current", Some(&walker), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (me["access"].as_str(), me["accessFrom"].as_str()),
        (Some("outsideHours"), Some("2026-10-12T09:00:00.000Z"))
    );
    assert_eq!(h.status(Method::GET, "/v1/ice", &walker, None).await.0, StatusCode::OK);
    // The minute check closes its live video and tells it; then nothing
    // about cameras reaches it.
    assert_eq!(h.state.engine.viewer_count().await, 1);
    h.state.check_guests().await;
    assert_eq!(h.state.engine.viewer_count().await, 0);
    assert!(h.state.live.lock().unwrap().is_empty());
    let access = next_update(&mut ws).await.unwrap().unwrap();
    assert_eq!(
        (access["type"].as_str(), access["device"]["access"].as_str()),
        (Some("access"), Some("outsideHours"))
    );
    h.state.ws.send(event_on(&front)).unwrap();
    assert_eq!(next_update(&mut ws).await, Ok(None));

    // Monday morning it works again.
    clock.set(utc("2026-10-12T09:00:00Z"));
    assert_eq!(h.ids(&walker, "/v1/cameras", "cameras").await, [front.as_str()]);

    // The other guest's end date passed: the minute check removes it.
    h.state.check_guests().await;
    assert_eq!(
        h.status(Method::GET, "/v1/devices/current", &other, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    // After its end date, a request is refused and the guest removed.
    clock.set(utc("2026-10-20T00:00:00Z"));
    assert_eq!(
        h.status(Method::GET, "/v1/devices/current", &walker, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert!(h.state.store.device(&walker_id).unwrap().is_none());
    assert_eq!(h.state.store.device_count().unwrap(), 1);
    let (_, audit, _) = h.call(Method::GET, "/v1/audit?limit=2", Some(&owner), None).await;
    for e in audit["entries"].as_array().unwrap() {
        assert_eq!(
            (e["actor"].as_str(), e["action"].as_str()),
            (Some("Guest access ended"), Some("deviceRemoved"))
        );
        assert!(e["deviceId"].is_null());
    }
    assert_eq!(audit["entries"][0]["subject"], "Walker");
}

// ---------------------------------------------------------------- share device v2 (2026-10-17, ADR 0042)

/// The history routes a device without history is refused, for `camera`
/// (and one event and clip on it).
fn history_routes(camera: &str, event: &str, clip: &str) -> Vec<String> {
    vec![
        "/v1/events".into(),
        format!("/v1/events?cameraId={camera}"),
        format!("/v1/events/{event}"),
        format!("/v1/events/{event}/snapshot"),
        format!("/v1/events/{event}/clip"),
        "/v1/clips".into(),
        format!("/v1/clips/{clip}/meta"),
        format!("/v1/clips/{clip}/thumbnail"),
        format!("/v1/clips/{clip}"),
        format!("/v1/cameras/{camera}/recordings/days?month=2026-10"),
        format!("/v1/cameras/{camera}/recordings?date=2026-10-17"),
        format!("/v1/cameras/{camera}/timeline?date=2026-10-17"),
        format!("/v1/cameras/{camera}/segments?at=2026-10-17T12:00:00Z"),
        format!("/v1/cameras/{camera}/cloud-clips/days?month=2026-10"),
        format!("/v1/cameras/{camera}/cloud-clips?date=2026-10-17"),
    ]
}

#[tokio::test]
async fn live_only_and_history_only_devices_get_that_and_no_more() {
    let clock = Arc::new(FakeClock::new(utc("2026-10-17T12:00:00Z")));
    let h = harness_with_clock(clock.clone()).await;
    let (owner, _) = h.pair("Owner").await;
    let front = h.camera_at(&owner, "192.168.1.51").await;
    let event = plant_event(&h, &front);
    let clip = plant_clip_row(&h, &front);
    let bad = |body: Value| h.status(Method::POST, "/v1/invites", &owner, Some(body));
    assert_eq!(
        bad(json!({ "role": "viewer", "permissions": { "live": false, "history": false } })).await,
        (StatusCode::BAD_REQUEST, Some("invalid_request".into())),
        "one of them at least"
    );
    // A member who may watch live but not look back.
    let (nanny, nanny_id) = h
        .invite(
            &owner,
            json!({ "role": "member", "permissions": { "live": true, "history": false } }),
            "Nanny",
        )
        .await;
    let (_, me, _) = h.call(Method::GET, "/v1/devices/current", Some(&nanny), None).await;
    assert_eq!(me["permissions"], json!({ "live": true, "history": false }));
    // Everything that looks back says why; the camera itself still answers.
    for path in history_routes(&front, &event, &clip) {
        assert_eq!(
            h.status(Method::GET, &path, &nanny, None).await,
            (StatusCode::FORBIDDEN, Some("history_off".into())),
            "{path}"
        );
    }
    let (_, err, _) = h.call(Method::GET, "/v1/events", Some(&nanny), None).await;
    assert_eq!(err, hub_fixture("error_history_off.json"));
    assert_eq!(
        h.status(Method::GET, &format!("/v1/cameras/{front}"), &nanny, None).await.0,
        StatusCode::OK
    );
    assert_eq!(
        h.status(Method::GET, &format!("/v1/cameras/{front}/snapshot"), &nanny, None)
            .await
            .0,
        StatusCode::OK
    );
    let exports = json!({ "from": "2026-10-17T11:00:00.000Z", "to": "2026-10-17T11:10:00.000Z" });
    assert_eq!(
        h.status(Method::POST, &format!("/v1/cameras/{front}/exports"), &nanny, Some(exports))
            .await,
        (StatusCode::FORBIDDEN, Some("history_off".into()))
    );
    // A manual recording makes history: refused too.
    assert_eq!(
        h.status(
            Method::POST,
            &format!("/v1/cameras/{front}/recording"),
            &nanny,
            Some(json!({ "stream": "sub" }))
        )
        .await,
        (StatusCode::FORBIDDEN, Some("history_off".into()))
    );
    // Live: video, its PTZ.
    eventually("online", || status_of(&h, &front) == CameraStatus::Online).await;
    let (status, live, _) = h
        .call(
            Method::POST,
            &format!("/v1/cameras/{front}/live"),
            Some(&nanny),
            Some(json!({ "stream": "sub", "sdp": video_offer() })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{live}");
    assert_eq!(
        h.status(
            Method::POST,
            &format!("/v1/cameras/{front}/ptz"),
            &nanny,
            Some(json!({ "action": "stop" }))
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    // Who has access, and who's watching.
    let (_, list, _) = h.call(Method::GET, "/v1/devices", Some(&owner), None).await;
    let row = list["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == nanny_id.as_str())
        .unwrap()
        .clone();
    assert_eq!(row["permissions"], json!({ "live": true, "history": false }));
    assert_eq!(row["watching"], json!([front]));
    assert!(row["lastSeenAt"].is_string());
    let owner_row = list["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["current"] == true)
        .unwrap()
        .clone();
    assert!(
        owner_row.get("permissions").is_none() && owner_row.get("watching").is_none(),
        "{owner_row}"
    );

    // Live updates: no events or clips, but rings; then history only: the
    // live session closes at once and rings stop.
    let url = serve(&h).await;
    let mut ws = socket(&h, &url, &nanny).await;
    h.state.ws.send(event_on(&front)).unwrap();
    assert_eq!(next_update(&mut ws).await, Ok(None), "no event without history");
    let ring = |camera: &str| {
        let WsMessage::Event { event, .. } = event_on(camera) else {
            unreachable!()
        };
        WsMessage::Ring {
            event,
            camera_name: "Front".into(),
            quiet: false,
            notify: false,
        }
    };
    h.state.ws.send(ring(&front)).unwrap();
    assert_eq!(next_update(&mut ws).await.unwrap().unwrap()["type"], "ring");
    assert_eq!(h.state.engine.viewer_count().await, 1);
    let (status, dev, _) = h
        .call(
            Method::PATCH,
            &format!("/v1/devices/{nanny_id}"),
            Some(&owner),
            Some(hub_fixture("device_access_patch_permissions.json")),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{dev}");
    assert_eq!(
        dev["permissions"],
        json!({ "live": true, "history": false }),
        "unchanged: nothing closes"
    );
    assert_eq!(h.state.engine.viewer_count().await, 1);
    let history_only = json!({ "permissions": { "live": false, "history": true } });
    let (status, dev, _) = h
        .call(Method::PATCH, &format!("/v1/devices/{nanny_id}"), Some(&owner), Some(history_only))
        .await;
    assert_eq!(status, StatusCode::OK, "{dev}");
    assert_eq!(dev["permissions"], json!({ "live": false, "history": true }));
    assert_eq!(h.state.engine.viewer_count().await, 0, "the live session closed");
    assert!(h.state.live.lock().unwrap().is_empty());
    let access = next_update(&mut ws).await.unwrap().unwrap();
    assert_eq!(
        (access["type"].as_str(), &access["device"]["permissions"]),
        (Some("access"), &json!({ "live": false, "history": true }))
    );
    for path in [format!("/v1/cameras/{front}/snapshot"), format!("/v1/cameras/{front}/ptz/presets")] {
        assert_eq!(
            h.status(Method::GET, &path, &nanny, None).await,
            (StatusCode::FORBIDDEN, Some("live_off".into())),
            "{path}"
        );
    }
    let (status, err, _) = h
        .call(
            Method::POST,
            &format!("/v1/cameras/{front}/live"),
            Some(&nanny),
            Some(json!({ "stream": "sub", "sdp": video_offer() })),
        )
        .await;
    assert_eq!((status, err), (StatusCode::FORBIDDEN, hub_fixture("error_live_off.json")));
    assert_eq!(h.status(Method::GET, "/v1/events", &nanny, None).await.0, StatusCode::OK);
    assert_eq!(
        h.status(Method::GET, &format!("/v1/clips/{clip}/meta"), &nanny, None).await.0,
        StatusCode::OK
    );
    h.state.ws.send(ring(&front)).unwrap();
    h.state.ws.send(event_on(&front)).unwrap();
    assert_eq!(
        next_update(&mut ws).await.unwrap().unwrap()["type"],
        "event",
        "the ring didn't come"
    );
    // Both off can't be saved; an admin has no limits, whatever was stored.
    assert_eq!(
        h.status(
            Method::PATCH,
            &format!("/v1/devices/{nanny_id}"),
            &owner,
            Some(json!({ "permissions": { "live": false, "history": false } }))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let (_, dev, _) = h
        .call(
            Method::PATCH,
            &format!("/v1/devices/{nanny_id}"),
            Some(&owner),
            Some(json!({ "role": "admin" })),
        )
        .await;
    assert!(dev.get("permissions").is_none(), "{dev}");
    assert_eq!(
        h.status(Method::GET, &format!("/v1/cameras/{front}/snapshot"), &nanny, None)
            .await
            .0,
        StatusCode::OK
    );
    let (_, audit, _) = h.call(Method::GET, "/v1/audit?limit=5", Some(&owner), None).await;
    let actions: Vec<&str> = audit["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap())
        .collect();
    assert!(
        actions.contains(&"accessChanged") && actions.contains(&"roleChanged"),
        "{actions:?}"
    );
}

#[tokio::test]
async fn pushes_follow_live_and_history() {
    use aws_lc_rs::agreement::{ECDH_P256, PrivateKey, X25519};
    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let front = h.camera_at(&owner, "192.168.1.51").await;
    let (live_only, _) = h
        .invite(
            &owner,
            json!({ "role": "viewer", "permissions": { "live": true, "history": false } }),
            "Live",
        )
        .await;
    let (history_only, _) = h
        .invite(
            &owner,
            json!({ "role": "viewer", "permissions": { "live": false, "history": true } }),
            "History",
        )
        .await;
    let (endpoint, seen) = distributor(StatusCode::CREATED).await;
    for token in [&owner, &live_only, &history_only] {
        let device_key = PrivateKey::generate(&X25519).unwrap();
        let web_key = PrivateKey::generate(&ECDH_P256).unwrap();
        let reg = json!({
            "provider": "unifiedpush",
            "token": endpoint,
            "publicKey": B64.encode(device_key.compute_public_key().unwrap().as_ref()),
            "webPush": { "p256dh": B64.encode(web_key.compute_public_key().unwrap().as_ref()), "auth": B64.encode([7u8; 16]) },
        });
        assert_eq!(
            h.status(Method::PUT, "/v1/devices/current/push", token, Some(reg)).await.0,
            StatusCode::NO_CONTENT
        );
    }
    let client = camstead_hub::push::PushClient::new(
        None,
        Arc::clone(&h.state.identity),
        Arc::clone(&h.state.store),
        Arc::clone(&h.state.clock),
    )
    .unwrap();
    let camera: Camera = serde_json::from_str(include_str!("../../../../contracts/fixtures/hub/camera.json")).unwrap();
    let WsMessage::Event { mut event, .. } = event_on(&front) else {
        unreachable!()
    };
    // An alert opens the event: the owner and the history-only phone.
    assert_eq!(client.send(&camera, &event).await.unwrap(), 2);
    // A ring is answered live: the owner and the live-only phone.
    event.kind = Detection::Visitor;
    event.id = camstead_core::ids::new_id();
    assert_eq!(client.send(&camera, &event).await.unwrap(), 2);
    assert_eq!(seen.lock().unwrap().len(), 4);
}

#[tokio::test]
async fn revoking_a_phone_ends_its_webrtc_session_at_once() {
    let clock = Arc::new(FakeClock::new(utc("2026-10-17T12:00:00Z")));
    let h = harness_with_clock(clock.clone()).await;
    let (owner, _) = h.pair("Owner").await;
    let front = h.camera_at(&owner, "192.168.1.51").await;
    eventually("online", || status_of(&h, &front) == CameraStatus::Online).await;
    let (token, device, key) = invite_with_key(&h, &owner, json!({ "role": "member" }), "Lent phone").await;
    // A real WebRTC session (DTLS, SCTP) from the phone, and live video on it.
    let mut phone = Phone::connect(&h, &key, &device, false).await;
    let (status, _) = phone.call("GET", "/v1/cameras", None).await;
    assert_eq!(status, 200);
    let (status, live) = phone
        .call(
            "POST",
            &format!("/v1/cameras/{front}/live"),
            Some(json!({ "stream": "sub", "sdp": video_offer() })),
        )
        .await;
    assert_eq!(status, 200, "{live}");
    assert_eq!(h.state.engine.viewer_count().await, 2, "the phone's session and its live video");
    let (_, list, _) = h.call(Method::GET, "/v1/devices", Some(&owner), None).await;
    let row = list["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == device.as_str())
        .unwrap()
        .clone();
    assert_eq!(row["watching"], json!([front]));

    // The owner revokes it: both close at once, and nothing answers it.
    let started = std::time::Instant::now();
    assert_eq!(
        h.status(Method::DELETE, &format!("/v1/devices/{device}"), &owner, None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(h.state.engine.viewer_count().await, 0, "closed by the time DELETE answered");
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
    assert!(h.state.live.lock().unwrap().is_empty());
    phone.next += 1;
    phone
        .requests
        .send(json!({ "id": phone.next, "method": "GET", "path": "/v1/cameras", "body": null }))
        .await
        .ok();
    assert!(
        tokio::time::timeout(Duration::from_secs(2), phone.responses.recv()).await.is_err(),
        "the closed session answers nothing"
    );
    assert_eq!(h.status(Method::GET, "/v1/cameras", &token, None).await.0, StatusCode::UNAUTHORIZED);
    // It can't come back through the rendezvous either.
    let frame = signed_connect(
        &key,
        &device,
        &camstead_core::ids::new_id(),
        json!({ "kind": "offer", "sdp": "v=0" }),
        h.state.clock.now(),
    );
    let (tx, _rx) = tokio::sync::mpsc::channel(4);
    assert!(camstead_hub::remote::handle_connect(&h.state, &frame, &tx).await.is_err());
}

#[tokio::test]
async fn a_guest_for_a_day_ends_by_itself_and_so_does_its_link() {
    let clock = Arc::new(FakeClock::new(utc("2026-10-17T08:00:00Z")));
    let h = harness_with_clock(clock.clone()).await;
    let (owner, _) = h.pair("Owner").await;
    let front = h.camera_at(&owner, "192.168.1.51").await;
    eventually("online", || status_of(&h, &front) == CameraStatus::Online).await;
    // The fixture: a guest for 24 hours, live view only, through a link
    // that works for an hour.
    let invite = hub_fixture("invite_request_live_only.json");
    let mut invite = invite.clone();
    invite["scope"]["cameras"] = json!([front]);
    let unused = h.invite_code(&owner, invite.clone()).await;
    let (guest, guest_id) = h.invite(&owner, invite, "Visitor").await;
    let (_, me, _) = h.call(Method::GET, "/v1/devices/current", Some(&guest), None).await;
    assert_eq!(
        (me["role"].as_str(), me["guest"]["until"].as_str()),
        (Some("guest"), Some("2026-10-18T08:00:00.000Z"))
    );
    let (status, live, _) = h
        .call(
            Method::POST,
            &format!("/v1/cameras/{front}/live"),
            Some(&guest),
            Some(json!({ "stream": "sub", "sdp": video_offer() })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{live}");
    // The link lasts an hour.
    clock.set(utc("2026-10-17T09:01:00Z"));
    let late = json!({ "code": unused, "deviceName": "Late", "platform": "ios" });
    assert_eq!(
        h.call(Method::POST, "/v1/pair", None, Some(late)).await.1["error"]["code"],
        "pairing_code_invalid"
    );
    // A minute before the end it still works; at the end the minute check
    // removes it and closes its video.
    clock.set(utc("2026-10-18T07:59:00Z"));
    h.state.check_guests().await;
    assert_eq!(h.status(Method::GET, "/v1/cameras", &guest, None).await.0, StatusCode::OK);
    assert_eq!(h.state.engine.viewer_count().await, 1);
    clock.set(utc("2026-10-18T08:00:00Z"));
    h.state.check_guests().await;
    assert_eq!(h.state.engine.viewer_count().await, 0);
    assert!(h.state.store.device(&guest_id).unwrap().is_none());
    assert_eq!(h.status(Method::GET, "/v1/cameras", &guest, None).await.0, StatusCode::UNAUTHORIZED);
    let (_, audit, _) = h.call(Method::GET, "/v1/audit?limit=1", Some(&owner), None).await;
    assert_eq!(
        (audit["entries"][0]["actor"].as_str(), audit["entries"][0]["subject"].as_str()),
        (Some("Guest access ended"), Some("Visitor"))
    );
}

// ---------------------------------------------------------------- per-camera permissions (2026-10-18, ADR 0046)

/// `fixtures/hub/<name>` with the fixture's porch and garden ids (c1, c2)
/// replaced by real cameras'.
fn camera_fixture(name: &str, porch: &str, garden: &str) -> Value {
    let raw = serde_json::to_string(&hub_fixture(name)).unwrap();
    serde_json::from_str(
        &raw.replace("0192a8f0-0000-7000-8000-0000000000c1", porch)
            .replace("0192a8f0-0000-7000-8000-0000000000c2", garden),
    )
    .unwrap()
}

fn ring_on(camera: &str) -> WsMessage {
    let WsMessage::Event { event, .. } = event_on(camera) else {
        unreachable!()
    };
    WsMessage::Ring {
        event,
        camera_name: "Door".into(),
        quiet: false,
        notify: false,
    }
}

/// The live sessions' cameras, sorted.
fn live_cameras(h: &Harness) -> Vec<String> {
    sorted(h.state.live.lock().unwrap().values().map(|l| l.camera_id.clone()).collect())
}

#[tokio::test]
async fn live_view_off_on_one_camera_closes_that_cameras_session_only() {
    let clock = Arc::new(FakeClock::new(utc("2026-10-18T12:00:00Z")));
    let h = harness_with_clock(clock.clone()).await;
    let (owner, _) = h.pair("Owner").await;
    let porch = h.camera_at(&owner, "192.168.1.51").await;
    let garden = h.camera_at(&owner, "192.168.1.52").await;
    let (mum, mum_id) = h
        .invite(
            &owner,
            json!({ "role": "viewer", "scope": { "all": false, "cameras": [porch, garden] } }),
            "Mum",
        )
        .await;
    for camera in [&porch, &garden] {
        eventually("online", || status_of(&h, camera) == CameraStatus::Online).await;
        let (status, live, _) = h
            .call(
                Method::POST,
                &format!("/v1/cameras/{camera}/live"),
                Some(&mum),
                Some(json!({ "stream": "sub", "sdp": video_offer() })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{live}");
    }
    assert_eq!(h.state.engine.viewer_count().await, 2);
    let url = serve(&h).await;
    let mut ws = socket(&h, &url, &mum).await;

    // Live view and history on the porch, history only on the garden.
    let patch = camera_fixture("device_access_patch_camera_permissions.json", &porch, &garden);
    let (status, dev, _) = h
        .call(Method::PATCH, &format!("/v1/devices/{mum_id}"), Some(&owner), Some(patch))
        .await;
    assert_eq!(status, StatusCode::OK, "{dev}");
    assert_eq!(
        dev["cameraPermissions"],
        json!({ garden.as_str(): { "live": false, "history": true } })
    );
    assert!(dev.get("permissions").is_none(), "both on the default: {dev}");
    // The garden's video closed by the time PATCH answered; the porch's runs.
    assert_eq!(h.state.engine.viewer_count().await, 1);
    assert_eq!(live_cameras(&h), [porch.as_str()]);
    let access = next_update(&mut ws).await.unwrap().unwrap();
    assert_eq!(access["type"], "access");
    assert_eq!(access["device"]["cameraPermissions"], dev["cameraPermissions"]);
    let (_, list, _) = h.call(Method::GET, "/v1/devices", Some(&owner), None).await;
    let row = list["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == mum_id.as_str())
        .unwrap()
        .clone();
    assert_eq!(row["watching"], json!([porch]));

    // The garden: no live view, its picture now or rings; its events still.
    let (status, err, _) = h
        .call(
            Method::POST,
            &format!("/v1/cameras/{garden}/live"),
            Some(&mum),
            Some(json!({ "stream": "sub", "sdp": video_offer() })),
        )
        .await;
    assert_eq!((status, err), (StatusCode::FORBIDDEN, hub_fixture("error_live_off.json")));
    assert_eq!(
        h.status(Method::GET, &format!("/v1/cameras/{garden}/snapshot"), &mum, None).await,
        (StatusCode::FORBIDDEN, Some("live_off".into()))
    );
    assert_eq!(
        h.status(Method::GET, &format!("/v1/cameras/{porch}/snapshot"), &mum, None).await.0,
        StatusCode::OK
    );
    assert_eq!(
        h.status(Method::GET, &format!("/v1/cameras/{garden}"), &mum, None).await.0,
        StatusCode::OK,
        "the camera itself still answers"
    );
    h.state.ws.send(ring_on(&garden)).unwrap();
    h.state.ws.send(event_on(&garden)).unwrap();
    assert_eq!(
        next_update(&mut ws).await.unwrap().unwrap()["type"],
        "event",
        "no ring from the garden"
    );
    h.state.ws.send(ring_on(&porch)).unwrap();
    assert_eq!(next_update(&mut ws).await.unwrap().unwrap()["type"], "ring");

    // Nothing changed: nothing closes, no access message.
    let same = camera_fixture("device_access_patch_camera_permissions.json", &porch, &garden);
    assert_eq!(patch_device(&h, &owner, &mum_id, same).await.0, StatusCode::OK);
    assert_eq!(h.state.engine.viewer_count().await, 1);
    assert_eq!(next_update(&mut ws).await, Ok(None));
    // Live view off on the porch too: its session closes as well.
    let none_live = json!({ "cameraPermissions": {
        porch.as_str(): { "live": false, "history": true },
        garden.as_str(): { "live": false, "history": true } } });
    let (_, dev, _) = h
        .call(Method::PATCH, &format!("/v1/devices/{mum_id}"), Some(&owner), Some(none_live))
        .await;
    assert_eq!(dev["cameraPermissions"].as_object().unwrap().len(), 2, "{dev}");
    assert_eq!(h.state.engine.viewer_count().await, 0);
    assert!(live_cameras(&h).is_empty());
    let (_, audit, _) = h.call(Method::GET, "/v1/audit?limit=2", Some(&owner), None).await;
    assert_eq!(audit["entries"][0]["action"], "accessChanged");
}

#[tokio::test]
async fn history_off_on_one_camera_refuses_that_cameras_history_only() {
    use aws_lc_rs::agreement::{ECDH_P256, PrivateKey, X25519};
    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
    let clock = Arc::new(FakeClock::new(utc("2026-10-18T12:00:00Z")));
    let h = harness_with_clock(clock.clone()).await;
    let (owner, _) = h.pair("Owner").await;
    let porch = h.camera_at(&owner, "192.168.1.51").await;
    let garden = h.camera_at(&owner, "192.168.1.52").await;
    let (porch_event, porch_clip) = (plant_event(&h, &porch), plant_clip_row(&h, &porch));
    let (garden_event, garden_clip) = (plant_event(&h, &garden), plant_clip_row(&h, &garden));
    // A member who sees every camera, with live view only on the garden.
    let live_only = json!({ "live": true, "history": false });
    let (sam, sam_id) = h
        .invite(
            &owner,
            json!({ "role": "member", "cameraPermissions": { garden.as_str(): live_only } }),
            "Sam",
        )
        .await;
    let (_, me, _) = h.call(Method::GET, "/v1/devices/current", Some(&sam), None).await;
    assert_eq!(me["cameraPermissions"], json!({ garden.as_str(): live_only }));
    assert!(me.get("permissions").is_none(), "{me}");

    // The garden's history is refused, route by route; the lists keep the
    // porch's.
    for path in history_routes(&garden, &garden_event, &garden_clip)
        .into_iter()
        .filter(|p| p != "/v1/events" && p != "/v1/clips")
    {
        assert_eq!(
            h.status(Method::GET, &path, &sam, None).await,
            (StatusCode::FORBIDDEN, Some("history_off".into())),
            "{path}"
        );
    }
    for path in history_routes(&porch, &porch_event, &porch_clip) {
        assert_ne!(h.status(Method::GET, &path, &sam, None).await.0, StatusCode::FORBIDDEN, "{path}");
    }
    assert_eq!(h.ids(&sam, "/v1/events", "events").await, [porch_event.as_str()]);
    assert_eq!(h.ids(&sam, "/v1/clips", "clips").await, [porch_clip.as_str()]);
    assert_eq!(h.ids(&owner, "/v1/events", "events").await.len(), 2);
    let exports = json!({ "from": "2026-10-18T11:00:00.000Z", "to": "2026-10-18T11:10:00.000Z" });
    assert_eq!(
        h.status(Method::POST, &format!("/v1/cameras/{garden}/exports"), &sam, Some(exports))
            .await,
        (StatusCode::FORBIDDEN, Some("history_off".into()))
    );
    eventually("online", || status_of(&h, &garden) == CameraStatus::Online).await;
    assert_eq!(
        h.status(
            Method::POST,
            &format!("/v1/cameras/{garden}/recording"),
            &sam,
            Some(json!({ "stream": "sub" }))
        )
        .await,
        (StatusCode::FORBIDDEN, Some("history_off".into())),
        "a manual recording makes history"
    );
    assert_eq!(
        h.status(Method::GET, &format!("/v1/cameras/{garden}/snapshot"), &sam, None).await.0,
        StatusCode::OK,
        "live view on the garden"
    );

    // Live updates: the garden's events, clips and recordings don't come;
    // its rings do (live view).
    let url = serve(&h).await;
    let mut ws = socket(&h, &url, &sam).await;
    h.state.ws.send(event_on(&garden)).unwrap();
    h.state
        .ws
        .send(WsMessage::RecordingStopped {
            camera_id: garden.clone(),
            clip_id: garden_clip.clone(),
            reason: camstead_core::api::RecordingStopReason::TimeLimit,
        })
        .unwrap();
    h.state.ws.send(event_on(&porch)).unwrap();
    assert_eq!(next_update(&mut ws).await.unwrap().unwrap()["event"]["cameraId"], porch.as_str());
    h.state.ws.send(ring_on(&garden)).unwrap();
    assert_eq!(next_update(&mut ws).await.unwrap().unwrap()["type"], "ring");

    // Pushes: an alert opens the event, so none from the garden.
    let (endpoint, seen) = distributor(StatusCode::CREATED).await;
    for token in [&owner, &sam] {
        let device_key = PrivateKey::generate(&X25519).unwrap();
        let web_key = PrivateKey::generate(&ECDH_P256).unwrap();
        let reg = json!({
            "provider": "unifiedpush",
            "token": endpoint,
            "publicKey": B64.encode(device_key.compute_public_key().unwrap().as_ref()),
            "webPush": { "p256dh": B64.encode(web_key.compute_public_key().unwrap().as_ref()), "auth": B64.encode([7u8; 16]) },
        });
        assert_eq!(
            h.status(Method::PUT, "/v1/devices/current/push", token, Some(reg)).await.0,
            StatusCode::NO_CONTENT
        );
    }
    let client = camstead_hub::push::PushClient::new(
        None,
        Arc::clone(&h.state.identity),
        Arc::clone(&h.state.store),
        Arc::clone(&h.state.clock),
    )
    .unwrap();
    let camera: Camera = serde_json::from_str(include_str!("../../../../contracts/fixtures/hub/camera.json")).unwrap();
    let alert = |camera_id: &str| {
        let WsMessage::Event { event, .. } = event_on(camera_id) else {
            unreachable!()
        };
        event
    };
    assert_eq!(client.send(&camera, &alert(&garden)).await.unwrap(), 1, "the owner only");
    assert_eq!(client.send(&camera, &alert(&porch)).await.unwrap(), 2);
    let mut ring = alert(&garden);
    ring.kind = Detection::Visitor;
    assert_eq!(client.send(&camera, &ring).await.unwrap(), 2, "a ring is answered live");
    assert_eq!(seen.lock().unwrap().len(), 5);

    // A camera added later follows the default: live view and history.
    let shed = h.camera_at(&owner, "192.168.1.53").await;
    let shed_event = plant_event(&h, &shed);
    assert_eq!(
        h.status(Method::GET, &format!("/v1/events/{shed_event}/snapshot"), &sam, None)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(h.ids(&sam, "/v1/events", "events").await, sorted(vec![porch_event, shed_event]));
    eventually("online", || status_of(&h, &shed) == CameraStatus::Online).await;
    assert_eq!(
        h.status(Method::GET, &format!("/v1/cameras/{shed}/snapshot"), &sam, None).await.0,
        StatusCode::OK
    );

    // Removing the garden forgets its entry.
    assert_eq!(
        h.status(Method::DELETE, &format!("/v1/cameras/{garden}"), &owner, None).await.0,
        StatusCode::NO_CONTENT
    );
    assert!(h.state.store.device(&sam_id).unwrap().unwrap().camera_permissions.is_empty());
    let (_, me, _) = h.call(Method::GET, "/v1/devices/current", Some(&sam), None).await;
    assert!(me.get("cameraPermissions").is_none(), "{me}");
}

#[tokio::test]
async fn camera_permissions_are_checked_and_older_apps_still_work() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let porch = h.camera_at(&owner, "192.168.1.51").await;
    let garden = h.camera_at(&owner, "192.168.1.52").await;
    let kitchen = h.camera_at(&owner, "192.168.1.53").await;
    let both = json!({ "live": true, "history": true });
    let live_only = json!({ "live": true, "history": false });
    let history_only = json!({ "live": false, "history": true });
    let bad = |body: Value| h.status(Method::POST, "/v1/invites", &owner, Some(body));
    let invalid = (StatusCode::BAD_REQUEST, Some("invalid_request".to_string()));
    assert_eq!(
        bad(json!({ "role": "viewer", "cameraPermissions": { porch.as_str(): { "live": false, "history": false } } })).await,
        invalid,
        "one of them at least, on each camera"
    );
    assert_eq!(
        bad(json!({ "role": "viewer", "cameraPermissions": { "0192a8f0-0000-7000-8000-00000000dead": live_only } })).await,
        invalid,
        "an unknown camera"
    );

    // The fixture's invite: the porch both, the garden history only.
    let invite = camera_fixture("invite_request_camera_permissions.json", &porch, &garden);
    let (mum, mum_id) = h.invite(&owner, invite, "Mum").await;
    let (_, me, _) = h.call(Method::GET, "/v1/devices/current", Some(&mum), None).await;
    let fixture = camera_fixture("device_camera_permissions.json", &porch, &garden);
    assert_eq!(me["cameraPermissions"], fixture["cameraPermissions"]);
    assert_eq!(me["scope"], fixture["scope"]);

    // Entries that say what the default says, or name a camera outside
    // the scope, are left out.
    let (_, dev, _) = h
        .call(
            Method::PATCH,
            &format!("/v1/devices/{mum_id}"),
            Some(&owner),
            Some(json!({ "cameraPermissions": {
                porch.as_str(): both, garden.as_str(): history_only, kitchen.as_str(): live_only } })),
        )
        .await;
    assert_eq!(dev["cameraPermissions"], json!({ garden.as_str(): history_only }), "{dev}");

    // An older app: a scope change keeps the entries still in scope...
    let (_, dev, _) = h
        .call(
            Method::PATCH,
            &format!("/v1/devices/{mum_id}"),
            Some(&owner),
            Some(json!({ "scope": { "all": false, "cameras": [porch, garden, kitchen] } })),
        )
        .await;
    assert_eq!(dev["cameraPermissions"], json!({ garden.as_str(): history_only }), "{dev}");
    let (_, dev, _) = h
        .call(
            Method::PATCH,
            &format!("/v1/devices/{mum_id}"),
            Some(&owner),
            Some(json!({ "scope": { "all": false, "cameras": [porch] } })),
        )
        .await;
    assert!(dev.get("cameraPermissions").is_none(), "the garden left the scope: {dev}");
    // ...and `permissions` alone is for every camera, as it meant there.
    let (_, dev, _) = h
        .call(
            Method::PATCH,
            &format!("/v1/devices/{mum_id}"),
            Some(&owner),
            Some(json!({ "scope": { "all": true },
                "cameraPermissions": { garden.as_str(): history_only } })),
        )
        .await;
    assert_eq!(dev["cameraPermissions"], json!({ garden.as_str(): history_only }));
    let (status, dev, _) = h
        .call(
            Method::PATCH,
            &format!("/v1/devices/{mum_id}"),
            Some(&owner),
            Some(hub_fixture("device_access_patch_permissions.json")),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{dev}");
    assert_eq!(dev["permissions"], live_only);
    assert!(dev.get("cameraPermissions").is_none(), "{dev}");
    let history_off = (StatusCode::FORBIDDEN, Some("history_off".to_string()));
    assert_eq!(h.status(Method::GET, "/v1/events", &mum, None).await, history_off);

    // The default off, one camera's own on: its history alone is listed.
    let (porch_event, garden_event) = (plant_event(&h, &porch), plant_event(&h, &garden));
    let (_, dev, _) = h
        .call(
            Method::PATCH,
            &format!("/v1/devices/{mum_id}"),
            Some(&owner),
            Some(json!({ "cameraPermissions": { garden.as_str(): both } })),
        )
        .await;
    assert_eq!(
        (&dev["permissions"], &dev["cameraPermissions"]),
        (&live_only, &json!({ garden.as_str(): both }))
    );
    assert_eq!(h.ids(&mum, "/v1/events", "events").await, [garden_event.as_str()]);
    assert_eq!(
        h.status(Method::GET, &format!("/v1/events?cameraId={porch}"), &mum, None).await,
        history_off
    );
    assert_eq!(
        h.status(Method::GET, &format!("/v1/events/{porch_event}/snapshot"), &mum, None)
            .await,
        history_off
    );

    // A group's camera added later follows the default.
    let outside = h.group(&owner, "Outside", &[&porch, &garden]).await;
    let (_, dev, _) = h
        .call(
            Method::PATCH,
            &format!("/v1/devices/{mum_id}"),
            Some(&owner),
            Some(json!({ "scope": { "all": false, "groups": [outside] } })),
        )
        .await;
    assert_eq!(dev["cameraPermissions"], json!({ garden.as_str(): both }), "the group has it");
    let shed = h.camera_at(&owner, "192.168.1.54").await;
    let (status, _, _) = h
        .call(
            Method::PUT,
            &format!("/v1/groups/{outside}"),
            Some(&owner),
            Some(json!({ "name": "Outside", "cameraIds": [porch, garden, shed] })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let shed_event = plant_event(&h, &shed);
    assert_eq!(
        h.status(Method::GET, &format!("/v1/events/{shed_event}/snapshot"), &mum, None)
            .await,
        history_off
    );
    eventually("online", || status_of(&h, &shed) == CameraStatus::Online).await;
    assert_eq!(
        h.status(Method::GET, &format!("/v1/cameras/{shed}/snapshot"), &mum, None).await.0,
        StatusCode::OK
    );

    // An admin has no limits; an invite without entries makes none.
    let (_, dev, _) = h
        .call(
            Method::PATCH,
            &format!("/v1/devices/{mum_id}"),
            Some(&owner),
            Some(json!({ "role": "admin" })),
        )
        .await;
    assert!(dev.get("cameraPermissions").is_none() && dev.get("permissions").is_none(), "{dev}");
    let (old, _) = h.invite(&owner, json!({ "role": "viewer" }), "Older app").await;
    let (_, me, _) = h.call(Method::GET, "/v1/devices/current", Some(&old), None).await;
    assert!(me.get("cameraPermissions").is_none() && me.get("permissions").is_none(), "{me}");
    assert_eq!(h.ids(&old, "/v1/events", "events").await.len(), 3);
}

#[tokio::test]
async fn viewers_and_guests_never_count_for_home_and_away() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let (_, member_id, member_key) = pair_with_key(&h, "Sam").await;
    h.call(
        Method::PUT,
        "/v1/mode/automation",
        Some(&owner),
        Some(json!({ "presence": true, "schedule": [], "timeZone": "UTC" })),
    )
    .await;
    // A viewer paired with a key, as the app pairs.
    let (viewer_key, viewer_public) = {
        use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
        use base64::Engine;
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&aws_lc_rs::rand::SystemRandom::new()).unwrap();
        let key = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let public = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(key.public_key().as_ref());
        (key, public)
    };
    let code = h.invite_code(&owner, json!({ "role": "viewer" })).await;
    let (_, body, _) = h
        .call(
            Method::POST,
            "/v1/pair",
            None,
            Some(json!({ "code": code, "deviceName": "Mum", "platform": "ios", "publicKey": viewer_public })),
        )
        .await;
    let (viewer, viewer_id) = (body["token"].as_str().unwrap(), body["deviceId"].as_str().unwrap().to_string());
    assert_eq!(
        h.status(Method::PUT, "/v1/devices/current/presence", viewer, Some(json!({ "home": true })))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let now = h.state.clock.now();
    let (tx, mut rx) = tokio::sync::mpsc::channel(4);
    let frame = signed_connect(
        &viewer_key,
        &viewer_id,
        &camstead_core::ids::new_id(),
        json!({ "kind": "presence", "home": true }),
        now,
    );
    assert!(camstead_hub::remote::handle_connect(&h.state, &frame, &tx).await.is_err());
    assert!(rx.try_recv().is_err(), "no ack");

    // Even a report kept from before (a member made a viewer) doesn't count.
    h.state.store.set_presence(&viewer_id, true, &now).unwrap();
    report(&h, &owner, false).await;
    let away = signed_connect(
        &member_key,
        &member_id,
        &camstead_core::ids::new_id(),
        json!({ "kind": "presence", "home": false }),
        now,
    );
    camstead_hub::remote::handle_connect(&h.state, &away, &tx).await.unwrap();
    assert_eq!(mode(&h, &owner).await, ("away".into(), "Everyone left".into()));
    // A member made a viewer stops counting.
    report(&h, &owner, true).await;
    assert_eq!(mode(&h, &owner).await.0, "home");
    h.call(
        Method::PATCH,
        &format!("/v1/devices/{member_id}"),
        Some(&owner),
        Some(json!({ "role": "viewer" })),
    )
    .await;
    report(&h, &owner, false).await;
    assert_eq!(mode(&h, &owner).await, ("away".into(), "Everyone left".into()));
}

#[tokio::test]
async fn pushes_go_only_to_devices_that_see_the_camera_now() {
    use aws_lc_rs::agreement::{ECDH_P256, PrivateKey, X25519};
    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
    // Friday noon.
    let clock = Arc::new(FakeClock::new(utc("2026-10-09T12:00:00Z")));
    let h = harness_with_clock(clock.clone()).await;
    let (owner, _) = h.pair("Owner").await;
    let front = h.camera_at(&owner, "192.168.1.51").await;
    let kitchen = h.camera_at(&owner, "192.168.1.53").await;
    let outside = h.group(&owner, "Outside", &[&front]).await;
    let (viewer, _) = h
        .invite(
            &owner,
            json!({ "role": "viewer", "scope": { "all": false, "groups": [outside] } }),
            "Mum",
        )
        .await;
    let guest = json!({ "until": "2026-10-20T00:00:00.000Z",
        "hours": { "days": ["fri"], "start": "09:00", "end": "17:00", "timeZone": "UTC" } });
    let (walker, _) = h.invite(&owner, json!({ "role": "guest", "guest": guest }), "Walker").await;
    let (endpoint, seen) = distributor(StatusCode::CREATED).await;
    for token in [&owner, &viewer, &walker] {
        let device_key = PrivateKey::generate(&X25519).unwrap();
        let web_key = PrivateKey::generate(&ECDH_P256).unwrap();
        let reg = json!({
            "provider": "unifiedpush",
            "token": endpoint,
            "publicKey": B64.encode(device_key.compute_public_key().unwrap().as_ref()),
            "webPush": { "p256dh": B64.encode(web_key.compute_public_key().unwrap().as_ref()), "auth": B64.encode([7u8; 16]) },
        });
        assert_eq!(
            h.status(Method::PUT, "/v1/devices/current/push", token, Some(reg)).await.0,
            StatusCode::NO_CONTENT
        );
    }
    let client = camstead_hub::push::PushClient::new(
        None,
        Arc::clone(&h.state.identity),
        Arc::clone(&h.state.store),
        Arc::clone(&h.state.clock),
    )
    .unwrap();
    let camera: Camera = serde_json::from_str(include_str!("../../../../contracts/fixtures/hub/camera.json")).unwrap();
    let event = |camera: &str| {
        let WsMessage::Event { event, .. } = event_on(camera) else {
            unreachable!()
        };
        event
    };
    assert_eq!(client.send(&camera, &event(&front)).await.unwrap(), 3);
    assert_eq!(client.send(&camera, &event(&kitchen)).await.unwrap(), 2, "not the viewer");
    clock.set(utc("2026-10-09T18:00:00Z"));
    assert_eq!(client.send(&camera, &event(&front)).await.unwrap(), 2, "not the guest after hours");
    assert_eq!(seen.lock().unwrap().len(), 7);
}

#[tokio::test]
async fn each_device_hears_only_what_it_asked_for() {
    use aws_lc_rs::agreement::{ECDH_P256, PrivateKey, X25519};
    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
    // Monday 23:00 in Paris (21:00 UTC).
    let clock = Arc::new(FakeClock::new(utc("2026-10-12T21:00:00Z")));
    let h = harness_with_clock(clock.clone()).await;
    let (owner, _) = h.pair("Owner").await;
    let front = h.camera_at(&owner, "192.168.1.51").await;
    let garage = h.camera_at(&owner, "192.168.1.53").await;
    let (member, _) = h.invite(&owner, json!({ "role": "member" }), "Sam").await;

    // People in Away by default (both cameras tell them from plain motion).
    let (status, got, _) = h.call(Method::GET, "/v1/devices/current/notifications", Some(&member), None).await;
    assert_eq!(
        (status, lists(got)),
        (
            StatusCode::OK,
            json!({"mutedKinds": ["motion"], "mutedCameras": [], "pictures": true})
        )
    );

    // The owner mutes motion (and pets, twice) and the garage; the member
    // sleeps 22:00–07:00 on weeknights, in Paris.
    let (status, saved, _) = h
        .call(
            Method::PUT,
            "/v1/devices/current/notifications",
            Some(&owner),
            Some(json!({ "mutedKinds": ["pet", "motion", "pet"], "mutedCameras": [garage] })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(
        lists(saved),
        json!({"mutedKinds": ["motion", "pet"], "mutedCameras": [garage], "pictures": true})
    );
    let nights = json!({ "days": ["mon", "tue", "wed", "thu", "fri"], "start": "22:00", "end": "07:00", "timeZone": "Europe/Paris" });
    let (status, _, _) = h
        .call(
            Method::PUT,
            "/v1/devices/current/notifications",
            Some(&member),
            Some(json!({ "quietHours": nights })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, got, _) = h.call(Method::GET, "/v1/devices/current/notifications", Some(&member), None).await;
    assert_eq!(got["quietHours"], nights);
    // Hours that can't be read are refused.
    let bad = json!({ "quietHours": { "days": ["mon"], "start": "22:00", "end": "22:00", "timeZone": "UTC" } });
    let (status, _, _) = h
        .call(Method::PUT, "/v1/devices/current/notifications", Some(&member), Some(bad))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (endpoint, seen) = distributor(StatusCode::CREATED).await;
    for token in [&owner, &member] {
        let device_key = PrivateKey::generate(&X25519).unwrap();
        let web_key = PrivateKey::generate(&ECDH_P256).unwrap();
        let reg = json!({
            "provider": "unifiedpush",
            "token": endpoint,
            "publicKey": B64.encode(device_key.compute_public_key().unwrap().as_ref()),
            "webPush": { "p256dh": B64.encode(web_key.compute_public_key().unwrap().as_ref()), "auth": B64.encode([7u8; 16]) },
        });
        assert_eq!(
            h.status(Method::PUT, "/v1/devices/current/push", token, Some(reg)).await.0,
            StatusCode::NO_CONTENT
        );
    }
    let client = camstead_hub::push::PushClient::new(
        None,
        Arc::clone(&h.state.identity),
        Arc::clone(&h.state.store),
        Arc::clone(&h.state.clock),
    )
    .unwrap();
    let camera: Camera = serde_json::from_str(include_str!("../../../../contracts/fixtures/hub/camera.json")).unwrap();
    let event = |camera: &str, kind: Detection| {
        let WsMessage::Event { mut event, .. } = event_on(camera) else {
            unreachable!()
        };
        event.kind = kind;
        event
    };
    assert_eq!(
        client.send(&camera, &event(&front, Detection::Person)).await.unwrap(),
        1,
        "the member is asleep"
    );
    // Pets: the owner turned them off, the member is asleep.
    assert_eq!(client.send(&camera, &event(&front, Detection::Pet)).await.unwrap(), 0);
    assert_eq!(client.send(&camera, &event(&garage, Detection::Person)).await.unwrap(), 0);
    // Tuesday 07:00 in Paris: the member is awake.
    clock.set(utc("2026-10-13T05:00:00Z"));
    assert_eq!(client.send(&camera, &event(&front, Detection::Person)).await.unwrap(), 2);
    assert_eq!(client.send(&camera, &event(&garage, Detection::Person)).await.unwrap(), 1);
    assert_eq!(seen.lock().unwrap().len(), 4);
}

/// A pairing request's Body, as the app builds it.
fn pair_body(key: &aws_lc_rs::signature::Ed25519KeyPair, code: &str, session: &str, token_hash: &str) -> Value {
    use aws_lc_rs::signature::KeyPair;
    use base64::Engine;
    use sha2::Digest;
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let public = b64.encode(key.public_key().as_ref());
    let hmac_key = aws_lc_rs::hmac::Key::new(aws_lc_rs::hmac::HMAC_SHA256, &sha2::Sha256::digest(code.as_bytes()));
    let proof = aws_lc_rs::hmac::sign(
        &hmac_key,
        camstead_hub::remote::pair_message(session, &public, token_hash).as_bytes(),
    );
    json!({ "kind": "pair", "publicKey": public, "deviceName": "Pixel 9", "platform": "android",
            "tokenHash": token_hash, "proof": b64.encode(proof.as_ref()) })
}

/// A `connect` frame with `body`, signed by `key`, from "pair".
fn pair_frame(key: &aws_lc_rs::signature::Ed25519KeyPair, body: &Value, session: &str, sent_at: chrono::DateTime<chrono::Utc>) -> Value {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let body = b64.encode(body.to_string());
    let signature = b64.encode(key.sign(camstead_hub::remote::envelope_message(session, 1, &body).as_bytes()));
    json!({
        "type": "connect",
        "sessionId": session,
        "envelope": { "from": "pair", "seq": 1, "sentAt": ts(sent_at), "body": body, "signature": signature },
    })
}

/// A pairing request through the rendezvous, as the app sends it.
fn pair_connect(
    key: &aws_lc_rs::signature::Ed25519KeyPair,
    code: &str,
    session: &str,
    token_hash: &str,
    sent_at: chrono::DateTime<chrono::Utc>,
) -> Value {
    pair_frame(key, &pair_body(key, code, session, token_hash), session, sent_at)
}

fn new_key() -> aws_lc_rs::signature::Ed25519KeyPair {
    use aws_lc_rs::signature::Ed25519KeyPair;
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&aws_lc_rs::rand::SystemRandom::new()).unwrap();
    Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap()
}

/// The hub's signed answer: its body.
async fn answer(h: &Harness, rx: &mut tokio::sync::mpsc::Receiver<Value>, session: &str) -> Value {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let reply = rx.recv().await.unwrap();
    assert_eq!(
        (reply["type"].as_str(), reply["sessionId"].as_str()),
        (Some("signal"), Some(session))
    );
    let env = &reply["envelope"];
    assert_eq!(env["from"], h.state.identity.hub_id.as_str());
    aws_lc_rs::signature::UnparsedPublicKey::new(&aws_lc_rs::signature::ED25519, b64.decode(&h.state.identity.public_key).unwrap())
        .verify(
            camstead_hub::remote::envelope_message(session, 1, env["body"].as_str().unwrap()).as_bytes(),
            &b64.decode(env["signature"].as_str().unwrap()).unwrap(),
        )
        .expect("signed by the hub");
    serde_json::from_slice(&b64.decode(env["body"].as_str().unwrap()).unwrap()).unwrap()
}

#[tokio::test]
async fn invites_pair_through_the_rendezvous() {
    use sha2::Digest;
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let front = h.camera_at(&owner, "192.168.1.51").await;
    h.camera_at(&owner, "192.168.1.53").await;
    let code = h
        .invite_code(&owner, json!({ "role": "viewer", "scope": { "all": false, "cameras": [front] } }))
        .await;
    let key = new_key();
    let token = camstead_hub::pairing::random_secret();
    let token_hash = hex::encode(sha2::Sha256::digest(token.as_bytes()));
    let now = h.state.clock.now();
    let (tx, mut rx) = tokio::sync::mpsc::channel(4);
    let connect = |frame: Value| {
        let (state, tx) = (h.state.clone(), tx.clone());
        async move { camstead_hub::remote::handle_connect(&state, &frame, &tx).await }
    };

    // A wrong code: a signed refusal.
    let session = camstead_core::ids::new_id();
    connect(pair_connect(&key, "not-the-code", &session, &token_hash, now))
        .await
        .unwrap();
    assert_eq!(
        answer(&h, &mut rx, &session).await,
        json!({ "kind": "error", "code": "pairing_code_invalid" })
    );
    // Signed with another key, stale, or a bad token hash: no answer at all.
    let session = camstead_core::ids::new_id();
    let mut forged = pair_connect(&key, &code, &session, &token_hash, now);
    forged["envelope"]["signature"] = pair_connect(&new_key(), &code, &session, &token_hash, now)["envelope"]["signature"].clone();
    assert!(connect(forged).await.is_err());
    let stale = pair_connect(&key, &code, &session, &token_hash, now - chrono::Duration::minutes(2));
    assert!(connect(stale).await.is_err());
    assert!(connect(pair_connect(&key, &code, &session, "ABC", now)).await.is_err());
    assert!(rx.try_recv().is_err());
    // The rendezvous can't reuse a phone's proof for its own key.
    let other = new_key();
    let mut body = pair_body(&other, &code, &session, &token_hash);
    body["proof"] = pair_body(&key, &code, &session, &token_hash)["proof"].clone();
    connect(pair_frame(&other, &body, &session, now)).await.unwrap();
    assert_eq!(answer(&h, &mut rx, &session).await["code"], "pairing_code_invalid");

    // The right code: paired with the invite's role and scope.
    let session = camstead_core::ids::new_id();
    let frame = pair_connect(&key, &code, &session, &token_hash, now);
    connect(frame.clone()).await.unwrap();
    let paired = answer(&h, &mut rx, &session).await;
    assert_eq!((paired["kind"].as_str(), paired["role"].as_str()), (Some("paired"), Some("viewer")));
    assert_eq!(paired["hub"]["id"], h.state.identity.hub_id.as_str());
    let device_id = paired["deviceId"].as_str().unwrap();
    let device = h.state.store.device(device_id).unwrap().unwrap();
    {
        use aws_lc_rs::signature::KeyPair;
        use base64::Engine;
        let public = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(key.public_key().as_ref());
        assert_eq!((device.name.as_str(), device.public_key), ("Pixel 9", Some(public)));
    }
    assert_eq!(
        h.ids(&token, "/v1/cameras", "cameras").await,
        [front.as_str()],
        "the phone's own token works"
    );
    let (_, audit, _) = h.call(Method::GET, "/v1/audit?limit=1", Some(&owner), None).await;
    assert_eq!(
        (audit["entries"][0]["action"].as_str(), audit["entries"][0]["detail"].as_str()),
        (Some("paired"), Some("viewer"))
    );

    // The code is used up: the same request again is refused.
    connect(frame).await.unwrap();
    assert_eq!(answer(&h, &mut rx, &session).await["code"], "pairing_code_invalid");

    // At most 10 attempts a minute (7 so far).
    for _ in 0..3 {
        let session = camstead_core::ids::new_id();
        connect(pair_connect(&key, "nope", &session, &token_hash, now)).await.unwrap();
        assert_eq!(answer(&h, &mut rx, &session).await["code"], "pairing_code_invalid");
    }
    let session = camstead_core::ids::new_id();
    connect(pair_connect(&key, &code, &session, &token_hash, now)).await.unwrap();
    assert_eq!(
        answer(&h, &mut rx, &session).await,
        json!({ "kind": "error", "code": "rate_limited" })
    );
}

// ---------------------------------------------------------------- free relay allowance (ADR 0015)

fn hub_fixture(name: &str) -> Value {
    let path = format!("{}/../../../contracts/fixtures/hub/{name}", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// A fixture `IceConfig` with another expiry.
fn relay_answer(name: &str, expires_at: &str) -> Value {
    let mut v = hub_fixture(name);
    v["expiresAt"] = json!(expires_at);
    v
}

/// A stand-in Camstead cloud relay (`contracts/relay.md`): checks the hub's
/// signature on `POST /v1/relay/ice` and answers what the test sets.
#[derive(Clone)]
struct FakeRelay {
    url: String,
    answer: Arc<Mutex<(StatusCode, Value)>>,
    /// Device ids of the signed requests, in order.
    asked: Arc<Mutex<Vec<String>>>,
    /// The hub's id and public key, once it's started.
    hub: Arc<Mutex<Option<(String, String)>>>,
}

impl FakeRelay {
    async fn start() -> Self {
        let relay = FakeRelay {
            url: String::new(),
            answer: Arc::new(Mutex::new((StatusCode::NOT_FOUND, Value::Null))),
            asked: Arc::default(),
            hub: Arc::default(),
        };
        let r = relay.clone();
        let app = axum::Router::new().route(
            "/v1/relay/ice",
            axum::routing::post(move |headers: axum::http::HeaderMap, body: axum::body::Bytes| {
                let r = r.clone();
                async move {
                    use base64::Engine;
                    let header = |k: &str| headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
                    let hub = r.hub.lock().unwrap().clone();
                    let signed = hub.is_some_and(|(id, key)| {
                        let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
                        let input = camstead_hub::push::signing_input(&header("X-Camstead-Timestamp"), &body);
                        header("X-Camstead-Hub") == id
                            && aws_lc_rs::signature::UnparsedPublicKey::new(&aws_lc_rs::signature::ED25519, b64.decode(key).unwrap())
                                .verify(input.as_bytes(), &b64.decode(header("X-Camstead-Signature")).unwrap_or_default())
                                .is_ok()
                    });
                    if !signed {
                        return (
                            StatusCode::UNAUTHORIZED,
                            axum::Json(json!({ "error": { "code": "bad_signature", "message": "bad signature" } })),
                        );
                    }
                    let req: RelayIceRequest = serde_json::from_slice(&body).unwrap();
                    r.asked.lock().unwrap().push(req.device_id);
                    let (status, answer) = r.answer.lock().unwrap().clone();
                    (status, axum::Json(answer))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        FakeRelay { url, ..relay }
    }

    fn answer(&self, status: StatusCode, body: Value) {
        *self.answer.lock().unwrap() = (status, body);
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }

    /// Know the hub's key, as the rendezvous registered it.
    fn knows(&self, h: &Harness) {
        *self.hub.lock().unwrap() = Some((h.state.identity.hub_id.clone(), h.state.identity.public_key.clone()));
    }
}

/// A hub whose "Camstead cloud" is `relay`.
async fn relay_harness(clock: Arc<FakeClock>, relay: &FakeRelay, stun: &[&str]) -> Harness {
    let (url, stun): (String, Vec<String>) = (relay.url.clone(), stun.iter().map(|s| s.to_string()).collect());
    let h = harness_with(clock, move |o| {
        o.hosted_cloud_url = url;
        o.stun_servers = stun;
    })
    .await;
    relay.knows(&h);
    h
}

async fn use_camstead_cloud(h: &Harness, owner: &str) {
    let (status, s, _) = h
        .call(Method::PUT, "/v1/hub/cloud", Some(owner), Some(json!({ "mode": "camstead" })))
        .await;
    assert_eq!(status, StatusCode::OK, "{s}");
}

#[tokio::test]
async fn ice_adds_the_clouds_relay_per_device_and_keeps_it() {
    let clock = Arc::new(FakeClock::new(utc("2026-10-09T12:00:00Z")));
    let relay = FakeRelay::start().await;
    let cloud = hub_fixture("ice_config_relay.json");
    relay.answer(StatusCode::OK, cloud.clone());
    let h = relay_harness(clock.clone(), &relay, &["stun.cloudflare.com:3478"]).await;
    let (owner, body) = h.pair("Owner").await;
    let owner_id = body["deviceId"].as_str().unwrap().to_string();
    let (member, body) = h.pair("Sam").await;
    let member_id = body["deviceId"].as_str().unwrap().to_string();
    let ice = |token: String| {
        let h = &h;
        async move {
            let (status, ice, _) = h.call(Method::GET, "/v1/ice", Some(&token), None).await;
            assert_eq!(status, StatusCode::OK, "{ice}");
            ice
        }
    };
    let own_stun = json!({ "urls": ["stun:stun.cloudflare.com:3478"] });

    // Home only: the hub's own STUN, nothing asked.
    let home = ice(owner.clone()).await;
    assert_eq!(home["iceServers"], json!([own_stun]));
    assert!(home.get("relay").is_none(), "{home}");
    assert!(relay.asked().is_empty());

    // Camstead cloud: its TURN for this device (its STUN is already
    // there), the earliest expiry and the home's allowance.
    use_camstead_cloud(&h, &owner).await;
    let first = ice(owner.clone()).await;
    assert_eq!(first["iceServers"], json!([own_stun, cloud["iceServers"][1]]));
    assert_eq!(first["expiresAt"], "2026-10-10T12:00:00.000Z");
    assert_eq!(first["relay"], cloud["relay"]);
    assert_eq!(relay.asked(), [owner_id.as_str()]);
    // Kept per device until an hour before they expire.
    assert_eq!(ice(owner.clone()).await, first);
    ice(member.clone()).await;
    assert_eq!(relay.asked(), [owner_id.as_str(), member_id.as_str()]);
    clock.set(utc("2026-10-10T10:59:00Z"));
    assert_eq!(ice(owner.clone()).await, first);
    assert_eq!(relay.asked().len(), 2);
    clock.set(utc("2026-10-10T11:00:00Z"));
    relay.answer(StatusCode::OK, relay_answer("ice_config_relay.json", "2026-10-11T11:00:00.000Z"));
    assert_eq!(ice(owner.clone()).await["expiresAt"], "2026-10-11T11:00:00.000Z");
    assert_eq!(relay.asked().len(), 3);

    // The cloud fails: what's left of the last credentials, the last known
    // status, and no new attempt for a minute.
    relay.answer(StatusCode::INTERNAL_SERVER_ERROR, json!({}));
    let kept = ice(member.clone()).await;
    assert_eq!(relay.asked().len(), 4);
    assert_eq!(kept["iceServers"][1], cloud["iceServers"][1]);
    assert_eq!(kept["expiresAt"], "2026-10-10T12:00:00.000Z");
    assert_eq!(kept["relay"], cloud["relay"]);
    assert_eq!(ice(member.clone()).await, kept);
    assert_eq!(relay.asked().len(), 4);
    // Expired and still failing: the hub's own servers and the last status.
    clock.set(utc("2026-10-10T12:00:00Z"));
    let own = ice(member.clone()).await;
    assert_eq!(relay.asked().len(), 5);
    assert_eq!(own["iceServers"], json!([own_stun]));
    assert_eq!(own["expiresAt"], "2026-10-17T12:00:00.000Z");
    assert_eq!(own["relay"], cloud["relay"]);
    // The owner's are still good.
    assert_eq!(ice(owner.clone()).await["expiresAt"], "2026-10-11T11:00:00.000Z");
    assert_eq!(relay.asked().len(), 5);

    // Home only again: nothing from the cloud.
    h.call(Method::PUT, "/v1/hub/cloud", Some(&owner), Some(json!({ "mode": "off" })))
        .await;
    let off = ice(owner.clone()).await;
    assert_eq!(off["iceServers"], json!([own_stun]));
    assert!(off.get("relay").is_none(), "{off}");
    assert_eq!(relay.asked().len(), 5);
}

#[tokio::test]
async fn a_helper_without_a_relay_is_asked_again_an_hour_later() {
    let clock = Arc::new(FakeClock::new(utc("2026-10-09T12:00:00Z")));
    let relay = FakeRelay::start().await;
    relay.answer(
        StatusCode::NOT_FOUND,
        json!({ "error": { "code": "not_found", "message": "no relay" } }),
    );
    let h = harness_with(clock.clone(), |_| {}).await;
    relay.knows(&h);
    let (owner, _) = h.pair("Owner").await;
    h.call(
        Method::PUT,
        "/v1/hub/cloud",
        Some(&owner),
        Some(json!({ "mode": "custom", "url": relay.url })),
    )
    .await;
    for _ in 0..2 {
        let (_, ice, _) = h.call(Method::GET, "/v1/ice", Some(&owner), None).await;
        assert_eq!(ice["iceServers"], json!([]));
        assert!(ice.get("relay").is_none(), "{ice}");
    }
    assert_eq!(relay.asked().len(), 1, "a 404 is remembered");
    clock.advance(chrono::Duration::minutes(59));
    h.call(Method::GET, "/v1/ice", Some(&owner), None).await;
    assert_eq!(relay.asked().len(), 1);
    // The helper got a relay since.
    relay.answer(StatusCode::OK, relay_answer("ice_config_relay.json", "2026-10-10T14:00:00.000Z"));
    clock.advance(chrono::Duration::minutes(2));
    let (_, ice, _) = h.call(Method::GET, "/v1/ice", Some(&owner), None).await;
    assert_eq!(relay.asked().len(), 2);
    assert_eq!(ice["relay"]["state"], "warning");
    assert_eq!(ice["iceServers"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn a_hub_with_its_own_turn_never_uses_the_relay() {
    let clock = Arc::new(FakeClock::new(utc("2026-10-09T12:00:00Z")));
    let relay = FakeRelay::start().await;
    relay.answer(StatusCode::OK, hub_fixture("ice_config_limited.json"));
    let url = relay.url.clone();
    let h = harness_with(clock, move |o| {
        o.hosted_cloud_url = url;
        o.turn = Some(Turn {
            urls: vec!["turn.example.net:3478".into()],
            secret: "s3cret".into(),
        });
    })
    .await;
    relay.knows(&h);
    let (owner, _) = h.pair("Owner").await;
    use_camstead_cloud(&h, &owner).await;
    let (_, ice, _) = h.call(Method::GET, "/v1/ice", Some(&owner), None).await;
    assert_eq!(ice["iceServers"][0]["urls"][0], "turn:turn.example.net:3478?transport=udp");
    assert!(ice.get("relay").is_none(), "{ice}");
    assert!(relay.asked().is_empty());
}

/// Pair a phone with its own key through an invite made by `by`:
/// (token, device id, key).
async fn invite_with_key(h: &Harness, by: &str, invite: Value, name: &str) -> (String, String, aws_lc_rs::signature::Ed25519KeyPair) {
    use aws_lc_rs::signature::KeyPair;
    use base64::Engine;
    let key = new_key();
    let public = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(key.public_key().as_ref());
    let code = h.invite_code(by, invite).await;
    let (status, body, _) = h
        .call(
            Method::POST,
            "/v1/pair",
            None,
            Some(json!({ "code": code, "deviceName": name, "platform": "ios", "publicKey": public })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    (
        body["token"].as_str().unwrap().into(),
        body["deviceId"].as_str().unwrap().into(),
        key,
    )
}

#[tokio::test]
async fn ice_through_the_rendezvous_for_members_viewers_and_guests() {
    // 2026-10-09 is a Friday.
    let clock = Arc::new(FakeClock::new(utc("2026-10-09T12:00:00Z")));
    let relay = FakeRelay::start().await;
    let cloud = hub_fixture("ice_config_relay.json");
    relay.answer(StatusCode::OK, cloud.clone());
    let h = relay_harness(clock.clone(), &relay, &[]).await;
    let (owner, _, _) = pair_with_key(&h, "Owner").await;
    use_camstead_cloud(&h, &owner).await;
    let (member, member_id, member_key) = pair_with_key(&h, "Sam").await;
    let (viewer, viewer_id, viewer_key) = invite_with_key(&h, &owner, json!({ "role": "viewer" }), "Mum").await;
    let hours = json!({ "until": "2026-10-20T00:00:00.000Z",
        "hours": { "days": ["mon", "tue", "wed", "thu", "fri"], "start": "09:00", "end": "17:00", "timeZone": "UTC" } });
    let (_, guest_id, guest_key) = invite_with_key(&h, &owner, json!({ "role": "guest", "guest": hours }), "Walker").await;
    let (tx, mut rx) = tokio::sync::mpsc::channel(4);
    let ask = |key: &aws_lc_rs::signature::Ed25519KeyPair, id: &str, session: &str| {
        signed_connect(key, id, session, json!({ "kind": "ice" }), clock.now())
    };

    // Members, viewers and guests in their hours get what `/v1/ice` gives.
    for (token, id, key) in [
        (Some(&member), &member_id, &member_key),
        (Some(&viewer), &viewer_id, &viewer_key),
        (None, &guest_id, &guest_key),
    ] {
        let session = camstead_core::ids::new_id();
        camstead_hub::remote::handle_connect(&h.state, &ask(key, id, &session), &tx)
            .await
            .unwrap();
        let mut reply = answer(&h, &mut rx, &session).await;
        assert_eq!(reply["kind"], "ice", "{reply}");
        assert_eq!(reply["iceServers"], cloud["iceServers"]);
        assert_eq!(reply["relay"], cloud["relay"]);
        if let Some(token) = token {
            reply.as_object_mut().unwrap().remove("kind");
            let (_, ice, _) = h.call(Method::GET, "/v1/ice", Some(token), None).await;
            assert_eq!(reply, ice, "the same answer as GET /v1/ice");
        }
    }
    assert_eq!(relay.asked(), [member_id.as_str(), viewer_id.as_str(), guest_id.as_str()]);
    assert_eq!(h.state.engine.viewer_count().await, 0, "no WebRTC session for it");

    // A replayed request, a forged one, or one from no paired device: no answer.
    let session = camstead_core::ids::new_id();
    let frame = ask(&member_key, &member_id, &session);
    camstead_hub::remote::handle_connect(&h.state, &frame, &tx).await.unwrap();
    answer(&h, &mut rx, &session).await;
    assert!(camstead_hub::remote::handle_connect(&h.state, &frame, &tx).await.is_err());
    let forged = ask(&viewer_key, &member_id, &camstead_core::ids::new_id());
    assert!(camstead_hub::remote::handle_connect(&h.state, &forged, &tx).await.is_err());
    let stranger = ask(&new_key(), &camstead_core::ids::new_id(), &camstead_core::ids::new_id());
    assert!(camstead_hub::remote::handle_connect(&h.state, &stranger, &tx).await.is_err());
    assert!(rx.try_recv().is_err());

    // A guest outside their hours gets the error, as the API says it.
    clock.set(utc("2026-10-09T18:00:00Z"));
    let session = camstead_core::ids::new_id();
    camstead_hub::remote::handle_connect(&h.state, &ask(&guest_key, &guest_id, &session), &tx)
        .await
        .unwrap();
    assert_eq!(
        answer(&h, &mut rx, &session).await,
        json!({ "kind": "error", "code": "outside_hours" })
    );
    assert_eq!(relay.asked().len(), 3, "kept per device, nothing asked for the guest");
}

/// A phone's remote session, played with str0m over loopback: hub API
/// requests through the `api` data channel (`signaling.md`). With
/// `relayed`, its one candidate is announced as `typ relay`, as when only
/// its TURN relay gets through.
struct Phone {
    session: String,
    requests: tokio::sync::mpsc::Sender<Value>,
    responses: tokio::sync::mpsc::Receiver<(u64, u16, Vec<u8>)>,
    next: u64,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Phone {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Phone {
    async fn connect(h: &Harness, key: &aws_lc_rs::signature::Ed25519KeyPair, device_id: &str, relayed: bool) -> Phone {
        use base64::Engine;
        use std::time::Instant;
        use str0m::change::SdpAnswer;
        use str0m::net::{Protocol, Receive};
        use str0m::{Candidate, Event as RtcEvent, Input, Output, RtcConfig};

        let socket = camstead_udp::bind("127.0.0.1:0").await.unwrap();
        let local = socket.local_addr().unwrap();
        let mut rtc = RtcConfig::new().build(Instant::now());
        rtc.add_local_candidate(Candidate::host(local, "udp").unwrap());
        let mut change = rtc.sdp_api();
        let cid = change.add_channel(camstead_media::API_CHANNEL.into());
        let (offer, pending) = change.apply().unwrap();
        let mut sdp = offer.to_sdp_string();
        if relayed {
            assert!(sdp.contains(" typ host"), "{sdp}");
            sdp = sdp.replace(" typ host", " typ relay raddr 0.0.0.0 rport 0");
        }
        let session = camstead_core::ids::new_id();
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let frame = signed_connect(
            key,
            device_id,
            &session,
            json!({ "kind": "offer", "sdp": sdp }),
            h.state.clock.now(),
        );
        camstead_hub::remote::handle_connect(&h.state, &frame, &tx).await.unwrap();
        let reply = answer(h, &mut rx, &session).await;
        rtc.sdp_api()
            .accept_answer(pending, SdpAnswer::from_sdp_string(reply["sdp"].as_str().unwrap()).unwrap())
            .unwrap();

        let (req_tx, mut req_rx) = tokio::sync::mpsc::channel::<Value>(8);
        let (resp_tx, resp_rx) = tokio::sync::mpsc::channel(8);
        let (open_tx, open_rx) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(async move {
            let mut open = Some(open_tx);
            let mut parts: std::collections::HashMap<u64, Vec<Vec<u8>>> = Default::default();
            let mut buf = vec![0u8; 2048];
            loop {
                let timeout = loop {
                    match rtc.poll_output() {
                        Ok(Output::Timeout(t)) => break t,
                        Ok(Output::Transmit(t)) => {
                            let _ = socket.try_send_to(&t.contents, t.destination);
                        }
                        Ok(Output::Event(RtcEvent::ChannelOpen(id, _))) if id == cid => {
                            if let Some(tx) = open.take() {
                                let _ = tx.send(());
                            }
                        }
                        Ok(Output::Event(RtcEvent::ChannelData(d))) => {
                            let v: Value = serde_json::from_slice(&d.data).unwrap();
                            let id = v["id"].as_u64().unwrap();
                            let got = parts.entry(id).or_default();
                            got.push(
                                base64::engine::general_purpose::STANDARD
                                    .decode(v["data"].as_str().unwrap())
                                    .unwrap(),
                            );
                            if got.len() == v["parts"].as_u64().unwrap() as usize {
                                let bytes = parts.remove(&id).unwrap().concat();
                                let _ = resp_tx.send((id, v["status"].as_u64().unwrap() as u16, bytes)).await;
                            }
                        }
                        Ok(Output::Event(_)) => {}
                        Err(_) => return,
                    }
                };
                let wait = timeout.saturating_duration_since(Instant::now());
                tokio::select! {
                    got = socket.recv_from(&mut buf) => if let Ok((n, source)) = got {
                        let _ = rtc.handle_input(Input::Receive(
                            Instant::now(),
                            Receive { proto: Protocol::Udp, source, destination: local, contents: buf[..n].try_into().unwrap() },
                        ));
                    },
                    Some(req) = req_rx.recv() => {
                        if let Some(mut c) = rtc.channel(cid) {
                            c.write(false, req.to_string().as_bytes()).unwrap();
                        }
                    }
                    _ = tokio::time::sleep(wait) => {
                        let _ = rtc.handle_input(Input::Timeout(Instant::now()));
                    }
                }
            }
        });
        tokio::time::timeout(Duration::from_secs(10), open_rx)
            .await
            .expect("the api channel opens")
            .unwrap();
        Phone {
            session,
            requests: req_tx,
            responses: resp_rx,
            next: 0,
            task,
        }
    }

    /// A request through the data channel: (status, JSON body or Null).
    async fn call(&mut self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        self.next += 1;
        let id = self.next;
        self.requests
            .send(json!({ "id": id, "method": method, "path": path, "body": body }))
            .await
            .unwrap();
        let (got, status, bytes) = tokio::time::timeout(Duration::from_secs(10), self.responses.recv())
            .await
            .expect("an answer")
            .unwrap();
        assert_eq!(got, id);
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    /// A GET through the data channel with the frame's `range` (2026-10-17):
    /// (status, body bytes).
    async fn fetch(&mut self, path: &str, range: &str) -> (u16, Vec<u8>) {
        self.next += 1;
        let id = self.next;
        self.requests
            .send(json!({ "id": id, "method": "GET", "path": path, "body": null, "range": range }))
            .await
            .unwrap();
        let (got, status, bytes) = tokio::time::timeout(Duration::from_secs(10), self.responses.recv())
            .await
            .expect("an answer")
            .unwrap();
        assert_eq!(got, id);
        (status, bytes)
    }
}

#[tokio::test]
async fn relayed_video_waits_at_the_limit_and_the_rest_keeps_working() {
    use base64::Engine;
    let clock = Arc::new(FakeClock::new(utc("2026-10-09T12:00:00Z")));
    let relay = FakeRelay::start().await;
    relay.answer(StatusCode::OK, hub_fixture("ice_config_limited.json"));
    let h = relay_harness(clock.clone(), &relay, &[]).await;
    let (owner, owner_id, key) = pair_with_key(&h, "Owner").await;
    use_camstead_cloud(&h, &owner).await;
    let camera = h.add_camera(&owner).await;
    let cam = camera["id"].as_str().unwrap().to_string();
    eventually("online", || status_of(&h, &cam) == CameraStatus::Online).await;
    let clip = plant_clip(&h, false, false);
    let event = camstead_core::ids::new_id();
    h.state
        .store
        .insert_event(&camstead_store::EventRecord {
            id: event.clone(),
            camera_id: cam.clone(),
            kind: Detection::Person,
            started_at: clock.now(),
            ended_at: None,
            has_snapshot: false,
            clip_id: Some(clip.clone()),
        })
        .unwrap();
    let rid = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode("Mp4Record/2026-10-08/Rec_summer.mp4");
    let live = json!({ "stream": "sub", "sdp": video_offer() });
    let videos = [
        ("POST", format!("/v1/cameras/{cam}/live"), Some(live.clone())),
        ("GET", format!("/v1/clips/{clip}"), None),
        ("GET", format!("/v1/events/{event}/clip"), None),
        ("GET", format!("/v1/cameras/{cam}/recordings/{rid}"), None),
    ];

    // A phone that only gets through its TURN relay.
    let mut relayed = Phone::connect(&h, &key, &owner_id, true).await;
    eventually("relayed", || h.state.engine.remote_relayed(&relayed.session)).await;
    for (method, path, body) in &videos {
        let (status, err) = relayed.call(method, path, body.clone()).await;
        assert_eq!(status, 409, "{path}: {err}");
        assert_eq!(err, hub_fixture("error_relay_limit.json"), "{path}");
    }
    assert_eq!(relay.asked(), [owner_id.as_str()], "asked once, then kept");
    // Controls, snapshots, events and the rest keep working.
    for path in [
        format!("/v1/cameras/{cam}/snapshot"),
        format!("/v1/clips/{clip}/meta"),
        format!("/v1/clips/{clip}/thumbnail"),
        "/v1/events".to_string(),
        "/v1/cameras".to_string(),
    ] {
        assert_eq!(relayed.call("GET", &path, None).await.0, 200, "{path}");
    }
    assert_eq!(
        relayed
            .call("POST", &format!("/v1/cameras/{cam}/ptz"), Some(json!({ "action": "stop" })))
            .await
            .0,
        204
    );

    // Peer to peer, or at home over HTTPS: no limit.
    let mut direct = Phone::connect(&h, &key, &owner_id, false).await;
    assert!(!h.state.engine.remote_relayed(&direct.session));
    for (method, path, body) in &videos {
        let (status, body) = direct.call(method, path, body.clone()).await;
        assert_eq!(status, 200, "{path}: {body}");
    }
    let (status, _, _) = h.call(Method::GET, &format!("/v1/clips/{clip}"), Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK);

    // More relay since (a purchase): while the status blocks video it is
    // asked again once it's a minute old, not the usual 5, and video flows
    // again.
    relay.answer(StatusCode::OK, relay_answer("ice_config_relay.json", "2026-10-10T12:05:00.000Z"));
    clock.advance(chrono::Duration::seconds(59));
    assert_eq!(relayed.call("GET", &format!("/v1/clips/{clip}"), None).await.0, 409);
    assert_eq!(relay.asked().len(), 1);
    clock.advance(chrono::Duration::seconds(1));
    let (status, _) = relayed.call("GET", &format!("/v1/clips/{clip}"), None).await;
    assert_eq!(status, 200);
    assert_eq!(relay.asked().len(), 2);
    // An unblocked status holds for the usual 5 minutes.
    clock.advance(chrono::Duration::seconds(299));
    assert_eq!(relayed.call("GET", &format!("/v1/clips/{clip}"), None).await.0, 200);
    assert_eq!(relay.asked().len(), 2);

    // Free relay paused for everyone: refused again, naming when it resets.
    let mut paused = hub_fixture("ice_config_limited.json");
    paused["relay"]["state"] = json!("paused");
    relay.answer(StatusCode::OK, paused);
    clock.advance(chrono::Duration::seconds(300));
    let (status, err) = relayed.call("POST", &format!("/v1/cameras/{cam}/live"), Some(live)).await;
    assert_eq!((status, err["error"]["code"].as_str()), (409, Some("relay_limit")));
    assert_eq!(err["error"]["message"], "free relay is paused until 2026-11-01T00:00:00.000Z");
}

// ---------------------------------------------------------------- cloud alerts

/// Camstead cloud's alert channels (`contracts/alerts.md`), as the hub uses
/// them: opened, changed and closed, with what it was told.
/// Channel id, the key it came with, and the body.
type AlertChanges = Arc<Mutex<Vec<(String, Option<String>, Value)>>>;
/// Channel id and the key it came with.
type AlertCloses = Arc<Mutex<Vec<(String, Option<String>)>>>;

#[derive(Clone, Default)]
struct FakeAlertCloud {
    url: String,
    opened: Arc<Mutex<Vec<Value>>>,
    changed: AlertChanges,
    closed: AlertCloses,
    /// The cloud forgot every channel (answers 404 to changes).
    forgot: Arc<Mutex<bool>>,
}

impl FakeAlertCloud {
    async fn start() -> Self {
        let cloud = Self::default();
        let (o, c, d) = (cloud.clone(), cloud.clone(), cloud.clone());
        let bearer = |h: &axum::http::HeaderMap| {
            h.get("authorization")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.strip_prefix("Bearer "))
                .map(str::to_string)
        };
        let app = axum::Router::new()
            .route(
                "/v1/alerts/channels",
                axum::routing::post(move |axum::Json(body): axum::Json<Value>| {
                    let o = o.clone();
                    async move {
                        let mut opened = o.opened.lock().unwrap();
                        opened.push(body);
                        let n = opened.len();
                        (
                            StatusCode::CREATED,
                            axum::Json(
                                json!({"id": format!("ch{n}"), "path": format!("/v1/alerts/in/ch{n}/secret{n}"), "key": format!("key{n}")}),
                            ),
                        )
                    }
                }),
            )
            .route(
                "/v1/alerts/channels/{id}",
                axum::routing::put(
                    move |axum::extract::Path(id): axum::extract::Path<String>,
                          headers: axum::http::HeaderMap,
                          axum::Json(body): axum::Json<Value>| {
                        let c = c.clone();
                        async move {
                            if *c.forgot.lock().unwrap() {
                                return StatusCode::NOT_FOUND;
                            }
                            c.changed.lock().unwrap().push((id, bearer(&headers), body));
                            StatusCode::NO_CONTENT
                        }
                    },
                )
                .delete(
                    move |axum::extract::Path(id): axum::extract::Path<String>, headers: axum::http::HeaderMap| {
                        let d = d.clone();
                        async move {
                            d.closed.lock().unwrap().push((id, bearer(&headers)));
                            StatusCode::NO_CONTENT
                        }
                    },
                ),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        FakeAlertCloud { url, ..cloud }
    }
}

/// The hub inside the app with Camstead cloud at `cloud`: an owner phone
/// registered for push and one camera.
async fn alerts_harness(cloud: &FakeAlertCloud) -> (Harness, String, String) {
    alerts_harness_at(cloud, Arc::new(SystemClock)).await
}

async fn alerts_harness_at(cloud: &FakeAlertCloud, clock: Arc<dyn Clock>) -> (Harness, String, String) {
    let url = cloud.url.clone();
    let h = harness_with(clock, move |o| {
        o.hosted_cloud_url = url;
        o.no_cloud = true;
    })
    .await;
    let (owner, _) = h.pair("Pixel").await;
    let key = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";
    let (status, _, _) = h
        .call(
            Method::PUT,
            "/v1/devices/current/push",
            Some(&owner),
            Some(json!({"provider": "fcm", "token": "fcm-1", "publicKey": key})),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let cam = h.add_camera(&owner).await["id"].as_str().unwrap().to_string();
    (h, owner, cam)
}

#[tokio::test]
async fn cloud_alerts_follow_away_mode_and_the_phones() {
    let cloud = FakeAlertCloud::start().await;
    let (h, owner, cam) = alerts_harness(&cloud).await;
    let cam_url = format!("{}/v1/alerts/in/ch1/secret1", cloud.url);
    // The camera already pushes (to the Reolink app): left on throughout.
    h.calls.lock().unwrap().push_on = true;

    // Off by default; only the owner switches it.
    let (_, off, _) = h.call(Method::GET, "/v1/alerts/cloud", Some(&owner), None).await;
    assert_eq!(off, json!({"enabled": false, "cameras": []}));

    // On, at home: the channel opens (the camera's own name, the phone), the
    // camera stays quiet.
    let (status, on, _) = h
        .call(Method::PUT, "/v1/alerts/cloud", Some(&owner), Some(json!({"enabled": true})))
        .await;
    assert_eq!(status, StatusCode::OK, "{on}");
    assert_eq!(on, json!({"enabled": true, "cameras": [{"cameraId": cam, "state": "home"}]}));
    let opened = cloud.opened.lock().unwrap().clone();
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0]["hubId"], h.state.identity.hub_id.as_str());
    assert_eq!(opened[0]["cameraId"], cam.as_str());
    assert_eq!(opened[0]["cameraName"], "Front Door");
    assert_eq!(opened[0]["targets"][0]["token"], "fcm-1");
    assert_eq!(h.calls.lock().unwrap().webhook, None);

    // Away: the camera posts to its channel, after its test reached it.
    h.call(Method::PUT, "/v1/mode", Some(&owner), Some(json!({"mode": "away"}))).await;
    eventually("the camera's webhook is set", || {
        h.calls.lock().unwrap().webhook.as_deref() == Some(cam_url.as_str())
    })
    .await;
    assert_eq!(h.calls.lock().unwrap().webhook_tests, vec![cam_url.clone()]);
    eventually("armed", || h.state.cloud_alerts.status().cameras[0].state == CloudAlertState::Armed).await;

    // A new push address: the cloud is told, with the channel's key.
    h.call(
        Method::PUT,
        "/v1/devices/current/push",
        Some(&owner),
        Some(json!({"provider": "fcm", "token": "fcm-2", "publicKey": "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8"})),
    )
    .await;
    eventually("the cloud has the new token", || !cloud.changed.lock().unwrap().is_empty()).await;
    let (id, key, body) = cloud.changed.lock().unwrap()[0].clone();
    assert_eq!((id.as_str(), key.as_deref()), ("ch1", Some("key1")));
    assert_eq!(body["targets"][0]["token"], "fcm-2");

    // Home again: quiet.
    h.call(Method::PUT, "/v1/mode", Some(&owner), Some(json!({"mode": "home"}))).await;
    eventually("the webhook is cleared", || h.calls.lock().unwrap().webhook.is_none()).await;
    assert!(h.calls.lock().unwrap().push_on, "push was on before: still on");

    // Off: the channel closes.
    let (_, off, _) = h
        .call(Method::PUT, "/v1/alerts/cloud", Some(&owner), Some(json!({"enabled": false})))
        .await;
    assert_eq!(off, json!({"enabled": false, "cameras": []}));
    assert_eq!(
        cloud.closed.lock().unwrap().clone(),
        vec![("ch1".to_string(), Some("key1".to_string()))]
    );
}

#[tokio::test]
async fn cloud_alerts_without_a_phone_or_a_reachable_address() {
    let cloud = FakeAlertCloud::start().await;
    let (h, owner, cam) = alerts_harness(&cloud).await;
    h.call(Method::PUT, "/v1/mode", Some(&owner), Some(json!({"mode": "away"}))).await;

    // The camera's test didn't reach the cloud: failed, tried again later.
    h.calls.lock().unwrap().webhook_test_fails = true;
    let (_, on, _) = h
        .call(Method::PUT, "/v1/alerts/cloud", Some(&owner), Some(json!({"enabled": true})))
        .await;
    assert_eq!(on["cameras"][0]["state"], "failed");
    h.calls.lock().unwrap().webhook_test_fails = false;
    h.state.cloud_alerts.sync().await;
    assert_eq!(h.state.cloud_alerts.status().cameras[0].state, CloudAlertState::Armed);
    assert!(h.calls.lock().unwrap().push_on, "the webhook needs the camera's push");

    // No phone can take a push any more: nothing to send to.
    h.call(Method::PUT, "/v1/devices/current/push", Some(&owner), Some(json!({}))).await;
    h.state.cloud_alerts.sync().await;
    assert_eq!(h.state.cloud_alerts.status().cameras[0].state, CloudAlertState::NoPhone);
    assert_eq!(h.calls.lock().unwrap().webhook, None, "the camera stops posting");
    assert!(
        !h.calls.lock().unwrap().push_on,
        "push was off before arming (and its retry): off again"
    );

    // Removing the camera clears its webhook first and closes its channel.
    h.call(
        Method::PUT,
        "/v1/devices/current/push",
        Some(&owner),
        Some(json!({"provider": "fcm", "token": "fcm-3", "publicKey": "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8"})),
    )
    .await;
    h.state.cloud_alerts.sync().await;
    assert!(h.calls.lock().unwrap().webhook.is_some());
    let (status, _, _) = h.call(Method::DELETE, &format!("/v1/cameras/{cam}"), Some(&owner), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(h.calls.lock().unwrap().webhook, None);
    assert!(!h.calls.lock().unwrap().push_on);
    assert_eq!(cloud.closed.lock().unwrap().len(), 1);
    assert!(h.state.cloud_alerts.status().cameras.is_empty());
}

#[tokio::test]
async fn cloud_alerts_reopen_a_channel_the_cloud_forgot_and_are_the_owners() {
    let cloud = FakeAlertCloud::start().await;
    let (h, owner, _cam) = alerts_harness(&cloud).await;
    h.call(Method::PUT, "/v1/alerts/cloud", Some(&owner), Some(json!({"enabled": true})))
        .await;
    *cloud.forgot.lock().unwrap() = true;
    h.call(
        Method::PATCH,
        &format!("/v1/cameras/{_cam}"),
        Some(&owner),
        Some(json!({"name": "Porch"})),
    )
    .await;
    h.state.cloud_alerts.sync().await;
    let opened = cloud.opened.lock().unwrap().clone();
    assert_eq!(opened.len(), 2, "a new channel for the renamed camera");
    assert_eq!(opened[1]["cameraName"], "Porch");

    // Admins read it; only the owner switches it.
    let (member, _) = h.pair("Other").await;
    let (status, _, _) = h
        .call(Method::PUT, "/v1/alerts/cloud", Some(&member), Some(json!({"enabled": false})))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

/// An unused channel expires at the cloud: one this hub has is told again
/// once a day, though nothing changed.
#[tokio::test]
async fn cloud_alerts_renew_their_channels_once_a_day() {
    let cloud = FakeAlertCloud::start().await;
    let clock = Arc::new(FakeClock::new(SystemClock.now()));
    let (h, owner, _cam) = alerts_harness_at(&cloud, clock.clone()).await;
    h.call(Method::PUT, "/v1/alerts/cloud", Some(&owner), Some(json!({"enabled": true})))
        .await;
    let told = || cloud.changed.lock().unwrap().len();
    h.state.cloud_alerts.sync().await;
    clock.advance(chrono::Duration::hours(23));
    h.state.cloud_alerts.sync().await;
    assert_eq!(told(), 0, "nothing changed");
    clock.advance(chrono::Duration::hours(1));
    h.state.cloud_alerts.sync().await;
    assert_eq!(told(), 1, "a day later, at home too");
    h.state.cloud_alerts.sync().await;
    assert_eq!(told(), 1);

    // The cloud closed it (the hub's account was deleted): asked at once, a
    // new one opens.
    *cloud.forgot.lock().unwrap() = true;
    h.state.cloud_alerts.recheck().await;
    eventually("a new channel", || cloud.opened.lock().unwrap().len() == 2).await;
}

#[tokio::test]
async fn cloud_alerts_carry_each_phones_rules_to_the_cloud() {
    let cloud = FakeAlertCloud::start().await;
    let (h, owner, cam) = alerts_harness(&cloud).await;
    h.call(Method::PUT, "/v1/alerts/cloud", Some(&owner), Some(json!({"enabled": true})))
        .await;
    h.call(Method::PUT, "/v1/mode", Some(&owner), Some(json!({"mode": "away"}))).await;
    eventually("armed", || h.state.cloud_alerts.status().cameras[0].state == CloudAlertState::Armed).await;

    // No motion, and quiet at night: the cloud applies them (no hub runs
    // when the camera posts).
    let nights =
        json!({ "days": ["mon", "tue", "wed", "thu", "fri", "sat", "sun"], "start": "22:00", "end": "07:00", "timeZone": "Europe/Paris" });
    let (status, _, _) = h
        .call(
            Method::PUT,
            "/v1/devices/current/notifications",
            Some(&owner),
            Some(json!({ "mutedKinds": ["motion"], "quietHours": nights })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    eventually("the cloud is told", || !cloud.changed.lock().unwrap().is_empty()).await;
    let (_, _, body) = cloud.changed.lock().unwrap()[0].clone();
    assert_eq!(body["targets"][0]["mutedKinds"], json!(["motion"]));
    assert_eq!(body["targets"][0]["quietHours"], nights);

    // Muting the camera: no phone left to tell, so the camera stops posting.
    h.call(
        Method::PUT,
        "/v1/devices/current/notifications",
        Some(&owner),
        Some(json!({ "mutedCameras": [cam] })),
    )
    .await;
    eventually("no phone", || {
        h.state.cloud_alerts.status().cameras[0].state == CloudAlertState::NoPhone
    })
    .await;
    assert_eq!(h.calls.lock().unwrap().webhook, None);
}

/// A helper that takes pushes (all sent) and alert pictures, checking the
/// hub's signature on pictures as Camstead cloud does.
#[derive(Clone, Default)]
struct FakeHelper {
    url: String,
    pushes: Arc<Mutex<Vec<Value>>>,
    /// (id, body) of each picture left with a good signature.
    pictures: Arc<Mutex<Vec<(String, Value)>>>,
}

impl FakeHelper {
    async fn start(hub_key: String) -> Self {
        let helper = FakeHelper::default();
        let (pushes, pictures) = (helper.pushes.clone(), helper.pictures.clone());
        let app = axum::Router::new()
            .route(
                "/v1/relay/push",
                axum::routing::post(move |axum::Json(body): axum::Json<Value>| {
                    let pushes = pushes.clone();
                    async move {
                        let messages = body["messages"].as_array().cloned().unwrap_or_default();
                        let results: Vec<Value> = messages.iter().map(|_| json!({"status": "sent"})).collect();
                        pushes.lock().unwrap().extend(messages);
                        axum::Json(json!({ "results": results }))
                    }
                }),
            )
            .route(
                "/v1/relay/pictures/{id}",
                axum::routing::put(
                    move |axum::extract::Path(id): axum::extract::Path<String>, headers: axum::http::HeaderMap, body: axum::body::Bytes| {
                        let (pictures, key) = (pictures.clone(), hub_key.clone());
                        async move {
                            use base64::Engine;
                            let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
                            let header = |k: &str| headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
                            let input = camstead_alerts::picture::signing_input(&header("X-Camstead-Timestamp"), &id, &body);
                            let signed =
                                aws_lc_rs::signature::UnparsedPublicKey::new(&aws_lc_rs::signature::ED25519, b64.decode(&key).unwrap())
                                    .verify(input.as_bytes(), &b64.decode(header("X-Camstead-Signature")).unwrap_or_default())
                                    .is_ok();
                            if !signed {
                                return StatusCode::UNAUTHORIZED;
                            }
                            pictures.lock().unwrap().push((id, serde_json::from_slice(&body).unwrap()));
                            StatusCode::NO_CONTENT
                        }
                    },
                ),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        FakeHelper { url, ..helper }
    }
}

#[tokio::test]
async fn an_alert_brings_its_picture_sealed_for_phones_that_want_it() {
    use base64::Engine;
    use camstead_alerts::picture::Picture;
    use camstead_alerts::push::{decrypt, public_key};
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let h = harness_with_clock(Arc::new(FakeClock::new(utc("2026-10-12T12:00:00Z")))).await;
    let (owner, _) = h.pair("Owner").await;
    let (member, _) = h.invite(&owner, json!({ "role": "member" }), "Sam").await;
    let front = h.camera_at(&owner, "192.168.1.51").await;
    let seeds = [[3u8; 32], [4u8; 32]];
    for (token, seed) in [(&owner, &seeds[0]), (&member, &seeds[1])] {
        let reg = json!({ "provider": "fcm", "token": format!("fcm-{}", seed[0]), "publicKey": public_key(seed).unwrap() });
        assert_eq!(
            h.status(Method::PUT, "/v1/devices/current/push", token, Some(reg)).await.0,
            StatusCode::NO_CONTENT
        );
    }
    // Sam wants text only: nothing about the picture reaches their phone.
    h.call(
        Method::PUT,
        "/v1/devices/current/notifications",
        Some(&member),
        Some(json!({ "pictures": false })),
    )
    .await;

    let helper = FakeHelper::start(h.state.identity.public_key.clone()).await;
    let client = camstead_hub::push::PushClient::new(
        Some(&helper.url),
        Arc::clone(&h.state.identity),
        Arc::clone(&h.state.store),
        Arc::clone(&h.state.clock),
    )
    .unwrap()
    .with_pictures(camstead_hub::push::Snapshots::new(
        h.state.ws.clone(),
        Arc::clone(&h.state.store),
        h.state.snapshots_dir(),
    ));
    let WsMessage::Event { event, .. } = event_on(&front) else {
        unreachable!()
    };
    h.state
        .store
        .insert_event(&camstead_store::EventRecord {
            id: event.id.clone(),
            camera_id: front.clone(),
            kind: event.kind,
            started_at: event.started_at,
            ended_at: None,
            has_snapshot: false,
            clip_id: None,
        })
        .unwrap();
    let camera: Camera = serde_json::from_str(include_str!("../../../../contracts/fixtures/hub/camera.json")).unwrap();
    assert_eq!(
        client.send(&camera, &event).await.unwrap(),
        2,
        "the push doesn't wait for the picture"
    );

    let hub_id = h.state.identity.hub_id.clone();
    let opened = |seed: &[u8; 32]| -> Value {
        let pushes = helper.pushes.lock().unwrap().clone();
        let mine = pushes.iter().find(|m| m["token"] == format!("fcm-{}", seed[0])).unwrap();
        serde_json::from_slice(&decrypt(seed, &hub_id, mine["ciphertext"].as_str().unwrap()).unwrap()).unwrap()
    };
    let picture: Picture = serde_json::from_value(opened(&seeds[0])["picture"].clone()).unwrap();
    assert!(opened(&seeds[1]).get("picture").is_none());
    assert!(helper.pictures.lock().unwrap().is_empty(), "no snapshot yet");

    // The camera's snapshot comes: sealed, it's left under the push's id.
    let jpeg = b"\xff\xd8 a snapshot \xff\xd9".to_vec();
    std::fs::create_dir_all(h.state.snapshots_dir()).unwrap();
    std::fs::write(h.state.snapshots_dir().join(format!("{}.jpg", event.id)), &jpeg).unwrap();
    h.state.store.set_event_snapshot(&event.id, true).unwrap();
    let _ = h.state.ws.send(WsMessage::Event {
        event: Event {
            has_snapshot: true,
            ..event.clone()
        },
        notify: false,
    });
    eventually("the picture is left", || !helper.pictures.lock().unwrap().is_empty()).await;
    let (id, body) = helper.pictures.lock().unwrap()[0].clone();
    assert_eq!(id, picture.id);
    let sealed = b64.decode(body["picture"].as_str().unwrap()).unwrap();
    assert_eq!(picture.open(&sealed).unwrap(), jpeg, "only the push's key opens it");

    // Nobody wants pictures: none is made.
    h.call(
        Method::PUT,
        "/v1/devices/current/notifications",
        Some(&owner),
        Some(json!({ "pictures": false })),
    )
    .await;
    helper.pushes.lock().unwrap().clear();
    let WsMessage::Event { event, .. } = event_on(&front) else {
        unreachable!()
    };
    assert_eq!(client.send(&camera, &event).await.unwrap(), 2);
    assert!(opened(&seeds[0]).get("picture").is_none());
}

/// A second brand: it finds its own cameras and recognises one address.
struct OtherBrand(FakeFactory);

#[async_trait]
impl DriverFactory for OtherBrand {
    fn brand(&self) -> &str {
        "other"
    }
    async fn discover(&self, _lan: &[std::net::IpAddr]) -> Vec<camstead_core::driver::Discovered> {
        vec![camstead_core::driver::Discovered {
            host: "10.0.0.9".into(),
            name: Some("Gate".into()),
            model: Some("O-1".into()),
            id: None,
            paired: None,
        }]
    }
    async fn probe(&self, host: &str) -> bool {
        host == "10.0.0.9"
    }
    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        self.0.connect(req).await
    }
    fn restore(&self, host: &str, u: &str, p: &str, x: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        self.0.restore(host, u, p, x)
    }
}

#[tokio::test]
async fn discovery_and_adding_by_address_ask_every_brand() {
    let h = harness_with(Arc::new(SystemClock), |o| {
        let (events, _) = broadcast::channel(16);
        o.factories.push(Arc::new(OtherBrand(FakeFactory {
            events,
            calls: Arc::new(Mutex::new(FakeCalls::default())),
        })));
    })
    .await;
    let (owner, _) = h.pair("Owner").await;
    let (status, found, _) = h.call(Method::GET, "/v1/discovery", Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        found["devices"],
        json!([{ "host": "10.0.0.9", "brand": "other", "name": "Gate", "model": "O-1", "added": false }])
    );

    // An address with no brand: the brand that recognises it.
    let add = |host: &str| json!({ "host": host, "username": "admin", "password": "pw" });
    let (status, gate, _) = h.call(Method::POST, "/v1/cameras", Some(&owner), Some(add("10.0.0.9"))).await;
    assert_eq!(status, StatusCode::CREATED, "{gate}");
    assert_eq!(gate["brand"], "other");
    // Nobody recognises it: the first brand tries (and says why if it can't).
    let (_, porch, _) = h.call(Method::POST, "/v1/cameras", Some(&owner), Some(add("192.168.1.60"))).await;
    assert_eq!(porch["brand"], "fake");
    let (_, found, _) = h.call(Method::GET, "/v1/discovery", Some(&owner), None).await;
    assert_eq!(found["devices"][0]["added"], true);
}
// ---------------------------------------------------------------- MQTT and Home Assistant (ADR 0022)

/// The bridge against a real broker (rumqttd, in this process), with the
/// fake camera: `contracts/mqtt.md` end to end.
mod mqtt {
    use std::collections::HashMap;
    use std::net::SocketAddr;

    use rumqttc::{AsyncClient, MqttOptions, QoS};
    use tokio::net::{TcpListener, TcpStream};
    use tokio::task::JoinHandle;

    use super::*;

    const USER: &str = "camstead";
    const PASS: &str = "broker-s3cret";

    fn free_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
    }

    /// A broker that wants a user and password, on `port`.
    fn start_broker(port: u16) {
        let server = rumqttd::ServerSettings {
            name: format!("v4-{port}"),
            listen: SocketAddr::from(([127, 0, 0, 1], port)),
            tls: None,
            next_connection_delay_ms: 1,
            connections: rumqttd::ConnectionSettings {
                connection_timeout_ms: 5000,
                max_payload_size: 4 << 20,
                // Retained messages beyond this are dropped on subscription.
                max_inflight_count: 500,
                auth: Some(HashMap::from([(USER.to_string(), PASS.to_string())])),
                external_auth: None,
                dynamic_filters: true,
            },
        };
        let config = rumqttd::Config {
            router: rumqttd::RouterConfig {
                max_connections: 100,
                max_outgoing_packet_count: 500,
                max_segment_size: 16 << 20,
                max_segment_count: 10,
                ..Default::default()
            },
            v4: Some(HashMap::from([("v4".to_string(), server)])),
            ..Default::default()
        };
        // It runs on its own threads until the test process ends.
        std::thread::spawn(move || {
            let _ = rumqttd::Broker::new(config).start();
        });
    }

    async fn new_broker() -> u16 {
        let port = free_port();
        start_broker(port);
        until("the broker to listen", || std::net::TcpStream::connect(("127.0.0.1", port)).is_ok()).await;
        port
    }

    async fn until<F: Fn() -> bool>(what: &str, f: F) {
        for _ in 0..500 {
            if f() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("timed out waiting for {what}");
    }

    /// Between the hub and the broker, so a test can make the broker
    /// "restart": every connection drops and new ones reach another broker.
    struct Proxy {
        port: u16,
        upstream: Arc<Mutex<u16>>,
        links: Arc<Mutex<Vec<JoinHandle<()>>>>,
    }

    impl Proxy {
        async fn start(upstream: u16) -> Proxy {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let upstream = Arc::new(Mutex::new(upstream));
            let links: Arc<Mutex<Vec<JoinHandle<()>>>> = Arc::default();
            let (up, l) = (Arc::clone(&upstream), Arc::clone(&links));
            tokio::spawn(async move {
                while let Ok((mut inbound, _)) = listener.accept().await {
                    let to = *up.lock().unwrap();
                    l.lock().unwrap().push(tokio::spawn(async move {
                        if let Ok(mut out) = TcpStream::connect(("127.0.0.1", to)).await {
                            let _ = tokio::io::copy_bidirectional(&mut inbound, &mut out).await;
                        }
                    }));
                }
            });
            Proxy { port, upstream, links }
        }

        fn restart(&self, upstream: u16) {
            *self.upstream.lock().unwrap() = upstream;
            for link in self.links.lock().unwrap().drain(..) {
                link.abort();
            }
        }
    }

    /// Home Assistant's side: everything under both prefixes, last payload by topic.
    struct Watcher {
        client: AsyncClient,
        last: Arc<Mutex<HashMap<String, Vec<u8>>>>,
        _task: JoinHandle<()>,
    }

    impl Watcher {
        async fn connect(port: u16, id: &str) -> Watcher {
            let mut opts = MqttOptions::new(id, "127.0.0.1", port);
            opts.set_credentials(USER, PASS).set_max_packet_size(8 << 20, 8 << 20);
            let (client, mut events) = AsyncClient::new(opts, 64);
            client.subscribe("camstead/#", QoS::AtLeastOnce).await.unwrap();
            client.subscribe("homeassistant/#", QoS::AtLeastOnce).await.unwrap();
            let last: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::default();
            let seen = Arc::clone(&last);
            let task = tokio::spawn(async move {
                loop {
                    match events.poll().await {
                        Ok(rumqttc::Event::Incoming(rumqttc::Packet::Publish(p))) => {
                            seen.lock().unwrap().insert(p.topic, p.payload.to_vec());
                        }
                        Ok(_) => {}
                        Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
                    }
                }
            });
            Watcher { client, last, _task: task }
        }

        fn get(&self, topic: &str) -> Option<Vec<u8>> {
            self.last.lock().unwrap().get(topic).cloned()
        }

        async fn wait(&self, topic: &str, payload: &str) {
            until(&format!("{topic} = {payload:?}"), || {
                self.get(topic).as_deref() == Some(payload.as_bytes())
            })
            .await;
        }

        async fn json(&self, topic: &str) -> Value {
            until(topic, || self.get(topic).is_some_and(|p| !p.is_empty())).await;
            serde_json::from_slice(&self.get(topic).unwrap()).unwrap()
        }

        async fn publish(&self, topic: &str, payload: &str, retain: bool) {
            self.client
                .publish(topic, QoS::AtLeastOnce, retain, payload.as_bytes().to_vec())
                .await
                .unwrap();
        }
    }

    fn config(port: u16) -> camstead_mqtt::Config {
        let mut config = camstead_mqtt::Config::parse(&format!("mqtt://{USER}:{PASS}@127.0.0.1:{port}"), None, None).unwrap();
        config.retry_min = Duration::from_millis(100);
        config.retry_max = Duration::from_millis(400);
        config.siren_seconds = 1;
        config
    }

    #[tokio::test]
    async fn home_assistant_sees_the_cameras_and_drives_the_hub() {
        let h = harness().await;
        let (owner, _) = h.pair("Owner phone").await;
        h.calls.lock().unwrap().light = LightState {
            on: false,
            brightness: Some(40),
        };
        let cam = h.add_camera(&owner).await;
        let id = cam["id"].as_str().unwrap().to_string();
        until("the camera online", || {
            h.state.cameras.get(&id).is_ok_and(|c| c.status == CameraStatus::Online)
        })
        .await;

        let broker = new_broker().await;
        let proxy = Proxy::start(broker).await;
        let ha = Watcher::connect(broker, "qa-ha").await;
        let bridge = camstead_hub::mqtt::spawn(&h.state, config(proxy.port)).unwrap();

        let node = format!("camstead_{}", h.state.identity.hub_id);
        let cfg = |component: &str, leaf: &str| format!("homeassistant/{component}/{node}/{id}_{leaf}/config");
        let state = |leaf: &str| format!("camstead/camera/{id}/{leaf}");

        // Discovery: the hub's mode, and a device per camera with what it can do.
        let select = ha.json(&format!("homeassistant/select/{node}/mode/config")).await;
        assert_eq!(select["options"], json!(["home", "away"]));
        assert_eq!(select["command_topic"], "camstead/mode/set");
        for (component, leaf) in [
            ("binary_sensor", "motion"),
            ("binary_sensor", "person"),
            ("image", "snapshot"),
            ("switch", "privacy"),
            ("light", "light"),
            ("switch", "siren"),
        ] {
            let c = ha.json(&cfg(component, leaf)).await;
            assert_eq!(c["unique_id"], format!("camstead_{id}_{leaf}"));
            assert_eq!(c["device"]["name"], "Front Door");
            assert_eq!(c["device"]["manufacturer"], "Fake");
            assert_eq!(c["device"]["model"], "Fake 1");
            assert_eq!(c["device"]["via_device"], node);
        }
        // The floodlight dims: its first read said so.
        until("the light's config with brightness", || {
            ha.get(&cfg("light", "light"))
                .and_then(|p| serde_json::from_slice::<Value>(&p).ok())
                .is_some_and(|c| c["supported_color_modes"] == json!(["brightness"]))
        })
        .await;
        ha.wait("camstead/status", "online").await;
        ha.wait("camstead/mode", "home").await;
        ha.wait(&state("availability"), "online").await;
        ha.wait(&state("person"), "OFF").await;
        ha.wait(&state("privacy"), "OFF").await;
        ha.wait(&state("siren"), "OFF").await;
        assert_eq!(ha.json(&state("light")).await, json!({ "state": "OFF", "brightness": 40 }));

        // A detection turns its sensor on, its picture follows, then off.
        h.events.send(DriverEvent::Detections(BTreeSet::from([Detection::Person]))).unwrap();
        ha.wait(&state("person"), "ON").await;
        until("the event picture", || ha.get(&state("snapshot")).as_deref() == Some(JPEG)).await;
        h.events.send(DriverEvent::Detections(BTreeSet::new())).unwrap();
        ha.wait(&state("person"), "OFF").await;

        // Home Assistant switches the hub to Away, like the app would.
        ha.publish("camstead/mode/set", "away", false).await;
        ha.wait("camstead/mode", "away").await;
        let (_, mode, _) = h.call(Method::GET, "/v1/mode", Some(&owner), None).await;
        assert_eq!(
            (mode["mode"].as_str(), mode["changedBy"].as_str()),
            (Some("away"), Some("Home Assistant (MQTT)"))
        );

        // Privacy, floodlight and siren reach the camera.
        ha.publish(&format!("camstead/camera/{id}/privacy/set"), "ON", false).await;
        ha.wait(&state("privacy"), "ON").await;
        assert_eq!(h.calls.lock().unwrap().privacy, vec![true]);
        ha.publish(&format!("camstead/camera/{id}/privacy/set"), "OFF", false).await;
        ha.wait(&state("privacy"), "OFF").await;

        ha.publish(
            &format!("camstead/camera/{id}/light/set"),
            r#"{"state":"ON","brightness":70}"#,
            false,
        )
        .await;
        until("the light on at 70", || {
            ha.get(&state("light")).and_then(|p| serde_json::from_slice::<Value>(&p).ok())
                == Some(json!({ "state": "ON", "brightness": 70 }))
        })
        .await;
        assert_eq!(
            h.calls.lock().unwrap().lights.last(),
            Some(&LightRequest {
                on: true,
                brightness: Some(70)
            })
        );

        // The fake camera has no speaker: nothing sounds.
        ha.publish(&format!("camstead/camera/{id}/siren/set"), "ON", false).await;
        ha.wait(&state("siren"), "ON").await;
        assert_eq!(h.calls.lock().unwrap().siren, vec![true]);
        ha.wait(&state("siren"), "OFF").await; // after its second

        // Unknown or malformed commands change nothing.
        ha.publish("camstead/mode/set", "vacation", false).await;
        ha.publish(&format!("camstead/camera/{id}/ptz/set"), "ON", false).await;
        ha.publish("camstead/camera/0192a8f0-0000-7000-8000-00000000dead/siren/set", "ON", false)
            .await;

        // Everything is in the owner's activity log, as Home Assistant.
        let (_, audit, _) = h.call(Method::GET, "/v1/audit", Some(&owner), None).await;
        let ours: Vec<(&str, &str)> = audit["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["actor"] == "Home Assistant (MQTT)")
            .map(|e| (e["action"].as_str().unwrap(), e["detail"].as_str().unwrap()))
            .collect();
        for expected in [
            ("mode", "away"),
            ("privacy", "on"),
            ("privacy", "off"),
            ("light", "on"),
            ("siren", "on"),
        ] {
            assert!(ours.contains(&expected), "{expected:?} isn't in {ours:?}");
        }
        assert_eq!(h.calls.lock().unwrap().siren, vec![true], "{ours:?}");

        // The broker restarts and forgets everything. Left on the new one:
        // a camera removed long ago and a retained command.
        let fresh = new_broker().await;
        let ha2 = Watcher::connect(fresh, "qa-ha-2").await;
        let gone = "0192a8f0-0000-7000-8000-00000000dead";
        let stale = format!("homeassistant/switch/{node}/{gone}_privacy/config");
        ha2.publish(&stale, "{}", true).await;
        ha2.publish(&format!("camstead/camera/{gone}/privacy"), "ON", true).await;
        ha2.publish("camstead/mode/set", "home", true).await;
        ha2.wait(&stale, "{}").await;
        proxy.restart(fresh);

        // The old broker heard the hub's last will; the new one gets everything again.
        ha.wait("camstead/status", "offline").await;
        ha2.wait("camstead/status", "online").await;
        ha2.json(&cfg("switch", "privacy")).await;
        ha2.wait("camstead/mode", "away").await;
        ha2.wait(&stale, "").await;
        ha2.wait(&format!("camstead/camera/{gone}/privacy"), "").await;
        // The retained "home" came back on subscription and was ignored.
        let (_, mode, _) = h.call(Method::GET, "/v1/mode", Some(&owner), None).await;
        assert_eq!(mode["mode"], "away");
        ha2.publish("camstead/mode/set", "", true).await;

        // Removing the camera clears its configs and states.
        let (status, _, _) = h.call(Method::DELETE, &format!("/v1/cameras/{id}"), Some(&owner), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        for (component, leaf) in [
            ("binary_sensor", "motion"),
            ("binary_sensor", "person"),
            ("image", "snapshot"),
            ("switch", "privacy"),
            ("light", "light"),
            ("switch", "siren"),
        ] {
            ha2.wait(&cfg(component, leaf), "").await;
        }
        ha2.wait(&state("availability"), "").await;
        // A newcomer finds only the hub's own config.
        let late = Watcher::connect(fresh, "qa-ha-late").await;
        late.wait("camstead/status", "online").await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let configs: Vec<String> = late
            .last
            .lock()
            .unwrap()
            .keys()
            .filter(|t| t.ends_with("/config"))
            .cloned()
            .collect();
        assert_eq!(configs, vec![format!("homeassistant/select/{node}/mode/config")]);

        // Stopping says goodbye.
        bridge.shutdown(Duration::from_secs(2)).await;
        ha2.wait("camstead/status", "offline").await;
    }

    #[tokio::test]
    async fn a_broker_that_is_down_never_holds_the_hub_up() {
        let h = harness().await;
        let (owner, _) = h.pair("Owner phone").await;
        let port = free_port();
        let _bridge = camstead_hub::mqtt::spawn(&h.state, config(port)).unwrap();

        // Nothing listens: the hub carries on.
        let cam = h.add_camera(&owner).await;
        let id = cam["id"].as_str().unwrap().to_string();
        eventually("event subscription", || h.events.receiver_count() > 0).await;
        h.events.send(DriverEvent::Detections(BTreeSet::from([Detection::Motion]))).unwrap();
        eventually("the event", || h.state.store.events(None, None, None, 10).unwrap().len() == 1).await;
        let (status, _, _) = h.call(Method::PUT, "/v1/mode", Some(&owner), Some(json!({ "mode": "away" }))).await;
        assert_eq!(status, StatusCode::OK);

        // The broker comes up later: the bridge finds it and catches up.
        start_broker(port);
        until("the broker", || std::net::TcpStream::connect(("127.0.0.1", port)).is_ok()).await;
        let ha = Watcher::connect(port, "qa-ha").await;
        ha.wait("camstead/status", "online").await;
        ha.wait("camstead/mode", "away").await;
        ha.wait(&format!("camstead/camera/{id}/motion"), "ON").await;
    }
}

/// Doorbell rings (ADR 0023): a camera's `visitor` rings at most once a
/// spell, in any mode; every press is still an event.
#[tokio::test]
async fn doorbell_presses_ring_once_a_spell() {
    let clock = Arc::new(FakeClock::new(utc("2026-10-12T18:00:00Z")));
    let h = harness_with_clock(clock.clone()).await;
    let (owner, _) = h.pair("Owner").await;
    let cam = h.add_camera(&owner).await;
    let id = cam["id"].as_str().unwrap().to_string();
    let name = cam["name"].as_str().unwrap().to_string();
    eventually("event subscription", || h.events.receiver_count() > 0).await;
    let mut ws = h.state.ws.subscribe();
    let presses = || h.state.store.events(None, None, None, 50).unwrap();
    let rings = |ws: &mut broadcast::Receiver<WsMessage>| {
        let mut rings = Vec::new();
        while let Ok(m) = ws.try_recv() {
            if let WsMessage::Ring {
                event, camera_name, quiet, ..
            } = m
            {
                rings.push((event.camera_id, camera_name, quiet));
            }
        }
        rings
    };
    let rang = || h.notified.lock().unwrap().iter().filter(|k| **k == Detection::Visitor).count();

    // Pressed 5 times in 10 s, in Home mode (a fresh hub): one ring.
    for n in 1..=6 {
        if n == 6 {
            // 30 s after the ring, a press rings again.
            clock.set(utc("2026-10-12T18:00:30Z"));
        }
        h.events
            .send(DriverEvent::Detections(BTreeSet::from([Detection::Visitor])))
            .unwrap();
        eventually("a press", || presses().len() == n).await;
        h.events.send(DriverEvent::Detections(BTreeSet::new())).unwrap();
        eventually("its end", || presses().iter().all(|e| e.ended_at.is_some())).await;
        if n == 5 {
            assert_eq!(rang(), 1);
            assert_eq!(rings(&mut ws), vec![(id.clone(), name.clone(), false)]);
        }
        clock.advance(chrono::Duration::seconds(2));
    }
    assert_eq!(presses().len(), 6, "every press is kept");
    assert_eq!(rang(), 2);
    assert_eq!(rings(&mut ws).len(), 1);
}

/// What each phone hears of a ring: its scope, then its notification
/// settings (muted: nothing; quiet hours: quietly), on the live updates and
/// in pushes.
#[tokio::test]
async fn a_ring_follows_each_phones_settings() {
    use camstead_alerts::push::{decrypt, public_key};
    // Monday 23:00 in Paris (21:00 UTC).
    let clock = Arc::new(FakeClock::new(utc("2026-10-12T21:00:00Z")));
    let h = harness_with_clock(clock.clone()).await;
    let (owner, body) = h.pair("Owner").await;
    let owner_id = body["deviceId"].as_str().unwrap().to_string();
    let door = h.camera_at(&owner, "192.168.1.51").await;
    let garage = h.camera_at(&owner, "192.168.1.53").await;
    let (member, member_id) = h.invite(&owner, json!({ "role": "member" }), "Sam").await;
    let (viewer, viewer_id) = h
        .invite(
            &owner,
            json!({ "role": "viewer", "scope": { "all": false, "cameras": [garage] } }),
            "Mum",
        )
        .await;
    // Sam sleeps 22:00–07:00 in Paris; Mum muted visitors (and only sees
    // the garage anyway).
    let nights =
        json!({ "days": ["mon", "tue", "wed", "thu", "fri", "sat", "sun"], "start": "22:00", "end": "07:00", "timeZone": "Europe/Paris" });
    for (token, settings) in [
        (&member, json!({ "quietHours": nights })),
        (&viewer, json!({ "mutedKinds": ["visitor"] })),
    ] {
        let (status, _, _) = h
            .call(Method::PUT, "/v1/devices/current/notifications", Some(token), Some(settings))
            .await;
        assert_eq!(status, StatusCode::OK);
    }

    // The live updates.
    let ring = |camera: &str| {
        let WsMessage::Event { mut event, .. } = event_on(camera) else {
            unreachable!()
        };
        event.kind = Detection::Visitor;
        WsMessage::Ring {
            event,
            camera_name: "Front Door".into(),
            quiet: false,
            notify: false,
        }
    };
    let heard = |device: &str, msg: &WsMessage| {
        let mut grant = camstead_hub::access::LiveGrant::open(&h.state, device).unwrap();
        match grant.view(msg).unwrap() {
            Some(WsMessage::Ring { quiet, .. }) => Some(quiet),
            Some(other) => panic!("{other:?}"),
            None => None,
        }
    };
    assert_eq!(heard(&owner_id, &ring(&door)), Some(false), "rings");
    assert_eq!(heard(&member_id, &ring(&door)), Some(true), "quietly at 23:00");
    assert_eq!(heard(&viewer_id, &ring(&door)), None, "not their camera");
    assert_eq!(heard(&viewer_id, &ring(&garage)), None, "visitors muted");
    // Muting the camera silences its rings, quiet hours or not.
    h.call(
        Method::PUT,
        "/v1/devices/current/notifications",
        Some(&owner),
        Some(json!({ "mutedCameras": [door] })),
    )
    .await;
    assert_eq!(heard(&owner_id, &ring(&door)), None);
    assert_eq!(heard(&owner_id, &ring(&garage)), Some(false));

    // Pushes (FCM through a helper).
    let seeds = [[3u8; 32], [4u8; 32], [5u8; 32]];
    for (token, seed) in [(&owner, &seeds[0]), (&member, &seeds[1]), (&viewer, &seeds[2])] {
        let reg = json!({ "provider": "fcm", "token": format!("fcm-{}", seed[0]), "publicKey": public_key(seed).unwrap() });
        assert_eq!(
            h.status(Method::PUT, "/v1/devices/current/push", token, Some(reg)).await.0,
            StatusCode::NO_CONTENT
        );
    }
    let helper = FakeHelper::start(h.state.identity.public_key.clone()).await;
    let client = camstead_hub::push::PushClient::new(
        Some(&helper.url),
        Arc::clone(&h.state.identity),
        Arc::clone(&h.state.store),
        Arc::clone(&h.state.clock),
    )
    .unwrap();
    let camera: Camera = serde_json::from_str(include_str!("../../../../contracts/fixtures/hub/camera.json")).unwrap();
    let WsMessage::Ring { event, .. } = ring(&garage) else {
        unreachable!()
    };
    assert_eq!(client.send(&camera, &event).await.unwrap(), 2, "not Mum: visitors muted");
    let hub_id = h.state.identity.hub_id.clone();
    let opened = |seed: &[u8; 32]| -> (Value, Value) {
        let pushes = helper.pushes.lock().unwrap().clone();
        let mine = pushes.iter().find(|m| m["token"] == format!("fcm-{}", seed[0])).unwrap().clone();
        let plain = decrypt(seed, &hub_id, mine["ciphertext"].as_str().unwrap()).unwrap();
        (mine, serde_json::from_slice(&plain).unwrap())
    };
    let (message, owner_push) = opened(&seeds[0]);
    assert_eq!(owner_push["ring"], json!({ "quiet": false }));
    assert!(
        owner_push["title"].as_str().is_some_and(|t| t.starts_with("Someone rang ")),
        "{owner_push}"
    );
    assert_eq!(message["collapseKey"], format!("ring-{garage}"));
    assert_eq!(message["ttlSeconds"], 120);
    let (_, member_push) = opened(&seeds[1]);
    assert_eq!(member_push["ring"], json!({ "quiet": true }), "in quiet hours, quietly");

    // Other kinds stay ordinary alerts, and quiet hours still drop them.
    helper.pushes.lock().unwrap().clear();
    let WsMessage::Event { event, .. } = event_on(&garage) else {
        unreachable!()
    };
    assert_eq!(client.send(&camera, &event).await.unwrap(), 2, "the owner and Mum; Sam is asleep");
    let (message, owner_push) = opened(&seeds[0]);
    assert_eq!(message["collapseKey"], format!("camera-{garage}"));
    assert!(owner_push.get("ring").is_none());
}

/// Desktop alerts from the live updates (ADR 0109): the update that
/// announces a new event says `notify` for each device by the rule its
/// pushes follow (Away, then its scope and settings), with no push
/// registration; the event's later updates, and a doorbell press's own
/// event, never do (its `ring` does).
#[tokio::test]
async fn a_new_event_notifies_each_device_as_a_push_would() {
    // Monday 23:00 in Paris (21:00 UTC).
    let clock = Arc::new(FakeClock::new(utc("2026-10-12T21:00:00Z")));
    let h = harness_with_clock(clock.clone()).await;
    let (owner, body) = h.pair("Owner").await;
    let owner_id = body["deviceId"].as_str().unwrap().to_string();
    let cam = h.add_camera(&owner).await;
    let camera = cam["id"].as_str().unwrap().to_string();
    let (sam, sam_id) = h.invite(&owner, json!({ "role": "member" }), "Sam").await;
    let (ana, ana_id) = h.invite(&owner, json!({ "role": "member" }), "Ana").await;
    // Sam sleeps 22:00–07:00 in Paris; Ana muted motion.
    let nights =
        json!({ "days": ["mon", "tue", "wed", "thu", "fri", "sat", "sun"], "start": "22:00", "end": "07:00", "timeZone": "Europe/Paris" });
    // The owner hears plain motion there too.
    let motion = json!({ "cameras": { camera.as_str(): { "away": { "motion": true } } } });
    for (token, settings) in [
        (&owner, motion),
        (&sam, json!({ "quietHours": nights })),
        (&ana, json!({ "mutedKinds": ["motion"] })),
    ] {
        let (status, _, _) = h
            .call(Method::PUT, "/v1/devices/current/notifications", Some(token), Some(settings))
            .await;
        assert_eq!(status, StatusCode::OK);
    }
    for id in [&owner_id, &sam_id, &ana_id] {
        assert!(h.state.store.device(id).unwrap().unwrap().push.is_none(), "no push registration");
    }
    eventually("event subscription", || h.events.receiver_count() > 0).await;
    let mut ws = h.state.ws.subscribe();
    let drain = |ws: &mut broadcast::Receiver<WsMessage>| {
        let mut out = Vec::new();
        while let Ok(m) = ws.try_recv() {
            if matches!(m, WsMessage::Event { .. } | WsMessage::Ring { .. }) {
                out.push(m);
            }
        }
        out
    };
    let presses = || h.state.store.events(None, None, None, 50).unwrap();
    let detect = |kinds: &[Detection]| {
        h.events.send(DriverEvent::Detections(kinds.iter().copied().collect())).unwrap();
    };
    // Each device's view of a message: Some(notify), or None for nothing.
    let notify = |device: &str, msg: &WsMessage| {
        let mut grant = camstead_hub::access::LiveGrant::open(&h.state, device).unwrap();
        match grant.view(msg).unwrap() {
            Some(WsMessage::Event { notify, .. }) => Some((notify, None)),
            Some(WsMessage::Ring { notify, quiet, .. }) => Some((notify, Some(quiet))),
            Some(other) => panic!("{other:?}"),
            None => None,
        }
    };

    // Home (a fresh hub): a person comes and goes; nothing alerts, not when
    // the moment closes either.
    detect(&[Detection::Person]);
    eventually("the event", || presses().len() == 1).await;
    tokio::time::sleep(MOMENT_CLOSED).await;
    detect(&[]);
    eventually("its end", || presses().iter().all(|e| e.ended_at.is_some())).await;
    let home = drain(&mut ws);
    assert!(home.len() >= 2, "{home:?}");
    assert!(home.iter().all(|m| matches!(m, WsMessage::Event { notify: false, .. })), "{home:?}");
    assert_eq!(notify(&owner_id, &home[0]), Some((false, None)));

    // Away: the update that announces it alerts, as a push would.
    let (status, _, _) = h.call(Method::PUT, "/v1/mode", Some(&owner), Some(json!({ "mode": "away" }))).await;
    assert_eq!(status, StatusCode::OK);
    clock.advance(chrono::Duration::seconds(60));
    detect(&[Detection::Person]);
    eventually("the second event", || presses().len() == 2).await;
    // Announced at once, its alert when its moment closes (ADR 0019,
    // 2026-12-10).
    tokio::time::sleep(MOMENT_CLOSED).await;
    detect(&[]);
    eventually("its end", || presses().iter().all(|e| e.ended_at.is_some())).await;
    let away = drain(&mut ws);
    let alerting = |msgs: &[WsMessage]| {
        msgs.iter()
            .position(|m| matches!(m, WsMessage::Event { notify: true, .. }))
            .unwrap_or_else(|| panic!("no alert: {msgs:?}"))
    };
    let at = alerting(&away);
    assert!(matches!(&away[0], WsMessage::Event { notify: false, .. }), "{away:?}");
    let WsMessage::Event { event: first, .. } = &away[at] else {
        unreachable!()
    };
    assert_eq!(first.camera_id, camera);
    assert!(first.ended_at.is_none());
    assert_eq!(notify(&owner_id, &away[at]), Some((true, None)));
    assert_eq!(notify(&sam_id, &away[at]), Some((false, None)), "in his quiet hours");
    assert_eq!(notify(&ana_id, &away[at]), Some((true, None)), "she muted motion, not people");
    // Its other updates (its announcement, its end, its picture) never alert.
    let later: Vec<_> = away
        .iter()
        .enumerate()
        .filter(|(i, m)| *i != at && matches!(m, WsMessage::Event { event, .. } if event.id == first.id))
        .map(|(_, m)| m)
        .collect();
    assert!(!later.is_empty(), "{away:?}");
    for m in later {
        assert!(matches!(m, WsMessage::Event { notify: false, .. }), "{m:?}");
        assert_eq!(notify(&owner_id, m), Some((false, None)));
    }

    // Motion: not for Ana, who muted it.
    clock.advance(chrono::Duration::seconds(60));
    detect(&[Detection::Motion]);
    eventually("the motion", || presses().len() == 3).await;
    tokio::time::sleep(MOMENT_CLOSED).await;
    detect(&[]);
    eventually("its end", || presses().iter().all(|e| e.ended_at.is_some())).await;
    let motion = drain(&mut ws);
    let at = alerting(&motion);
    assert_eq!(notify(&owner_id, &motion[at]), Some((true, None)));
    assert_eq!(notify(&ana_id, &motion[at]), Some((false, None)));

    // A doorbell press: its event doesn't alert, its ring does (quietly
    // for Sam).
    clock.advance(chrono::Duration::seconds(60));
    detect(&[Detection::Visitor]);
    eventually("the press", || presses().len() == 4).await;
    detect(&[]);
    eventually("its end", || presses().iter().all(|e| e.ended_at.is_some())).await;
    let press = drain(&mut ws);
    assert!(matches!(&press[0], WsMessage::Event { notify: false, .. }), "{press:?}");
    let ring = press.iter().find(|m| matches!(m, WsMessage::Ring { .. })).expect("a ring");
    assert!(matches!(ring, WsMessage::Ring { notify: true, .. }), "{ring:?}");
    assert_eq!(notify(&owner_id, &press[0]), Some((false, None)));
    assert_eq!(notify(&owner_id, ring), Some((true, Some(false))));
    assert_eq!(notify(&sam_id, ring), Some((true, Some(true))));
}

/// Per-camera alerts (ADR 0019, amendment 2026-12-09): a phone hears a
/// camera at Home too when it chose "Home and Away" for it (`homeCameras`),
/// and mutes kinds on one camera (`cameraMutedKinds`). Pushes and the live
/// updates' `notify` follow the same rule, each device deciding; rings and
/// crying come in any mode as before.
#[tokio::test]
async fn a_camera_heard_at_home_alerts_there_too() {
    use camstead_alerts::push::public_key;
    use camstead_hub::push::Audience;
    // Monday noon in Paris: no quiet hours in play.
    let clock = Arc::new(FakeClock::new(utc("2026-10-12T10:00:00Z")));
    let h = harness_with_clock(clock.clone()).await;
    let (owner, body) = h.pair("Owner").await;
    let owner_id = body["deviceId"].as_str().unwrap().to_string();
    let cam = h.add_camera(&owner).await;
    let camera = cam["id"].as_str().unwrap().to_string();
    let garage = h.camera_at(&owner, "192.168.1.53").await;
    let (sam, sam_id) = h.invite(&owner, json!({ "role": "member" }), "Sam").await;
    let path = "/v1/devices/current/notifications";

    // The owner hears the camera at Home too, without its motion or pets
    // (pets twice); the garage's empty list leaves no entry.
    let settings = json!({
        "homeCameras": [camera, camera],
        "cameraMutedKinds": { camera.as_str(): ["pet", "motion", "pet"], garage.as_str(): [] },
    });
    let (status, saved, _) = h.call(Method::PUT, path, Some(&owner), Some(settings)).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    let expected = json!({
        // Pets are off wherever they're spoken of; motion on the garage is on.
        "mutedKinds": ["pet"], "mutedCameras": [], "homeCameras": [camera],
        "cameraMutedKinds": { camera.as_str(): ["motion"] }, "pictures": true,
    });
    assert_eq!(lists(saved), expected);
    let (status, got, _) = h.call(Method::GET, path, Some(&owner), None).await;
    assert_eq!((status, lists(got)), (StatusCode::OK, expected));
    // Sam keeps the default: people in Away only.
    assert_eq!(
        lists(h.call(Method::GET, path, Some(&sam), None).await.1),
        json!({"mutedKinds": ["motion"], "mutedCameras": [], "pictures": true})
    );

    let (status, _, _) = h.call(Method::PUT, "/v1/mode", Some(&owner), Some(json!({ "mode": "home" }))).await;
    assert_eq!(status, StatusCode::OK);
    let home = Some(ModeKind::Home);

    // The live updates: each device's view of a new event that may alert.
    let new_event = |camera: &str, kind: Detection| {
        let WsMessage::Event { mut event, .. } = event_on(camera) else {
            unreachable!()
        };
        event.kind = kind;
        event.ended_at = None;
        WsMessage::Event { event, notify: true }
    };
    let notify = |device: &str, msg: &WsMessage| {
        let mut grant = camstead_hub::access::LiveGrant::open(&h.state, device).unwrap();
        match grant.view(msg).unwrap() {
            Some(WsMessage::Event { notify, .. }) => notify,
            other => panic!("{other:?}"),
        }
    };
    let person = new_event(&camera, Detection::Person);
    assert!(notify(&owner_id, &person), "heard at Home");
    assert!(!notify(&sam_id, &person), "Away only");
    let motion = new_event(&camera, Detection::Motion);
    assert!(!notify(&owner_id, &motion), "muted on this camera");
    assert!(!notify(&owner_id, &new_event(&garage, Detection::Person)), "the garage: Away only");
    let cry = new_event(&camera, Detection::Cry);
    assert!(notify(&sam_id, &cry), "crying in any mode");
    assert!(notify(&owner_id, &cry));

    // Pushes, by the same rule (FCM through a helper).
    let seeds = [[3u8; 32], [4u8; 32]];
    for (token, seed) in [(&owner, &seeds[0]), (&sam, &seeds[1])] {
        let reg = json!({ "provider": "fcm", "token": format!("fcm-{}", seed[0]), "publicKey": public_key(seed).unwrap() });
        assert_eq!(
            h.status(Method::PUT, "/v1/devices/current/push", token, Some(reg)).await.0,
            StatusCode::NO_CONTENT
        );
    }
    let helper = FakeHelper::start(h.state.identity.public_key.clone()).await;
    let client = camstead_hub::push::PushClient::new(
        Some(&helper.url),
        Arc::clone(&h.state.identity),
        Arc::clone(&h.state.store),
        Arc::clone(&h.state.clock),
    )
    .unwrap();
    let fixture: Camera = serde_json::from_str(include_str!("../../../../contracts/fixtures/hub/camera.json")).unwrap();
    let event = |msg: &WsMessage| match msg {
        WsMessage::Event { event, .. } => event.clone(),
        _ => unreachable!(),
    };
    let tokens = || -> Vec<String> {
        let mut t: Vec<String> = helper
            .pushes
            .lock()
            .unwrap()
            .drain(..)
            .map(|m| m["token"].as_str().unwrap().to_string())
            .collect();
        t.sort();
        t
    };
    let send = |msg: &WsMessage, audience: Audience| {
        let ev = event(msg);
        let (client, fixture) = (&client, &fixture);
        async move { client.send_to(fixture, &ev, audience).await.unwrap() }
    };
    // The event's own alert at Home: the owner only.
    assert_eq!(send(&person, Audience::Own(home)).await, 1);
    assert_eq!(tokens(), vec!["fcm-3"]);
    // An automation's Alert at Home: the others, never the owner twice.
    assert_eq!(send(&person, Audience::Others(home)).await, 1);
    assert_eq!(tokens(), vec!["fcm-4"]);
    assert_eq!(send(&motion, Audience::Own(home)).await, 0, "muted on the camera; Sam is Away only");
    assert_eq!(send(&cry, Audience::Own(home)).await, 2, "crying, any mode");
    tokens();
    let ring = new_event(&camera, Detection::Visitor);
    assert_eq!(send(&ring, Audience::Own(home)).await, 2, "a ring, any mode");
    tokens();
    assert_eq!(send(&person, Audience::Own(Some(ModeKind::Away))).await, 2, "Away: everyone");
    assert_eq!(send(&person, Audience::Others(Some(ModeKind::Away))).await, 0);
    tokens();

    // The hub's broadcast: a new event at Home may alert only while some
    // phone hears its camera there.
    eventually("event subscription", || h.events.receiver_count() > 0).await;
    let mut ws = h.state.ws.subscribe();
    // Both test cameras hear the same fake driver: count this one's.
    let presses = || {
        let all = h.state.store.events(None, None, None, 50).unwrap();
        all.into_iter().filter(|e| e.camera_id == camera).collect::<Vec<_>>()
    };
    // Whether an update about this camera's events alerted (once their
    // moment closed: ADR 0019, 2026-12-10).
    let first_new = |ws: &mut broadcast::Receiver<WsMessage>| {
        let (mut seen, mut alerted) = (false, false);
        while let Ok(m) = ws.try_recv() {
            if let WsMessage::Event { event, notify } = m
                && event.camera_id == camera
            {
                seen = true;
                alerted |= notify;
            }
        }
        assert!(seen, "no new event");
        alerted
    };
    h.events.send(DriverEvent::Detections([Detection::Person].into())).unwrap();
    eventually("the event", || presses().len() == 1).await;
    h.events.send(DriverEvent::Detections(Default::default())).unwrap();
    eventually("its end", || presses().iter().all(|e| e.ended_at.is_some())).await;
    tokio::time::sleep(MOMENT_CLOSED).await;
    assert!(first_new(&mut ws), "the owner hears it at Home");
    let (status, _, _) = h.call(Method::PUT, path, Some(&owner), Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK);
    clock.advance(chrono::Duration::seconds(60));
    h.events.send(DriverEvent::Detections([Detection::Person].into())).unwrap();
    eventually("the second event", || presses().len() == 2).await;
    h.events.send(DriverEvent::Detections(Default::default())).unwrap();
    eventually("its end", || presses().iter().all(|e| e.ended_at.is_some())).await;
    tokio::time::sleep(MOMENT_CLOSED).await;
    assert!(!first_new(&mut ws), "nobody hears it at Home now");
}

// ---------------------------------------------------------------- cloud recording

/// A stand-in S3 bucket that scopes each access key to prefixes, as R2's
/// temporary credentials do: a write or read outside them is `403`.
#[derive(Default)]
struct FakeS3 {
    objects: std::collections::BTreeMap<String, Vec<u8>>,
    /// access key → (may write, prefixes).
    keys: std::collections::HashMap<String, (bool, Vec<String>)>,
    refused: Vec<String>,
}

type Shared<T> = Arc<Mutex<T>>;

fn access_key(headers: &axum::http::HeaderMap) -> String {
    headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|a| a.split("Credential=").nth(1))
        .and_then(|c| c.split('/').next())
        .unwrap_or_default()
        .to_string()
}

fn s3_denied() -> axum::response::Response {
    use axum::response::IntoResponse;
    (
        StatusCode::FORBIDDEN,
        "<?xml version=\"1.0\"?><Error><Code>AccessDenied</Code><Message>Access Denied</Message></Error>",
    )
        .into_response()
}

async fn fake_s3() -> (String, Shared<FakeS3>) {
    use axum::extract::{Path as P, Query as Q, State as S};
    use axum::response::IntoResponse;
    let s3: Shared<FakeS3> = Arc::default();
    async fn put(
        S(s3): S<Shared<FakeS3>>,
        P((_, key)): P<(String, String)>,
        headers: axum::http::HeaderMap,
        body: axum::body::Bytes,
    ) -> axum::response::Response {
        let mut s = s3.lock().unwrap();
        let ak = access_key(&headers);
        let allowed = s
            .keys
            .get(&ak)
            .is_some_and(|(write, ps)| *write && ps.iter().any(|p| key.starts_with(p)));
        if !allowed {
            s.refused.push(key);
            return s3_denied();
        }
        s.objects.insert(key, body.to_vec());
        ([("etag", "\"e\"")], "").into_response()
    }
    async fn get(S(s3): S<Shared<FakeS3>>, P((_, key)): P<(String, String)>, headers: axum::http::HeaderMap) -> axum::response::Response {
        let s = s3.lock().unwrap();
        let ak = access_key(&headers);
        if !s.keys.get(&ak).is_some_and(|(_, ps)| ps.iter().any(|p| key.starts_with(p))) {
            return s3_denied();
        }
        match s.objects.get(&key) {
            Some(b) => (
                [
                    ("etag", "\"e\"".to_string()),
                    ("last-modified", "Mon, 12 Oct 2026 18:00:00 GMT".to_string()),
                    ("content-type", "application/octet-stream".to_string()),
                ],
                b.clone(),
            )
                .into_response(),
            None => (
                StatusCode::NOT_FOUND,
                "<?xml version=\"1.0\"?><Error><Code>NoSuchKey</Code></Error>",
            )
                .into_response(),
        }
    }
    async fn list(
        S(s3): S<Shared<FakeS3>>,
        P(bucket): P<String>,
        Q(q): Q<std::collections::HashMap<String, String>>,
        headers: axum::http::HeaderMap,
    ) -> axum::response::Response {
        let s = s3.lock().unwrap();
        let prefix = q.get("prefix").cloned().unwrap_or_default();
        let ak = access_key(&headers);
        if !s.keys.get(&ak).is_some_and(|(_, ps)| ps.iter().any(|p| prefix.starts_with(p))) {
            return s3_denied();
        }
        let delimiter = q.get("delimiter").cloned();
        let mut contents = String::new();
        let mut common = BTreeSet::new();
        for (k, v) in s.objects.range(prefix.clone()..) {
            if !k.starts_with(&prefix) {
                break;
            }
            let rest = &k[prefix.len()..];
            match (&delimiter, rest.find('/')) {
                (Some(_), Some(i)) => {
                    common.insert(format!("{prefix}{}", &rest[..=i]));
                }
                _ => contents.push_str(&format!(
                    "<Contents><Key>{k}</Key><LastModified>2026-10-12T18:00:00.000Z</LastModified><ETag>\"e\"</ETag><Size>{}</Size><StorageClass>STANDARD</StorageClass></Contents>",
                    v.len()
                )),
            }
        }
        let prefixes: String = common
            .iter()
            .map(|p| format!("<CommonPrefixes><Prefix>{p}</Prefix></CommonPrefixes>"))
            .collect();
        let xml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><ListBucketResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Name>{bucket}</Name><Prefix>{prefix}</Prefix><MaxKeys>1000</MaxKeys><IsTruncated>false</IsTruncated>{contents}{prefixes}</ListBucketResult>"
        );
        ([("content-type", "application/xml")], xml).into_response()
    }
    let app = axum::Router::new()
        .route("/{bucket}", axum::routing::get(list))
        .route("/{bucket}/{*key}", axum::routing::get(get).put(put))
        .with_state(Arc::clone(&s3));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (base, s3)
}

/// A stand-in Camstead cloud for `POST /v1/recording/hub`: answers what the
/// test sets (`None`: `404`, a helper without cloud recording) and remembers
/// what the hub sent.
#[derive(Default)]
struct FakeRecordingCloud {
    answer: Option<Value>,
    asked: Vec<Value>,
    /// The cameras the hub asked an FTPS login for (Phone only).
    logins: Vec<Value>,
}

async fn fake_recording_cloud() -> (String, Shared<FakeRecordingCloud>) {
    use axum::extract::State as S;
    use axum::response::IntoResponse;
    let cloud: Shared<FakeRecordingCloud> = Arc::new(Mutex::new(FakeRecordingCloud {
        answer: Some(json!({ "cameras": [], "storage": null, "upload": null, "read": null, "checkAgainAt": "2030-01-01T00:00:00.000Z" })),
        asked: vec![],
        logins: vec![],
    }));
    async fn hub(S(c): S<Shared<FakeRecordingCloud>>, headers: axum::http::HeaderMap, body: axum::body::Bytes) -> axum::response::Response {
        assert!(headers.get("x-camstead-signature").is_some(), "hub-signed");
        let mut c = c.lock().unwrap();
        c.asked.push(serde_json::from_slice(&body).unwrap());
        match &c.answer {
            Some(a) => axum::Json(a.clone()).into_response(),
            None => StatusCode::NOT_FOUND.into_response(),
        }
    }
    async fn ftps(
        S(c): S<Shared<FakeRecordingCloud>>,
        headers: axum::http::HeaderMap,
        body: axum::body::Bytes,
    ) -> axum::response::Response {
        assert!(headers.get("x-camstead-signature").is_some(), "hub-signed");
        c.lock().unwrap().logins.push(serde_json::from_slice(&body).unwrap());
        axum::Json(json!({ "host": "ftps.test", "port": 2121, "user": "c0123456789abcd", "password": "f".repeat(32) })).into_response()
    }
    let app = axum::Router::new()
        .route("/v1/recording/hub", axum::routing::post(hub))
        .route("/v1/recording/ftps", axum::routing::post(ftps))
        .with_state(Arc::clone(&cloud));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (base, cloud)
}

/// A finished segment in the hub's spool, as a writer leaves it.
fn spool_segment(h: &Harness, camera: &str, prefix: &str, stream: &str, start_ms: i64, bytes: &[u8]) -> String {
    let id = camstead_core::ids::new_id();
    let dir = h.state.data_dir.join("cloud-spool");
    std::fs::write(dir.join(format!("{id}.mp4")), bytes).unwrap();
    let meta = json!({ "cameraId": camera, "stream": stream, "prefix": prefix, "kind": "continuous",
        "startMs": start_ms, "durationMs": 60000, "date": "2026-10-12", "id": id });
    std::fs::write(dir.join(format!("{id}.json")), meta.to_string()).unwrap();
    id
}

#[tokio::test]
async fn cloud_recording_follows_the_plan_and_falls_back_at_a_lapse() {
    let (s3_url, s3) = fake_s3().await;
    let (cloud_url, cloud) = fake_recording_cloud().await;
    let url = cloud_url.clone();
    // Ten minutes after the spooled segments (2026-10-12T18:00Z): the uploader
    // drops segments older than a day by the hub's clock, so a real clock
    // made this test fail from 2026-10-13T18:00Z on.
    let h = harness_with(Arc::new(FakeClock::new(utc("2026-10-12T18:10:00Z"))), move |o| {
        o.cloud_url = Some(url)
    })
    .await;
    let (owner, _) = h.pair("Owner phone").await;
    let (member, _) = h.pair("Kid tablet").await;
    let cam = h.add_camera(&owner).await["id"].as_str().unwrap().to_string();
    let hub_id = h.state.identity.hub_id.clone();
    let refresh = || h.call(Method::POST, "/v1/cloud-recording/refresh", Some(&owner), None);

    // No plan: every camera is off, priced from what the hub measured (here
    // nothing yet: estimates).
    let (status, s, _) = refresh().await;
    assert_eq!(status, StatusCode::OK, "{s}");
    assert_eq!(s["available"], true);
    assert_eq!(s["cameras"][0]["cameraId"], cam.as_str());
    assert_eq!(s["cameras"][0]["state"], "off");
    assert!(
        s["cameras"][0]["usage"]["estimated"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f == "subBps")
    );
    let asked = cloud.lock().unwrap().asked.last().cloned().unwrap();
    assert_eq!(asked["cameras"][0]["cameraId"], cam.as_str());
    assert!(asked["cameras"][0]["usage"]["mainBps"].as_u64().unwrap() > 0);
    // Only the owner makes the hub ask; everyone in scope sees the status.
    assert_eq!(
        h.call(Method::POST, "/v1/cloud-recording/refresh", Some(&member), None).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        h.call(Method::GET, "/v1/cloud-recording", Some(&member), None).await.0,
        StatusCode::OK
    );
    assert_eq!(
        h.call(
            Method::GET,
            &format!("/v1/cameras/{cam}/cloud-clips?date=2026-10-12"),
            Some(&owner),
            None
        )
        .await
        .0,
        StatusCode::CONFLICT,
        "no read credentials without a plan"
    );

    // A plan for the sub stream, 24/7, a week: credentials limited to that
    // stream's prefix (and reads to this camera).
    let plan = |streams: Value, write: Vec<String>, read: bool, state: &str| {
        let mut s = s3.lock().unwrap();
        let n = s.keys.len();
        let up = format!("up-{n}");
        let rd = format!("rd-{n}");
        s.keys.insert(up.clone(), (true, write.clone()));
        let reads: Vec<String> = [1, 3, 7, 14, 30, 60, 90, 180]
            .iter()
            .map(|d| format!("r{d}/{hub_id}/{cam}/"))
            .collect();
        s.keys.insert(rd.clone(), (false, reads));
        let creds = |k: &str| json!({ "accessKeyId": k, "secretAccessKey": "secret", "sessionToken": "token", "expiresAt": "2099-01-01T00:00:00.000Z" });
        cloud.lock().unwrap().answer = Some(json!({
            "cameras": [{ "cameraId": cam, "state": state, "streams": streams,
                          "endedAt": if state == "ended" { json!("2026-10-12T18:00:00.000Z") } else { Value::Null },
                          "deleteAt": if state == "ended" { json!("2026-11-11T18:00:00.000Z") } else { Value::Null } }],
            "storage": { "endpoint": s3_url, "region": "us-east-1", "bucket": "recordings" },
            "upload": if write.is_empty() { Value::Null } else { creds(&up) },
            "read": if read { creds(&rd) } else { Value::Null },
            "checkAgainAt": "2030-01-01T00:00:00.000Z",
        }));
    };
    let r7 = format!("r7/{hub_id}/{cam}/sub/");
    plan(
        json!([{ "stream": "sub", "record": "continuous", "retentionDays": 7, "schedule": null, "prefix": r7 }]),
        vec![r7.clone()],
        true,
        "active",
    );
    let (_, s, _) = refresh().await;
    assert_eq!(s["cameras"][0]["state"], "active", "{s}");
    assert_eq!(s["cameras"][0]["streams"][0]["record"], "continuous");

    // Two minutes of the sub stream and a stray main segment wait in the
    // spool: the sub ones go up sealed under their prefix, the main one
    // isn't in the plan and is dropped.
    let start = 1_791_828_000_000; // 2026-10-12T18:00:00Z
    let first = b"\0\0\0\x18ftypisom first minute of video".to_vec();
    spool_segment(&h, &cam, &r7, "sub", start, &first);
    spool_segment(&h, &cam, &r7, "sub", start + 60_000, b"\0\0\0\x18ftypisom second minute");
    spool_segment(&h, &cam, &format!("r30/{hub_id}/{cam}/main/"), "main", start, b"main");
    let (_, s, _) = refresh().await;
    assert_eq!(s["cameras"][0]["upload"]["uploaded"], 2, "{s}");
    assert_eq!(s["cameras"][0]["upload"]["pending"], 0);
    {
        let s3 = s3.lock().unwrap();
        let keys: Vec<&String> = s3.objects.keys().collect();
        assert_eq!(keys.len(), 2, "{keys:?}");
        assert!(
            keys.iter()
                .all(|k| k.starts_with(&format!("{r7}2026-10-12/")) && k.ends_with(".mp4.sealed"))
        );
        assert!(s3.objects.values().all(|b| b.starts_with(b"CSR1")), "sealed before it left");
        assert!(
            s3.objects.values().all(|b| !b.windows(6).any(|w| w == b"minute")),
            "no plaintext in the bucket"
        );
        assert!(s3.refused.is_empty(), "the hub never tried elsewhere: {:?}", s3.refused);
    }
    // The upload key can't write anywhere else, another camera included.
    {
        let other = object_store::aws::AmazonS3Builder::new()
            .with_endpoint(&s3_url)
            .with_allow_http(true)
            .with_region("us-east-1")
            .with_bucket_name("recordings")
            .with_access_key_id("up-0")
            .with_secret_access_key("secret")
            .with_token("token")
            .build()
            .unwrap();
        use object_store::ObjectStoreExt;
        let elsewhere = object_store::path::Path::from(format!("r7/{hub_id}/another-camera/sub/2026-10-12/x.mp4"));
        assert!(other.put(&elsewhere, object_store::PutPayload::from_static(b"x")).await.is_err());
        assert!(
            s3.lock().unwrap().refused.iter().any(|k| k.contains("another-camera")),
            "refused by the bucket"
        );
    }

    // Played back through the hub: listed by day, opened, with Range.
    let (status, days, _) = h
        .call(
            Method::GET,
            &format!("/v1/cameras/{cam}/cloud-clips/days?month=2026-10"),
            Some(&member),
            None,
        )
        .await;
    assert_eq!((status, &days), (StatusCode::OK, &json!({ "days": [12] })));
    let (_, list, _) = h
        .call(
            Method::GET,
            &format!("/v1/cameras/{cam}/cloud-clips?date=2026-10-12"),
            Some(&member),
            None,
        )
        .await;
    let clips = list["clips"].as_array().unwrap();
    assert_eq!(clips.len(), 2, "{list}");
    assert_eq!(clips[1]["startedAt"], "2026-10-12T18:00:00.000Z", "newest first");
    assert_eq!(
        (clips[1]["sealed"].as_bool(), clips[1]["kind"].as_str()),
        (Some(true), Some("continuous"))
    );
    let id = clips[1]["id"].as_str().unwrap().to_string();
    let (status, _, video) = h
        .call(Method::GET, &format!("/v1/cameras/{cam}/cloud-clips/{id}"), Some(&member), None)
        .await;
    assert_eq!((status, video), (StatusCode::OK, first.clone()));
    let ranged = Request::builder()
        .uri(format!("/v1/cameras/{cam}/cloud-clips/{id}"))
        .header("authorization", format!("Bearer {member}"))
        .header("range", "bytes=4-7")
        .body(Body::empty())
        .unwrap();
    let resp = h.app.clone().oneshot(ranged).await.unwrap();
    assert_eq!(resp.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(axum::body::to_bytes(resp.into_body(), 64).await.unwrap().as_ref(), b"ftyp");
    for bad in ["r7~sub~2026-10-12~..%2Fx.mp4", "r5~sub~2026-10-12~1_2_c_a.mp4"] {
        assert_eq!(
            h.call(Method::GET, &format!("/v1/cameras/{cam}/cloud-clips/{bad}"), Some(&owner), None)
                .await
                .0,
            StatusCode::NOT_FOUND
        );
    }

    // The plan changes (30 days, plus main events): segments of the old
    // prefix are dropped, the new prefixes take uploads.
    let r30 = format!("r30/{hub_id}/{cam}/sub/");
    let main = format!("r30/{hub_id}/{cam}/main/");
    plan(
        json!([
            { "stream": "sub", "record": "continuous", "retentionDays": 30, "schedule": null, "prefix": r30 },
            { "stream": "main", "record": "events", "retentionDays": 30, "schedule": null, "prefix": main },
        ]),
        vec![r30.clone(), main.clone()],
        true,
        "active",
    );
    spool_segment(&h, &cam, &r7, "sub", start + 120_000, b"old plan");
    spool_segment(&h, &cam, &r30, "sub", start + 180_000, b"new plan");
    let (_, s, _) = refresh().await;
    assert_eq!(s["cameras"][0]["streams"].as_array().unwrap().len(), 2);
    assert_eq!(s["cameras"][0]["upload"]["uploaded"], 3, "{s}");
    {
        let s3 = s3.lock().unwrap();
        assert_eq!(s3.objects.keys().filter(|k| k.starts_with(&r30)).count(), 1);
        assert_eq!(
            s3.objects.keys().filter(|k| k.starts_with(&r7)).count(),
            2,
            "nothing new under the old prefix"
        );
    }

    // The plan lapses: no uploads, nothing written for the cloud, what's in
    // the spool is dropped, and the clips stay playable until deleteAt.
    plan(json!([]), vec![], true, "ended");
    spool_segment(&h, &cam, &r30, "sub", start + 240_000, b"after the lapse");
    let (_, s, _) = refresh().await;
    let c = &s["cameras"][0];
    assert_eq!(
        (c["state"].as_str(), c["deleteAt"].as_str()),
        (Some("ended"), Some("2026-11-11T18:00:00.000Z")),
        "{s}"
    );
    assert_eq!(c["recording"], json!([]));
    assert_eq!(c["upload"]["pending"], 0);
    assert_eq!(s3.lock().unwrap().objects.len(), 3, "uploads stopped");
    let (status, _, video) = h
        .call(Method::GET, &format!("/v1/cameras/{cam}/cloud-clips/{id}"), Some(&owner), None)
        .await;
    assert_eq!((status, video), (StatusCode::OK, first.clone()), "still downloadable");
    // The hub's own recording goes on as before.
    assert_eq!(h.call(Method::GET, "/v1/clips", Some(&owner), None).await.0, StatusCode::OK);

    // A helper without cloud recording: not available, nothing kept.
    cloud.lock().unwrap().answer = None;
    let (_, s, _) = refresh().await;
    assert_eq!(
        (s["available"].as_bool(), s["cameras"][0]["state"].as_str()),
        (Some(false), Some("off")),
        "{s}"
    );
}

#[tokio::test]
async fn a_home_only_hub_has_no_cloud_recording() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner phone").await;
    h.add_camera(&owner).await;
    let (status, s, _) = h.call(Method::POST, "/v1/cloud-recording/refresh", Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(s["available"], false);
    assert_eq!(s["cameras"][0]["state"], "off");
    assert_eq!(s["timeZone"], "UTC");
}

/// The helper refuses the hub's first ask (`401`: it hasn't taken the hub's
/// key yet, as right after linking or turning Away on); once the rendezvous
/// says ready, the hub asks again at once, not after its backoff (a minute,
/// then up to 15), and the app never reads "this helper doesn't offer it".
#[tokio::test]
async fn a_refused_ask_is_asked_again_once_the_rendezvous_is_ready() {
    use axum::extract::ws::{Message, WebSocketUpgrade};
    use axum::response::IntoResponse;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    let asked = Arc::new(AtomicU32::new(0));
    let known = Arc::new(AtomicBool::new(false));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let rv = format!("ws://{}/rv", listener.local_addr().unwrap());
    let (a, k) = (Arc::clone(&asked), Arc::clone(&known));
    let (a2, k2) = (Arc::clone(&asked), Arc::clone(&known));
    let app = axum::Router::new()
        .route(
            "/v1/helper",
            axum::routing::get(move || {
                let rv = rv.clone();
                async move { axum::Json(json!({ "rendezvousUrl": rv })) }
            }),
        )
        .route(
            "/v1/recording/hub",
            axum::routing::post(move || {
                let (a, k) = (Arc::clone(&a), Arc::clone(&k));
                async move {
                    a.fetch_add(1, Ordering::SeqCst);
                    if !k.load(Ordering::SeqCst) {
                        return StatusCode::UNAUTHORIZED.into_response();
                    }
                    axum::Json(json!({ "cameras": [], "storage": null, "upload": null, "read": null,
                                       "checkAgainAt": "2030-01-01T00:00:00.000Z" }))
                    .into_response()
                }
            }),
        )
        .route(
            "/rv",
            axum::routing::get(move |ws: WebSocketUpgrade| {
                let (a, k) = (Arc::clone(&a2), Arc::clone(&k2));
                async move {
                    ws.on_upgrade(move |mut socket| async move {
                        let _ = socket
                            .send(Message::Text(json!({ "type": "challenge", "nonce": "n1" }).to_string().into()))
                            .await;
                        while let Some(Ok(msg)) = socket.recv().await {
                            let Message::Text(t) = msg else { continue };
                            let v: Value = serde_json::from_str(&t).unwrap_or_default();
                            if v["type"] != "hello" {
                                continue;
                            }
                            // Ready only after the hub's first ask was refused.
                            while a.load(Ordering::SeqCst) == 0 {
                                tokio::time::sleep(Duration::from_millis(20)).await;
                            }
                            k.store(true, Ordering::SeqCst);
                            let _ = socket.send(Message::Text(json!({ "type": "ready" }).to_string().into())).await;
                        }
                    })
                }
            }),
        );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let url = base.clone();
    let h = harness_with(Arc::new(SystemClock), move |o| o.cloud_url = Some(url)).await;
    let (owner, _) = h.pair("Owner phone").await;
    let mut available = Value::Null;
    for _ in 0..100 {
        available = h.call(Method::GET, "/v1/cloud-recording", Some(&owner), None).await.1["available"].clone();
        if available == true {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(available, true, "asked {} times", asked.load(Ordering::SeqCst));
    assert!(asked.load(Ordering::SeqCst) >= 2, "refused once, then asked again");
}

/// Phone only (ADR 0034): the cloud's plan isn't recorded by the hub inside
/// the app, which runs only while it's open; the camera uploads itself with
/// a login the cloud gives, and stops when the plan ends.
#[tokio::test]
async fn in_phone_only_the_camera_uploads_its_own_video() {
    let (cloud_url, cloud) = fake_recording_cloud().await;
    let url = cloud_url.clone();
    let h = harness_with(Arc::new(FakeClock::new(utc("2026-10-14T12:00:00Z"))), move |o| {
        o.this_phone = true;
        o.hosted_cloud_url = url;
    })
    .await;
    let (owner, _) = h.pair("This phone").await;
    let cam = h.add_camera(&owner).await["id"].as_str().unwrap().to_string();
    let hub_id = h.state.identity.hub_id.clone();
    let answer = |state: &str, record: &str| {
        let prefix = format!("r7/{hub_id}/{cam}/sub/");
        json!({
            "cameras": [{ "cameraId": cam, "state": state,
                          "streams": if state == "active" {
                              json!([{ "stream": "sub", "record": record, "retentionDays": 7, "schedule": null, "prefix": prefix }])
                          } else { json!([]) },
                          "endedAt": null, "deleteAt": if state == "ended" { json!("2026-11-13T12:00:00.000Z") } else { Value::Null } }],
            "storage": null, "upload": null, "read": null, "checkAgainAt": "2030-01-01T00:00:00.000Z",
        })
    };

    // A 24/7 plan: the camera is set to upload its sub stream itself, with
    // the cloud's login, and sends its test file; the hub writes nothing.
    cloud.lock().unwrap().answer = Some(answer("active", "continuous"));
    let (status, s, _) = h.call(Method::POST, "/v1/cloud-recording/refresh", Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{s}");
    let c = status_until(&h, &owner, "uploading itself", |c| c["selfUpload"] == true).await;
    assert_eq!(c["recording"], json!(["sub"]));
    assert_eq!(c["singleStream"], true, "one stream: the camera uploads it");
    assert_eq!(c["upload"]["lastError"], Value::Null);
    assert_eq!(cloud.lock().unwrap().logins, vec![json!({ "cameraId": cam })]);
    {
        let calls = h.calls.lock().unwrap();
        let up = calls.self_upload.clone().expect("set on the camera");
        assert_eq!(
            (up.host.as_str(), up.port, up.user.as_str()),
            ("ftps.test", 2121, "c0123456789abcd")
        );
        assert_eq!((up.stream, up.events, up.max_mb), (StreamId::Sub, false, 20));
        assert!(up.continuous.len() == 168 && up.continuous.iter().all(|h| *h));
        assert_eq!(calls.self_upload_tests, 1);
    }
    let spool = std::fs::read_dir(h.state.data_dir.join("cloud-spool")).unwrap().count();
    assert_eq!(spool, 0, "the hub doesn't record it too");

    // Asking again changes nothing: no new login while the camera is set.
    h.call(Method::POST, "/v1/cloud-recording/refresh", Some(&owner), None).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(cloud.lock().unwrap().logins.len(), 1);
    // And the hub doesn't keep asking: once at start, once per refresh.
    let asked = cloud.lock().unwrap().asked.len();
    assert!(asked <= 4, "asked {asked} times");

    // The plan ends: the camera stops uploading.
    cloud.lock().unwrap().answer = Some(answer("ended", "continuous"));
    h.call(Method::POST, "/v1/cloud-recording/refresh", Some(&owner), None).await;
    status_until(&h, &owner, "stopped", |c| c["selfUpload"] != true && c["state"] == "ended").await;
    for _ in 0..100 {
        if h.calls.lock().unwrap().self_upload_cleared == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(h.calls.lock().unwrap().self_upload.is_none(), "cleared on the camera");

    // A schedule needs a hub (the camera's week is in its own clock): said,
    // not set.
    cloud.lock().unwrap().answer = Some(answer("active", "schedule"));
    h.call(Method::POST, "/v1/cloud-recording/refresh", Some(&owner), None).await;
    let c = status_until(&h, &owner, "explained", |c| c["upload"]["lastError"].is_string()).await;
    assert_eq!(c["upload"]["lastError"], "schedules need a hub");
    assert_eq!(c["selfUpload"], Value::Null);
    assert!(h.calls.lock().unwrap().self_upload.is_none());
}

/// The first camera's cloud recording status once `ok` holds (the hub
/// works in the background).
async fn status_until(h: &Harness, token: &str, what: &str, ok: fn(&Value) -> bool) -> Value {
    for _ in 0..100 {
        let (_, s, _) = h.call(Method::GET, "/v1/cloud-recording", Some(token), None).await;
        if ok(&s["cameras"][0]) {
            return s["cameras"][0].clone();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("never {what}");
}

/// Phone only, encrypted with your key (ADR 0035): the ingest sealed the
/// camera's clip to the owner's key; the hub opens it only with that key,
/// which the app hands it.
#[tokio::test]
async fn in_phone_only_a_clip_sealed_with_the_owners_key_opens_with_it() {
    use base64::Engine as _;
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let (s3_url, s3) = fake_s3().await;
    let (cloud_url, cloud) = fake_recording_cloud().await;
    let url = cloud_url.clone();
    let h = harness_with(Arc::new(FakeClock::new(utc("2026-10-14T12:10:00Z"))), move |o| {
        o.this_phone = true;
        o.hosted_cloud_url = url;
    })
    .await;
    let (owner, _) = h.pair("This phone").await;
    let cam = h.add_camera(&owner).await["id"].as_str().unwrap().to_string();
    let hub_id = h.state.identity.hub_id.clone();
    let prefix = format!("r7/{hub_id}/{cam}/sub/");
    let reads: Vec<String> = [1, 3, 7, 14, 30, 60, 90, 180]
        .iter()
        .map(|d| format!("r{d}/{hub_id}/{cam}/"))
        .collect();
    s3.lock().unwrap().keys.insert("rd".into(), (false, reads));
    cloud.lock().unwrap().answer = Some(json!({
        "cameras": [{ "cameraId": cam, "state": "active",
                      "streams": [{ "stream": "sub", "record": "continuous", "retentionDays": 7, "schedule": null, "prefix": prefix }],
                      "endedAt": null, "deleteAt": null }],
        "storage": { "endpoint": s3_url, "region": "us-east-1", "bucket": "recordings" },
        "upload": null,
        "read": { "accessKeyId": "rd", "secretAccessKey": "secret", "sessionToken": "token", "expiresAt": "2099-01-01T00:00:00.000Z" },
        "checkAgainAt": "2030-01-01T00:00:00.000Z",
    }));
    // The ingest's clip, sealed to the owner's key: 2026-10-14T12:00Z, a minute.
    let seed = [7u8; 32];
    let public = camstead_clipseal::public_key(&seed).unwrap();
    let key_id = camstead_clipseal::key_id_text(&public);
    let object = format!("{prefix}2026-10-14/1791979200000_60000_c_0192a8f0-0000-7000-8000-00000000d201.mp4.sealed");
    let video = b"\0\0\0\x18ftypmp42 a camera's own minute".to_vec();
    s3.lock()
        .unwrap()
        .objects
        .insert(object.clone(), camstead_clipseal::seal(&public, &object, &video).unwrap());
    h.call(Method::POST, "/v1/cloud-recording/refresh", Some(&owner), None).await;

    let (status, list, _) = h
        .call(
            Method::GET,
            &format!("/v1/cameras/{cam}/cloud-clips?date=2026-10-14"),
            Some(&owner),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let id = list["clips"][0]["id"].as_str().expect("the clip is listed").to_string();
    let clip = format!("/v1/cameras/{cam}/cloud-clips/{id}");

    // Without the key: it says which key it needs.
    let (status, body, _) = h.call(Method::GET, &clip, Some(&owner), None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "needs_key");
    assert_eq!(body["error"]["details"]["keyId"], key_id.as_str());

    // A seed that isn't the key its id names is refused; the right one opens it.
    let wrong = json!({ "keys": [{ "keyId": key_id, "seed": b64.encode([9u8; 32]) }] });
    assert_eq!(
        h.call(Method::PUT, "/v1/cloud-recording/keys", Some(&owner), Some(wrong)).await.0,
        StatusCode::BAD_REQUEST
    );
    let keys = json!({ "keys": [{ "keyId": key_id, "seed": b64.encode(seed) }] });
    assert_eq!(
        h.call(Method::PUT, "/v1/cloud-recording/keys", Some(&owner), Some(keys.clone()))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    let (status, _, opened) = h.call(Method::GET, &clip, Some(&owner), None).await;
    assert_eq!((status, opened), (StatusCode::OK, video));

    // The contract's body (the app sends the same) and its error.
    let fixture: Value = serde_json::from_str(include_str!("../../../../contracts/fixtures/hub/cloud_recording_keys.json")).unwrap();
    assert_eq!(
        h.call(Method::PUT, "/v1/cloud-recording/keys", Some(&owner), Some(fixture)).await.0,
        StatusCode::NO_CONTENT
    );
    let (status, body, _) = h.call(Method::GET, &clip, Some(&owner), None).await;
    let shape: Value = serde_json::from_str(include_str!("../../../../contracts/fixtures/hub/error_needs_key.json")).unwrap();
    assert_eq!((status, &body["error"]["code"]), (StatusCode::CONFLICT, &shape["error"]["code"]));
    assert_eq!(
        body["error"]["details"].as_object().map(|d| d.keys().collect::<Vec<_>>()),
        shape["error"]["details"].as_object().map(|d| d.keys().collect::<Vec<_>>())
    );

    // A hub that isn't the one inside the app holds no keys.
    let home = harness_with(Arc::new(FakeClock::new(utc("2026-10-14T12:10:00Z"))), |_| {}).await;
    let (home_owner, _) = home.pair("Owner").await;
    assert_eq!(
        home.call(Method::PUT, "/v1/cloud-recording/keys", Some(&home_owner), Some(keys))
            .await
            .0,
        StatusCode::CONFLICT
    );
}

// ---------------------------------------------------------------- recording to the hub (ADR 0036)

/// A continuous segment (or, with `segment: None`, an event clip) planted
/// for a camera: a 10 fps file of `secs`, keyframe every second.
fn plant_video(h: &Harness, camera: &str, at: chrono::DateTime<chrono::Utc>, secs: u64, segment: Option<StreamId>) -> String {
    use camstead_media::mp4::{Fmp4Writer, Sample, VideoConfig, avcc_from_keyframe};
    let nal = |n: &[u8]| [&[0u8, 0, 0, 1][..], n].concat();
    let key = [
        nal(&[0x67, 0x42, 0xc0, 0x1e, 0xda, 0x02, 0x80, 0x2d, 0xd0]),
        nal(&[0x68, 0xce, 0x3c, 0x80]),
        nal(&[0x65, 0x88, 0x84]),
    ]
    .concat();
    let mut w = Fmp4Writer::new();
    let mut data = w.init_segment(&VideoConfig::Avc(avcc_from_keyframe(&key).unwrap()), 640, 360);
    for _ in 0..secs {
        let mut gop = vec![Sample {
            annexb: key.clone(),
            keyframe: true,
            duration: 9000,
        }];
        gop.extend((0..9).map(|_| Sample {
            annexb: nal(&[0x41, 0x9a]),
            keyframe: false,
            duration: 9000,
        }));
        data.extend(w.fragment(&gop));
    }
    let id = camstead_core::ids::new_id();
    std::fs::write(h.state.data_dir.join("clips").join(format!("{id}.mp4")), &data).unwrap();
    h.state
        .store
        .insert_clip(&camstead_store::ClipRecord {
            id: id.clone(),
            camera_id: camera.into(),
            started_at: at,
            duration_ms: secs * 1000,
            size_bytes: data.len() as u64,
            kinds: if segment.is_some() { vec![] } else { vec![Detection::Person] },
            kept: false,
            title: None,
            recording: false,
            thumbnail_event_id: None,
            manual: false,
            segment,
            timelapse: false,
        })
        .unwrap();
    id
}

#[tokio::test]
async fn recording_to_the_hub_and_one_timeline_per_day() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let cam = h.add_camera(&owner).await;
    let id = cam["id"].as_str().unwrap().to_string();
    let (viewer, _) = h.invite(&owner, json!({ "role": "viewer" }), "Viewer").await;
    let rec = format!("/v1/cameras/{id}/local-recording");

    // Events only by default, as before.
    let (status, r, _) = h.call(Method::GET, &rec, Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(
        r["plan"],
        json!({ "record": "events", "stream": "sub", "retentionDays": 7, "schedule": null, "audio": true })
    );
    assert_eq!(
        (r["continuous"].as_bool(), r["status"]["recording"].as_bool()),
        (Some(true), Some(false))
    );
    // Sound (2026-10-17): the fake camera's stream has none yet, and it has
    // no Record audio of its own.
    assert_eq!(r["audio"], json!({ "available": false, "followsCamera": false }));
    assert_eq!(r["streams"], json!(["sub"]));
    // Owners and admins only.
    assert_eq!(h.call(Method::GET, &rec, Some(&viewer), None).await.0, StatusCode::FORBIDDEN);
    let plan = json!({ "record": "continuous", "stream": "sub", "retentionDays": 3, "schedule": null, "audio": true });
    assert_eq!(
        h.call(Method::PUT, &rec, Some(&viewer), Some(plan.clone())).await.0,
        StatusCode::FORBIDDEN
    );
    // Bad plans.
    for (bad, code) in [
        (
            json!({ "record": "continuous", "stream": "sub", "retentionDays": 0, "schedule": null }),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({ "record": "schedule", "stream": "sub", "retentionDays": 7, "schedule": null }),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({ "record": "schedule", "stream": "sub", "retentionDays": 7, "schedule": { "kind": "hours", "rules": [] } }),
            StatusCode::BAD_REQUEST,
        ),
        // The fake camera has no HD stream.
        (
            json!({ "record": "continuous", "stream": "main", "retentionDays": 7, "schedule": null }),
            StatusCode::CONFLICT,
        ),
    ] {
        assert_eq!(h.call(Method::PUT, &rec, Some(&owner), Some(bad.clone())).await.0, code, "{bad}");
    }

    // 24/7: the writer waits for video the fake camera never sends.
    let (status, r, _) = h.call(Method::PUT, &rec, Some(&owner), Some(plan.clone())).await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(r["plan"], plan);
    let mut waiting = Value::Null;
    for _ in 0..40 {
        waiting = h.call(Method::GET, &rec, Some(&owner), None).await.1;
        if waiting["status"]["recording"] == true {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(waiting["status"]["recording"], true, "{waiting}");
    assert_eq!(waiting["status"]["capturing"], false);
    assert_eq!(waiting["status"]["reason"], "no_video");
    assert!(waiting["status"]["waitingSince"].is_string());
    // It's in the activity log.
    let (_, audit, _) = h.call(Method::GET, "/v1/audit", Some(&owner), None).await;
    assert!(
        audit["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["detail"] == "hub_recording:continuous"),
        "{audit}"
    );

    // A day: two contiguous minutes, a 5 s hole the hub logged, a third
    // minute, and an event clip in the middle.
    let day = chrono::Utc::now().date_naive();
    let t0 = day.and_hms_opt(9, 0, 0).unwrap().and_utc();
    let s1 = plant_video(&h, &id, t0, 60, Some(StreamId::Sub));
    let s2 = plant_video(&h, &id, t0 + chrono::Duration::seconds(60), 60, Some(StreamId::Sub));
    h.state
        .store
        .insert_gap(&camstead_store::GapRecord {
            id: camstead_core::ids::new_id(),
            camera_id: id.clone(),
            started_at: t0 + chrono::Duration::seconds(120),
            ended_at: t0 + chrono::Duration::seconds(125),
            reason: "no_video".into(),
        })
        .unwrap();
    let s3 = plant_video(&h, &id, t0 + chrono::Duration::seconds(125), 60, Some(StreamId::Sub));
    let clip = plant_video(&h, &id, t0 + chrono::Duration::seconds(70), 12, None);

    // History lists the event clip, never the minutes.
    let (_, page, _) = h.call(Method::GET, "/v1/clips", Some(&viewer), None).await;
    let listed: Vec<&str> = page["clips"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(listed, vec![clip.as_str()]);

    // The timeline (viewers see it too): runs, the clip, the gap, the SD
    // card's recordings of the day; no cloud plan.
    let (status, t, _) = h
        .call(Method::GET, &format!("/v1/cameras/{id}/timeline?date={day}"), Some(&viewer), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{t}");
    assert_eq!(t["timeZone"], "UTC");
    assert_eq!(t["sources"], json!({ "hub": "ok", "sd": "ok", "cloud": "off" }));
    let of = |kind: &str| -> Vec<Value> {
        t["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["source"] == kind)
            .cloned()
            .collect()
    };
    let runs = of("continuous");
    assert_eq!(runs.len(), 2, "{t}");
    assert_eq!(runs[0]["segments"], 2);
    assert_eq!(runs[0]["start"], camstead_core::time::format(&t0));
    assert_eq!(runs[0]["end"], camstead_core::time::format(&(t0 + chrono::Duration::seconds(120))));
    assert_eq!(runs[1]["segments"], 1);
    assert_eq!(of("clip").len(), 1);
    assert_eq!(of("clip")[0]["clipId"], clip.as_str());
    let gaps = of("gap");
    assert!(gaps.iter().any(|g| g["reason"] == "no_video" && g["ongoing"] == false), "{t}");
    // The writer waits for video since a moment ago: not a gap yet (the
    // first keyframe has 10 s).
    assert!(!gaps.iter().any(|g| g["ongoing"] == true), "{t}");
    // The fake card has a recording at 06:51:52 New York summer time.
    assert!(
        of("sd").iter().any(|r| r["start"].as_str().unwrap().ends_with("10:51:52.000Z")),
        "{t}"
    );
    // Asking for the hub alone skips the others.
    let (_, only, _) = h
        .call(
            Method::GET,
            &format!("/v1/cameras/{id}/timeline?date={day}&sources=hub"),
            Some(&owner),
            None,
        )
        .await;
    assert_eq!(only["sources"], json!({ "hub": "ok", "sd": "skipped", "cloud": "skipped" }));
    assert_eq!(
        h.call(
            Method::GET,
            &format!("/v1/cameras/{id}/timeline?date=17-10-2026"),
            Some(&owner),
            None
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );

    // Playing from a time: the segment that holds it, then the next.
    let at = camstead_core::time::format(&(t0 + chrono::Duration::seconds(90)));
    let (status, segs, _) = h
        .call(
            Method::GET,
            &format!("/v1/cameras/{id}/segments?at={at}&limit=2"),
            Some(&viewer),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{segs}");
    let ids: Vec<&str> = segs["segments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec![s2.as_str(), s3.as_str()]);
    assert_eq!(segs["segments"][0]["continuous"], true);
    let (status, _, bytes) = h.call(Method::GET, &format!("/v1/clips/{s1}"), Some(&viewer), None).await;
    assert_eq!((status, &bytes[4..8]), (StatusCode::OK, &b"ftyp"[..]));

    // Saved, a minute is a History clip; continuous video is cut only into a
    // new clip.
    let (_, c, _) = h
        .call(
            Method::PATCH,
            &format!("/v1/clips/{s1}"),
            Some(&owner),
            Some(json!({ "kept": true })),
        )
        .await;
    assert_eq!((c["kept"].as_bool(), c["continuous"].as_bool()), (Some(true), Some(true)));
    assert!(c["expiresAt"].is_null());
    let (_, page, _) = h.call(Method::GET, "/v1/clips", Some(&owner), None).await;
    assert_eq!(page["clips"].as_array().unwrap().len(), 2);
    let trim = |save: bool| json!({ "startMs": 10_000, "endMs": 20_000, "saveAsNew": save });
    assert_eq!(
        h.call(Method::POST, &format!("/v1/clips/{s2}/trim"), Some(&owner), Some(trim(false)))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    let (status, cut, _) = h
        .call(Method::POST, &format!("/v1/clips/{s2}/trim"), Some(&owner), Some(trim(true)))
        .await;
    assert_eq!(status, StatusCode::OK, "{cut}");
    assert!(cut.get("continuous").is_none(), "a cut is a clip of its own: {cut}");
    // Unsaved minutes are counted apart from clips.
    let (_, storage, _) = h.call(Method::GET, "/v1/storage", Some(&owner), None).await;
    assert_eq!(storage["continuousCount"], 2, "{storage}");

    // Retention: minutes older than the camera's days go, saved ones stay.
    let old = plant_video(&h, &id, chrono::Utc::now() - chrono::Duration::days(4), 60, Some(StreamId::Sub));
    let old_saved = plant_video(&h, &id, chrono::Utc::now() - chrono::Duration::days(5), 60, Some(StreamId::Sub));
    h.state.store.set_clip_kept(&old_saved, true).unwrap();
    assert_eq!(h.state.local_recording.prune(), 1);
    assert!(h.state.store.clip(&old).unwrap().is_none());
    assert!(h.state.store.clip(&old_saved).unwrap().is_some());

    // Off: events keep their pictures and get no clip.
    let off = json!({ "record": "off", "stream": "sub", "retentionDays": 3, "schedule": null });
    let (status, r, _) = h.call(Method::PUT, &rec, Some(&owner), Some(off)).await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert!(!h.state.recorder.event_clips(&id));
    eventually("the writer stops", || {
        h.state.local_recording.status(&id).is_ok_and(|s| !s.status.recording)
    })
    .await;
}

// ---- exports, the card's week, HD card files, longer recordings (2026-10-17)

#[tokio::test]
async fn exports_join_minutes_into_one_video_in_parts_through_the_tunnel() {
    let h = harness().await;
    let (owner, owner_id, key) = pair_with_key(&h, "Owner").await;
    let cam = h.add_camera(&owner).await;
    let id = cam["id"].as_str().unwrap().to_string();
    let (viewer, _) = h.invite(&owner, json!({ "role": "viewer" }), "Viewer").await;
    // Three minutes; a 10 s hole before the third.
    for at in ["2026-10-17T18:37:00Z", "2026-10-17T18:38:00Z", "2026-10-17T18:39:10Z"] {
        plant_video(&h, &id, utc(at), 60, Some(StreamId::Sub));
    }
    let exports = format!("/v1/cameras/{id}/exports");
    let span = json!({ "from": "2026-10-17T18:37:30.500Z", "to": "2026-10-17T18:39:40.000Z" });
    // Exports keep Clip storage's free share of the test machine's real
    // disk (10 % by default): 1 %, so a nearly full one doesn't fail this.
    let keep = json!({ "target": { "kind": "hub" }, "retentionDays": 30, "hubDays": 2, "whenFull": "delete_oldest", "keepFreePercent": 1 });
    assert_eq!(
        h.call(Method::PUT, "/v1/storage/target", Some(&owner), Some(keep)).await.0,
        StatusCode::OK
    );

    // Bad spans, a stream the camera doesn't have, a span with nothing.
    for (bad, code) in [
        (
            json!({ "from": "2026-10-17T18:37:00Z", "to": "2026-10-17T18:37:00Z" }),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({ "from": "2026-10-17T18:00:00Z", "to": "2026-10-17T19:00:01Z" }),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({ "from": "2026-10-17T18:37:00Z", "to": "2026-10-17T18:40:00Z", "stream": "main" }),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({ "from": "2026-10-17T20:00:00Z", "to": "2026-10-17T20:10:00Z" }),
            StatusCode::CONFLICT,
        ),
    ] {
        let (status, body, _) = h.call(Method::POST, &exports, Some(&owner), Some(bad.clone())).await;
        assert_eq!(status, code, "{bad}: {body}");
    }

    // The viewer exports (anyone who sees the camera can).
    let (status, made, _) = h.call(Method::POST, &exports, Some(&viewer), Some(span.clone())).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!((made["stream"].as_str(), made["segments"].as_u64()), (Some("sub"), Some(3)));
    let eid = made["id"].as_str().unwrap().to_string();
    let meta = format!("/v1/exports/{eid}");
    let mut ready = Value::Null;
    for _ in 0..100 {
        ready = h.call(Method::GET, &meta, Some(&viewer), None).await.1;
        if ready["state"] == "ready" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(ready["state"], "ready", "{ready}");
    // Cut at keyframes: from a's 30 s, all of b, c's first 30 s; the hole left out.
    assert_eq!(ready["startedAt"], "2026-10-17T18:37:30.000Z");
    assert_eq!(
        (ready["durationMs"].as_u64(), ready["skippedMs"].as_u64()),
        (Some(120_000), Some(10_000))
    );
    assert_eq!(ready["audio"], false, "these minutes have no sound");
    assert!(ready["expiresAt"].is_string());

    // Another device's export isn't there for a viewer; the owner sees it.
    let (other, _) = h.invite(&owner, json!({ "role": "viewer" }), "Other").await;
    assert_eq!(h.call(Method::GET, &meta, Some(&other), None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(h.call(Method::GET, &meta, Some(&owner), None).await.0, StatusCode::OK);

    // The video, whole and in parts.
    let video = format!("{meta}/video");
    let (status, _, whole) = h.call(Method::GET, &video, Some(&viewer), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(whole.len() as u64, ready["sizeBytes"].as_u64().unwrap());
    assert_eq!(camstead_media::mp4::duration_ticks(&whole), 120 * 90_000);
    let req = Request::builder()
        .uri(&video)
        .header("authorization", format!("Bearer {viewer}"))
        .header("range", "bytes=100-199")
        .body(Body::empty())
        .unwrap();
    let resp = h.app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::PARTIAL_CONTENT);
    let part = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    assert_eq!(&part[..], &whole[100..200]);
    // Through the remote tunnel, a frame's `range` is the request's Range.
    let mut phone = Phone::connect(&h, &key, &owner_id, false).await;
    let (status, got) = phone.fetch(&video, "bytes=0-1023").await;
    assert_eq!((status, &got[..]), (206, &whole[..1024]));
    let (status, got) = phone.fetch(&video, &format!("bytes=1024-{}", whole.len() - 1)).await;
    assert_eq!((status, got.len()), (206, whole.len() - 1024));

    // One being prepared per device; four at most kept (the oldest goes).
    for _ in 0..4 {
        let (status, e, _) = h.call(Method::POST, &exports, Some(&owner), Some(span.clone())).await;
        assert_eq!(status, StatusCode::CREATED, "{e}");
        let path = format!("/v1/exports/{}", e["id"].as_str().unwrap());
        for _ in 0..100 {
            if h.call(Method::GET, &path, Some(&owner), None).await.1["state"] == "ready" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
    assert_eq!(
        h.call(Method::GET, &meta, Some(&viewer), None).await.0,
        StatusCode::NOT_FOUND,
        "the oldest went"
    );

    // Deleted.
    let (status, e, _) = h.call(Method::POST, &exports, Some(&viewer), Some(span.clone())).await;
    assert_eq!(status, StatusCode::CREATED, "{e}");
    let path = format!("/v1/exports/{}", e["id"].as_str().unwrap());
    assert_eq!(h.call(Method::DELETE, &path, Some(&viewer), None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(h.call(Method::GET, &path, Some(&viewer), None).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_cards_week_hd_card_files_and_longer_recordings() {
    use camstead_core::delivery::{AlarmWeek, Trigger};
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let cam = h.add_camera(&owner).await;
    let id = cam["id"].as_str().unwrap().to_string();
    let (viewer, _) = h.invite(&owner, json!({ "role": "viewer" }), "Viewer").await;
    let week = format!("/v1/cameras/{id}/sd-schedule");

    // A card without schedules.
    let (status, body, _) = h.call(Method::GET, &week, Some(&owner), None).await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("unsupported"))
    );
    h.calls.lock().unwrap().sd_schedule = Some(
        camstead_core::recordings::SdSchedule {
            revision: String::new(),
            schedule: vec![
                AlarmWeek::always(Trigger::Motion),
                AlarmWeek::always(Trigger::Person),
                AlarmWeek::never(Trigger::Timer),
            ],
            streams: vec![StreamId::Main, StreamId::Sub],
        }
        .sealed(),
    );
    assert_eq!(h.call(Method::GET, &week, Some(&viewer), None).await.0, StatusCode::FORBIDDEN);
    let (status, read, _) = h.call(Method::GET, &week, Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{read}");
    assert_eq!(read["schedule"][2]["trigger"], "timer");
    assert_eq!(read["streams"], json!(["main", "sub"]));
    // Nights around the clock: Sunday 00:00–06:00 each day of the week.
    let nights: String = (0..7).map(|_| format!("{}{}", "1".repeat(6), "0".repeat(18))).collect();
    let patch = json!({ "revision": read["revision"], "schedule": [ { "trigger": "timer", "hours": nights } ] });
    let (status, after, _) = h.call(Method::PUT, &week, Some(&owner), Some(patch.clone())).await;
    assert_eq!(status, StatusCode::OK, "{after}");
    assert_eq!(after["schedule"][2]["hours"], nights.as_str());
    assert_eq!(after["schedule"][0]["hours"], "1".repeat(168), "the rest as it was");
    assert_ne!(after["revision"], read["revision"]);
    assert_eq!(h.calls.lock().unwrap().sd_schedule_writes.len(), 1);
    // Stale, a trigger the card doesn't have, a broken week.
    let (status, body, _) = h.call(Method::PUT, &week, Some(&owner), Some(patch)).await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("setting_changed"))
    );
    for (schedule, code) in [
        (json!([ { "trigger": "pet", "hours": "1".repeat(168) } ]), StatusCode::CONFLICT),
        (json!([ { "trigger": "timer", "hours": "1" } ]), StatusCode::BAD_REQUEST),
    ] {
        let p = json!({ "revision": after["revision"], "schedule": schedule });
        assert_eq!(h.call(Method::PUT, &week, Some(&owner), Some(p)).await.0, code);
    }
    let (_, log, _) = h.call(Method::GET, "/v1/audit", Some(&owner), None).await;
    assert!(
        log["entries"].as_array().unwrap().iter().any(|e| e["detail"] == "sdSchedule"),
        "{log}"
    );

    // HD card files: the same moments from the main stream.
    let (status, hd, _) = h
        .call(
            Method::GET,
            &format!("/v1/cameras/{id}/recordings?date=2026-10-08&stream=main"),
            Some(&owner),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{hd}");
    assert!(hd["recordings"].as_array().unwrap().iter().all(|r| r["stream"] == "main"), "{hd}");
    let (_, sd, _) = h
        .call(
            Method::GET,
            &format!("/v1/cameras/{id}/recordings?date=2026-10-08"),
            Some(&owner),
            None,
        )
        .await;
    assert!(sd["recordings"].as_array().unwrap().iter().all(|r| r["stream"] == "sub"), "{sd}");
    assert_ne!(hd["recordings"][0]["id"], sd["recordings"][0]["id"]);

    // Manual recordings run up to 30 minutes and 2 GiB.
    let (status, idle, _) = h
        .call(Method::GET, &format!("/v1/cameras/{id}/recording"), Some(&owner), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(idle, clips_fixture("manual_recording_idle_long.json"));
}

#[tokio::test]
async fn the_hubs_clips_follow_the_cameras_own_record_audio_and_the_plan() {
    let h = harness().await;
    // A camera with its own Record audio, on.
    h.calls.lock().unwrap().record_audio = Some(true);
    let (owner, _) = h.pair("Owner").await;
    let cam = h.add_camera(&owner).await;
    let id = cam["id"].as_str().unwrap().to_string();
    let rec = format!("/v1/cameras/{id}/local-recording");
    let (_, r, _) = h.call(Method::GET, &rec, Some(&owner), None).await;
    assert_eq!(r["audio"]["followsCamera"], true, "{r}");
    assert!(h.state.recorder.keeps_audio(&id));

    // Switched off through the hub: its clips leave the sound out (the
    // stream may keep it), whatever the plan says.
    let patch = json!({ "field": "recordAudio", "value": false, "expected": true });
    let (status, s, _) = h
        .call(
            Method::PATCH,
            &format!("/v1/cameras/{id}/settings/sounds"),
            Some(&owner),
            Some(patch),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{s}");
    assert_eq!(h.state.cameras.record_audio(&id), Some(false));
    let plan = json!({ "record": "events", "stream": "sub", "retentionDays": 7, "schedule": null, "audio": true });
    let (_, r, _) = h.call(Method::PUT, &rec, Some(&owner), Some(plan.clone())).await;
    assert_eq!(r["audio"]["available"], false, "{r}");
    assert!(!h.state.recorder.keeps_audio(&id));

    // On again; then the hub's own switch off.
    let patch = json!({ "field": "recordAudio", "value": true, "expected": false });
    h.call(
        Method::PATCH,
        &format!("/v1/cameras/{id}/settings/sounds"),
        Some(&owner),
        Some(patch),
    )
    .await;
    h.call(Method::PUT, &rec, Some(&owner), Some(plan)).await;
    assert!(h.state.recorder.keeps_audio(&id));
    let off = json!({ "record": "events", "stream": "sub", "retentionDays": 7, "schedule": null, "audio": false });
    let (_, r, _) = h.call(Method::PUT, &rec, Some(&owner), Some(off)).await;
    assert_eq!(r["plan"]["audio"], false);
    assert!(!h.state.recorder.keeps_audio(&id));
}

fn clips_fixture(name: &str) -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../contracts/fixtures/clips")
        .join(name);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// Sound alerts the hub hears itself (ADR 0117): off until the owner or an
/// admin turns them on; then the camera lists the kinds, and what the hub
/// hears joins the camera's own detections without ending them.
#[tokio::test]
async fn sound_alerts_are_chosen_per_camera_and_join_the_cameras_detections() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let (admin, _) = h.invite(&owner, json!({ "role": "admin" }), "Admin").await;
    let (member, _) = h.invite(&owner, json!({ "role": "member" }), "Member").await;
    let cam = h.add_camera(&owner).await;
    let id = cam["id"].as_str().unwrap().to_string();
    eventually("event subscription", || h.events.receiver_count() > 0).await;
    let path = format!("/v1/cameras/{id}/sound-detection");

    assert_eq!(h.call(Method::GET, &path, None, None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(h.call(Method::GET, &path, Some(&member), None).await.0, StatusCode::FORBIDDEN);
    let (status, read, _) = h.call(Method::GET, &path, Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(read, json!({ "loud": false, "cry": false, "sensitivity": 50 }));
    assert!(!cam["capabilities"]["detections"].as_array().unwrap().contains(&json!("sound")));
    let bad = json!({ "sensitivity": 0 });
    assert_eq!(h.call(Method::PUT, &path, Some(&owner), Some(bad)).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(
        h.call(Method::PUT, &path, Some(&member), Some(json!({ "loud": true }))).await.0,
        StatusCode::FORBIDDEN
    );

    // Loud sound on: listed, stored, kept over a restart of the hub's view.
    let (status, set, _) = h
        .call(Method::PUT, &path, Some(&admin), Some(json!({ "loud": true, "sensitivity": 70 })))
        .await;
    assert_eq!(status, StatusCode::OK, "{set}");
    assert_eq!(set, json!({ "loud": true, "cry": false, "sensitivity": 70 }));
    assert_eq!(
        h.state.store.camera_sound(&id).unwrap().as_deref(),
        Some(r#"{"loud":true,"cry":false,"sensitivity":70}"#)
    );
    let (_, cam, _) = h.call(Method::GET, &format!("/v1/cameras/{id}"), Some(&owner), None).await;
    let kinds = cam["capabilities"]["detections"].as_array().unwrap();
    assert!(kinds.contains(&json!("sound")) && !kinds.contains(&json!("cry")), "{kinds:?}");
    assert_eq!(cam["activity"]["sound"], false);

    // The camera sees a person; the hub hears a loud sound: two events,
    // and the camera's all clear doesn't end the hub's.
    h.events.send(DriverEvent::Detections(BTreeSet::from([Detection::Person]))).unwrap();
    eventually("person event", || h.state.store.events(None, None, None, 10).unwrap().len() == 1).await;
    h.state.cameras.hear(&id, true, false).unwrap();
    let sound = h.state.store.events(None, Some(Detection::Sound), None, 10).unwrap();
    assert_eq!(sound.len(), 1);
    assert!(sound[0].ended_at.is_none());
    h.events.send(DriverEvent::Detections(BTreeSet::new())).unwrap();
    eventually("person ends", || {
        h.state.store.events(None, Some(Detection::Person), None, 10).unwrap()[0]
            .ended_at
            .is_some()
    })
    .await;
    assert!(h.state.store.event(&sound[0].id).unwrap().unwrap().ended_at.is_none(), "still loud");
    let (_, live, _) = h.call(Method::GET, &format!("/v1/cameras/{id}"), Some(&owner), None).await;
    assert_eq!(
        (live["activity"]["sound"].clone(), live["activity"]["person"].clone()),
        (json!(true), json!(false))
    );
    // History filters by it.
    let (_, page, _) = h.call(Method::GET, "/v1/events?kind=sound", Some(&owner), None).await;
    assert_eq!(page["events"].as_array().unwrap().len(), 1);
    // Quiet again ends it.
    h.state.cameras.hear(&id, false, false).unwrap();
    assert!(h.state.store.event(&sound[0].id).unwrap().unwrap().ended_at.is_some());

    // Crying asked for: listed where this hub can afford the classifier.
    let (status, set, _) = h.call(Method::PUT, &path, Some(&owner), Some(json!({ "cry": true }))).await;
    assert_eq!(status, StatusCode::OK, "{set}");
    let (_, cam, _) = h.call(Method::GET, &format!("/v1/cameras/{id}"), Some(&owner), None).await;
    let kinds = cam["capabilities"]["detections"].as_array().unwrap();
    assert_eq!(
        kinds.contains(&json!("cry")),
        set.get("cryUnavailable").is_none(),
        "{set} {kinds:?}"
    );
    assert_eq!(set["cry"], true);

    // Privacy mode: the hub hears nothing.
    h.events.send(DriverEvent::Privacy(true)).unwrap();
    eventually("privacy", || status_of(&h, &id) == CameraStatus::Privacy).await;
    h.state.cameras.hear(&id, true, true).unwrap();
    assert_eq!(
        h.state.store.events(None, Some(Detection::Sound), None, 10).unwrap().len(),
        1,
        "no new event"
    );
}

/// The hub's local AI per camera (ADR 0113, 2026-12-05): on until the owner
/// or an admin turns it off; while off, what the AI sees on that camera
/// raises nothing. Each switch, and each sound alert switched (ADR 0117),
/// is a line in the activity log.
#[tokio::test]
async fn the_hubs_ai_is_switched_per_camera_and_audited() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let (admin, _) = h.invite(&owner, json!({ "role": "admin" }), "Admin").await;
    let (member, _) = h.invite(&owner, json!({ "role": "member" }), "Member").await;
    let cam = h.add_camera(&owner).await;
    let id = cam["id"].as_str().unwrap().to_string();
    eventually("event subscription", || h.events.receiver_count() > 0).await;
    let path = format!("/v1/cameras/{id}/ai");

    assert_eq!(h.call(Method::GET, &path, Some(&member), None).await.0, StatusCode::FORBIDDEN);
    let (status, read, _) = h.call(Method::GET, &path, Some(&admin), None).await;
    assert_eq!((status, read), (StatusCode::OK, json!({ "on": true, "describe": "everything" })));
    let off = json!({ "on": false });
    let is_off = json!({ "on": false, "describe": "everything" });
    assert_eq!(
        h.call(Method::PUT, &path, Some(&member), Some(off.clone())).await.0,
        StatusCode::FORBIDDEN
    );

    // Off: stored, and a pet the AI sees during motion raises nothing.
    let (status, set, _) = h.call(Method::PUT, &path, Some(&admin), Some(off.clone())).await;
    assert_eq!((status, set), (StatusCode::OK, is_off));
    assert!(h.state.store.camera_ai_off(&id).unwrap());
    // The same again changes nothing, and isn't logged twice.
    h.call(Method::PUT, &path, Some(&admin), Some(off)).await;
    h.events.send(DriverEvent::Detections(BTreeSet::from([Detection::Motion]))).unwrap();
    eventually("motion", || {
        h.state.cameras.get(&id).unwrap().activity.get(&Detection::Motion) == Some(&true)
    })
    .await;
    let pet = camstead_core::hub_zones::Position {
        kind: Detection::Pet,
        x: 100,
        y: 100,
        width: 200,
        height: 400,
        score: Some(90),
    };
    let labels = std::collections::BTreeMap::from([(Detection::Pet, vec!["dog".to_string()])]);
    h.state.cameras.ai_seen(&id, &[pet], &labels);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let by_hub = || -> Vec<Detection> {
        let all = h.state.store.events(None, None, None, 50).unwrap();
        let ai = |e: &camstead_store::EventRecord| camstead_hub::cameras::api_event(&h.state.store, e).ai;
        all.iter().filter(|e| ai(e).is_some_and(|a| a.by_hub)).map(|e| e.kind).collect()
    };
    assert!(by_hub().is_empty());

    // On again: the same sight is a pet; a person isn't the hub's to raise, as
    // the camera reports people itself.
    let (_, set, _) = h.call(Method::PUT, &path, Some(&owner), Some(json!({ "on": true }))).await;
    assert_eq!(set, json!({ "on": true, "describe": "everything" }));
    let person = camstead_core::hub_zones::Position {
        kind: Detection::Person,
        ..pet
    };
    let mut labels = labels;
    labels.insert(Detection::Person, vec!["person".to_string()]);
    h.state.cameras.ai_seen(&id, &[pet, person], &labels);
    eventually("the AI's pet", || by_hub() == [Detection::Pet]).await;
    assert_eq!(h.state.cameras.get(&id).unwrap().activity.get(&Detection::Person), Some(&false));

    // Sound alerts switched: one line per kind; the sensitivity is a setting.
    let sound = format!("/v1/cameras/{id}/sound-detection");
    h.call(Method::PUT, &sound, Some(&owner), Some(json!({ "loud": true, "sensitivity": 60 })))
        .await;
    h.call(Method::PUT, &sound, Some(&owner), Some(json!({ "loud": false }))).await;

    let (_, log, _) = h.call(Method::GET, "/v1/audit", Some(&owner), None).await;
    let mut lines: Vec<(String, String, String, String)> = log["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| ["aiSwitched", "soundSwitched", "cameraSettings"].contains(&e["action"].as_str().unwrap()))
        .map(|e| {
            let s = |k: &str| e[k].as_str().unwrap_or_default().to_string();
            (s("actor"), s("action"), s("subject"), s("detail"))
        })
        .collect();
    let name = cam["name"].as_str().unwrap().to_string();
    let line = |who: &str, action: &str, detail: &str| (who.to_string(), action.to_string(), name.clone(), detail.to_string());
    // Lines written in the same millisecond have no order of their own.
    lines.sort();
    let mut want = vec![
        line("Owner", "soundSwitched", "loud off"),
        line("Owner", "soundSwitched", "loud on"),
        line("Owner", "cameraSettings", "sound detection"),
        line("Owner", "aiSwitched", "on"),
        line("Admin", "aiSwitched", "off"),
    ];
    want.sort();
    assert_eq!(lines, want, "{log}");
}

/// A noisy room (ADR 0117): every `sound` event is kept, but a camera's
/// sounds alert three times in a row, then once every 20 minutes; other
/// kinds and other cameras' sounds aren't held by it. On top, a busy
/// camera alerts once a spell per kind (ADR 0019, 2026-12-10).
#[tokio::test]
async fn a_noisy_room_alerts_a_few_times_and_keeps_every_event() {
    let clock = Arc::new(FakeClock::new(utc("2026-12-05T14:30:00Z")));
    let h = harness_with_clock(clock.clone()).await;
    let (owner, _) = h.pair("Owner").await;
    h.add_camera(&owner).await;
    let (status, _, _) = h.call(Method::PUT, "/v1/mode", Some(&owner), Some(json!({ "mode": "away" }))).await;
    assert_eq!(status, StatusCode::OK);
    eventually("event subscription", || h.events.receiver_count() > 0).await;
    // A short moment (ADR 0019, 2026-12-10), so 100 events don't take minutes.
    h.state.cameras.set_moment_window(Duration::from_millis(20));
    let mut ws = h.state.ws.subscribe();
    let events = || h.state.store.events(None, None, None, 500).unwrap();
    // One event of `kind`: whether an update about it alerted. `gap`
    // seconds after the last one.
    let mut heard = async |kind: Detection, gap: i64| {
        let before = events().len();
        clock.advance(chrono::Duration::seconds(gap));
        h.events.send(DriverEvent::Detections([kind].into())).unwrap();
        eventually("the event", || events().len() == before + 1).await;
        h.events.send(DriverEvent::Detections(Default::default())).unwrap();
        eventually("its end", || events().iter().all(|e| e.ended_at.is_some())).await;
        // Its moment closes.
        tokio::time::sleep(Duration::from_millis(80)).await;
        let mut announced = false;
        let mut notify = false;
        while let Ok(m) = ws.try_recv() {
            if let WsMessage::Event { event, notify: n } = m
                && event.kind == kind
            {
                announced = true;
                notify |= n;
            }
        }
        assert!(announced, "announced");
        notify
    };
    let mut alerted = Vec::new();
    // Two quiet minutes apart, so only the sound gate holds them.
    let quiet = camstead_core::notify::ALERT_QUIET_SECS;
    for _ in 0..5 {
        alerted.push(heard(Detection::Sound, quiet).await);
    }
    assert_eq!(alerted, [true, true, true, false, false]);
    assert!(heard(Detection::Person, quiet).await, "other kinds aren't held");
    clock.advance(chrono::Duration::minutes(20));
    assert!(heard(Detection::Sound, quiet).await, "one more after 20 minutes");
    assert!(!heard(Detection::Sound, quiet).await);
    // A busy spell of people 9 s apart: the first alerts, then one reminder
    // 15 minutes after it; crying always alerts.
    let mut people = Vec::new();
    for _ in 0..101 {
        people.push(heard(Detection::Person, 9).await);
    }
    assert_eq!(people.iter().filter(|a| **a).count(), 2, "{people:?}");
    assert!(people[0] && people[100], "{people:?}");
    assert!(
        heard(Detection::Cry, 1).await && heard(Detection::Cry, 1).await,
        "crying isn't held by the spell"
    );
    assert_eq!(events().len(), 8 + 101 + 2, "every event kept");
}

// ---------------------------------------------------------------- pre-public limits

/// Cloud AI needs the owner's yes on the hub itself (ADR 0116, 2026-12-10):
/// off by default, everyone can read it, only the owner switches it, and a
/// switch is in the activity log.
#[tokio::test]
async fn cloud_ai_is_the_owners_switch_on_the_hub() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let (admin, _) = h.invite(&owner, json!({ "role": "admin" }), "Admin").await;
    let (viewer, _) = h.invite(&owner, json!({ "role": "viewer" }), "Mum").await;
    let path = "/v1/ai/cloud";
    for token in [&owner, &viewer] {
        assert_eq!(h.call(Method::GET, path, Some(token), None).await.1, json!({ "on": false }));
    }
    assert!(!camstead_hub::cloud_ai::hub_on(&h.state.store));
    assert_eq!(
        h.call(Method::PUT, path, Some(&admin), Some(json!({ "on": true }))).await.0,
        StatusCode::FORBIDDEN
    );
    for _ in 0..2 {
        let (status, body, _) = h.call(Method::PUT, path, Some(&owner), Some(json!({ "on": true }))).await;
        assert_eq!((status, body), (StatusCode::OK, json!({ "on": true })));
    }
    assert!(camstead_hub::cloud_ai::hub_on(&h.state.store));
    assert_eq!(h.call(Method::GET, path, Some(&viewer), None).await.1, json!({ "on": true }));
    h.call(Method::PUT, path, Some(&owner), Some(json!({ "on": false }))).await;
    assert!(!camstead_hub::cloud_ai::hub_on(&h.state.store));
    let (_, log, _) = h.call(Method::GET, "/v1/audit", Some(&owner), None).await;
    let switched: Vec<&str> = log["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["action"] == "aiSwitched")
        .map(|e| e["detail"].as_str().unwrap())
        .collect();
    assert_eq!(switched, ["cloud off", "cloud on"], "once per change, newest first");
}

/// What Cloud AI describes on a camera (ADR 0123): everyone who manages the
/// hub reads it, only the owner changes it, and it's in the activity log.
#[tokio::test]
async fn what_cloud_ai_describes_is_the_owners_choice_per_camera() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let (admin, _) = h.invite(&owner, json!({ "role": "admin" }), "Admin").await;
    let cam = h.add_camera(&owner).await;
    let path = format!("/v1/cameras/{}/ai", cam["id"].as_str().unwrap());
    let people = json!({ "on": true, "describe": "people" });
    assert_eq!(
        h.call(Method::PUT, &path, Some(&admin), Some(people.clone())).await.0,
        StatusCode::FORBIDDEN
    );
    for _ in 0..2 {
        let (status, set, _) = h.call(Method::PUT, &path, Some(&owner), Some(people.clone())).await;
        assert_eq!((status, &set), (StatusCode::OK, &people));
    }
    // An admin (and an app from before it) switches the AI and leaves it be.
    let off = json!({ "on": false });
    let (status, set, _) = h.call(Method::PUT, &path, Some(&admin), Some(off)).await;
    assert_eq!((status, set), (StatusCode::OK, json!({ "on": false, "describe": "people" })));
    assert_eq!(h.call(Method::PUT, &path, Some(&admin), Some(people.clone())).await.1, people);
    let (status, _, _) = h
        .call(Method::PUT, &path, Some(&owner), Some(json!({ "on": true, "describe": "cats" })))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (_, log, _) = h.call(Method::GET, "/v1/audit", Some(&owner), None).await;
    let lines = log["entries"].as_array().unwrap();
    let chosen = lines
        .iter()
        .filter(|e| e["action"] == "cameraSettings" && e["detail"] == "cloud AI");
    assert_eq!(chosen.count(), 1, "once per change");
}

/// `GET /v1/events/counts` (ADR 0123): owners and admins, half-open windows
/// of 31 days at most, and every camera listed.
#[tokio::test]
async fn event_counts_by_camera_and_kind() {
    let clock = Arc::new(FakeClock::new(utc("2026-12-10T12:00:00Z")));
    let h = harness_with_clock(clock.clone()).await;
    let (owner, _) = h.pair("Owner").await;
    let (admin, _) = h.invite(&owner, json!({ "role": "admin" }), "Admin").await;
    let (member, _) = h.invite(&owner, json!({ "role": "member" }), "Member").await;
    let cam = h.add_camera(&owner).await;
    let id = cam["id"].as_str().unwrap();
    for (at, kind) in [
        ("2026-12-09T11:59:59Z", Detection::Person),
        ("2026-12-09T12:00:00Z", Detection::Motion),
        ("2026-12-10T08:00:00Z", Detection::Motion),
        ("2026-12-10T08:00:01Z", Detection::Person),
        ("2026-12-10T12:00:00Z", Detection::Vehicle),
    ] {
        let rec = camstead_store::EventRecord {
            id: camstead_core::ids::new_id(),
            camera_id: id.into(),
            kind,
            started_at: utc(at),
            ended_at: None,
            has_snapshot: false,
            clip_id: None,
        };
        h.state.store.insert_event(&rec).unwrap();
    }
    let path = "/v1/events/counts";
    assert_eq!(h.call(Method::GET, path, Some(&member), None).await.0, StatusCode::FORBIDDEN);
    let (status, day, _) = h.call(Method::GET, path, Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{day}");
    let want = json!({
        "since": "2026-12-09T12:00:00.000Z",
        "until": "2026-12-10T12:00:00.000Z",
        "cameras": [{ "cameraId": id, "total": 3, "kinds": { "motion": 2, "person": 1 } }],
    });
    assert_eq!(day, want);
    // Older than 31 days is moved up, and said.
    let (_, month, _) = h
        .call(Method::GET, &format!("{path}?since=2026-01-01T00:00:00Z"), Some(&owner), None)
        .await;
    assert_eq!(
        (&month["since"], &month["cameras"][0]["total"]),
        (&json!("2026-11-09T12:00:00.000Z"), &json!(4))
    );
    // A quiet window still lists the camera.
    let quiet = format!("{path}?since=2026-12-01T00:00:00Z&until=2026-12-02T00:00:00Z");
    let (_, none, _) = h.call(Method::GET, &quiet, Some(&owner), None).await;
    assert_eq!(none["cameras"], json!([{ "cameraId": id, "total": 0, "kinds": {} }]));
    for bad in [
        "since=yesterday",
        "since=2026-12-10T12:00:00Z",
        "until=2026-12-01T00:00:00Z&since=2026-12-02T00:00:00Z",
    ] {
        let (status, _, _) = h.call(Method::GET, &format!("{path}?{bad}"), Some(&owner), None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    }
}

/// Event search: 20 a minute per device, then `429`; another device has
/// its own.
#[tokio::test]
async fn event_search_is_rate_limited_per_device() {
    let clock = Arc::new(FakeClock::new(utc("2026-12-10T12:00:00Z")));
    let h = harness_with_clock(clock.clone()).await;
    let (owner, _) = h.pair("Owner").await;
    let (viewer, _) = h.invite(&owner, json!({ "role": "viewer" }), "Mum").await;
    let path = "/v1/events/search?q=dog";
    for _ in 0..20 {
        assert_eq!(h.call(Method::GET, path, Some(&viewer), None).await.0, StatusCode::OK);
    }
    let (status, body, _) = h.call(Method::GET, path, Some(&viewer), None).await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::TOO_MANY_REQUESTS, Some("rate_limited"))
    );
    assert_eq!(h.call(Method::GET, path, Some(&owner), None).await.0, StatusCode::OK);
    clock.advance(chrono::TimeDelta::seconds(60));
    assert_eq!(h.call(Method::GET, path, Some(&viewer), None).await.0, StatusCode::OK);
}

/// Event search runs one or two at a time on the whole hub: past that a
/// search waits a moment, then gets `429 busy`.
#[tokio::test]
async fn event_search_waits_for_a_free_slot_then_answers_busy() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    // Every slot taken (as by long searches elsewhere).
    let mut held = Vec::new();
    while let Ok(Some(slot)) = tokio::time::timeout(Duration::from_millis(50), h.state.ai.search_slot()).await {
        held.push(slot);
    }
    assert!(matches!(held.len(), 1 | 2), "{}", held.len());
    let (status, body, _) = h.call(Method::GET, "/v1/events/search?q=dog", Some(&owner), None).await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::TOO_MANY_REQUESTS, Some("busy"))
    );
    held.clear();
    assert_eq!(
        h.call(Method::GET, "/v1/events/search?q=dog", Some(&owner), None).await.0,
        StatusCode::OK
    );
}

/// A device's alert settings keep only cameras that exist and that it
/// sees (`mutedCameras`, `homeCameras`, `cameraMutedKinds`).
#[tokio::test]
async fn alert_settings_keep_only_cameras_the_device_sees() {
    let h = harness().await;
    let (owner, _) = h.pair("Owner").await;
    let front = h.camera_at(&owner, "192.168.1.51").await;
    let kitchen = h.camera_at(&owner, "192.168.1.53").await;
    let outside = h.group(&owner, "Outside", &[&front]).await;
    let (viewer, _) = h
        .invite(
            &owner,
            json!({ "role": "viewer", "scope": { "all": false, "groups": [outside] } }),
            "Mum",
        )
        .await;
    let ask = json!({
        "mutedCameras": ["nope", kitchen],
        "homeCameras": [front, kitchen, "nope"],
        "cameraMutedKinds": { front.as_str(): ["pet"], kitchen.as_str(): ["motion"], "nope": ["person"] },
    });
    let path = "/v1/devices/current/notifications";
    let (status, saved, _) = h.call(Method::PUT, path, Some(&viewer), Some(ask.clone())).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(
        lists(saved),
        json!({ "mutedKinds": ["pet"], "mutedCameras": [], "homeCameras": [front], "pictures": true })
    );
    // The owner sees both cameras; the one that doesn't exist still goes.
    let (_, saved, _) = h.call(Method::PUT, path, Some(&owner), Some(ask)).await;
    // The kitchen is off whatever else it says.
    assert_eq!(
        lists(saved),
        json!({ "mutedKinds": ["pet"], "mutedCameras": [kitchen], "homeCameras": [front], "pictures": true })
    );
}

/// One moment, one alert a device (ADR 0019, 2026-12-10, 2026-12-13):
/// person, vehicle and motion that start together alert each device once,
/// as the most specific kind it has on, in the live update and for the
/// notifier alike. A doorbell ring is never held by a moment.
#[tokio::test]
async fn a_moment_alerts_each_device_once_with_the_kind_it_has_on() {
    let clock = Arc::new(FakeClock::new(utc("2026-12-10T18:47:56Z")));
    let h = harness_with_clock(clock.clone()).await;
    let (owner, body) = h.pair("Owner").await;
    let owner_id = body["deviceId"].as_str().unwrap().to_string();
    let cam = h.add_camera(&owner).await["id"].as_str().unwrap().to_string();
    let (sam, sam_id) = h.invite(&owner, json!({ "role": "member" }), "Sam").await;
    // The owner hears everything there in Away; Sam cars and motion.
    for (token, person) in [(&owner, true), (&sam, false)] {
        let away = json!({ "person": person, "vehicle": true, "motion": true, "visitor": true });
        let (status, got, _) = h
            .call(
                Method::PUT,
                "/v1/devices/current/notifications",
                Some(token),
                Some(json!({ "cameras": { cam.as_str(): { "away": away } } })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{got}");
    }
    let (status, _, _) = h.call(Method::PUT, "/v1/mode", Some(&owner), Some(json!({ "mode": "away" }))).await;
    assert_eq!(status, StatusCode::OK);
    eventually("event subscription", || h.events.receiver_count() > 0).await;
    h.state.cameras.set_moment_window(Duration::from_millis(400));
    let mut ws = h.state.ws.subscribe();
    let events = || h.state.store.events(None, None, None, 50).unwrap();
    let send = |kinds: &[Detection]| h.events.send(DriverEvent::Detections(kinds.iter().copied().collect())).unwrap();
    // What the updates so far said: (kind, alert) for each `Event`, and
    // the rings.
    let mut drain = || {
        let (mut updates, mut rings, mut told) = (Vec::new(), 0, Vec::new());
        while let Ok(m) = ws.try_recv() {
            match m {
                WsMessage::Event { event, notify } => {
                    for id in [&owner_id, &sam_id] {
                        let view = camstead_hub::access::LiveGrant::open(&h.state, id)
                            .unwrap()
                            .view(&WsMessage::Event {
                                event: event.clone(),
                                notify,
                            });
                        if let Some(WsMessage::Event { notify: true, .. }) = view.unwrap() {
                            told.push((id.clone(), event.kind));
                        }
                    }
                    updates.push((event.kind, notify));
                }
                WsMessage::Ring { .. } => rings += 1,
                _ => {}
            }
        }
        told.sort();
        (updates, rings, told)
    };
    // What each device's live updates alerted it with, sorted.
    let told = |t: &[(&str, Detection)]| {
        let mut t: Vec<(String, Detection)> = t.iter().map(|(id, k)| (id.to_string(), *k)).collect();
        t.sort();
        t
    };
    let alerts = |updates: &[(Detection, bool)]| -> Vec<Detection> { updates.iter().filter(|(_, n)| *n).map(|(k, _)| *k).collect() };

    // The car: "person" first, the vehicle and motion within 0.4 s.
    use Detection::*;
    send(&[Person]);
    eventually("person", || events().len() == 1).await;
    clock.advance(chrono::Duration::milliseconds(378));
    send(&[Person, Vehicle]);
    clock.advance(chrono::Duration::milliseconds(30));
    send(&[Person, Vehicle, Motion]);
    eventually("all three kept", || events().len() == 3).await;
    let (early, _, _) = drain();
    assert!(alerts(&early).is_empty(), "held until the moment closes: {early:?}");
    tokio::time::sleep(Duration::from_millis(700)).await;
    let (_, _, who) = drain();
    assert_eq!(who, told(&[(&owner_id, Person), (&sam_id, Vehicle)]), "one alert each");
    assert_eq!(h.notified.lock().unwrap().len(), 3, "every event reaches the notifier");
    // What the notifier pushes is the same decision.
    let alerting = h.state.cameras.alerting();
    for e in events() {
        let devices: Vec<String> = alerting.told(&e.id).unwrap().devices.iter().cloned().collect();
        let expected: &[&String] = match e.kind {
            Person => &[&owner_id],
            Vehicle => &[&sam_id],
            _ => &[],
        };
        assert_eq!(devices.iter().collect::<Vec<_>>(), expected, "{:?}", e.kind);
    }
    send(&[]);

    // Two quiet minutes on, a person alone alerts who has people on.
    clock.advance(chrono::Duration::seconds(camstead_core::notify::ALERT_QUIET_SECS + 1));
    send(&[Person]);
    eventually("the person", || events().len() == 4).await;
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(drain().2, told(&[(&owner_id, Person)]));
    send(&[]);

    // A ring during a moment rings at once; the moment still alerts after.
    clock.advance(chrono::Duration::seconds(camstead_core::notify::ALERT_QUIET_SECS + 1));
    send(&[Motion]);
    eventually("the motion", || events().len() == 5).await;
    send(&[Motion, Visitor]);
    eventually("the press", || events().len() == 6).await;
    let (early, rings, _) = drain();
    assert_eq!(rings, 1, "the ring isn't held");
    assert!(alerts(&early).is_empty(), "{early:?}");
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(drain().2, told(&[(&owner_id, Motion), (&sam_id, Motion)]));
    assert_eq!(events().len(), 6, "every event kept");
}

/// A `NotificationSettings` answer as an older app reads it: its lists.
fn lists(mut answer: Value) -> Value {
    answer.as_object_mut().unwrap().remove("cameras").expect("switches");
    answer
}

/// `GET`/`PUT /v1/devices/current/notifications` with switches per camera,
/// mode and kind, and the snooze call (ADR 0019, 2026-12-13).
#[tokio::test]
async fn alerts_are_switched_per_camera_mode_and_kind_and_snoozed() {
    let clock = Arc::new(FakeClock::new(utc("2026-12-13T12:00:00Z")));
    let h = harness_with_clock(clock.clone()).await;
    let (owner, body) = h.pair("Owner").await;
    let owner_id = body["deviceId"].as_str().unwrap().to_string();
    let front = h.camera_at(&owner, "192.168.1.51").await;
    let garage = h.camera_at(&owner, "192.168.1.53").await;
    let (sam, _) = h
        .invite(
            &owner,
            json!({ "role": "member", "scope": { "all": false, "groups": [], "cameras": [front] } }),
            "Sam",
        )
        .await;
    let path = "/v1/devices/current/notifications";
    let snooze = format!("{path}/snooze");

    // Every camera the device sees, every kind it reports, filled in.
    let kinds: Vec<String> = h
        .state
        .cameras
        .alert_kinds(&front)
        .all()
        .iter()
        .map(|k| k.as_str().to_string())
        .collect();
    let (_, all, _) = h.call(Method::GET, path, Some(&owner), None).await;
    for cam in [&front, &garage] {
        for mode in ["home", "away"] {
            let map = all["cameras"][cam][mode].as_object().unwrap();
            let mut named: Vec<&String> = map.keys().collect();
            named.sort();
            let mut expected: Vec<&String> = kinds.iter().collect();
            expected.sort();
            assert_eq!(named, expected);
        }
    }
    assert_eq!(all["cameras"][&front]["away"]["person"], true);
    assert!(all["cameras"][&front].get("snoozedUntil").is_none());
    let (_, his, _) = h.call(Method::GET, path, Some(&sam), None).await;
    assert_eq!(
        his["cameras"].as_object().unwrap().keys().collect::<Vec<_>>(),
        [&front],
        "only what he sees"
    );

    // One camera's switches; the other keeps its own, and Sam his.
    let (status, got, _) = h
        .call(
            Method::PUT,
            path,
            Some(&owner),
            Some(json!({ "cameras": { front.as_str(): { "home": { "person": true, "motion": true } } } })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{got}");
    assert_eq!(got["cameras"][&front]["home"]["person"], true);
    assert_eq!(got["cameras"][&garage], all["cameras"][&garage]);
    assert_eq!(got["homeCameras"], json!([front]), "an older app shows Home and Away");
    assert_eq!(h.call(Method::GET, path, Some(&owner), None).await.1, got);
    assert_eq!(h.call(Method::GET, path, Some(&sam), None).await.1, his);

    // The snooze: until then, as the hub's clock says.
    let (status, got, _) = h
        .call(
            Method::POST,
            &snooze,
            Some(&owner),
            Some(json!({ "cameraId": front, "minutes": 60 })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{got}");
    assert_eq!(got["cameras"][&front]["snoozedUntil"], "2026-12-13T13:00:00.000Z");
    assert_eq!(got["cameras"][&front]["home"]["person"], true, "the switches stay");
    let notify = |kind: Detection| {
        let WsMessage::Event { mut event, .. } = event_on(&front) else {
            unreachable!()
        };
        event.kind = kind;
        let mut grant = camstead_hub::access::LiveGrant::open(&h.state, &owner_id).unwrap();
        match grant.view(&WsMessage::Event { event, notify: true }).unwrap() {
            Some(WsMessage::Event { notify, .. }) => notify,
            other => panic!("{other:?}"),
        }
    };
    h.call(Method::PUT, "/v1/mode", Some(&owner), Some(json!({ "mode": "home" }))).await;
    assert!(!notify(Detection::Person), "snoozed");
    assert!(notify(Detection::Visitor), "rings come through");
    clock.advance(chrono::Duration::minutes(60));
    assert!(notify(Detection::Person), "over");
    let (_, got, _) = h.call(Method::GET, path, Some(&owner), None).await;
    assert!(got["cameras"][&front].get("snoozedUntil").is_none());
    // Ended by hand.
    let on = json!({ "cameraId": front, "minutes": 10080 });
    assert_eq!(h.status(Method::POST, &snooze, &owner, Some(on)).await.0, StatusCode::OK);
    assert!(!notify(Detection::Person));
    let off = json!({ "cameraId": front, "minutes": 0 });
    assert_eq!(h.status(Method::POST, &snooze, &owner, Some(off)).await.0, StatusCode::OK);
    assert!(notify(Detection::Person));

    // What can't be: too long, a camera he doesn't see, more than 7 days.
    let long = json!({ "cameraId": front, "minutes": 10081 });
    assert_eq!(h.status(Method::POST, &snooze, &owner, Some(long)).await.0, StatusCode::BAD_REQUEST);
    let unseen = json!({ "cameraId": garage, "minutes": 5 });
    assert_eq!(h.status(Method::POST, &snooze, &sam, Some(unseen)).await.0, StatusCode::NOT_FOUND);
    let far = json!({ "cameras": { front.as_str(): { "snoozedUntil": "2026-12-30T00:00:00.000Z" } } });
    assert_eq!(h.status(Method::PUT, path, &owner, Some(far)).await.0, StatusCode::BAD_REQUEST);
}
