//! Roborock's cloud: the account's region, its sign-in with the code
//! Roborock emails (python-roborock's `request_code` and `code_login`,
//! Apache-2.0; the v1 calls), the home's devices with their local keys
//! (Hawk-signed), and what the hub keeps of it all ([`Login`]).
//!
//! Only Roborock's hosts get the account's token; nothing else is called.

use std::time::Duration;

use base64::Engine as _;
use camstead_cloudkeys::tls::MakerTrust;
use md5::{Digest, Md5};
use serde_json::{Value, json};
use tracing::debug;

use crate::crypto;

pub const MAKER: &str = "Roborock";

/// Roborock's regions, asked in turn for the account's.
pub const REGIONS: [&str; 4] = [
    "https://usiot.roborock.com",
    "https://euiot.roborock.com",
    "https://cniot.roborock.com",
    "https://ruiot.roborock.com",
];

/// Where the sign-in goes, and what the broker's certificate is checked
/// against.
#[derive(Debug, Clone)]
pub struct Cloud {
    pub regions: Vec<String>,
    pub trust: MakerTrust,
}

impl Default for Cloud {
    fn default() -> Self {
        Self::roborock()
    }
}

impl Cloud {
    pub fn roborock() -> Self {
        Self {
            regions: REGIONS.iter().map(|s| (*s).to_string()).collect(),
            trust: MakerTrust::web(&["roborock.com"]),
        }
    }

    /// One stand-in for every region (a fake), with its trust.
    pub fn at(base: &str, trust: MakerTrust) -> Self {
        Self {
            regions: vec![base.trim_end_matches('/').to_string()],
            trust,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    /// The code was wrong (2018), or the account's token was refused (2010).
    #[error("Roborock refused the sign-in")]
    Refused,
    #[error("Roborock has no account with that email")]
    NoAccount,
    #[error("Roborock wants the hub to wait before asking for another code")]
    TooMany,
    #[error("accept Roborock's user agreement in its app first")]
    Agreement,
    #[error("Roborock's servers didn't answer: {0}")]
    Offline(String),
    #[error("Roborock answered oddly: {0}")]
    Bad(String),
}

/// The account's keys for its devices (`rriot`): the Hawk id and secret,
/// the HMAC key, the broker login's salt, and where the API and broker are.
#[derive(Clone, PartialEq, Eq)]
pub struct Rriot {
    pub u: String,
    pub s: String,
    pub h: String,
    pub k: String,
    pub api: String,
    pub mqtt: String,
}

impl std::fmt::Debug for Rriot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Rriot")
            .field("api", &self.api)
            .field("mqtt", &self.mqtt)
            .finish_non_exhaustive()
    }
}

impl Rriot {
    pub fn of(v: &Value) -> Option<Self> {
        let s = |k: &str| v[k].as_str().filter(|x| !x.is_empty()).map(str::to_string);
        Some(Self {
            u: s("u")?,
            s: s("s")?,
            h: s("h")?,
            k: s("k")?,
            api: v["r"]["a"].as_str()?.trim_end_matches('/').to_string(),
            mqtt: v["r"]["m"].as_str()?.to_string(),
        })
    }

    fn to_json(&self) -> Value {
        json!({ "u": self.u, "s": self.s, "h": self.h, "k": self.k, "r": { "a": self.api, "m": self.mqtt } })
    }
}

/// What a camera keeps as its password (sealed in Phone only): the
/// account's token and keys, the hub's client id with Roborock, and this
/// vacuum's local key and pattern (its MD5). Never the code.
#[derive(Clone, PartialEq, Eq)]
pub struct Login {
    pub email: String,
    pub base: String,
    pub token: String,
    pub rriot: Rriot,
    pub client: String,
    pub local_key: String,
    pub pattern: Option<String>,
    /// The vacuum this login is a camera's for.
    pub duid: Option<String>,
}

impl std::fmt::Debug for Login {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Login").field("base", &self.base).finish_non_exhaustive()
    }
}

const PREFIX: &str = "rr1.";

impl Login {
    pub fn encode(&self) -> String {
        let v = json!({
            "email": self.email, "base": self.base, "token": self.token, "rriot": self.rriot.to_json(),
            "client": self.client, "localKey": self.local_key, "pattern": self.pattern, "duid": self.duid,
        });
        format!("{PREFIX}{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v.to_string()))
    }

    /// A login the hub kept (`rr1.`…), or `None` for a typed password.
    pub fn decode_kept(s: &str) -> Option<Self> {
        let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(s.strip_prefix(PREFIX)?)
            .ok()?;
        let v: Value = serde_json::from_slice(&raw).ok()?;
        let st = |k: &str| v[k].as_str().map(str::to_string);
        Some(Self {
            email: st("email")?,
            base: st("base")?,
            token: st("token")?,
            rriot: Rriot::of(&v["rriot"])?,
            client: st("client")?,
            local_key: st("localKey")?,
            pattern: st("pattern"),
            duid: st("duid"),
        })
    }
}

/// A vacuum of the home.
#[derive(Clone, PartialEq, Eq)]
pub struct Device {
    pub duid: String,
    pub name: String,
    pub local_key: String,
    pub model: Option<String>,
    pub online: bool,
    /// The messages' version (`pv`): "1.0" is the one spoken.
    pub protocol: String,
    pub firmware: Option<String>,
}

impl std::fmt::Debug for Device {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Device")
            .field("duid", &self.duid)
            .field("name", &self.name)
            .field("model", &self.model)
            .finish_non_exhaustive()
    }
}

