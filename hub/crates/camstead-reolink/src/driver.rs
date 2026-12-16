//! [`ReolinkCamera`] behind the hub's driver traits.

use std::sync::Arc;

use async_trait::async_trait;
use camstead_core::api::{DeviceChannels, DeviceKind, PtzRequest, StreamId};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource, TalkSink};
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::sync::broadcast;
use tracing::info;

use crate::baichuan::{Credentials, DEFAULT_PORT, Push};
use crate::camera::{CameraInfo, ReolinkCamera};
use crate::device::{DeviceKey, Devices, ReolinkDevice};
use crate::error::Error;

/// Models that freeze with their main and sub RTSP streams both open. On the
/// E1 Pro (fw 3.1.0.4417, 2026-10-10), with HD and the always-on sub stream
/// both open, 7 of 14 pans stopped both streams, the SD recorder and PTZ
/// for 5–25 s (the camera kept turning); with main alone 1 of 54, with sub
/// alone 0 of 8.
/// The rest of the E1 family is assumed to share the firmware.
fn single_stream(model: Option<&str>) -> bool {
    model.is_some_and(|m| m.trim_start().starts_with("E1"))
}

impl From<Error> for DriverError {
    fn from(e: Error) -> Self {
        match e {
            Error::AuthFailed => DriverError::AuthFailed,
            Error::Connect { .. } | Error::Timeout(_) | Error::Disconnected => DriverError::Offline(e.to_string()),
            Error::Unsupported(m) => DriverError::Unsupported(m),
            other => DriverError::Other(other.to_string()),
        }
    }
}

#[async_trait]
impl CameraDriver for ReolinkCamera {
    fn host(&self) -> &str {
        ReolinkCamera::host(self)
    }

    fn stream_source(&self, stream: StreamId) -> StreamSource {
        let creds = self.credentials();
        StreamSource {
            url: self.rtsp_url(stream),
            username: creds.username.clone(),
            password: creds.password.clone(),
        }
    }

    fn single_stream(&self, model: Option<&str>) -> bool {
        single_stream(model)
    }

    fn network_changed(&self) {
        self.device().network_changed();
    }

    async fn snapshot(&self, stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        Ok(ReolinkCamera::snapshot(self, stream == StreamId::Sub).await?)
    }

    async fn ptz(&self, req: &PtzRequest) -> Result<(), DriverError> {
        Ok(ReolinkCamera::ptz(self, req).await?)
    }

    async fn ptz_position(&self) -> Result<Option<(i64, i64)>, DriverError> {
        Ok(Some(ReolinkCamera::ptz_position(self).await?))
    }

    async fn wifi_signal(&self) -> Result<Option<i64>, DriverError> {
        Ok(Some(ReolinkCamera::wifi_signal(self).await?))
    }

    async fn siren(&self, on: bool, duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Ok(ReolinkCamera::siren(self, on, duration_seconds).await?)
    }

    async fn open_talk(&self) -> Result<Box<dyn TalkSink>, DriverError> {
        let creds = self.credentials();
        Ok(Box::new(
            camstead_rtsp::talk::RtspTalk::open(&self.rtsp_url(StreamId::Sub), &creds.username, &creds.password).await?,
        ))
    }

    async fn settings(&self, section: &str) -> Result<camstead_core::settings::CameraSettings, DriverError> {
        crate::settings::get_on(
            self.http(),
            self.channel(),
            self.kind().is_none(),
            &self.credentials().username,
            section,
        )
        .await
    }

    async fn set_setting(
        &self,
        section: &str,
        patch: &camstead_core::settings::SettingPatch,
    ) -> Result<camstead_core::settings::CameraSettings, DriverError> {
        let _guard = self.device().settings_lock.lock().await;
        crate::settings::set_on(
            self.http(),
            self.channel(),
            self.kind().is_none(),
            &self.credentials().username,
            section,
            patch,
        )
        .await
    }

    async fn detection(&self) -> Result<camstead_core::detection::DetectionSettings, DriverError> {
        crate::detection::get(self.http(), self.channel()).await
    }

