//! Brand presets in the hub (ADR 0052): `GET /v1/catalog`, adding a camera
//! with `preset`, and the brand each discovered device looks like.
//!
//! Adding with a preset: the hub fills the preset's addresses for the
//! camera, then
//! 1. where a driver of the hub's speaks the brand's own firmware (Dahua
//!    and its OEMs, ADR 0054; Hikvision and its OEMs, ADR 0053; Xiongmai's
//!    DVRIP, ADR 0057) and its check without a login answers, adds it with
//!    that driver;
//! 2. where the preset says the brand's ONVIF is on with its own login
//!    (Tapo, VIGI, Uniview…) and its ONVIF service answers without one,
//!    adds it with the ONVIF driver (PTZ, events, a picture);
//! 3. else DESCRIBEs the main and sub addresses, one login each, and adds
//!    it as an RTSP camera with what plays (H.264 or H.265, ADR 0049).
//!
//! It stops at the first refused login: Hikvision locks the hub out for 30
//! minutes after 5 wrong tries, Dahua after 3. Each failure says what went
//! wrong (`camera_auth_failed`, `no_stream`, `unsupported`, `camera_offline`).
//! A password never goes into a stored link: a login in the path stays
//! `{user}`/`{pass}` (`camstead_rtsp::link`).

use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use camstead_core::api::{AddCameraRequest, DiscoveredDevice};
use camstead_core::catalog::PresetKind;
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverFactory, DriverInfo};
use camstead_presets::template::{Vars, fill};
use camstead_presets::{Fingerprint, Preset, catalog, suggest};
use camstead_rtsp::{Answered, DescribeError, Described};
use serde_json::json;
use tracing::info;

use crate::cameras::CameraManager;
use crate::error::{ApiError, ApiResult};

/// How long the hub waits for each of a preset's ports to take a connection.
const PORT_CHECK: Duration = Duration::from_millis(1500);

/// What a preset made of a request.
pub(crate) enum Resolved {
    /// Add it the usual way: a preset that names a driver (Reolink), or a
    /// link preset (an RTSP camera with the pasted link).
    Request(AddCameraRequest),
    /// The camera answered: its driver and details.
    Connected {
        factory: Arc<dyn DriverFactory>,
        driver: Arc<dyn CameraDriver>,
        info: DriverInfo,
    },
}

