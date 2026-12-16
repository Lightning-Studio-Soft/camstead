//! Reolink's HTTPS CGI API (`/cgi-bin/api.cgi`): one pooled login token per
//! camera, refreshed when the camera says "please login first".
//!
//! Never send `AudioAlarmPlay` here: on the E1 Pro (fw 3.1.0.4417) it never
//! answers and wedges the HTTP server and RTSP until a reboot. The siren goes
//! over Baichuan.

use std::time::{Duration, Instant};

use bytes::Bytes;
use serde_json::{Value, json};
use tokio::sync::Mutex;
use tracing::debug;

use crate::baichuan::Credentials;
use crate::error::{Error, Result};

const TIMEOUT: Duration = Duration::from_secs(20);
/// See `HttpApi::new`.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(12);
/// Reolink's code for an expired or unknown token.
const RSP_LOGIN_FIRST: i64 = -6;

struct Token {
    value: String,
    expires: Instant,
}

pub struct HttpApi {
    base: String,
    creds: Credentials,
    client: reqwest::Client,
    token: Mutex<Option<Token>>,
}

impl HttpApi {
    pub fn new(host: &str, port: u16, creds: Credentials) -> Result<Self> {
        let client = reqwest::Client::builder()
            // Cameras use self-signed certificates; the LAN host is the identity.
            .tls_danger_accept_invalid_certs(true)
            .timeout(TIMEOUT)
            // The E1 Pro's TLS 1.2 handshake (an RSA signature on a small
            // CPU) takes 0.2–3 s idle and up to 10 s busy (2026-10-10). A
            // shorter limit abandons it and retries: the camera pays the
            // handshake again and the call still fails.
            .connect_timeout(CONNECT_TIMEOUT)
            .build()
            .map_err(|e| Error::Http(e.to_string()))?;
        let base = if port == 443 {
            format!("https://{host}/cgi-bin/api.cgi")
        } else {
            format!("https://{host}:{port}/cgi-bin/api.cgi")
        };
        Ok(Self {
            base,
            creds,
            client,
            token: Mutex::new(None),
        })
    }

    /// The user this client logs in as: what `GetAbility` and `GetUser`
    /// name (reolink_aio sends its own login's `userName` too).
    pub fn username(&self) -> &str {
        &self.creds.username
    }

    async fn token(&self) -> Result<String> {
        let mut guard = self.token.lock().await;
        if let Some(t) = guard.as_ref()
            && t.expires > Instant::now()
        {
            return Ok(t.value.clone());
        }
        let body = json!([{
            "cmd": "Login", "action": 0,
            "param": { "User": { "Version": "0", "userName": self.creds.username, "password": self.creds.password } }
        }]);
        let reply = self.post_raw("Login", None, &body).await.map_err(|e| match e {
            Error::Api { code: -7, .. } => Error::AuthFailed,
            other => other,
        })?;
        let value = &reply["value"];
        let token = value["Token"]["name"]
            .as_str()
            .ok_or_else(|| Error::Protocol("login reply without token".into()))?
            .to_string();
        let lease = value["Token"]["leaseTime"].as_u64().unwrap_or(3600);
        // Renew a minute early.
        let expires = Instant::now() + Duration::from_secs(lease.saturating_sub(60).max(60));
        *guard = Some(Token {
            value: token.clone(),
            expires,
        });
        Ok(token)
    }

    async fn post_raw(&self, cmd: &str, token: Option<&str>, body: &Value) -> Result<Value> {
        self.post_raw_within(cmd, token, body, TIMEOUT).await
    }