    async fn set_detection(
        &self,
        patch: &camstead_core::detection::DetectionPatch,
    ) -> Result<camstead_core::detection::DetectionSettings, DriverError> {
        let _guard = self.device().settings_lock.lock().await;
        crate::detection::set(self.http(), self.channel(), patch).await
    }

    async fn privacy_masks(&self) -> Result<camstead_core::detection::PrivacyMasks, DriverError> {
        crate::detection::masks(self.http(), self.channel()).await
    }

    async fn set_privacy_masks(
        &self,
        patch: &camstead_core::detection::PrivacyMasksPatch,
    ) -> Result<camstead_core::detection::PrivacyMasks, DriverError> {
        let _guard = self.device().settings_lock.lock().await;
        crate::detection::set_masks(self.http(), self.channel(), patch).await
    }

    // ---- PTZ presets, guard, patrol, calibration; siren and light
    // settings (2026-10-17). Writes hold the device's settings lock.

    async fn ptz_presets(&self) -> Result<camstead_core::ptz::PtzPresets, DriverError> {
        crate::ptz::presets(self.http(), self.channel()).await
    }

    async fn save_ptz_preset(&self, name: &str) -> Result<camstead_core::ptz::PtzPreset, DriverError> {
        let _guard = self.device().settings_lock.lock().await;
        crate::ptz::save_preset(self.http(), self.channel(), name).await
    }

    async fn rename_ptz_preset(&self, id: u32, name: &str) -> Result<camstead_core::ptz::PtzPreset, DriverError> {
        let _guard = self.device().settings_lock.lock().await;
        let bc = self.baichuan().await.ok();
        crate::ptz::rename_preset(self.http(), bc.as_ref(), self.channel(), id, name).await
    }

    async fn delete_ptz_preset(&self, id: u32) -> Result<(), DriverError> {
        let _guard = self.device().settings_lock.lock().await;
        crate::ptz::delete_preset(self.http(), self.channel(), id).await
    }

    async fn ptz_guard(&self) -> Result<camstead_core::ptz::PtzGuard, DriverError> {
        crate::ptz::guard(self.http(), self.channel()).await
    }

    async fn set_ptz_guard(&self, patch: &camstead_core::ptz::GuardPatch) -> Result<camstead_core::ptz::PtzGuard, DriverError> {
        let _guard = self.device().settings_lock.lock().await;
        crate::ptz::set_guard(self.http(), self.channel(), patch).await
    }

    async fn ptz_patrol(&self) -> Result<camstead_core::ptz::PtzPatrol, DriverError> {
        crate::ptz::patrol(self.http(), self.channel()).await
    }

    async fn set_ptz_patrol(&self, patch: &camstead_core::ptz::PatrolPatch) -> Result<camstead_core::ptz::PtzPatrol, DriverError> {
        let _guard = self.device().settings_lock.lock().await;
        crate::ptz::set_patrol(self.http(), self.channel(), patch).await
    }

    async fn ptz_calibrate(&self) -> Result<(), DriverError> {
        crate::ptz::calibrate(self.http(), self.channel()).await
    }

    async fn siren_settings(&self) -> Result<camstead_core::siren::SirenSettings, DriverError> {
        crate::siren::get(self.http(), self.channel()).await
    }

    async fn set_siren_settings(
        &self,
        patch: &camstead_core::siren::SirenPatch,
    ) -> Result<camstead_core::siren::SirenSettings, DriverError> {
        let _guard = self.device().settings_lock.lock().await;
        crate::siren::set(self.http(), self.channel(), patch).await
    }

    async fn light_settings(&self) -> Result<camstead_core::light::LightSettings, DriverError> {
        let bc = self.baichuan().await.ok();
        crate::light::get(self.http(), bc.as_ref(), self.channel(), &self.credentials().username).await
    }

    async fn set_light_settings(
        &self,
        patch: &camstead_core::light::LightSettingsPatch,
    ) -> Result<camstead_core::light::LightSettings, DriverError> {
        let _guard = self.device().settings_lock.lock().await;
        let bc = self.baichuan().await.ok();
        crate::light::set(self.http(), bc.as_ref(), self.channel(), &self.credentials().username, patch).await
    }