/// The preset's way to add `req`'s camera.
pub(crate) async fn resolve(cams: &CameraManager, req: &AddCameraRequest) -> ApiResult<Resolved> {
    let id = req.preset.as_deref().unwrap_or_default();
    let preset = catalog()
        .get(id)
        .ok_or_else(|| ApiError::bad_request(format!("no preset {id:?}")))?;
    if let Some(driver) = &preset.driver {
        // The hub's own driver; its channels are numbered from 0.
        return Ok(Resolved::Request(AddCameraRequest {
            brand: Some(driver.clone()),
            channel: req.channel.map(|c| c.saturating_sub(1)),
            preset: None,
            ..req.clone()
        }));
    }
    if preset.link {
        let main = req
            .main_url
            .as_deref()
            .filter(|u| !u.trim().is_empty())
            .ok_or_else(|| ApiError::bad_request("paste the camera's link"))?;
        let mut main = rewrite_link(preset, main);
        let mut sub = req.sub_url.as_deref().map(|u| rewrite_link(preset, u));
        // UniFi over TLS first (ADR 0055); where its TLS fails, the same
        // stream as plain RTSP (the link's token is its only login).
        if let Some(plain) = plain_link(preset, &main) {
            let pin = Arc::new(camstead_rtsps::Pin::new(None));
            let said = camstead_rtsp::describe_pinned(&main, &req.username, &req.password, &pin).await;
            if let Err(DescribeError::Tls(why) | DescribeError::Unreachable(why)) = said {
                info!(preset = %preset.id, error = %why, "the console's RTSPS didn't answer; using its plain RTSP");
                main = plain;
                sub = sub.map(|s| plain_link(preset, &s).unwrap_or(s));
            }
        }
        return Ok(Resolved::Request(AddCameraRequest {
            brand: Some("rtsp".into()),
            host: String::new(),
            main_url: Some(main),
            sub_url: sub,
            // Named after its brand, not its address.
            name: req
                .name
                .clone()
                .filter(|n| !n.trim().is_empty())
                .or_else(|| Some(preset.brand.clone())),
            preset: None,
            ..req.clone()
        }));
    }
    let rtsp = preset
        .rtsp
        .as_ref()
        .ok_or_else(|| ApiError::conflict("unsupported", "this preset has no stream address yet"))?;
    let (host, port) = host_and_port(&req.host)?;
    let channel = match preset.channels {
        Some(range) => {
            let ch = req.channel.map_or(range.first.max(1), u16::from);
            if ch < range.first.max(1) || ch > range.max {
                return Err(ApiError::bad_request(format!(
                    "channel {ch} isn't between {} and {}",
                    range.first.max(1),
                    range.max
                )));
            }
            ch
        }
        None => 1,
    };
    // A camera on its own here through a driver of its own (ONVIF, Reolink)
    // is already added; RTSP cameras are told apart by their links below
    // (several streams can share an address).
    if preset.kind != PresetKind::Recorder && cams.driver_camera_at(&host) {
        return Err(ApiError::conflict("already_added", "this camera is already added"));
    }
    // The brand's own firmware, where a driver of the hub's speaks it.
    if let Some(found) = try_native(cams, preset, &host, channel, req).await? {
        return Ok(found);
    }
    if preset.onvif_first()
        && let Some(found) = try_onvif(cams, preset, &host, port, channel, req).await?
    {
        return Ok(found);
    }
    // RTSPS first where the preset has it (ADR 0055: Wyze's default, Bosch
    // INTEOX from firmware 8.90): on its port when that answers, or on a
    // port given with the address that isn't one of the plain ones. A TLS
    // try that finds nothing to play falls back to plain RTSP (on the port
    // given, or the preset's when it answers); a refused login stops, as
    // everywhere.
    let at = Here { host: &host, channel, req };
    if let Some(tls) = &rtsp.tls {
        let (tls_port, fallback) = match port {
            Some(p) if tls.ports.contains(&p) => (Some(p), Fallback::No),
            Some(p) if rtsp.ports.contains(&p) => (None, Fallback::No),
            Some(p) => (Some(p), Fallback::On(p)),
            None => (listening(&host, &tls.ports).await, Fallback::Listening),
        };
        if let Some(tls_port) = tls_port {
            match streams_at(cams, preset, &at, tls_port, (&tls.main, tls.sub.as_deref())).await {
                Ok(found) => return Ok(found),
                Err(e) if ["camera_auth_failed", "already_added"].contains(&e.code) => return Err(e),
                Err(e) => {
                    let plain = match fallback {
                        Fallback::On(p) => Some(p),
                        Fallback::Listening => listening(&host, &rtsp.ports).await,
                        Fallback::No => None,
                    };
                    let Some(plain) = plain else { return Err(e) };
                    info!(preset = %preset.id, error = %e.message, "RTSPS didn't play; trying plain RTSP");
                    return streams_at(cams, preset, &at, plain, (&rtsp.main, rtsp.sub.as_deref())).await;
                }
            }
        }
    }
    let port = match port {
        Some(p) => p,
        None => first_open(&host, &rtsp.ports).await,
    };
    streams_at(cams, preset, &at, port, (&rtsp.main, rtsp.sub.as_deref())).await
}

/// Where plain RTSP is tried when a preset's RTSPS finds nothing to play.
enum Fallback {
    /// On the port given with the address.
    On(u16),
    /// On the first of the preset's plain ports that answers.
    Listening,
    No,
}

/// Where a preset's camera is and who asks.
struct Here<'a> {
    host: &'a str,
    channel: u16,
    req: &'a AddCameraRequest,
}