    async fn post_raw_within(&self, cmd: &str, token: Option<&str>, body: &Value, timeout: Duration) -> Result<Value> {
        let mut req = self.client.post(&self.base).query(&[("cmd", cmd)]).timeout(timeout);
        if let Some(t) = token {
            req = req.query(&[("token", t)]);
        }
        let started = std::time::Instant::now();
        let sent = req.json(body).send().await;
        // Each one can cost the camera a TLS handshake (seconds on the E1 Pro).
        debug!(cmd, ms = started.elapsed().as_millis() as u64, ok = sent.is_ok(), "camera https");
        let resp = sent.map_err(|e| Error::Http(e.without_url().to_string()))?;
        let status = resp.status();
        let json: Value = resp
            .json()
            .await
            .map_err(|e| Error::Http(format!("{status}: {}", e.without_url())))?;
        let first = json.get(0).cloned().ok_or_else(|| Error::Protocol(format!("{cmd}: empty reply")))?;
        if first["code"].as_i64() == Some(0) {
            Ok(first)
        } else {
            let code = first["error"]["rspCode"].as_i64().unwrap_or(-1);
            let detail = first["error"]["detail"].as_str().unwrap_or("").to_string();
            Err(Error::Api {
                cmd: cmd.to_string(),
                code,
                detail,
            })
        }
    }

    /// Run one command (`action` 0 = get, 1 = get with ranges), re-logging in once if the token expired.
    pub async fn cmd(&self, cmd: &str, action: u8, param: Value) -> Result<Value> {
        Ok(self.cmd_full(cmd, action, param).await?["value"].clone())
    }

    /// Full value/range reply, retained privately by the driver. Configuration
    /// responses may contain credentials and must never be sent to clients.
    pub async fn cmd_full(&self, cmd: &str, action: u8, param: Value) -> Result<Value> {
        let body = json!([{ "cmd": cmd, "action": action, "param": param }]);
        let token = self.token().await?;
        match self.post_raw(cmd, Some(&token), &body).await {
            Err(Error::Api { code: RSP_LOGIN_FIRST, .. }) => {
                debug!(cmd, "reolink token expired; logging in again");
                *self.token.lock().await = None;
                let token = self.token().await?;
                self.post_raw(cmd, Some(&token), &body).await
            }
            other => other,
        }
    }

    /// One command with its own time limit and nothing sent twice but a
    /// new login: a camera's test mail or upload takes as long as the
    /// server it tries (`crate::mail`, `crate::ftp`).
    pub async fn cmd_within(&self, cmd: &str, action: u8, param: Value, timeout: Duration) -> Result<Value> {
        let body = json!([{ "cmd": cmd, "action": action, "param": param }]);
        let token = self.token().await?;
        let reply = match self.post_raw_within(cmd, Some(&token), &body, timeout).await {
            Err(Error::Api { code: RSP_LOGIN_FIRST, .. }) => {
                debug!(cmd, "reolink token expired; logging in again");
                *self.token.lock().await = None;
                let token = self.token().await?;
                self.post_raw_within(cmd, Some(&token), &body, timeout).await
            }
            other => other,
        }?;
        Ok(reply["value"].clone())
    }

    /// Several commands in one request (one TLS handshake for all of them on
    /// a slow camera), each answered on its own: `(cmd, action, param)`.
    /// Logs in again once when the token expired. The full replies can hold
    /// private settings, like [`Self::cmd_full`]'s.
    pub async fn batch(&self, cmds: &[(&str, u8, Value)]) -> Result<Vec<Result<Value>>> {
        let first = cmds.first().map(|c| c.0).ok_or_else(|| Error::Protocol("empty batch".into()))?;
        let body = Value::Array(
            cmds.iter()
                .map(|(cmd, action, param)| json!({ "cmd": cmd, "action": action, "param": param }))
                .collect(),
        );
        for attempt in 0..2 {
            let token = self.token().await?;
            let replies = self.post_batch(first, &token, &body, cmds).await?;
            let expired = replies.iter().any(|r| matches!(r, Err(Error::Api { code: RSP_LOGIN_FIRST, .. })));
            if expired && attempt == 0 {
                debug!(cmd = first, "reolink token expired; logging in again");
                *self.token.lock().await = None;
                continue;
            }
            return Ok(replies);
        }
        Err(Error::Disconnected)
    }