    async fn refresh_info(&self) -> Result<Option<DriverInfo>, DriverError> {
        let mut info = self.info().await?;
        let creds = self.credentials();
        info.capabilities.talk = camstead_rtsp::talk::RtspTalk::supported(&self.rtsp_url(StreamId::Sub), &creds.username, &creds.password)
            .await
            .unwrap_or(false);
        info.capabilities.privacy = ReolinkCamera::privacy(self).await.is_ok();
        // Rules the camera keeps itself, by either ability (as reolink_aio).
        if !info.capabilities.camera_rules {
            info.capabilities.camera_rules = self.has_linkages().await;
        }
        Ok(Some(driver_info(self, info)))
    }

    /// `GetEnc` alone: one HTTPS call while the camera's encoder restarts
    /// (2026-10-17: the full read right after a change, on top of the
    /// streams reconnecting, left the E1 Pro's HTTPS unanswered for a minute).
    async fn encoder_streams(&self) -> Result<Option<Vec<camstead_core::api::StreamInfo>>, DriverError> {
        let enc = self
            .http()
            .cmd("GetEnc", 0, serde_json::json!({ "channel": self.channel() }))
            .await
            .map_err(crate::settings::safe_error)?;
        Ok(Some(crate::camera::encoder_streams(&enc)))
    }

    async fn privacy(&self) -> Result<bool, DriverError> {
        Ok(ReolinkCamera::privacy(self).await?)
    }

    async fn light(&self) -> Result<camstead_core::api::LightState, DriverError> {
        Ok(ReolinkCamera::light(self).await?)
    }

    async fn set_light(&self, req: &camstead_core::api::LightRequest) -> Result<camstead_core::api::LightState, DriverError> {
        Ok(ReolinkCamera::set_light(self, req).await?)
    }

    async fn set_alert_webhook(&self, url: &str) -> Result<bool, DriverError> {
        Ok(ReolinkCamera::set_alert_webhook(self, url).await?)
    }

    async fn clear_alert_webhook(&self, restore: bool) -> Result<(), DriverError> {
        Ok(ReolinkCamera::clear_alert_webhook(self, restore).await?)
    }

    async fn test_alert_webhook(&self, url: &str) -> Result<bool, DriverError> {
        Ok(ReolinkCamera::test_alert_webhook(self, url).await?)
    }

    async fn set_self_upload(&self, upload: &camstead_core::driver::SelfUpload) -> Result<(), DriverError> {
        Ok(ReolinkCamera::set_self_upload(self, upload).await?)
    }

    async fn clear_self_upload(&self) -> Result<(), DriverError> {
        Ok(ReolinkCamera::clear_self_upload(self).await?)
    }

    async fn test_self_upload(&self, upload: &camstead_core::driver::SelfUpload) -> Result<bool, DriverError> {
        Ok(ReolinkCamera::test_self_upload(self, upload).await?)
    }

    // ---- email alerts and the owner's FTP (crate::mail, crate::ftp)

    async fn camera_email(&self) -> Result<camstead_core::delivery::CameraEmail, DriverError> {
        crate::mail::get(self.http(), self.channel()).await
    }

    async fn set_camera_email(
        &self,
        patch: &camstead_core::delivery::CameraEmailPatch,
    ) -> Result<camstead_core::delivery::CameraEmail, DriverError> {
        let _guard = self.device().settings_lock.lock().await;
        crate::mail::set(self.http(), self.channel(), patch).await
    }

    async fn test_camera_email(&self) -> Result<camstead_core::delivery::TestOutcome, DriverError> {
        let _guard = self.device().settings_lock.lock().await;
        crate::mail::test(self.http(), self.channel()).await
    }

    async fn camera_ftp(&self) -> Result<camstead_core::delivery::CameraFtp, DriverError> {
        crate::ftp::get(self.http(), self.channel()).await
    }

    async fn set_camera_ftp(
        &self,
        patch: &camstead_core::delivery::CameraFtpPatch,
    ) -> Result<camstead_core::delivery::CameraFtp, DriverError> {
        let _guard = self.device().settings_lock.lock().await;
        crate::ftp::set(self.http(), self.channel(), patch).await
    }

    async fn test_camera_ftp(&self) -> Result<camstead_core::delivery::TestOutcome, DriverError> {
        let _guard = self.device().settings_lock.lock().await;
        crate::ftp::test(self.http(), self.channel()).await
    }