/// The camera at the preset's addresses `templates` (main, sub) on `port`:
/// one DESCRIBE each, one login each, and what plays added as an RTSP
/// camera. An `rtsps://` camera's certificate is trusted here and kept
/// with it (ADR 0055).
async fn streams_at(
    cams: &CameraManager,
    preset: &Preset,
    at: &Here<'_>,
    port: u16,
    templates: (&str, Option<&str>),
) -> ApiResult<Resolved> {
    let (host, channel, req) = (at.host, at.channel, at.req);
    let vars = Vars { host, port, channel };
    let filled = |t: &str| fill(t, &vars).map_err(ApiError::internal);
    let main = filled(templates.0)?;
    let sub = templates.1.map(filled).transpose()?;
    if cams.has_stream_url(&main) {
        return Err(ApiError::conflict("already_added", "this camera is already added"));
    }
    // Both streams are one TLS server: one certificate.
    let pin = Arc::new(camstead_rtsps::Pin::new(None));
    let main_said = camstead_rtsp::describe_pinned(&main, &req.username, &req.password, &pin).await;
    if main_said == Err(DescribeError::AuthFailed) {
        return Err(refused(preset));
    }
    let sub_said = match &sub {
        Some(s) => Some(camstead_rtsp::describe_pinned(s, &req.username, &req.password, &pin).await),
        None => None,
    };
    if sub_said == Some(Err(DescribeError::AuthFailed)) {
        return Err(refused(preset));
    }
    // What plays (H.264 or H.265, ADR 0049); one stream is enough.
    let plays = |said: &Result<Described, DescribeError>| said.as_ref().ok().and_then(|d| camstead_rtsp::check_codec(d).ok());
    let (main_plays, sub_plays) = (plays(&main_said), sub_said.as_ref().and_then(plays));
    let partly = main_plays.is_none() || (sub.is_some() && sub_plays.is_none());
    let (first, second) = match (main_plays, sub_plays) {
        (Some(m), Some(s)) => ((main.as_str(), m), Some((sub.as_deref().unwrap_or_default(), s))),
        (Some(m), None) => ((main.as_str(), m), None),
        (None, Some(s)) => ((sub.as_deref().unwrap_or_default(), s), None),
        (None, None) => return Err(why_not(host, port, [Some(&main_said), sub_said.as_ref()])),
    };
    if partly {
        info!(preset = %preset.id, "one of the preset's streams doesn't play; adding the one that does");
    }
    // The brand's picture address, kept only if a JPEG came back with the
    // login the streams just took: thumbnails and event pictures.
    let snapshot = match preset.snapshot.as_deref().map(|t| fill(t, &vars)) {
        Some(Ok(url)) => camstead_rtsp::snapshot::checked_preset(&url, &req.username, &req.password).await,
        _ => None,
    };
    if preset.snapshot.is_some() {
        info!(preset = %preset.id, answered = snapshot.is_some(), "the preset's picture address");
    }
    let recorder = preset.kind == PresetKind::Recorder;
    let mut extra = json!({ "preset": preset.id, "channel": recorder.then_some(channel) });
    if camstead_rtsps::is_rtsps(first.0)
        && let Some(fp) = pin.pinned()
    {
        extra[camstead_rtsp::TLS_PIN] = json!(fp);
    }
    let (driver, mut info) = Answered {
        host,
        username: &req.username,
        password: &req.password,
        main: first,
        sub: second,
        snapshot,
        name: if recorder {
            format!("{} {channel}", preset.brand)
        } else {
            preset.brand.clone()
        },
        model: Some(preset.brand.clone()),
        extra,
    }
    .connected();
    // A recorder's cameras share its address: one each, by channel.
    info.channel = recorder.then(|| u8::try_from(channel - 1).unwrap_or(u8::MAX));
    let factory = cams
        .factory_for("rtsp")
        .ok_or_else(|| ApiError::internal("the hub has no RTSP driver"))?;
    info!(preset = %preset.id, host = %host, "camera answered at the preset's addresses");
    Ok(Resolved::Connected { factory, driver, info })
}

