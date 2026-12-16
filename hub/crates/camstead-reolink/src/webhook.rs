//! The camera's own webhook (ADR 0018): with no hub running, the camera posts
//! its alerts to Camstead cloud by itself. Reolink calls it "Webhook" (Push →
//! For developers): four slots, each an address the camera posts every alert
//! to (`contracts/alerts.md` has what it sends). It only posts while the
//! camera's push is on.
//!
//! Camstead uses one slot and leaves the others, which the owner may use.
//! Checked on the E1 Pro (fw 3.1.0.4417): `GetWebHook`, `SetWebHook` and
//! `TestWebHook` (its test answers code -100 unless the address answers 2xx).

use serde_json::{Value, json};

use crate::camera::ReolinkCamera;
use crate::error::{Error, Result};

/// The path Camstead's alert addresses have (any cloud): slots with it are
/// ours to change.
const OURS: &str = "/v1/alerts/in/";

/// `TestWebHook` when the address didn't answer 2xx.
const TEST_FAILED: i64 = -100;

fn hook_url(hook: &Value) -> &str {
    hook["hookUrl"].as_str().unwrap_or("")
}

/// Which slot to write: ours if we have one, else the first free one.
pub(crate) fn pick_slot(hooks: &[Value]) -> Option<u64> {
    let index = |h: &Value| h["index"].as_u64();
    hooks.iter().find(|h| hook_url(h).contains(OURS)).and_then(index).or_else(|| {
        hooks
            .iter()
            .find(|h| hook_url(h).is_empty() && h["indexEnable"].as_i64() != Some(1))
            .and_then(index)
    })
}

fn hook(channel: u8, index: u64, url: Option<&str>) -> Value {
    json!({"WebHook": {
        "channel": channel,
        "index": index,
        "indexEnable": if url.is_some() { 1 } else { -1 },
        "hookUrl": url.unwrap_or(""),
        "bCustom": 0,
        "hookBody": "",
    }})
}

impl ReolinkCamera {
    async fn webhooks(&self) -> Result<Vec<Value>> {
        let hooks = self.http().cmd("GetWebHook", 0, json!({"channel": self.channel()})).await?;
        Ok(hooks["WebHook"].as_array().cloned().unwrap_or_default())
    }

    /// Points our slot at `url`. The camera only posts while its push is on
    /// (which also pushes to the Reolink app on phones signed in to it), so
    /// that's turned on when it's off: true then, for
    /// [`Self::clear_alert_webhook`] to turn it back off.
    pub async fn set_alert_webhook(&self, url: &str) -> Result<bool> {
        let _turn = self.device().settings_lock.lock().await;
        let index = pick_slot(&self.webhooks().await?).ok_or_else(|| Error::Api {
            cmd: "SetWebHook".into(),
            code: 0,
            detail: "every webhook slot is in use".into(),
        })?;
        self.http().cmd("SetWebHook", 0, hook(self.channel(), index, Some(url))).await?;
        let push = self.http().cmd("GetPushV20", 0, json!({"channel": self.channel()})).await?;
        if push["Push"]["enable"].as_i64() == Some(1) {
            return Ok(false);
        }
        self.http().cmd("SetPushV20", 0, json!({"Push": {"enable": 1}})).await?;
        Ok(true)
    }

    /// Clears our slot (any with our path). `restore`: turns push back off,
    /// as it was before [`Self::set_alert_webhook`].
    pub async fn clear_alert_webhook(&self, restore: bool) -> Result<()> {
        let _turn = self.device().settings_lock.lock().await;
        for h in self.webhooks().await?.iter().filter(|h| hook_url(h).contains(OURS)) {
            if let Some(index) = h["index"].as_u64() {
                self.http().cmd("SetWebHook", 0, hook(self.channel(), index, None)).await?;
            }
        }
        if restore {
            self.http().cmd("SetPushV20", 0, json!({"Push": {"enable": 0}})).await?;
        }
        Ok(())
    }

    /// The camera posts its test to `url` (`type: TEST`): true when the
    /// address answered 2xx.
    pub async fn test_alert_webhook(&self, url: &str) -> Result<bool> {
        let param = json!({"WebHook": {
            "alarmChannel": self.channel(), "type": 3, "source": "hook", "hookUrl": url, "bCustom": 0, "hookBody": "",
        }});
        match self.http().cmd("TestWebHook", 0, param).await {
            Ok(_) => Ok(true),
            Err(Error::Api { code: TEST_FAILED, .. }) => Ok(false),
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slots(urls: [(&str, i64); 4]) -> Vec<Value> {
        urls.iter()
            .enumerate()
            .map(|(i, (url, enable))| json!({"index": i, "indexEnable": enable, "hookUrl": url, "bCustom": 0, "hookBody": ""}))
            .collect()
    }

    #[test]
    fn our_slot_first_then_a_free_one_never_the_owners() {
        // As read from the E1 Pro: slot 0 holds someone's (disabled) address.
        let owners = "http://192.168.1.20:8123/api/webhook/x";
        assert_eq!(pick_slot(&slots([(owners, -1), ("", -1), ("", -1), ("", -1)])), Some(1));
        let ours = "https://api.mycamstead.com/v1/alerts/in/a/b";
        assert_eq!(pick_slot(&slots([(owners, 1), ("", -1), (ours, 1), ("", -1)])), Some(2));
        assert_eq!(pick_slot(&slots([(owners, 1), (owners, 1), (owners, 1), (owners, 1)])), None);
        assert_eq!(pick_slot(&[]), None);
    }

    #[test]
    fn clearing_disables_the_slot() {
        assert_eq!(hook(0, 3, None)["WebHook"]["indexEnable"], -1);
        assert_eq!(hook(0, 3, None)["WebHook"]["hookUrl"], "");
        assert_eq!(hook(0, 1, Some("https://x/v1/alerts/in/a/b"))["WebHook"]["indexEnable"], 1);
    }
}