    // ---- camera administration and advanced network (crate::admin,
    // crate::network; 2026-10-17, ADR 0041): a camera on its own only.
    // Writes hold the device's settings lock.

    async fn camera_users(&self) -> Result<camstead_core::admin::CameraUsers, DriverError> {
        self.own_device()?;
        crate::admin::users(self.http(), &self.credentials().username).await
    }

    async fn add_camera_user(&self, user: &camstead_core::admin::NewCameraUser) -> Result<camstead_core::admin::CameraUsers, DriverError> {
        self.own_device()?;
        let _guard = self.device().settings_lock.lock().await;
        crate::admin::add_user(self.http(), &self.credentials().username, user).await
    }

    async fn set_camera_user_password(&self, name: &str, password: &str) -> Result<(), DriverError> {
        self.own_device()?;
        // The hub's own login changes only through change_login_password.
        if name == self.credentials().username {
            return Err(DriverError::InvalidSetting("the hub's own login".into()));
        }
        let _guard = self.device().settings_lock.lock().await;
        crate::admin::set_password(self.http(), name, password, None).await
    }

    async fn delete_camera_user(&self, name: &str) -> Result<camstead_core::admin::CameraUsers, DriverError> {
        self.own_device()?;
        let _guard = self.device().settings_lock.lock().await;
        crate::admin::delete_user(self.http(), &self.credentials().username, name).await
    }

    async fn change_login_password(&self, new: &str) -> Result<(), DriverError> {
        self.own_device()?;
        let _guard = self.device().settings_lock.lock().await;
        let creds = self.credentials();
        crate::admin::set_password(self.http(), &creds.username, new, Some(&creds.password)).await
    }

    async fn camera_time(&self) -> Result<camstead_core::admin::CameraTime, DriverError> {
        self.own_device()?;
        crate::admin::time(self.http()).await
    }