    async fn post_batch(&self, first: &str, token: &str, body: &Value, cmds: &[(&str, u8, Value)]) -> Result<Vec<Result<Value>>> {
        let started = std::time::Instant::now();
        let sent = self
            .client
            .post(&self.base)
            .query(&[("cmd", first), ("token", token)])
            .json(body)
            .send()
            .await;
        debug!(
            cmd = first,
            n = cmds.len(),
            ms = started.elapsed().as_millis() as u64,
            ok = sent.is_ok(),
            "camera https batch"
        );
        let resp = sent.map_err(|e| Error::Http(e.without_url().to_string()))?;
        let status = resp.status();
        let json: Value = resp
            .json()
            .await
            .map_err(|e| Error::Http(format!("{status}: {}", e.without_url())))?;
        let replies = json
            .as_array()
            .ok_or_else(|| Error::Protocol(format!("{first}: batch reply isn't a list")))?;
        if replies.len() != cmds.len() {
            return Err(Error::Protocol(format!(
                "{first}: {} replies to {} commands",
                replies.len(),
                cmds.len()
            )));
        }
        Ok(replies
            .iter()
            .zip(cmds)
            .map(|(reply, (cmd, ..))| {
                if reply["code"].as_i64() == Some(0) {
                    Ok(reply.clone())
                } else {
                    Err(Error::Api {
                        cmd: (*cmd).to_string(),
                        code: reply["error"]["rspCode"].as_i64().unwrap_or(-1),
                        detail: reply["error"]["detail"].as_str().unwrap_or("").to_string(),
                    })
                }
            })
            .collect())
    }

