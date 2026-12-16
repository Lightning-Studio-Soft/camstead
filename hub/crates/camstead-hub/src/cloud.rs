//! How the hub is reached away from home (ADR 0014): Camstead's hosted
//! helpers, the owner's own helper, or nothing. A fresh hub stays home only
//! until its owner chooses in the app (`PUT /v1/hub/cloud`); `--cloud-url`,
//! `--no-cloud` and the add-on option decide instead and lock the choice.
//! Everything that talks to the helper (rendezvous, push relay, STUN) follows
//! [`Cloud::subscribe`].

use std::sync::Arc;

use camstead_core::api::{CloudMode, CloudRequest, CloudSettings, CloudStatus};
use camstead_store::Store;
use tokio::sync::watch;

/// What "Camstead cloud" means unless `--hosted-cloud-url` says otherwise.
pub const CAMSTEAD_CLOUD_URL: &str = "https://api.mycamstead.com";

const MODE_KEY: &str = "cloud_mode";
const URL_KEY: &str = "cloud_url";

/// Set on the hub itself, which the app can't change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Locked {
    /// `--no-cloud`.
    Off,
    /// `--cloud-url` or the add-on's `cloud_url`.
    Url(String),
    /// The hub inside the app ("Phone only", ADR 0018): never reached away
    /// from home, though its account features work (linking, the cameras
    /// that upload themselves, ADR 0034).
    Home,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CloudError {
    #[error("set on the hub (--cloud-url, --no-cloud or the add-on option)")]
    Locked,
    #[error("a helper URL is http(s)://host[:port]")]
    BadUrl,
}

pub struct Cloud {
    store: Arc<Store>,
    locked: Option<Locked>,
    hosted: String,
    url: watch::Sender<Option<String>>,
    status: watch::Sender<CloudStatus>,
}

impl Cloud {
    pub fn new(store: Arc<Store>, locked: Option<Locked>, hosted: impl Into<String>) -> Arc<Self> {
        let hosted = trim(&hosted.into());
        let (url, _) = watch::channel(None);
        let (status, _) = watch::channel(CloudStatus::Off);
        let cloud = Arc::new(Self {
            store,
            locked,
            hosted,
            url,
            status,
        });
        cloud.url.send_replace(cloud.effective());
        cloud
    }

    /// The owner's stored choice: mode and custom URL.
    fn stored(&self) -> (Option<CloudMode>, Option<String>) {
        let mode = match self.store.meta(MODE_KEY).ok().flatten().as_deref() {
            Some("camstead") => Some(CloudMode::Camstead),
            Some("custom") => Some(CloudMode::Custom),
            Some("off") => Some(CloudMode::Off),
            _ => None,
        };
        (mode, self.store.meta(URL_KEY).ok().flatten())
    }

    fn mode_and_url(&self) -> (CloudMode, Option<String>, bool) {
        match &self.locked {
            Some(Locked::Off) => (CloudMode::Off, None, true),
            Some(Locked::Home) => (CloudMode::Off, None, true),
            Some(Locked::Url(u)) if trim(u) == self.hosted => (CloudMode::Camstead, Some(self.hosted.clone()), true),
            Some(Locked::Url(u)) => (CloudMode::Custom, Some(trim(u)), true),
            None => match self.stored() {
                (Some(CloudMode::Camstead), _) => (CloudMode::Camstead, Some(self.hosted.clone()), true),
                (Some(CloudMode::Custom), Some(u)) => (CloudMode::Custom, Some(u), true),
                (Some(CloudMode::Off), _) => (CloudMode::Off, None, true),
                // Not chosen yet: home only.
                _ => (CloudMode::Off, None, false),
            },
        }
    }

    /// The helper URL in use now, if any.
    /// What "Camstead cloud" is for this hub, chosen or not (alerts through
    /// the cloud use it, `crate::cloud_alerts`).
    pub fn hosted(&self) -> &str {
        &self.hosted
    }

    /// `--no-cloud`: the hub never talks to Camstead cloud, not even for
    /// the account (`crate::account`).
    pub fn locked_off(&self) -> bool {
        self.locked == Some(Locked::Off)
    }

    /// The hub inside the app in Phone only ([`Locked::Home`]).
    pub fn this_phone(&self) -> bool {
        self.locked == Some(Locked::Home)
    }

    /// Where account features go (cloud recording): the helper in use, or
    /// for this phone, which no one reaches from away, Camstead cloud.
    pub fn account_url(&self) -> Option<String> {
        self.effective().or_else(|| self.this_phone().then(|| self.hosted.clone()))
    }

    pub fn effective(&self) -> Option<String> {
        self.mode_and_url().1
    }

    pub fn settings(&self) -> CloudSettings {
        let (mode, url, chosen) = self.mode_and_url();
        CloudSettings {
            mode,
            url,
            chosen,
            locked: self.locked.is_some(),
            status: if self.effective().is_some() {
                *self.status.borrow()
            } else {
                CloudStatus::Off
            },
        }
    }

    /// The owner's choice. Takes effect at once (the rendezvous reconnects).
    pub fn set(&self, req: &CloudRequest) -> Result<CloudSettings, CloudError> {
        if self.locked.is_some() {
            return Err(CloudError::Locked);
        }
        let url = match req.mode {
            CloudMode::Custom => Some(valid_url(req.url.as_deref().unwrap_or_default())?),
            _ => None,
        };
        let _ = self.store.set_meta(MODE_KEY, req.mode.as_str());
        if let Some(u) = &url {
            let _ = self.store.set_meta(URL_KEY, u);
        }
        self.url.send_if_modified(|cur| {
            let next = self.effective();
            let changed = *cur != next;
            *cur = next;
            changed
        });
        Ok(self.settings())
    }