    async fn set_camera_time(
        &self,
        patch: &camstead_core::admin::CameraTimePatch,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<camstead_core::admin::CameraTime, DriverError> {
        self.own_device()?;
        let _guard = self.device().settings_lock.lock().await;
        let written = crate::admin::set_time(self.http(), patch, now).await;
        // Its card files are placed by its clock: read it again (also
        // after a failure, which may have landed).
        self.device().forget_clock();
        written
    }

    async fn firmware(&self) -> Result<camstead_core::admin::Firmware, DriverError> {
        self.own_device()?;
        crate::admin::firmware(self.http(), &self.credentials().username).await
    }

    async fn check_firmware(&self) -> Result<(Option<bool>, Option<String>), DriverError> {
        self.own_device()?;
        crate::admin::check_firmware(self.http()).await
    }

    async fn install_firmware(&self, name: &str, file: bytes::Bytes) -> Result<(), DriverError> {
        self.own_device()?;
        let _guard = self.device().settings_lock.lock().await;
        crate::admin::install_firmware(self.http(), name, file).await
    }

    async fn restart(&self) -> Result<(), DriverError> {
        self.own_device()?;
        // As reolink_aio: HTTPS first, Baichuan's reboot (cmd 23) if that
        // fails (it also recovers a camera whose HTTPS is wedged).
        match crate::admin::reboot(self.http()).await {
            Ok(()) => Ok(()),
            Err(e) => {
                info!("reboot over HTTPS failed ({e}); using Baichuan");
                Ok(self.baichuan().await?.reboot().await?)
            }
        }
    }

    async fn factory_reset(&self) -> Result<(), DriverError> {
        self.own_device()?;
        let _guard = self.device().settings_lock.lock().await;
        crate::admin::factory_reset(self.http()).await
    }

    async fn network(&self) -> Result<camstead_core::network::NetworkSettings, DriverError> {
        self.own_device()?;
        crate::network::get(self.http()).await
    }

    async fn set_network(
        &self,
        current: &camstead_core::network::NetworkSettings,
        next: &camstead_core::network::NetworkSettings,
    ) -> Result<Option<camstead_core::network::NetworkSettings>, DriverError> {
        self.own_device()?;
        let _guard = self.device().settings_lock.lock().await;
        crate::network::set(self.http(), current, next).await
    }

    // ---- the camera's Wi-Fi (crate::wifi; 2026-10-18, ADR 0045): a camera
    // on its own. The password goes to the camera and nowhere else.

    async fn camera_wifi(&self) -> Result<camstead_core::wifi::CameraWifi, DriverError> {
        self.own_device()?;
        // dBm over the Baichuan session already open (cheap); a camera that
        // doesn't answer it in time just has no dBm.
        let dbm = tokio::time::timeout(std::time::Duration::from_secs(3), ReolinkCamera::wifi_signal(self))
            .await
            .ok()
            .and_then(Result::ok);
        crate::wifi::get(self.http(), &self.credentials().username, dbm).await
    }

    async fn scan_wifi(&self) -> Result<camstead_core::wifi::WifiNetworks, DriverError> {
        self.own_device()?;
        crate::wifi::scan(self.http()).await
    }

    async fn test_wifi(&self, ssid: &str, password: &str) -> Result<bool, DriverError> {
        self.own_device()?;
        let _guard = self.device().settings_lock.lock().await;
        crate::wifi::test(self.http(), ssid, password).await
    }

    async fn set_camera_wifi(&self, ssid: &str, password: &str) -> Result<(), DriverError> {
        self.own_device()?;
        let _guard = self.device().settings_lock.lock().await;
        crate::wifi::set(self.http(), ssid, password).await
    }

    async fn sd_days(&self, year: i32, month: u32, stream: StreamId) -> Result<Vec<u32>, DriverError> {
        Ok(ReolinkCamera::sd_days(self, year, month, stream).await?)
    }

    async fn sd_schedule(&self) -> Result<camstead_core::recordings::SdSchedule, DriverError> {
        crate::sd_schedule::get(self.http(), self.channel()).await
    }

    async fn set_sd_schedule(
        &self,
        patch: &camstead_core::recordings::SdSchedulePatch,
    ) -> Result<camstead_core::recordings::SdSchedule, DriverError> {
        let _guard = self.device().settings_lock.lock().await;
        crate::sd_schedule::set(self.http(), self.channel(), patch).await
    }

    // ---- the camera's card and sounds (2026-10-17). Writes hold the
    // device's settings lock; nothing here plays a sound.

    async fn camera_card(&self) -> Result<camstead_core::card::CameraCard, DriverError> {
        self.own_device()?;
        crate::card::get(self.http(), self.channel()).await
    }

    async fn set_camera_card(&self, patch: &camstead_core::card::CardPatch) -> Result<camstead_core::card::CameraCard, DriverError> {
        self.own_device()?;
        let _guard = self.device().settings_lock.lock().await;
        crate::card::set(self.http(), self.channel(), patch).await
    }

    async fn format_card(&self, req: &camstead_core::card::FormatRequest) -> Result<camstead_core::card::CameraCard, DriverError> {
        self.own_device()?;
        let _guard = self.device().settings_lock.lock().await;
        // Nothing else reads the card meanwhile (searches, downloads).
        let _turn = self
            .device()
            .sd_turn
            .acquire()
            .await
            .map_err(|_| DriverError::Offline("camera settings unavailable".into()))?;
        crate::card::format(self.http(), self.channel(), req).await
    }

    async fn sounds(&self) -> Result<camstead_core::sounds::CameraSounds, DriverError> {
        let bc = self.baichuan().await.ok();
        crate::sounds::get(self.http(), bc.as_ref(), self.sound_camera()).await
    }

    async fn set_sounds(&self, patch: &camstead_core::sounds::SoundsPatch) -> Result<camstead_core::sounds::CameraSounds, DriverError> {
        let _guard = self.device().settings_lock.lock().await;
        let bc = self.baichuan().await.ok();
        crate::sounds::set(self.http(), bc.as_ref(), self.sound_camera(), patch).await
    }

    /// `GetEnc`'s `audio` (Camera settings → Sounds → Record audio). With it
    /// off the E1 Pro (fw 3.1.0.4417) still sends AAC over RTSP: the hub
    /// reads it ([`Self::record_audio`]) and leaves the sound out itself.
    fn records_audio_setting(&self) -> bool {
        true
    }

    async fn record_audio(&self) -> Result<bool, DriverError> {
        let reply = self
            .http()
            .cmd_full("GetEnc", 1, serde_json::json!({ "channel": self.channel() }))
            .await
            .map_err(crate::settings::safe_error)?;
        match reply["value"]["Enc"]["audio"].as_i64() {
            Some(v) => Ok(v != 0),
            None => Err(DriverError::Unsupported("record audio".into())),
        }
    }

    async fn sd_files(
        &self,
        date: chrono::NaiveDate,
        stream: StreamId,
    ) -> Result<(Vec<camstead_core::driver::SdFile>, camstead_core::driver::CameraClock), DriverError> {
        let (files, local_now, dst_offset_secs) = ReolinkCamera::sd_files(self, date, stream).await?;
        // The camera doesn't say whether DST is on now; its newest
        // recording does (`_DST` in the name), else assume it's on when enabled.
        let dst_now = files.last().map_or(dst_offset_secs != 0, |f| f.dst);
        Ok((
            files,
            camstead_core::driver::CameraClock {
                local_now,
                dst_offset_secs,
                dst_now,
            },
        ))
    }

    async fn sd_download(&self, name: &str, range: Option<(u64, u64)>) -> Result<camstead_core::driver::SdBody, DriverError> {
        let (resp, turn) = ReolinkCamera::sd_download(self, name, range).await?;
        // "bytes a-b/total" when ranged; else the whole length.
        let content_range = resp.headers().get("content-range").and_then(|v| v.to_str().ok()).and_then(|v| {
            let (span, total) = v.strip_prefix("bytes ")?.split_once('/')?;
            let (a, b) = span.split_once('-')?;
            Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?, total.parse::<u64>().ok()?))
        });
        let (range, total) = match content_range {
            Some((a, b, total)) => (Some((a, b)), total),
            None => (None, resp.content_length().unwrap_or(0)),
        };
        // The turn goes when the body has been read (or dropped).
        let stream = resp
            .bytes_stream()
            .map(move |r| {
                let _held = &turn;
                r.map_err(std::io::Error::other)
            })
            .boxed();
        Ok(camstead_core::driver::SdBody { total, range, stream })
    }

    async fn set_privacy(&self, on: bool) -> Result<bool, DriverError> {
        Ok(ReolinkCamera::set_privacy(self, on).await?)
    }

    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let rx = ReolinkCamera::events(self).await?;
        Ok(channel_events(rx, self.channel()))
    }

    // ---- the camera's own rules (crate::rules, ADR 0042)

    async fn camera_rules(&self) -> Result<camstead_core::camera_rules::CameraRules, DriverError> {
        Ok(ReolinkCamera::camera_rules(self).await?)
    }

    async fn set_camera_rule(&self, id: u32, enabled: bool) -> Result<camstead_core::camera_rules::CameraRules, DriverError> {
        Ok(ReolinkCamera::set_camera_rule(self, id, enabled).await?)
    }

    async fn close(&self) {
        ReolinkCamera::close(self).await;
    }
}