/// `header_clientid`: base64 of MD5(email + the hub's id with Roborock).
pub fn client_header(email: &str, client: &str) -> String {
    let mut h = Md5::new();
    h.update(email.as_bytes());
    h.update(client.as_bytes());
    base64::engine::general_purpose::STANDARD.encode(h.finalize())
}

/// A new id the hub signs in as (kept with the login).
pub fn new_client() -> String {
    hex::encode(rand::random::<[u8; 12]>())
}

fn offline(e: &reqwest::Error) -> AuthError {
    AuthError::Offline(if e.is_timeout() {
        "it didn't answer in time".into()
    } else if e.is_connect() {
        "nothing answers".into()
    } else {
        "the connection failed".into()
    })
}

async fn json_of(resp: reqwest::Response) -> Result<Value, AuthError> {
    let status = resp.status();
    let body = resp.bytes().await.map_err(|e| offline(&e))?;
    serde_json::from_slice(&body).map_err(|_| AuthError::Bad(format!("HTTP {} without JSON", status.as_u16())))
}

fn code_error(v: &Value) -> AuthError {
    match v["code"].as_i64() {
        Some(2008 | 3039) => AuthError::NoAccount,
        Some(9002) => AuthError::TooMany,
        Some(2018 | 2010 | 1001) => AuthError::Refused,
        Some(3006 | 3009) => AuthError::Agreement,
        Some(c) => AuthError::Bad(format!("code {c}")),
        None => AuthError::Bad("no code".into()),
    }
}

/// The account's region (`getUrlByEmail`), each region asked in turn.
pub async fn region(http: &reqwest::Client, cloud: &Cloud, email: &str) -> Result<String, AuthError> {
    let mut last = AuthError::NoAccount;
    for base in &cloud.regions {
        let resp = match http
            .post(format!("{base}/api/v1/getUrlByEmail"))
            .query(&[("email", email), ("needtwostepauth", "false")])
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                last = offline(&e);
                continue;
            }
        };
        let v = json_of(resp).await?;
        if v["code"].as_i64() == Some(200)
            && let Some(url) = v["data"]["url"].as_str()
        {
            return Ok(url.trim_end_matches('/').to_string());
        }
        last = code_error(&v);
    }
    Err(last)
}

/// Asks Roborock to email the sign-in code.
pub async fn send_code(http: &reqwest::Client, base: &str, email: &str, client: &str) -> Result<(), AuthError> {
    let resp = http
        .post(format!("{base}/api/v1/sendEmailCode"))
        .header("header_clientid", client_header(email, client))
        .query(&[("username", email), ("type", "auth")])
        .send()
        .await
        .map_err(|e| offline(&e))?;
    let v = json_of(resp).await?;
    if v["code"].as_i64() == Some(200) {
        Ok(())
    } else {
        Err(code_error(&v))
    }
}

/// Signs in with the emailed code: the account's token and keys.
pub async fn code_login(http: &reqwest::Client, base: &str, email: &str, code: &str, client: &str) -> Result<(String, Rriot), AuthError> {
    let resp = http
        .post(format!("{base}/api/v1/loginWithCode"))
        .header("header_clientid", client_header(email, client))
        .query(&[("username", email), ("verifycode", code), ("verifycodetype", "AUTH_EMAIL_CODE")])
        .send()
        .await
        .map_err(|e| offline(&e))?;
    let v = json_of(resp).await?;
    if v["code"].as_i64() != Some(200) {
        return Err(code_error(&v));
    }
    let token = v["data"]["token"]
        .as_str()
        .filter(|t| !t.is_empty())
        .ok_or_else(|| AuthError::Bad("no token".into()))?
        .to_string();
    let rriot = Rriot::of(&v["data"]["rriot"]).ok_or_else(|| AuthError::Bad("no device keys".into()))?;
    Ok((token, rriot))
}

/// The account's home (`getHomeDetail`).
pub async fn home_id(http: &reqwest::Client, base: &str, token: &str, email: &str, client: &str) -> Result<u64, AuthError> {
    let resp = http
        .get(format!("{base}/api/v1/getHomeDetail"))
        .header("header_clientid", client_header(email, client))
        .header("authorization", token)
        .send()
        .await
        .map_err(|e| offline(&e))?;
    let v = json_of(resp).await?;
    if v["code"].as_i64() != Some(200) {
        return Err(code_error(&v));
    }
    v["data"]["rrHomeId"].as_u64().ok_or_else(|| AuthError::Bad("no home".into()))
}