    /// The helper URL now and whenever it changes.
    pub fn subscribe(&self) -> watch::Receiver<Option<String>> {
        self.url.subscribe()
    }

    /// The rendezvous connection's status now and whenever it changes.
    pub fn subscribe_status(&self) -> watch::Receiver<CloudStatus> {
        self.status.subscribe()
    }

    pub fn set_status(&self, status: CloudStatus) {
        self.status.send_replace(status);
    }
}

fn trim(u: &str) -> String {
    u.trim().trim_end_matches('/').to_string()
}

/// `http(s)://host[:port][/path]`, no credentials, query or fragment.
pub fn valid_url(raw: &str) -> Result<String, CloudError> {
    let u = url::Url::parse(raw.trim()).map_err(|_| CloudError::BadUrl)?;
    let ok = matches!(u.scheme(), "http" | "https")
        && u.host().is_some()
        && u.username().is_empty()
        && u.password().is_none()
        && u.query().is_none()
        && u.fragment().is_none();
    if !ok {
        return Err(CloudError::BadUrl);
    }
    Ok(trim(raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Arc<Store> {
        Arc::new(Store::open_in_memory().unwrap())
    }

    #[test]
    fn a_fresh_hub_stays_home_until_the_owner_chooses() {
        let cloud = Cloud::new(store(), None, "https://api.mycamstead.com/");
        let s = cloud.settings();
        assert_eq!(
            (s.mode, s.chosen, s.locked, s.status),
            (CloudMode::Off, false, false, CloudStatus::Off)
        );
        assert_eq!(cloud.effective(), None);

        let mut rx = cloud.subscribe();
        let s = cloud
            .set(&CloudRequest {
                mode: CloudMode::Camstead,
                url: None,
            })
            .unwrap();
        assert_eq!(s.url.as_deref(), Some("https://api.mycamstead.com"));
        assert!(s.chosen);
        assert!(rx.has_changed().unwrap());
        assert_eq!(rx.borrow_and_update().as_deref(), Some("https://api.mycamstead.com"));
        cloud.set_status(CloudStatus::Online);
        assert_eq!(cloud.settings().status, CloudStatus::Online);

        let s = cloud
            .set(&CloudRequest {
                mode: CloudMode::Custom,
                url: Some("https://helper.example.net/".into()),
            })
            .unwrap();
        assert_eq!((s.mode, s.url.as_deref()), (CloudMode::Custom, Some("https://helper.example.net")));
        assert_eq!(
            cloud.set(&CloudRequest {
                mode: CloudMode::Custom,
                url: Some("ftp://x".into()),
            }),
            Err(CloudError::BadUrl)
        );
        let s = cloud
            .set(&CloudRequest {
                mode: CloudMode::Off,
                url: None,
            })
            .unwrap();
        assert_eq!((s.mode, s.chosen, s.status), (CloudMode::Off, true, CloudStatus::Off));
        assert_eq!(rx.borrow_and_update().as_deref(), None);
    }

    #[test]
    fn the_choice_survives_a_restart_and_flags_win() {
        let st = store();
        Cloud::new(Arc::clone(&st), None, CAMSTEAD_CLOUD_URL)
            .set(&CloudRequest {
                mode: CloudMode::Camstead,
                url: None,
            })
            .unwrap();
        assert_eq!(
            Cloud::new(Arc::clone(&st), None, CAMSTEAD_CLOUD_URL).effective().as_deref(),
            Some(CAMSTEAD_CLOUD_URL)
        );

        let off = Cloud::new(Arc::clone(&st), Some(Locked::Off), CAMSTEAD_CLOUD_URL);
        assert_eq!(off.effective(), None);
        assert!(off.settings().locked);
        assert_eq!(
            off.set(&CloudRequest {
                mode: CloudMode::Camstead,
                url: None,
            }),
            Err(CloudError::Locked)
        );
        // This phone: never away, locked, but the account's cloud is there.
        let phone = Cloud::new(Arc::clone(&st), Some(Locked::Home), CAMSTEAD_CLOUD_URL);
        assert_eq!(phone.effective(), None);
        assert!(phone.settings().locked && !phone.locked_off());
        assert_eq!(phone.hosted(), CAMSTEAD_CLOUD_URL);
        assert_eq!(
            phone.set(&CloudRequest {
                mode: CloudMode::Camstead,
                url: None,
            }),
            Err(CloudError::Locked)
        );
        let mine = Cloud::new(st, Some(Locked::Url("http://127.0.0.1:8787".into())), CAMSTEAD_CLOUD_URL);
        let s = mine.settings();
        assert_eq!(
            (s.mode, s.url.as_deref(), s.chosen),
            (CloudMode::Custom, Some("http://127.0.0.1:8787"), true)
        );
    }

    #[test]
    fn helper_urls() {
        assert_eq!(valid_url(" https://helper.example.net/ ").unwrap(), "https://helper.example.net");
        assert_eq!(valid_url("http://10.0.2.2:8787").unwrap(), "http://10.0.2.2:8787");
        for bad in [
            "",
            "helper.example.net",
            "ws://x",
            "https://u:p@x",
            "https://x/?a=1",
            "https://x/#f",
        ] {
            assert_eq!(valid_url(bad), Err(CloudError::BadUrl), "{bad}");
        }
    }
}
