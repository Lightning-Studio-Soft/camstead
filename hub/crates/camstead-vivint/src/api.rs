//! Vivint's API (ADR 0072), its reads only, as vivintpy reads them (MIT,
//! see NOTICE): the account (`authuser`: the user, its PubNub channel, its
//! systems), each system's partitions and devices (`systems/{panid}`), the
//! panel's RTSP login (`panel-login/{panid}`), a camera's newest thumbnail
//! (`…/camera-thumbnail`, a redirect to the picture).
//!
//! Every call here is a GET that changes nothing. The alarm's calls
//! (arming, disarming, sounding it), the locks', the panel's reboot and
//! update, and asking a camera for a new thumbnail are never made.

use std::fmt;

use bytes::Bytes;
use serde_json::Value;

use crate::auth::{Account, ApiError, without_url};

/// The account, as `authuser` says it.
#[derive(Clone, PartialEq, Eq)]
pub struct User {
    pub id: String,
    /// Its PubNub channel's name (`mbc`): who knows it gets the account's
    /// events, so it's a secret, never logged.
    pub mbc: Option<String>,
    pub systems: Vec<SystemRef>,
}

impl fmt::Debug for User {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("User").field("systems", &self.systems).finish_non_exhaustive()
    }
}

/// One system (a home with a panel) of the account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemRef {
    pub panid: u64,
    /// Its nickname (`sn`).
    pub name: String,
}

/// A camera's own stream on the home network (`cda`): its address, paths
/// and login.
#[derive(Clone, PartialEq, Eq)]
pub struct Direct {
    pub ip: String,
    pub port: u16,
    pub hd: String,
    pub sd: String,
    pub user: String,
    pub password: String,
}

impl fmt::Debug for Direct {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Direct")
            .field("ip", &self.ip)
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

/// One camera or doorbell of a system.
#[derive(Clone, PartialEq, Eq)]
pub struct Camera {
    pub id: u64,
    pub panid: u64,
    pub parid: u64,
    pub name: String,
    /// The model's type (`act`, `vivint_odc350_camera_device`).
    pub kind: String,
    pub online: bool,
    /// The camera's own stream, when Vivint says it has one the LAN reaches.
    pub direct: Option<Direct>,
    /// The panel's RTSP proxy for it (`ciu`, `cius`), HD and SD, without a
    /// login (the panel's comes from `panel-login`).
    pub panel_hd: Option<String>,
    pub panel_sd: Option<String>,
    /// The owner's privacy switch in Vivint's app (`cpri`).
    pub privacy: bool,
    /// When its newest thumbnail was taken (`ctd`, as Vivint writes it).
    pub thumbnail: Option<String>,
    pub doorbell: bool,
    pub firmware: Option<String>,
    /// The system's nickname.
    pub system: String,
}

impl fmt::Debug for Camera {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Camera")
            .field("id", &self.id)
            .field("panid", &self.panid)
            .field("kind", &self.kind)
            .field("online", &self.online)
            .field("direct", &self.direct)
            .finish_non_exhaustive()
    }
}

/// vivintpy's `SKIP_DIRECT`: its own stream doesn't serve the LAN.
const SKIP_DIRECT: &[&str] = &["alpha_cs6022_camera_device"];

/// Vivint's models by their type (vivintpy's `CAMERA_INFO_MAP`, the
/// Vivint-made ones).
fn model_name(kind: &str) -> String {
    let known = match kind {
        "vivint_dbc300_camera_device" | "vivint_dbc301_camera_device" => Some("Doorbell Camera Pro"),
        "vivint_dbc350_camera_device" => Some("Doorbell Camera Pro Gen 2"),
        "vivint_idc350_camera_device" => Some("Indoor Camera Pro"),
        "vivint_odc300_camera_device" => Some("Outdoor Camera Pro"),
        "vivint_odc350_camera_device" => Some("Outdoor Camera Pro Gen 2"),
        "alpha_cs6022_camera_device" => Some("Indoor Camera"),
        "panel_camera_device" | "touch_link_camera_device" => Some("Panel Camera"),
        _ => None,
    };
    if let Some(k) = known {
        return k.to_string();
    }
    // As vivintpy does: the maker and the model from the type.
    let mut parts = kind.split('_');
    match (parts.next(), parts.next()) {
        (Some(maker), Some(model)) if model != "device" && model != "camera" => {
            let mut m = maker.to_string();
            if let Some(c) = m.get_mut(0..1) {
                c.make_ascii_uppercase();
            }
            format!("{m} {}", model.to_ascii_uppercase())
        }
        _ => "Camera".to_string(),
    }
}

