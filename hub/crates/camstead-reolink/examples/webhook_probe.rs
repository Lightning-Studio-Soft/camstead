//! The camera's own webhook (ADR 0018: alerts for homes without a hub).
//! `CAM_USER` (default `admin`) and `CAM_PASS` are the camera's login; the
//! password is never printed. Each mode logs out when it's done.
//! - `test <url>`: one test request to `url`; changes no setting.
//! - `set <slot> <url>`: slot 0–3 posts every alert to `url`.
//! - `off <slot>`: that slot stops (its address is cleared).
//! - `list`: each slot, on or off, with only its address's host and first
//!   path segment (the rest can be a secret), then the camera's push.
//! - `push on|off`: the camera's push, which webhooks need.
//! - `arm <url>` / `disarm yes|no`: what the hub does, through the driver
//!   (`set_alert_webhook`, then `clear_alert_webhook` with or without
//!   turning push back off).
//!   cargo run -p camstead-reolink --example webhook_probe -- <host> test <url>
use camstead_reolink::ReolinkCamera;
use camstead_reolink::baichuan::Credentials;
use camstead_reolink::http::HttpApi;
use serde_json::json;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let usage = "usage: webhook_probe <host> (test <url> | set <slot> <url> | off <slot> | push on|off | arm <url> | disarm yes|no | list)";
    let host = args.first().ok_or(usage)?;
    let creds = || -> Result<Credentials, std::env::VarError> {
        Ok(Credentials {
            username: std::env::var("CAM_USER").unwrap_or_else(|_| "admin".into()),
            password: std::env::var("CAM_PASS")?,
        })
    };
    let http = HttpApi::new(host, 443, creds()?)?;
    if args.get(1).map(String::as_str) == Some("list") {
        let hooks = http.cmd("GetWebHook", 0, json!({"channel": 0})).await?;
        for h in hooks["WebHook"].as_array().into_iter().flatten() {
            let url = h["hookUrl"].as_str().unwrap_or("");
            let shown = match url.split_once("://") {
                Some((scheme, rest)) => {
                    let mut parts = rest.splitn(3, '/');
                    let host = parts.next().unwrap_or("");
                    let first = parts.next().map(|p| format!("/{p}/…")).unwrap_or_default();
                    format!("{scheme}://{host}{first}")
                }
                None if url.is_empty() => "(empty)".into(),
                None => "(not a URL)".into(),
            };
            let on = if h["indexEnable"].as_i64() == Some(1) { "on " } else { "off" };
            println!("slot {}: {on} {shown}", h["index"]);
        }
        let push = http.cmd("GetPushV20", 0, json!({"channel": 0})).await?;
        let on = if push["Push"]["enable"].as_i64() == Some(1) { "on" } else { "off" };
        println!("push: {on}");
        http.logout().await;
        return Ok(());
    }
    match args[1..].iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["arm", url] => {
            let (cam, _) = ReolinkCamera::connect(host, creds()?).await?;
            let armed = cam.set_alert_webhook(url).await;
            cam.close().await;
            println!("armed; push turned on: {}", armed?);
            return Ok(());
        }
        ["disarm", restore @ ("yes" | "no")] => {
            let (cam, _) = ReolinkCamera::connect(host, creds()?).await?;
            let disarmed = cam.clear_alert_webhook(*restore == "yes").await;
            cam.close().await;
            disarmed?;
            println!("disarmed (restore: {restore})");
            return Ok(());
        }
        _ => {}
    }
    let (cmd, param) = match args[1..].iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["test", url] => (
            "TestWebHook",
            json!({"WebHook": {"alarmChannel": 0, "type": 3, "source": "hook", "hookUrl": url, "bCustom": 0, "hookBody": ""}}),
        ),
        ["set", slot, url] => (
            "SetWebHook",
            json!({"WebHook": {"channel": 0, "index": slot.parse::<u8>()?, "indexEnable": 1, "hookUrl": url, "bCustom": 0, "hookBody": ""}}),
        ),
        ["off", slot] => (
            "SetWebHook",
            json!({"WebHook": {"channel": 0, "index": slot.parse::<u8>()?, "indexEnable": -1, "hookUrl": "", "bCustom": 0, "hookBody": ""}}),
        ),
        ["push", on @ ("on" | "off")] => ("SetPushV20", json!({"Push": {"enable": i32::from(*on == "on")}})),
        _ => return Err(usage.into()),
    };
    match http.cmd_full(cmd, 0, param).await {
        Ok(v) => println!("{cmd}: {}", v["value"]),
        Err(e) => println!("{cmd} failed: {e}"),
    }
    http.logout().await;
    Ok(())
}
