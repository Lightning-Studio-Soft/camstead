//! The account's servers and cameras, a camera's live preview and its live
//! stream's address, on the API host Ivideon named at sign-in.
//!
//! - The cameras: `POST {api}/servers?op=FIND` with the owner and a
//!   projection of what to send (the bearer token; `Origin` and `Referer`
//!   my.ivideon.com, as the web app sends them). The answer: `success`,
//!   `result.items`, each server's `id`, `name`, `online` and `cameras`
//!   (`id`, `name`, `online`, `sound_enabled`, `width`, `height`). A
//!   camera's full id is `{server}:{camera}`. (alexanderznamensky's
//!   Ivideon integration, MIT; ivideon-php, GPL-3.0, read for the fields.)
//! - The live preview: `GET {api}/cameras/{id}/live_preview?op=GET&q=2`
//!   (SergGT's 2mozg-oss, Apache-2.0, for public cameras) with the
//!   account's token as `access_token`: a JPEG, or one redirect to one.
//! - The live stream: `GET {api}/cameras/{id}/live_stream?op=GET&q=2&
//!   video_codecs=h264&audio_codecs=aac&format=ws-fmp4` (go2rtc's
//!   `pkg/ivideon`, MIT, for public cameras) with the account's token as
//!   `access_token`: `{success, result: {url}}`, a WebSocket address.
//!
//! The token goes only to the API's host (Ivideon's own, `auth`), and a
//! link outside Ivideon's domains is never followed. URLs carrying the
//! token are never logged or put in an error.

use bytes::Bytes;
use camstead_core::api::Capabilities;
use serde_json::{Value, json};
use tracing::debug;
use url::Url;

use crate::auth::{Account, Error, without_url};

/// A camera of the account, as the server list gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Camera {
    /// `{server}:{camera}`.
    pub id: String,
    pub name: String,
    pub server: String,
    pub online: bool,
    pub sound: bool,
    pub width: u32,
    pub height: u32,
}

impl Camera {
    pub fn name(&self) -> String {
        let n = self.name.trim();
        if n.is_empty() {
            "Ivideon camera".into()
        } else {
            n.chars().take(64).collect()
        }
    }

    pub fn model(&self) -> String {
        "Ivideon camera".into()
    }

    /// The model and the server, for the channel list (`"Ivideon camera, Shop"`).
    pub fn label(&self) -> String {
        let server = self.server.trim();
        if server.is_empty() {
            self.model()
        } else {
            format!("{}, {server}", self.model())
        }
    }

    pub fn capabilities(&self) -> Capabilities {
        Capabilities {
            audio: self.sound,
            snapshot: true,
            cloud_video: Some(crate::BRAND.to_string()),
            ..Capabilities::default()
        }
    }
}

fn text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// The cameras in a `servers?op=FIND` answer, in its order.
pub fn parse_servers(v: &Value) -> Result<Vec<Camera>, Error> {
    if v["success"] == Value::Bool(false) {
        let m = v["message"].as_str().or(v["code"].as_str()).unwrap_or("refused the list");
        return Err(Error::Other(m.chars().take(120).collect()));
    }
    let items = v["result"]["items"].as_array().cloned().unwrap_or_default();
    let mut out = Vec::new();
    for s in &items {
        let Some(server) = text(&s["id"]) else { continue };
        let server_online = s["online"].as_bool().unwrap_or(true);
        let server_name = s["name"].as_str().unwrap_or_default().to_string();
        for c in s["cameras"].as_array().into_iter().flatten() {
            let Some(cam) = text(&c["id"]) else { continue };
            let id = if cam.contains(':') { cam } else { format!("{server}:{cam}") };
            let size = |k: &str| c[k].as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
            out.push(Camera {
                id,
                name: c["name"].as_str().unwrap_or_default().to_string(),
                server: server_name.clone(),
                online: server_online && c["online"].as_bool().unwrap_or(false),
                sound: c["sound_enabled"].as_bool().unwrap_or(false),
                width: size("width"),
                height: size("height"),
            });
        }
    }
    Ok(out)
}

/// A camera id as the hub keeps it: Ivideon's characters only.
pub fn valid_id(id: &str) -> bool {
    (3..=128).contains(&id.len()) && id.contains(':') && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '-' | '_' | '.'))
}

fn path(base: &Url, segments: &[&str]) -> Url {
    let mut u = base.clone();
    if let Ok(mut p) = u.path_segments_mut() {
        p.pop_if_empty();
        for s in segments {
            p.push(s);
        }
    }
    u
}

/// The account's cameras.
pub async fn cameras(account: &Account) -> Result<Vec<Camera>, Error> {
    for attempt in 0..2 {
        let token = account.access_token().await?;
        let mut url = path(&account.api_base()?, &["servers"]);
        url.query_pairs_mut().append_pair("op", "FIND");
        let body = json!({
            "user": account.login().owner,
            "include_all": false,
            "limit": 1000,
            "projection": {
                "id": 1, "name": 1, "online": 1,
                "cameras": { "id": 1, "name": 1, "online": 1, "sound_enabled": 1, "width": 1, "height": 1 },
            },
            "sort": { "name": 1 },
        });
        let r = account
            .http()
            .post(url)
            .bearer_auth(&token)
            .header("accept", "application/json")
            .header("origin", "https://my.ivideon.com")
            .header("referer", "https://my.ivideon.com/")
            .json(&body)
            .send()
            .await
            .map_err(|e| Error::Offline(without_url(e)))?;
        let status = r.status().as_u16();
        if status == 401 && attempt == 0 {
            account.forget_token(&token);
            continue;
        }
        if status == 401 || status == 403 {
            return Err(Error::Revoked);
        }
        if !(200..300).contains(&status) {
            return Err(Error::Status(status));
        }
        let v: Value = r.json().await.map_err(|e| Error::Other(without_url(e)))?;
        return parse_servers(&v);
    }
    Err(Error::Revoked)
}