impl Camera {
    /// The model as the app shows it, with the system's nickname
    /// (`"Outdoor Camera Pro Gen 2, Home"`).
    pub fn model(&self) -> String {
        let m = model_name(&self.kind);
        if self.system.is_empty() {
            m
        } else {
            format!("{m}, {}", self.system)
        }
    }

    /// The thumbnail's time in milliseconds since 1970 (UTC; Vivint
    /// writes it with or without fractions and its `Z`).
    pub fn thumbnail_ms(&self) -> Option<i64> {
        let raw = self.thumbnail.as_deref()?.trim().trim_end_matches('Z');
        let t = chrono::NaiveDateTime::parse_from_str(raw, "%Y-%m-%dT%H:%M:%S%.f").ok()?;
        Some(t.and_utc().timestamp_millis())
    }
}

/// An `ol`, `cda` or `cpri`: a boolean, or 0 and 1.
fn flag(v: &Value) -> bool {
    v.as_bool().unwrap_or_else(|| v.as_u64().is_some_and(|n| n != 0))
}

fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// The first address of a URL list (`ciu`), or a URL on its own.
fn first_url(v: &Value) -> Option<String> {
    match v {
        Value::Array(a) => a.iter().find_map(text),
        v => text(v),
    }
}

/// A device of a partition, when it's a camera.
pub fn camera_of(d: &Value, panid: u64, parid: u64, system: &str) -> Option<Camera> {
    if d["t"].as_str() != Some("camera_device") {
        return None;
    }
    let id = d["_id"].as_u64()?;
    let kind = d["act"].as_str().unwrap_or("camera_device").to_string();
    let direct = (flag(&d["cda"]) && !SKIP_DIRECT.contains(&kind.as_str()))
        .then(|| {
            Some(Direct {
                ip: text(&d["caip"])?,
                port: d["cap"].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(554),
                hd: text(&d["cdp"])?,
                sd: text(&d["cdps"]).or_else(|| text(&d["cdp"]))?,
                user: text(&d["un"])?,
                password: d["pswd"].as_str().unwrap_or_default().to_string(),
            })
        })
        .flatten();
    let doorbell = kind.contains("_dbc")
        || kind.contains("_db8")
        || d["caca"].as_array().is_some_and(|c| c.iter().any(|x| x["t"].as_u64() == Some(2)));
    Some(Camera {
        id,
        panid,
        parid,
        name: text(&d["n"]).unwrap_or_else(|| format!("Camera {id}")),
        kind,
        online: d.get("ol").is_none_or(flag),
        direct,
        panel_hd: first_url(&d["ciu"]),
        panel_sd: first_url(&d["cius"]),
        privacy: flag(&d["cpri"]),
        thumbnail: text(&d["ctd"]),
        doorbell,
        firmware: text(&d["sv"]).or_else(|| d["sv"].as_u64().map(|n| n.to_string())),
        system: system.to_string(),
    })
}