/// The brand's native driver (`dahua`, ADR 0054; `xiongmai`, ADR 0057), if the hub has it and
/// its unauthenticated check answers at `host`: its events with the object,
/// presets, light and siren beat ONVIF's and plain RTSP. A refused login
/// stops everything; a recorder's channels are listed as for Reolink; any
/// other failure falls back to ONVIF and RTSP.
async fn try_native(
    cams: &CameraManager,
    preset: &Preset,
    host: &str,
    channel: u16,
    req: &AddCameraRequest,
) -> ApiResult<Option<Resolved>> {
    let Some(native) = preset.native.as_deref() else {
        return Ok(None);
    };
    // A driver that needs the owner's cloud password (Tapo's TP-Link one,
    // ADR 0059) is tried only with it; without it, ONVIF and RTSP as before.
    let cloud = req.cloud_password.as_deref().filter(|p| !p.is_empty());
    if preset.cloud_password.is_some() && cloud.is_none() {
        return Ok(None);
    }
    let Some(factory) = cams.factory_for(native) else {
        return Ok(None);
    };
    // The owner chose the brand: an open port is enough (`guess`: DVRIP's
    // own port typed as another).
    if !(factory.probe(host).await || factory.guess(host).await) {
        return Ok(None);
    }
    // The driver numbers a recorder's channels from 0.
    let index = preset.channels.map(|_| u8::try_from(channel.saturating_sub(1)).unwrap_or(u8::MAX));
    if cams.has_camera(host, index, native) {
        return Err(ApiError::conflict("already_added", "this camera is already added"));
    }
    let connect = ConnectRequest {
        host: host.to_string(),
        username: req.username.clone(),
        password: req.password.clone(),
        options: json!({ "channel": index, camstead_core::driver::CLOUD_PASSWORD: cloud }),
    };
    match factory.connect(&connect).await {
        Ok((driver, info)) => {
            info!(preset = %preset.id, driver = native, "added with the brand's own driver");
            Ok(Some(Resolved::Connected { factory, driver, info }))
        }
        Err(DriverError::AuthFailed) => Err(refused_tapo(preset)),
        // The device holds the hub's address out: nothing else is tried.
        Err(e @ DriverError::LockedOut(_)) => Err(e.into()),
        // A recorder where the preset said camera: its cameras, to choose.
        Err(DriverError::ChooseChannel(mut device)) => {
            for c in &mut device.channels {
                c.added = cams.has_camera(host, Some(c.channel), native);
            }
            Err(ApiError::choose_channel(device))
        }
        Err(e) => {
            info!(preset = %preset.id, driver = native, error = %e, "the brand's driver didn't add it; trying ONVIF and RTSP");
            Ok(None)
        }
    }
}

/// ONVIF with the camera's own login, if its service answers without one.
/// A refused login stops everything; anything else falls back to RTSP.
async fn try_onvif(
    cams: &CameraManager,
    preset: &Preset,
    host: &str,
    port: Option<u16>,
    channel: u16,
    req: &AddCameraRequest,
) -> ApiResult<Option<Resolved>> {
    let Some(onvif) = cams.factory_for("onvif") else {
        return Ok(None);
    };
    // The brand's driver knows where its Camera Account's ONVIF answers
    // (Tapo's ports move for QA, `CAMSTEAD_TAPO_PORTS`); else the preset's port.
    let native = preset
        .native
        .as_deref()
        .and_then(|n| cams.factory_for(n))
        .and_then(|f| f.camera_account_onvif(host));
    let target = match (native, preset.onvif.as_ref().and_then(|o| o.port)) {
        (Some(t), _) => t,
        (None, Some(p)) if p != 80 => format!("{host}:{p}"),
        _ => host.to_string(),
    };
    if !onvif.probe(&target).await {
        return Ok(None);
    }
    let snap_port = port
        .or_else(|| preset.rtsp.as_ref().and_then(|r| r.ports.first().copied()))
        .unwrap_or(554);
    let snapshot = preset.snapshot.as_deref().and_then(|t| {
        fill(
            t,
            &Vars {
                host,
                port: snap_port,
                channel,
            },
        )
        .ok()
    });
    let options = match snapshot {
        Some(url) => json!({ camstead_rtsp::SNAPSHOT_URL: url }),
        None => json!({}),
    };
    let connect = ConnectRequest {
        host: target,
        username: req.username.clone(),
        password: req.password.clone(),
        options,
    };
    match onvif.connect(&connect).await {
        Ok((driver, info)) => {
            // Some cameras (Xiongmai) hand ONVIF clients links with the
            // login inside: never keep one of those.
            let carries = ["mainUrl", "subUrl"]
                .iter()
                .filter_map(|k| info.extra[*k].as_str())
                .any(camstead_rtsp::link::has_login);
            if carries {
                driver.close().await;
                info!(preset = %preset.id, "the camera's ONVIF links carry its login; using the preset's own");
                return Ok(None);
            }
            info!(preset = %preset.id, "added with ONVIF");
            Ok(Some(Resolved::Connected {
                factory: onvif,
                driver,
                info,
            }))
        }
        Err(DriverError::AuthFailed) => Err(refused(preset)),
        Err(e @ DriverError::LockedOut(_)) => Err(e.into()),
        Err(e) => {
            info!(preset = %preset.id, error = %e, "ONVIF didn't add it; trying the preset's RTSP addresses");
            Ok(None)
        }
    }
}

