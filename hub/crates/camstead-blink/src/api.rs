//! The account's devices, and what the hub asks Blink's cloud about them.
//!
//! Paths and fields from blinkpy (MIT, see NOTICE): `api.py` (the
//! homescreen, clips changed since a time, the command's status and done,
//! the live-view command per kind: cameras on `v6`, Minis (`owls`) and
//! doorbells on `v2`), `camera.py` (the thumbnail's link: a path, or a
//! timestamp in `v3/media`).

use bytes::Bytes;
use camstead_core::api::{Capabilities, Detection};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::{Account, ApiError, without_url};

/// Which list a device came in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    /// `cameras`: on a Sync Module (Outdoor, XT, Wired Floodlight).
    #[default]
    Camera,
    /// `owls`: Mini and Mini 2, on Wi-Fi alone.
    Mini,
    /// `doorbells`: Video Doorbell.
    Doorbell,
}

/// A camera, Mini or doorbell as the homescreen lists it.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Device {
    pub id: u64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub network_id: u64,
    /// `catalina`, `sedona`, `white`, `superior`, `owl`, `hawk`, `lotus`…
    #[serde(default, rename = "type")]
    pub kind_name: String,
    #[serde(default)]
    pub serial: String,
    #[serde(default)]
    pub fw_version: Option<String>,
    /// `online`, `done` (online), `offline`.
    #[serde(default)]
    pub status: String,
    /// The last picture: a path, or a timestamp (newer API).
    #[serde(default)]
    pub thumbnail: Value,
    #[serde(skip)]
    pub kind: Kind,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Network {
    pub id: u64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub armed: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SyncModule {
    pub id: u64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub network_id: u64,
    #[serde(default)]
    pub status: String,
}

/// What the homescreen lists.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Homescreen {
    #[serde(default)]
    pub networks: Vec<Network>,
    #[serde(default)]
    pub sync_modules: Vec<SyncModule>,
    #[serde(default)]
    pub cameras: Vec<Device>,
    #[serde(default)]
    pub owls: Vec<Device>,
    #[serde(default)]
    pub doorbells: Vec<Device>,
}

impl Homescreen {
    /// Every camera, Mini and doorbell, in their ids' order (ids grow with
    /// time: one set up later comes last and the others keep their
    /// channel numbers).
    pub fn devices(&self) -> Vec<Device> {
        let mut all: Vec<Device> = Vec::new();
        for (list, kind) in [
            (&self.cameras, Kind::Camera),
            (&self.owls, Kind::Mini),
            (&self.doorbells, Kind::Doorbell),
        ] {
            for d in list {
                if !all.iter().any(|x| x.id == d.id) {
                    all.push(Device { kind, ..d.clone() });
                }
            }
        }
        all.sort_by_key(|d| d.id);
        all
    }

    pub fn network(&self, id: u64) -> Option<&Network> {
        self.networks.iter().find(|n| n.id == id)
    }

    /// The network's Sync Module, if it has one.
    pub fn sync_module(&self, network: u64) -> Option<&SyncModule> {
        self.sync_modules.iter().find(|s| s.network_id == network)
    }
}

impl Device {
    pub fn online(&self) -> bool {
        matches!(self.status.as_str(), "online" | "done" | "")
    }

    /// Runs on batteries: every camera but the wired floodlight, and the
    /// doorbell; Minis are plugged in.
    pub fn battery(&self) -> bool {
        match self.kind {
            Kind::Mini => false,
            Kind::Camera => self.kind_name != "superior",
            Kind::Doorbell => true,
        }
    }

    pub fn model(&self) -> String {
        model_of(&self.kind_name).map(str::to_string).unwrap_or_else(|| {
            match self.kind {
                Kind::Camera => "Blink Camera",
                Kind::Mini => "Blink Mini",
                Kind::Doorbell => "Blink Video Doorbell",
            }
            .to_string()
        })
    }

    pub fn name(&self) -> String {
        let n = self.name.trim();
        if n.is_empty() { self.model() } else { n.to_string() }
    }

    pub fn capabilities(&self) -> Capabilities {
        let mut detections = vec![Detection::Motion];
        if self.kind == Kind::Doorbell {
            detections.push(Detection::Visitor);
        }
        Capabilities {
            // The live view carries its sound; talk isn't built.
            audio: true,
            snapshot: true,
            detections,
            battery: self.battery(),
            cloud_video: Some(crate::BRAND.to_string()),
            ..Capabilities::default()
        }
    }