/// Only this channel's alarms and privacy changes, from a device's pushes
/// (an NVR pushes every channel's on its one session). Ends when the
/// session closes.
pub fn channel_events(rx: broadcast::Receiver<Push>, channel: u8) -> BoxStream<'static, DriverEvent> {
    futures::stream::unfold(rx, move |mut rx| async move {
        loop {
            match rx.recv().await {
                Ok(Push::Alarm(states)) => {
                    if let Some(s) = states.into_iter().find(|s| s.channel == channel) {
                        return Some((DriverEvent::Detections(s.active), rx));
                    }
                }
                Ok(Push::Privacy(states)) => {
                    if let Some(s) = states.into_iter().find(|s| s.channel == channel) {
                        return Some((DriverEvent::Privacy(s.on), rx));
                    }
                }
                Ok(Push::Disconnected) | Err(broadcast::error::RecvError::Closed) => return None,
                Ok(Push::Other { .. }) | Err(broadcast::error::RecvError::Lagged(_)) => {}
            }
        }
    })
    .boxed()
}

fn driver_info(cam: &ReolinkCamera, info: CameraInfo) -> DriverInfo {
    DriverInfo {
        name: info.name,
        model: info.model,
        firmware: info.firmware,
        serial: info.serial,
        capabilities: info.capabilities,
        streams: info.streams,
        channel: cam.kind().map(|_| cam.channel()),
        extra: cam.extra(),
        factory_login: false,
    }
}