/// The login was refused: the hub tries no other address with it.
fn refused(preset: &Preset) -> ApiError {
    let message = match preset.lockout {
        Some(l) => format!("camera rejected the login ({} wrong tries lock it for {} min)", l.tries, l.minutes),
        None => "camera rejected the login".to_string(),
    };
    ApiError::conflict("camera_auth_failed", message)
}

/// The native driver's refusal: with a cloud password (Tapo, ADR 0059) it
/// may be that one or the camera's own login.
fn refused_tapo(preset: &Preset) -> ApiError {
    if preset.cloud_password.is_some() {
        ApiError::conflict("camera_auth_failed", "camera rejected the TP-Link password or its Camera Account")
    } else {
        refused(preset)
    }
}

/// Why neither address played, the most telling reason first.
fn why_not(host: &str, port: u16, said: [Option<&Result<Described, DescribeError>>; 2]) -> ApiError {
    let said: Vec<_> = said.into_iter().flatten().collect();
    let codecs: Vec<&str> = said
        .iter()
        .filter_map(|r| r.as_ref().ok().and_then(|d| d.video.as_deref()))
        .collect();
    if let Some(c) = codecs.first() {
        return ApiError::conflict("unsupported", format!("{c} video isn't supported (H.264 or H.265 only)"));
    }
    if said.iter().any(|r| matches!(r, Ok(d) if d.video.is_none())) {
        return ApiError::conflict("unsupported", "the stream has no video");
    }
    if said.iter().any(|r| matches!(r, Err(DescribeError::NotFound(_)))) {
        return ApiError::conflict("no_stream", "the camera has no stream at the preset's address");
    }
    if said.iter().any(|r| matches!(r, Err(DescribeError::Unreachable(_)))) {
        return ApiError::conflict("camera_offline", format!("nothing answered at {host}:{port}"));
    }
    let other = said.iter().find_map(|r| match r {
        Err(DescribeError::Other(m) | DescribeError::Tls(m)) => Some(m.clone()),
        Err(DescribeError::CertificateChanged) => Some("the camera's two streams show different certificates".into()),
        _ => None,
    });
    ApiError::conflict("camera_offline", other.unwrap_or_else(|| "the camera didn't answer".into()))
}

/// `host` or `host:port` (the port is RTSP's).
fn host_and_port(raw: &str) -> ApiResult<(String, Option<u16>)> {
    let raw = raw.trim();
    let bad = || ApiError::bad_request("host must be an IP address or hostname");
    if raw.is_empty() || raw.len() > 253 || raw.contains(['/', ' ', '@', '?', '#', '[', ']']) {
        return Err(bad());
    }
    match raw.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') => {
            let port: u16 = p.parse().ok().filter(|p| *p > 0).ok_or_else(bad)?;
            if h.is_empty() {
                return Err(bad());
            }
            Ok((h.to_string(), Some(port)))
        }
        Some(_) => Err(bad()),
        None => Ok((raw.to_string(), None)),
    }
}

/// The first of `ports` that takes a connection (cameras that moved RTSP
/// to another port), else the first.
async fn first_open(host: &str, ports: &[u16]) -> u16 {
    let first = ports.first().copied().unwrap_or(554);
    if ports.len() < 2 {
        return first;
    }
    for port in ports {
        if let Ok(Ok(_)) = tokio::time::timeout(PORT_CHECK, tokio::net::TcpStream::connect((host, *port))).await {
            return *port;
        }
    }
    first
}

/// The first of `ports` that takes a connection, if any does.
async fn listening(host: &str, ports: &[u16]) -> Option<u16> {
    for port in ports {
        if let Ok(Ok(_)) = tokio::time::timeout(PORT_CHECK, tokio::net::TcpStream::connect((host, *port))).await {
            return Some(*port);
        }
    }
    None
}