    /// The live-view command's path (blinkpy's `_CAMERA_ACTION_PATTERNS`).
    pub fn liveview_path(&self, account: u64) -> String {
        let n = self.network_id;
        let id = self.id;
        match self.kind {
            Kind::Camera => format!("api/v6/accounts/{account}/networks/{n}/cameras/{id}/liveview"),
            Kind::Mini => format!("api/v2/accounts/{account}/networks/{n}/owls/{id}/liveview"),
            Kind::Doorbell => format!("api/v2/accounts/{account}/networks/{n}/doorbells/{id}/liveview"),
        }
    }

    /// The last picture's path on the region's host (`camera.py`): a
    /// timestamp names it in `v3/media`; an older path gets `.jpg`.
    pub fn thumbnail_path(&self, account: u64) -> Option<String> {
        let path = match &self.thumbnail {
            Value::Number(n) => format!(
                "api/v3/media/accounts/{account}/networks/{}/{}/{}/thumbnail/thumbnail.jpg?ts={n}&ext=",
                self.network_id, self.kind_name, self.id
            ),
            Value::String(s) if s.trim().parse::<u64>().is_ok() => format!(
                "api/v3/media/accounts/{account}/networks/{}/{}/{}/thumbnail/thumbnail.jpg?ts={}&ext=",
                self.network_id,
                self.kind_name,
                self.id,
                s.trim()
            ),
            Value::String(s) if !s.trim().is_empty() => {
                let s = s.trim().trim_start_matches('/');
                if s.ends_with("&ext=") || s.ends_with(".jpg") {
                    s.to_string()
                } else {
                    format!("{s}.jpg")
                }
            }
            _ => return None,
        };
        // Only a path on the region's host: nothing that names another.
        (!path.contains("://") && !path.starts_with("//")).then_some(path)
    }
}

/// Blink's names for its kinds.
pub fn model_of(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "white" => "XT2",
        "xt" => "XT",
        "catalina" => "Outdoor",
        "sedona" => "Outdoor 4",
        "superior" => "Wired Floodlight",
        "owl" => "Mini",
        "hawk" => "Mini 2",
        "lotus" => "Video Doorbell",
        _ => return None,
    })
}

/// The account's homescreen.
pub async fn homescreen(account: &Account) -> Result<Homescreen, ApiError> {
    let (id, _) = account.home().await?;
    let v = account
        .json(reqwest::Method::GET, &format!("api/v3/accounts/{id}/homescreen"), None)
        .await?;
    serde_json::from_value(v).map_err(|_| ApiError::Other("Blink's homescreen didn't read".into()))
}

/// The camera's last picture (with the account's token).
pub async fn thumbnail(account: &Account, device: &Device) -> Result<Bytes, ApiError> {
    let (id, _) = account.home().await?;
    let path = device
        .thumbnail_path(id)
        .ok_or_else(|| ApiError::Other("Blink has no picture of this camera yet".into()))?;
    let r = account.send(reqwest::Method::GET, &path, None).await?;
    let jpeg = r.bytes().await.map_err(|e| ApiError::Offline(without_url(e)))?;
    if !jpeg.starts_with(&[0xff, 0xd8]) {
        return Err(ApiError::Other("Blink's picture isn't a JPEG".into()));
    }
    Ok(jpeg)
}

/// One clip of the account's media.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Media {
    pub id: u64,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub device_id: u64,
    /// `camera`, `owl`, `doorbell`/`lotus`…
    #[serde(default)]
    pub device: String,
    #[serde(default)]
    pub network_id: u64,
    /// `pir` (motion), `snapshot`, `liveview`, a press…
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub deleted: bool,
}

#[derive(Debug, Deserialize)]
struct MediaPage {
    #[serde(default)]
    media: Vec<Media>,
}

/// Clips changed since `since` (`%Y-%m-%dT%H:%M:%S+0000`), first page.
pub async fn media_since(account: &Account, since: &str) -> Result<Vec<Media>, ApiError> {
    let (id, _) = account.home().await?;
    let since: String = url::form_urlencoded::byte_serialize(since.as_bytes()).collect();
    let page: MediaPage = serde_json::from_value(
        account
            .json(
                reqwest::Method::GET,
                &format!("api/v1/accounts/{id}/media/changed?since={since}&page=1"),
                None,
            )
            .await?,
    )
    .map_err(|_| ApiError::Other("Blink's clips didn't read".into()))?;
    Ok(page.media)
}