/// A Reolink camera's factory login: `admin` with no password (what a
/// factory reset leaves). Logging in with it proves a reset (ADR 0028).
pub fn is_factory_login(username: &str, password: &str) -> bool {
    password.is_empty() && username.trim().eq_ignore_ascii_case("admin")
}

/// `DriverInfo::extra`'s Baichuan port, when the owner typed another than
/// the factory's (9000): the hub keeps the host bare.
const BAICHUAN_PORT: &str = "baichuanPort";

/// Creates Reolink drivers. Cameras on the same device (an NVR's or a Home
/// Hub's channels) share one connection to it ([`Devices`]).
pub struct ReolinkFactory {
    devices: Devices,
    baichuan_port: u16,
}

impl Default for ReolinkFactory {
    fn default() -> Self {
        Self::new()
    }
}

impl ReolinkFactory {
    pub fn new() -> Self {
        Self::with_baichuan_port(DEFAULT_PORT)
    }

    /// Devices whose Baichuan service listens elsewhere than 9000 (tests).
    pub fn with_baichuan_port(baichuan_port: u16) -> Self {
        Self {
            devices: Devices::default(),
            baichuan_port,
        }
    }

    /// The address and the Baichuan port: a typed one (`host:9000`, or
    /// the port the owner moved it to), else this factory's.
    fn split(&self, host: &str) -> (String, u16) {
        let host = host.trim();
        match host.rsplit_once(':') {
            Some((h, p)) if !h.is_empty() && !h.contains(':') => match p.parse::<u16>() {
                Ok(port) if port > 0 => (h.to_string(), port),
                _ => (host.to_string(), self.baichuan_port),
            },
            _ => (host.to_string(), self.baichuan_port),
        }
    }

    /// The devices cameras hold, one per address and login.
    pub fn devices(&self) -> &Devices {
        &self.devices
    }

    fn creds(username: &str, password: &str) -> Credentials {
        Credentials {
            username: username.to_string(),
            password: password.to_string(),
        }
    }

    /// The camera on `channel` of `device` (`None`: the device is the camera).
    async fn connect_channel(
        device: &Arc<ReolinkDevice>,
        switched: bool,
        channel: Option<u8>,
    ) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        // A web server that was just switched on needs a few seconds.
        let id = device.identify(if switched { 12 } else { 1 }).await?;
        let cam = match (id.kind, channel) {
            (None, None | Some(0)) => ReolinkCamera::on(Arc::clone(device), 0, None),
            (None, Some(n)) => return Err(DriverError::Unsupported(format!("this camera has no channel {n}"))),
            (Some(kind), None) => {
                let channels = device.channels(&id).await?;
                info!(
                    host = device.host(),
                    ?kind,
                    channels = channels.len(),
                    "a device with several cameras"
                );
                return Err(DriverError::ChooseChannel(Box::new(DeviceChannels {
                    kind,
                    name: id.name,
                    model: id.model,
                    channels,
                })));
            }
            (Some(kind), Some(n)) => {
                if n >= id.channel_count {
                    return Err(DriverError::Unsupported(format!("{} has no channel {n}", id.name)));
                }
                ReolinkCamera::on(Arc::clone(device), n, Some(kind))
            }
        };
        let info = cam.info().await?;
        let info = driver_info(&cam, info);
        Ok((Arc::new(cam), info))
    }
}