/// UniFi Protect hands out `rtsps://console:7441/<token>?enableSrtp`. The
/// hub speaks RTSPS (ADR 0055) over TCP, where SRTP has no place: the link
/// loses `?enableSrtp` and stays on TLS.
fn rewrite_link(preset: &Preset, raw: &str) -> String {
    let raw = raw.trim();
    if preset.id != "unifi-protect-link" || !camstead_rtsps::is_rtsps(raw) {
        return raw.to_string();
    }
    raw.strip_suffix("?enableSrtp").unwrap_or(raw).to_string()
}

/// The same UniFi stream without TLS: `rtsp://console:7447/<token>`, for a
/// console whose TLS the hub can't speak.
fn plain_link(preset: &Preset, link: &str) -> Option<String> {
    if preset.id != "unifi-protect-link" || !camstead_rtsps::is_rtsps(link) {
        return None;
    }
    let rest = &link["rtsps://".len()..];
    Some(format!("rtsp://{}", rest.replacen(":7441/", ":7447/", 1)))
}

// ---------------------------------------------------------------- discovery

/// `GET /v1/discovery`: what the drivers found (on `lan`), each with the
/// preset it looks like, and devices only the brand fingerprints found
/// (cameras with ONVIF off: Hikvision's default, Dahua with its own user
/// list). The fingerprints look only on `own`, the hub's own home network
/// as it was started with: a hub on loopback (tests) sends no probes, and
/// `CAMSTEAD_BRAND_SCAN=off` turns them off (QA next to real cameras).
pub async fn discover(cams: &CameraManager, lan: &[IpAddr], own: &[IpAddr]) -> Vec<DiscoveredDevice> {
    let off = std::env::var("CAMSTEAD_BRAND_SCAN").is_ok_and(|v| v.eq_ignore_ascii_case("off"));
    let looks = !off && own.iter().any(|ip| !ip.is_loopback());
    if !looks {
        return cams.discover(lan).await;
    }
    let opts = camstead_presets::scan::Options::default();
    let (devices, prints) = tokio::join!(cams.discover(lan), camstead_presets::scan::scan(own, &[], &opts));
    let added: Vec<String> = cams.hosts().into_iter().filter(|(_, ch)| ch.is_none()).map(|(h, _)| h).collect();
    merge(devices, prints, &added)
}