/// A live view Blink started: where to connect, and its command.
#[derive(Debug, Clone, Deserialize)]
pub struct LiveView {
    pub command_id: u64,
    /// `immis://<address>:443/<connection>__IMDS_<serial>?client_id=<n>`.
    pub server: String,
    #[serde(default = "default_polling")]
    pub polling_interval: u64,
    /// How long Blink keeps it (300 s without a plan).
    #[serde(default)]
    pub duration: Option<u64>,
}

fn default_polling() -> u64 {
    15
}

/// Starts the live view of `device`.
pub async fn start_liveview(account: &Account, device: &Device) -> Result<LiveView, ApiError> {
    let (id, _) = account.home().await?;
    let v = account
        .json(
            reqwest::Method::POST,
            &device.liveview_path(id),
            Some(json!({ "intent": "liveview", "motion_event_start_time": null })),
        )
        .await?;
    serde_json::from_value(v).map_err(|_| ApiError::Other("Blink's live view didn't read".into()))
}

/// Whether the command still runs (`908`, `new`/`running`).
pub async fn command_running(account: &Account, network: u64, command: u64) -> Result<bool, ApiError> {
    let v = account
        .json(reqwest::Method::GET, &format!("network/{network}/command/{command}"), None)
        .await?;
    if v["status_code"].as_u64() != Some(908) {
        return Ok(false);
    }
    let state = v["commands"]
        .as_array()
        .and_then(|cs| cs.iter().find(|c| c["id"].as_u64() == Some(command)))
        .and_then(|c| c["state_condition"].as_str().map(str::to_string));
    Ok(matches!(state.as_deref(), Some("new" | "running") | None))
}

/// Marks the command done (the live view over).
pub async fn command_done(account: &Account, network: u64, command: u64) -> Result<(), ApiError> {
    account
        .send(reqwest::Method::POST, &format!("network/{network}/command/{command}/done/"), None)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_homescreen_reads_as_blink_lists_it() {
        let raw = json!({
            "networks": [{"id": 7, "name": "Home", "armed": true}],
            "sync_modules": [{"id": 70, "name": "Home", "network_id": 7, "status": "online", "type": "sm2"}],
            "cameras": [
                {"id": 12, "name": "Yard", "network_id": 7, "type": "sedona", "serial": "G8T1", "status": "done", "thumbnail": 1761152000},
                {"id": 11, "name": "", "network_id": 7, "type": "superior", "serial": "G8T2", "status": "offline", "thumbnail": "/media/u011/account/1/network/7/camera/11/clip_x"}
            ],
            "owls": [{"id": 30, "name": "Hall", "network_id": 7, "type": "owl", "serial": "G8T3", "status": "online"}],
            "doorbells": [{"id": 40, "name": "Door", "network_id": 7, "type": "lotus", "serial": "G8T4", "status": "online"}],
            "chimes": []
        });
        let h: Homescreen = serde_json::from_value(raw).unwrap();
        let all = h.devices();
        assert_eq!(all.iter().map(|d| d.id).collect::<Vec<_>>(), [11, 12, 30, 40]);
        assert_eq!(all[0].name(), "Wired Floodlight");
        assert!(!all[0].online() && !all[0].battery());
        assert!(all[1].online() && all[1].battery() && all[1].kind == Kind::Camera);
        assert_eq!(all[2].kind, Kind::Mini);
        assert!(!all[2].battery());
        assert_eq!(all[3].kind, Kind::Doorbell);
        assert!(all[3].capabilities().detections.contains(&Detection::Visitor));
        assert_eq!(all[1].capabilities().cloud_video.as_deref(), Some("blink"));
        assert_eq!(all[1].liveview_path(5), "api/v6/accounts/5/networks/7/cameras/12/liveview");
        assert_eq!(all[2].liveview_path(5), "api/v2/accounts/5/networks/7/owls/30/liveview");
        assert_eq!(all[3].liveview_path(5), "api/v2/accounts/5/networks/7/doorbells/40/liveview");
        assert_eq!(
            all[1].thumbnail_path(5).unwrap(),
            "api/v3/media/accounts/5/networks/7/sedona/12/thumbnail/thumbnail.jpg?ts=1761152000&ext="
        );
        assert_eq!(
            all[0].thumbnail_path(5).unwrap(),
            "media/u011/account/1/network/7/camera/11/clip_x.jpg"
        );
        assert_eq!(all[2].thumbnail_path(5), None);
        let other = Device {
            thumbnail: json!("https://evil.example/x"),
            ..all[1].clone()
        };
        assert_eq!(other.thumbnail_path(5), None, "never another host");
        assert_eq!(h.sync_module(7).unwrap().id, 70);
    }
}