#[async_trait]
impl DriverFactory for ReolinkFactory {
    fn brand(&self) -> &'static str {
        "reolink"
    }

    /// Reolink's own protocol (Baichuan) listens on 9000.
    fn discovery_port(&self) -> Option<u16> {
        Some(self.baichuan_port)
    }

    /// A typed port counts only when it is Baichuan's (`192.168.1.20:9000`):
    /// any other open port may be another brand's (ONVIF, RTSP), and
    /// Reolink is asked first.
    async fn probe(&self, host: &str) -> bool {
        let (host, port) = self.split(host);
        if port != self.baichuan_port {
            return false;
        }
        let addr = format!("{host}:{port}");
        matches!(
            tokio::time::timeout(std::time::Duration::from_millis(1500), tokio::net::TcpStream::connect(addr)).await,
            Ok(Ok(_))
        )
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let channel = match &req.options["channel"] {
            Value::Null => None,
            v => Some(
                v.as_u64()
                    .and_then(|n| u8::try_from(n).ok())
                    .ok_or_else(|| DriverError::InvalidSetting("channel must be 0-255".into()))?,
            ),
        };
        let (host, port) = self.split(&req.host);
        let creds = Self::creds(&req.username, &req.password);
        let key = DeviceKey::new(&host, port, &creds);
        // Another channel of this device is running: its session serves this
        // one too (no second login).
        let (device, switched) = match self.devices.get(&key) {
            Some(device) => (device, false),
            None => {
                let (device, switched) = ReolinkDevice::connect(&host, port, creds).await?;
                (self.devices.insert(key, device), switched)
            }
        };
        let result = Self::connect_channel(&device, switched, channel).await;
        // Listed only (or failed): nothing holds the device, log out.
        if result.is_err() && device.holders() == 0 {
            device.shutdown().await;
        }
        // The camera took the login given; no extra request to it.
        result.map(|(driver, mut info)| {
            info.factory_login = is_factory_login(&req.username, &req.password);
            // A typed Baichuan port is kept for [`Self::restore`]: the hub
            // stores the bare host.
            if port != self.baichuan_port {
                info.extra[BAICHUAN_PORT] = json!(port);
            }
            (driver, info)
        })
    }

    /// A device of its own, outside [`Devices`]: a session already open
    /// with the same login would say nothing about whether it still works.
    async fn check_login(&self, req: &ConnectRequest) -> Result<DriverInfo, DriverError> {
        let (host, port) = self.split(&req.host);
        let creds = Self::creds(&req.username, &req.password);
        let (device, switched) = ReolinkDevice::connect(&host, port, creds).await?;
        let device = Arc::new(device);
        let result = Self::connect_channel(&device, switched, None).await;
        if let Ok((driver, _)) = &result {
            driver.close().await;
        } else {
            device.shutdown().await;
        }
        result.map(|(_, info)| info)
    }

    fn restore(&self, host: &str, username: &str, password: &str, extra: &serde_json::Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let https = extra["httpsPort"].as_u64().unwrap_or(443) as u16;
        let rtsp = extra["rtspPort"].as_u64().unwrap_or(554) as u16;
        let channel = extra["channel"].as_u64().and_then(|n| u8::try_from(n).ok());
        let port = extra[BAICHUAN_PORT]
            .as_u64()
            .and_then(|p| u16::try_from(p).ok())
            .unwrap_or(self.baichuan_port);
        let kind: Option<DeviceKind> = serde_json::from_value(extra["kind"].clone()).ok();
        let creds = Self::creds(username, password);
        let key = DeviceKey::new(host, port, &creds);
        let device = match self.devices.get(&key) {
            Some(device) => device,
            None => self.devices.insert(key, ReolinkDevice::known(host, port, creds, https, rtsp)?),
        };
        let (channel, kind) = match (channel, kind) {
            (Some(n), Some(kind)) => (n, Some(kind)),
            _ => (0, None),
        };
        let cam = ReolinkCamera::on(device, channel, kind);
        cam.set_main_h265(extra["mainH265"].as_bool() == Some(true));
        Ok(Arc::new(cam))
    }
}

#[cfg(test)]
mod tests {
    use super::{is_factory_login, single_stream};

    #[test]
    fn the_e1_family_serves_one_stream_at_a_time() {
        assert!(single_stream(Some("E1 Pro")));
        assert!(single_stream(Some("E1 Zoom")));
        assert!(!single_stream(Some("RLC-810A")));
        assert!(!single_stream(None));
    }

    #[test]
    fn factory_login_is_admin_without_a_password() {
        assert!(is_factory_login("admin", ""));
        assert!(is_factory_login(" Admin ", ""));
        assert!(!is_factory_login("admin", "pw"));
        assert!(!is_factory_login("guest", ""));
    }
}