/// The drivers' devices with their suggestions, then the fingerprinted
/// devices no driver found: those that look like a preset, or serve RTSP.
pub fn merge(mut devices: Vec<DiscoveredDevice>, mut prints: Vec<Fingerprint>, added: &[String]) -> Vec<DiscoveredDevice> {
    for d in &mut devices {
        let i = prints.iter().position(|f| f.host == d.host);
        let mut f = i.map(|i| prints.remove(i)).unwrap_or_else(|| Fingerprint {
            host: d.host.clone(),
            ..Default::default()
        });
        // Reolink and HomeKit have their own drivers (a HomeKit accessory is
        // added with its setup code, ADR 0062); the rest get a preset where
        // one fits.
        if d.brand == "reolink" || d.brand == "homekit" {
            continue;
        }
        f.onvif.extend(d.name.iter().chain(&d.model).cloned());
        if let Some(s) = suggest(catalog(), &f) {
            d.preset = Some(s.preset.id.clone());
            d.brand_name = Some(s.brand);
            if d.model.is_none() {
                d.model = s.model;
            }
        }
    }
    for f in prints {
        let suggestion = suggest(catalog(), &f);
        let streams = f.open.iter().any(|p| [554, 8554].contains(p));
        if suggestion.is_none() && !streams {
            continue;
        }
        devices.push(DiscoveredDevice {
            added: added.contains(&f.host),
            host: f.host.clone(),
            brand: "rtsp".into(),
            name: None,
            model: suggestion
                .as_ref()
                .and_then(|s| s.model.clone())
                .or_else(|| f.model().map(str::to_string)),
            preset: suggestion.as_ref().map(|s| s.preset.id.clone()),
            brand_name: suggestion.map(|s| s.brand),
            device_id: None,
            paired: None,
        });
    }
    devices.sort_by(|a, b| a.host.cmp(&b.host));
    devices
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_may_carry_the_rtsp_port() {
        assert_eq!(host_and_port("192.168.1.20").unwrap(), ("192.168.1.20".into(), None));
        assert_eq!(host_and_port(" 192.168.1.20:8554 ").unwrap(), ("192.168.1.20".into(), Some(8554)));
        assert_eq!(host_and_port("cam.lan").unwrap(), ("cam.lan".into(), None));
        for bad in ["", "rtsp://x", "a b", "admin@h", "h:0", "h:x", ":554", "[::1]:554", "fe80::1"] {
            assert!(host_and_port(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn unifi_links_stay_on_tls_without_srtp() {
        let unifi = catalog().get("unifi-protect-link").unwrap();
        assert_eq!(
            rewrite_link(unifi, " rtsps://192.168.1.1:7441/AbCdEf123?enableSrtp "),
            "rtsps://192.168.1.1:7441/AbCdEf123"
        );
        assert_eq!(
            rewrite_link(unifi, "rtsp://192.168.1.1:7447/AbCdEf123"),
            "rtsp://192.168.1.1:7447/AbCdEf123",
            "a plain link stays as it was pasted"
        );
        assert_eq!(
            plain_link(unifi, "rtsps://192.168.1.1:7441/AbCdEf123").as_deref(),
            Some("rtsp://192.168.1.1:7447/AbCdEf123"),
            "the same stream without TLS"
        );
        assert_eq!(plain_link(unifi, "rtsp://192.168.1.1:7447/AbCdEf123"), None);
        let eufy = catalog().get("eufy").unwrap();
        assert_eq!(rewrite_link(eufy, "rtsps://h:7441/x?enableSrtp"), "rtsps://h:7441/x?enableSrtp");
        assert_eq!(plain_link(eufy, "rtsps://h:7441/x"), None);
    }

    fn device(host: &str, brand: &str, name: Option<&str>) -> DiscoveredDevice {
        DiscoveredDevice {
            host: host.into(),
            brand: brand.into(),
            name: name.map(str::to_string),
            model: None,
            added: false,
            preset: None,
            brand_name: None,
            device_id: None,
            paired: None,
        }
    }

    #[test]
    fn discovery_names_brands_and_adds_what_only_fingerprints_found() {
        let onvif = device("192.168.1.30", "onvif", Some("TP-Link"));
        let reolink = device("192.0.2.157", "reolink", Some("Living Room"));
        let tapo_ports = Fingerprint {
            host: "192.168.1.30".into(),
            open: vec![443, 554, 2020, 8800],
            ..Default::default()
        };
        let hik = Fingerprint {
            host: "192.168.1.64".into(),
            open: vec![80, 554, 8000],
            sadp: Some(camstead_presets::sadp::SadpReply {
                model: Some("DS-2CD2143G2-I".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let plain = Fingerprint {
            host: "192.168.1.90".into(),
            open: vec![554],
            ..Default::default()
        };
        let printer = Fingerprint {
            host: "192.168.1.91".into(),
            open: vec![80, 443],
            ..Default::default()
        };
        let reolink_print = Fingerprint {
            host: "192.0.2.157".into(),
            open: vec![554, 9000],
            mac: Some("ec:71:db:00:00:07".into()),
            ..Default::default()
        };
        let out = merge(
            vec![onvif, reolink],
            vec![tapo_ports, hik, plain, printer, reolink_print],
            &["192.168.1.90".to_string()],
        );
        let by = |h: &str| out.iter().find(|d| d.host == h).unwrap_or_else(|| panic!("{h}"));
        let tapo = by("192.168.1.30");
        assert_eq!((tapo.brand.as_str(), tapo.preset.as_deref()), ("onvif", Some("tapo")));
        assert_eq!(tapo.brand_name.as_deref(), Some("TP-Link Tapo"));
        let hik = by("192.168.1.64");
        assert_eq!((hik.brand.as_str(), hik.preset.as_deref()), ("rtsp", Some("hikvision")));
        assert_eq!(hik.model.as_deref(), Some("DS-2CD2143G2-I"));
        let plain = by("192.168.1.90");
        assert_eq!(
            (plain.preset.as_deref(), plain.added),
            (None, true),
            "an RTSP server with no brand, already added"
        );
        assert!(out.iter().all(|d| d.host != "192.168.1.91"), "nothing camera-like");
        let reolink = by("192.0.2.157");
        assert_eq!((reolink.brand.as_str(), reolink.preset.as_deref()), ("reolink", None));
        assert_eq!(out.len(), 4);
    }
}