/// A GET with the token as `access_token` (Ivideon's camera calls).
async fn camera_call(account: &Account, id: &str, what: &str, extra: &[(&str, &str)]) -> Result<reqwest::Response, Error> {
    for attempt in 0..2 {
        let token = account.access_token().await?;
        let mut url = path(&account.api_base()?, &["cameras", id, what]);
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("op", "GET");
            q.append_pair("access_token", &token);
            for (k, v) in extra {
                q.append_pair(k, v);
            }
        }
        let r = account
            .http()
            .get(url)
            .header("origin", "https://my.ivideon.com")
            .header("referer", "https://my.ivideon.com/")
            .send()
            .await
            .map_err(|e| Error::Offline(without_url(e)))?;
        if r.status().as_u16() == 401 && attempt == 0 {
            account.forget_token(&token);
            continue;
        }
        return Ok(r);
    }
    Err(Error::Revoked)
}

/// The camera's live preview, a JPEG.
pub async fn preview(account: &Account, id: &str) -> Result<Bytes, Error> {
    let mut r = camera_call(account, id, "live_preview", &[("q", "2")]).await?;
    if r.status().is_redirection() {
        let link = r
            .headers()
            .get("location")
            .and_then(|l| l.to_str().ok())
            .and_then(|l| account.api_base().ok()?.join(l).ok())
            .ok_or(Error::NotIvideon)?;
        if !account.endpoints().allows(&link) {
            return Err(Error::NotIvideon);
        }
        // The link carries what it needs: no token goes with it.
        r = account.http().get(link).send().await.map_err(|e| Error::Offline(without_url(e)))?;
    }
    let status = r.status().as_u16();
    if status == 401 || status == 403 {
        return Err(Error::Revoked);
    }
    if !(200..300).contains(&status) {
        return Err(Error::Status(status));
    }
    let jpeg = r.bytes().await.map_err(|e| Error::Offline(without_url(e)))?;
    if !jpeg.starts_with(&[0xff, 0xd8]) {
        return Err(Error::Other("Ivideon's preview isn't a JPEG".into()));
    }
    Ok(jpeg)
}

/// The camera's live stream: the WebSocket's address (it carries a key:
/// never logged).
pub async fn live_url(account: &Account, id: &str) -> Result<Url, Error> {
    let r = camera_call(
        account,
        id,
        "live_stream",
        &[("q", "2"), ("video_codecs", "h264"), ("audio_codecs", "aac"), ("format", "ws-fmp4")],
    )
    .await?;
    let status = r.status().as_u16();
    if status == 401 || status == 403 {
        return Err(Error::Revoked);
    }
    let v: Value = r.json().await.unwrap_or(Value::Null);
    if v["success"] != Value::Bool(true) {
        let m = v["message"].as_str().unwrap_or("no live stream");
        debug!(status, "Ivideon gave no live stream");
        if !(200..300).contains(&status) && v.is_null() {
            return Err(Error::Status(status));
        }
        return Err(Error::Other(m.chars().take(120).collect()));
    }
    let url = v["result"]["url"]
        .as_str()
        .and_then(|u| Url::parse(u).ok())
        .ok_or_else(|| Error::Other("no live stream address".into()))?;
    if !matches!(url.scheme(), "ws" | "wss") || !account.endpoints().allows(&url) {
        return Err(Error::NotIvideon);
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_servers_cameras() {
        let v = json!({"success": true, "result": {"items": [
            {"id": "100-shop", "name": "Shop", "online": true, "cameras": [
                {"id": "0", "name": "Shop floor", "online": true, "sound_enabled": true, "width": 1920, "height": 1080},
                {"id": 1, "name": "", "online": true}
            ]},
            {"id": "100-home", "name": "Home", "online": false, "cameras": [{"id": "100-home:0", "name": "Porch", "online": true}]},
            {"name": "no id", "cameras": [{"id": "0"}]}
        ]}});
        let c = parse_servers(&v).unwrap();
        assert_eq!(c.len(), 3);
        assert_eq!((c[0].id.as_str(), c[0].sound, c[0].width), ("100-shop:0", true, 1920));
        assert_eq!((c[1].id.as_str(), c[1].name().as_str()), ("100-shop:1", "Ivideon camera"));
        assert_eq!(c[0].label(), "Ivideon camera, Shop");
        assert!(!c[2].online, "its server is offline");
        assert_eq!(c[2].id, "100-home:0", "a full id stays");
        assert!(c[0].capabilities().audio && !c[1].capabilities().audio);
        assert_eq!(c[0].capabilities().cloud_video.as_deref(), Some("ivideon"));
        assert!(matches!(
            parse_servers(&json!({"success": false, "message": "nope"})),
            Err(Error::Other(_))
        ));
        assert!(valid_id("100-shop:0") && !valid_id("a/b:0") && !valid_id("nocolon"));
    }
}