    /// A read-only query that may be slow (an SD card search): 20 s, and two
    /// retries when the reply is cut or the connection drops (a busy camera:
    /// the E1 Pro also pauses RTSP while it searches its card).
    pub async fn query_slow(&self, cmd: &str, param: Value) -> Result<Value> {
        let body = json!([{ "cmd": cmd, "action": 0, "param": param }]);
        let mut last = None;
        for attempt in 0..3u64 {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_secs(attempt)).await;
            }
            let token = self.token().await?;
            match self.post_raw_within(cmd, Some(&token), &body, Duration::from_secs(20)).await {
                Ok(v) => return Ok(v["value"].clone()),
                Err(Error::Api { code: RSP_LOGIN_FIRST, .. }) => {
                    *self.token.lock().await = None;
                    last = Some(Error::Disconnected);
                }
                Err(e @ (Error::Http(_) | Error::Protocol(_))) => {
                    debug!(cmd, "slow query failed, retrying: {e}");
                    last = Some(e);
                }
                Err(e) => return Err(e),
            }
        }
        Err(last.unwrap_or(Error::Disconnected))
    }

    /// A JPEG of the current frame.
    pub async fn snapshot(&self, channel: u8, size: Option<(u32, u32)>) -> Result<Bytes> {
        let token = self.token().await?;
        static SNAP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let nonce = format!("cs{}", SNAP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        let resp = self
            .client
            .get(&self.base)
            .query(&[
                ("cmd", "Snap"),
                ("channel", &channel.to_string()),
                ("rs", &nonce),
                ("token", &token),
            ])
            // With a size the camera returns its sub-stream resolution (~30 KB, not ~160 KB).
            .query(
                &size
                    .map(|(w, h)| vec![("width", w.to_string()), ("height", h.to_string())])
                    .unwrap_or_default(),
            )
            .send()
            .await
            .map_err(|e| Error::Http(e.without_url().to_string()))?;
        debug!("camera https: Snap");
        let is_jpeg = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("image/"));
        let bytes = resp.bytes().await.map_err(|e| Error::Http(e.without_url().to_string()))?;
        if !is_jpeg {
            // Probably an expired token reported as JSON; try once more after logging in.
            *self.token.lock().await = None;
            return Err(Error::Protocol("snapshot reply wasn't an image".into()));
        }
        Ok(bytes)
    }

    /// A file from the SD card (`Download`), streamed; `range` is inclusive.
    /// Long timeout: a main-stream file is tens of MB.
    pub async fn download(&self, name: &str, range: Option<(u64, u64)>) -> Result<reqwest::Response> {
        let file = name.rsplit('/').next().unwrap_or(name);
        for attempt in 0..2 {
            let token = self.token().await?;
            let mut req = self
                .client
                .get(&self.base)
                .query(&[("cmd", "Download"), ("source", name), ("output", file), ("token", &token)])
                .timeout(Duration::from_secs(300));
            match range {
                Some((a, u64::MAX)) => req = req.header("range", format!("bytes={a}-")),
                Some((a, b)) => req = req.header("range", format!("bytes={a}-{b}")),
                None => {}
            }
            let resp = match req.send().await {
                Ok(r) => r,
                // A busy camera drops the connection now and then.
                Err(e) if attempt == 0 => {
                    debug!("download failed, retrying: {}", e.without_url());
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    continue;
                }
                Err(e) => return Err(Error::Http(e.without_url().to_string())),
            };
            let json = resp
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.contains("json") || v.contains("text"));
            if resp.status().is_success() && !json {
                return Ok(resp);
            }
            // An expired token comes back as a JSON error: log in again once.
            *self.token.lock().await = None;
            if attempt == 1 {
                return Err(Error::Protocol(format!("download refused ({})", resp.status())));
            }
        }
        Err(Error::Disconnected)
    }

    /// One chunk of a firmware upload (`Upgrade`): a multipart part named
    /// `upgrade-package` whose file name says which chunk it is
    /// (`crate::admin::chunk_names`), as reolink_aio sends it. Logs in again
    /// once if the token expired.
    pub async fn upload_chunk(&self, part_name: &str, chunk: Bytes) -> Result<()> {
        let boundary = format!("----CamsteadFirmware{}", camstead_core::ids::new_id().replace('-', ""));
        let mut body = Vec::with_capacity(chunk.len() + 256);
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"upgrade-package\"; filename=\"{part_name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(&chunk);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let body = Bytes::from(body);
        for attempt in 0..2 {
            let token = self.token().await?;
            let resp = self
                .client
                .post(&self.base)
                .query(&[
                    ("cmd", "Upgrade"),
                    ("token", &token),
                    ("clearConfig", "0"),
                    ("file", "upgrade-package"),
                ])
                .header("content-type", format!("multipart/form-data; boundary={boundary}"))
                .body(body.clone())
                .timeout(Duration::from_secs(60))
                .send()
                .await
                .map_err(|e| Error::Http(e.without_url().to_string()))?;
            let status = resp.status();
            let json: Value = resp
                .json()
                .await
                .map_err(|e| Error::Http(format!("{status}: {}", e.without_url())))?;
            let first = &json[0];
            if first["code"].as_i64() == Some(0) && first["value"]["rspCode"].as_i64().is_none_or(|c| c == 200) {
                return Ok(());
            }
            let code = first["error"]["rspCode"]
                .as_i64()
                .or_else(|| first["value"]["rspCode"].as_i64())
                .unwrap_or(-1);
            if code == RSP_LOGIN_FIRST && attempt == 0 {
                *self.token.lock().await = None;
                continue;
            }
            return Err(Error::Api {
                cmd: "Upgrade".into(),
                code,
                detail: first["error"]["detail"].as_str().unwrap_or("").to_string(),
            });
        }
        Err(Error::Disconnected)
    }

    pub async fn logout(&self) {
        let token = self.token.lock().await.take();
        if let Some(t) = token {
            let body = json!([{ "cmd": "Logout", "action": 0, "param": {} }]);
            let _ = self.post_raw("Logout", Some(&t.value), &body).await;
        }
    }
}