/// The account (`GET authuser`).
pub async fn user(account: &Account) -> Result<User, ApiError> {
    let v = account.json(account.api("authuser")?).await?;
    // `u` is the user (vivintpy), or a list holding it.
    let u = match &v["u"] {
        Value::Array(a) => a.first().cloned().unwrap_or(Value::Null),
        u => u.clone(),
    };
    let id = text(&u["_id"]).ok_or_else(|| ApiError::Other("Vivint's account didn't read".into()))?;
    let systems = u["system"]
        .as_array()
        .map(|s| {
            s.iter()
                .filter_map(|x| {
                    Some(SystemRef {
                        panid: x["panid"].as_u64()?,
                        name: text(&x["sn"]).unwrap_or_default(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(User {
        id,
        mbc: text(&u["mbc"]),
        systems,
    })
}

/// A system's cameras (`GET systems/{panid}?includerules=false`).
pub async fn cameras(account: &Account, system: &SystemRef) -> Result<Vec<Camera>, ApiError> {
    let mut url = account.api(&format!("systems/{}", system.panid))?;
    url.query_pairs_mut().append_pair("includerules", "false");
    let v = account.json(url).await?;
    let mut out = Vec::new();
    for p in v["system"]["par"].as_array().into_iter().flatten() {
        let parid = p["parid"].as_u64().unwrap_or(1);
        for d in p["d"].as_array().into_iter().flatten() {
            if let Some(c) = camera_of(d, system.panid, parid, &system.name) {
                out.push(c);
            }
        }
    }
    out.sort_by_key(|c| (c.parid, c.id));
    Ok(out)
}

/// Every camera of the account, system by system.
pub async fn all_cameras(account: &Account, user: &User) -> Result<Vec<Camera>, ApiError> {
    let mut out = Vec::new();
    for s in &user.systems {
        out.extend(cameras(account, s).await?);
    }
    Ok(out)
}

/// The panel's RTSP login (`n`, `pswd`).
#[derive(Clone, PartialEq, Eq)]
pub struct PanelLogin {
    pub user: String,
    pub password: String,
}

impl fmt::Debug for PanelLogin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PanelLogin").finish_non_exhaustive()
    }
}

/// `GET panel-login/{panid}`.
pub async fn panel_login(account: &Account, panid: u64) -> Result<PanelLogin, ApiError> {
    let v = account.json(account.api(&format!("panel-login/{panid}"))?).await?;
    Ok(PanelLogin {
        user: text(&v["n"]).ok_or_else(|| ApiError::Other("Vivint gave no panel login".into()))?,
        password: v["pswd"].as_str().unwrap_or_default().to_string(),
    })
}

/// The camera's newest thumbnail (the one taken at `ms`): Vivint answers
/// with a redirect to the picture, fetched without the account's token
/// (it goes to Vivint's API only).
pub async fn thumbnail(account: &Account, cam: &Camera, ms: i64) -> Result<Bytes, ApiError> {
    let mut url = account.api(&format!("{}/{}/{}/camera-thumbnail", cam.panid, cam.parid, cam.id))?;
    url.query_pairs_mut().append_pair("time", &ms.to_string());
    let r = account.get(url.clone()).await?;
    let location = r
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|l| l.to_str().ok())
        .ok_or(ApiError::NotFound)?;
    let picture = url
        .join(location)
        .map_err(|_| ApiError::Other("the thumbnail's address didn't read".into()))?;
    // HTTPS only, as Vivint's own; the fake's plain HTTP only when its API is.
    if picture.scheme() != "https" && picture.scheme() != account.endpoints().api.scheme() {
        return Err(ApiError::Other("the thumbnail isn't on HTTPS".into()));
    }
    let r = account
        .http()
        .get(picture)
        .send()
        .await
        .map_err(|e| ApiError::Offline(without_url(e)))?;
    match r.status().as_u16() {
        200..=299 => r.bytes().await.map_err(|e| ApiError::Offline(without_url(e))),
        404 => Err(ApiError::NotFound),
        s => Err(ApiError::Status(s)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_camera_reads_from_its_device() {
        let d = json!({
            "_id": 28, "t": "camera_device", "n": "Front Door", "act": "vivint_dbc350_camera_device",
            "ol": true, "cda": true, "caip": "192.168.0.194", "cap": 554, "cdp": "stream1,audio=opus",
            "cdps": "stream2,audio=opus", "un": "user", "pswd": "camera-secret",
            "ciu": ["rtsp://192.168.0.164:8554/Video-610"], "cius": ["rtsp://192.168.0.164:8554/Video-610_SD"],
            "cpri": false, "ctd": "2026-01-04T19:19:04Z", "sv": "1.2.3",
            "caca": [{"t": 2, "ca": [1]}]
        });
        let c = camera_of(&d, 1234, 1, "Home").unwrap();
        assert_eq!((c.id, c.panid, c.parid), (28, 1234, 1));
        assert!(c.doorbell && c.online && !c.privacy);
        assert_eq!(c.model(), "Doorbell Camera Pro Gen 2, Home");
        let direct = c.direct.clone().unwrap();
        assert_eq!((direct.ip.as_str(), direct.port), ("192.168.0.194", 554));
        assert_eq!(c.panel_sd.as_deref(), Some("rtsp://192.168.0.164:8554/Video-610_SD"));
        assert_eq!(c.thumbnail_ms(), Some(1_767_554_344_000));
        let shown = format!("{c:?}");
        assert!(!shown.contains("camera-secret") && !shown.contains("user"), "{shown}");
        // Not a camera, and a camera without its own stream.
        assert!(camera_of(&json!({"_id": 2, "t": "door_lock_device"}), 1, 1, "").is_none());
        let c = camera_of(
            &json!({"_id": 3, "t": "camera_device", "act": "alpha_cs6022_camera_device", "cda": 1, "caip": "10.0.0.2", "cdp": "s", "un": "u"}),
            1,
            1,
            "",
        )
        .unwrap();
        assert!(c.direct.is_none(), "vivintpy's SKIP_DIRECT");
        assert_eq!(c.model(), "Indoor Camera");
        assert_eq!(model_name("vivotek_720w_camera_device"), "Vivotek 720W");
        assert_eq!(model_name("camera_device"), "Camera");
    }

    #[test]
    fn thumbnail_times_with_and_without_fractions() {
        let mut c = camera_of(&json!({"_id": 1, "t": "camera_device"}), 1, 1, "").unwrap();
        c.thumbnail = Some("2026-01-04T19:19:04.250".into());
        assert_eq!(c.thumbnail_ms(), Some(1_767_554_344_250));
        c.thumbnail = Some("garbage".into());
        assert_eq!(c.thumbnail_ms(), None);
    }
}