fn devices_of(v: &Value) -> Vec<Device> {
    let products: Vec<(String, String)> = v["products"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let id = match &p["id"] {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                _ => return None,
            };
            Some((id, p["name"].as_str().or(p["model"].as_str())?.to_string()))
        })
        .collect();
    ["devices", "receivedDevices"]
        .iter()
        .flat_map(|k| v[*k].as_array().cloned().unwrap_or_default())
        .filter_map(|d| {
            let pid = match &d["productId"] {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                _ => String::new(),
            };
            Some(Device {
                duid: d["duid"].as_str()?.to_string(),
                name: d["name"].as_str().unwrap_or("Vacuum").to_string(),
                local_key: d["localKey"].as_str()?.to_string(),
                model: products.iter().find(|(id, _)| *id == pid).map(|(_, m)| m.clone()),
                online: d["online"].as_bool().unwrap_or(true),
                protocol: d["pv"].as_str().unwrap_or("1.0").to_string(),
                firmware: d["fv"].as_str().map(str::to_string),
            })
        })
        .collect()
}

/// The home's devices with their local keys (Hawk-signed).
pub async fn devices(http: &reqwest::Client, rriot: &Rriot, home: u64) -> Result<Vec<Device>, AuthError> {
    let path = format!("/user/homes/{home}");
    let nonce = hex::encode(rand::random::<[u8; 4]>());
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let resp = http
        .get(format!("{}{path}", rriot.api))
        .header("authorization", crypto::hawk(&rriot.u, &rriot.s, &rriot.h, &path, &nonce, ts))
        .send()
        .await
        .map_err(|e| offline(&e))?;
    let v = json_of(resp).await?;
    if v["success"].as_bool() != Some(true) {
        debug!("Roborock's home data refused");
        return Err(AuthError::Refused);
    }
    let mut out = devices_of(&v["result"]);
    out.sort_by(|a, b| a.name.cmp(&b.name).then(a.duid.cmp(&b.duid)));
    Ok(out)
}

/// The broker's address from `rriot.r.m` (`ssl://host:port`; a plain
/// `tcp://` only on the loopback, for fakes).
pub fn broker(m: &str) -> Option<(bool, String, u16)> {
    let u = url::Url::parse(m).ok()?;
    let host = u.host_str()?.trim_start_matches('[').trim_end_matches(']').to_string();
    let tls = match u.scheme() {
        "ssl" | "mqtts" | "tls" => true,
        "tcp" | "mqtt" => {
            let local = host == "localhost" || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback());
            if !local {
                return None;
            }
            false
        }
        _ => return None,
    };
    Some((tls, host, u.port().unwrap_or(if tls { 8883 } else { 1883 })))
}

/// Waits between sign-in calls (Roborock locks accounts that ask often).
pub const PACE: Duration = Duration::from_millis(300);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_login_round_trips_and_never_prints() {
        let l = Login {
            email: "owner@example.com".into(),
            base: "https://usiot.roborock.com".into(),
            token: "rr-token-secret".into(),
            rriot: Rriot::of(&json!({ "u": "U1", "s": "S1", "h": "H1", "k": "K1", "r": { "a": "https://api", "m": "ssl://mqtt:8883" } }))
                .unwrap(),
            client: "c1".into(),
            local_key: "LocalKey12345678".into(),
            pattern: Some(crypto::pattern("1235")),
            duid: Some("d1".into()),
        };
        let e = l.encode();
        assert!(e.starts_with("rr1.") && !e.contains("rr-token-secret"));
        assert_eq!(Login::decode_kept(&e), Some(l.clone()));
        assert_eq!(Login::decode_kept("a typed password"), None);
        let dbg = format!("{l:?} {:?}", l.rriot);
        assert!(
            !dbg.contains("rr-token-secret") && !dbg.contains("LocalKey") && !dbg.contains("H1"),
            "{dbg}"
        );
    }

    #[test]
    fn devices_and_their_products() {
        let v = json!({
            "products": [{ "id": "p1", "name": "Roborock S7 MaxV", "model": "roborock.vacuum.a27" }],
            "devices": [{ "duid": "d1", "name": "Downstairs", "localKey": "k1", "productId": "p1", "online": true, "pv": "1.0", "fv": "02.16.12" }],
            "receivedDevices": [{ "duid": "d2", "name": "Shared", "localKey": "k2", "productId": "p9" }]
        });
        let d = devices_of(&v);
        assert_eq!(d.len(), 2);
        assert_eq!(
            (d[0].model.as_deref(), d[0].firmware.as_deref()),
            (Some("Roborock S7 MaxV"), Some("02.16.12"))
        );
        assert_eq!((d[1].name.as_str(), d[1].model.as_deref()), ("Shared", None));
    }

    #[test]
    fn the_brokers_address() {
        assert_eq!(
            broker("ssl://mqtt-us-2.roborock.com:8883"),
            Some((true, "mqtt-us-2.roborock.com".into(), 8883))
        );
        assert_eq!(broker("tcp://127.0.0.1:1883"), Some((false, "127.0.0.1".into(), 1883)));
        assert_eq!(broker("tcp://mqtt.example.com:1883"), None, "plain only on the loopback");
    }
}
