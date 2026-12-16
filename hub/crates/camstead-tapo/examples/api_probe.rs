//! Does a Tapo camera's local API (HTTPS 443) take its Camera Account?
//! Reads only. From `hub/`, holding the camera's lock:
//! `../app/tool/lock.sh tapo bash -c 'set -a; . ~/.config/camstead/tapo.env; set +a; exec "$0" "$@"' \
//!   target/debug/examples/api_probe <host> <private out dir> [--port 443]`
//!
//! The login comes from `TAPO_CAM_USER` and `TAPO_CAM_PASS` (never printed).
//! First the login's `discover` (no password), then **one** login per kind
//! the camera may take (the one it names, then the plain one), each with
//! its own guard, stopping at the first sign of a block (`sec_left`,
//! `-40404`). With a session, only getters: the device's basic
//! information, the last alarm, the card, detection, privacy, night
//! vision, the LED, sound, presets, recording plan and the day's
//! recordings. Each answer goes to `<out>/<method>.json`; the screen gets
//! its code and top-level keys only (no MAC, ids or names).
use std::sync::Arc;
use std::time::Duration;

use camstead_tapo::api::{Api, Known, Login};
use camstead_tapo::client::{Error, Guard, Timing};
use serde_json::{Value, json};

const GETTERS: &[(&str, &str)] = &[
    ("getDeviceInfo", r#"{"device_info":{"name":["basic_info"]}}"#),
    ("getLastAlarmInfo", r#"{"system":{"name":["last_alarm_info"]}}"#),
    ("getSdCardStatus", r#"{"harddisk_manage":{"table":["hd_info"]}}"#),
    ("getCircularRecordingConfig", r#"{"harddisk_manage":{"name":"harddisk"}}"#),
    ("getRecordPlan", r#"{"record_plan":{"name":["chn1_channel"]}}"#),
    ("getDetectionConfig", r#"{"motion_detection":{"name":["motion_det"]}}"#),
    ("getPersonDetectionConfig", r#"{"people_detection":{"name":["detection"]}}"#),
    ("getBCDConfig", r#"{"sound_detection":{"name":["bcd"]}}"#),
    ("getAlertConfig", r#"{"msg_alarm":{"name":["chn1_msg_alarm_info"]}}"#),
    ("getLensMaskConfig", r#"{"lens_mask":{"name":["lens_mask_info"]}}"#),
    ("getLightFrequencyInfo", r#"{"image":{"name":"common"}}"#),
    ("getNightVisionModeConfig", r#"{"image":{"name":"switch"}}"#),
    ("getLedStatus", r#"{"led":{"name":["config"]}}"#),
    ("getAudioConfig", r#"{"audio_config":{"name":["speaker","microphone"]}}"#),
    ("getPresetConfig", r#"{"preset":{"name":["preset"]}}"#),
    ("getVideoCapability", r#"{"video_capability":{"name":"main"}}"#),
    ("getVideoQualities", r#"{"video":{"name":["main"]}}"#),
    ("getAppComponentList", r#"{"app_component":{"name":"app_component_list"}}"#),
    ("getMediaEncrypt", r#"{"cet":{"name":["media_encrypt"]}}"#),
];

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let host = args.first().ok_or("usage: api_probe <host> <out dir> [--port 443]")?.clone();
    let out = std::path::PathBuf::from(args.get(1).ok_or("no out dir")?);
    std::fs::create_dir_all(&out)?;
    let port: u16 = args
        .iter()
        .position(|a| a == "--port")
        .and_then(|i| args.get(i + 1)?.parse().ok())
        .unwrap_or(443);
    let user = std::env::var("TAPO_CAM_USER")?;
    let pass = std::env::var("TAPO_CAM_PASS")?;
    let save = |name: &str, v: &Value| {
        let _ = std::fs::write(out.join(format!("{name}.json")), serde_json::to_vec_pretty(v).unwrap_or_default());
    };

    // The login's discover: no password.
    let pin = Arc::new(camstead_tapo::tls::Pin::new(None));
    let http = reqwest::Client::builder()
        .tls_backend_preconfigured(camstead_tapo::tls::client_config(pin)?)
        .timeout(Duration::from_secs(10))
        .build()?;
    let base = format!("https://{host}:{port}");
    let v: Value = http
        .post(format!("{base}/"))
        .header("Referer", &base)
        .json(&json!({ "method": "login", "params": { "sub_method": "discover" } }))
        .send()
        .await?
        .json()
        .await?;
    save("discover", &v);
    println!(
        "discover: error_code {}, tpap {}, encrypt_type {}",
        v["error_code"], v["result"]["tpap"], v["result"]["data"]["encrypt_type"]
    );

    let mut kinds = vec![None, Some(Login::Plain)];
    let mut session = None;
    for kind in kinds.drain(..) {
        let known = Known {
            login: kind,
            ..Known::default()
        };
        let api = Api::new(&host, port, &pass, None, known, Arc::new(Guard::default()), Timing::default())?.with_user(&user);
        let label = kind.map_or("the camera's own choice", Login::as_str);
        match api.call(None, GETTERS[0].0, serde_json::from_str(GETTERS[0].1)?).await {
            Ok(v) => {
                println!("login ({label}, then {:?}): accepted", api.known().await.login.map(Login::as_str));
                save(GETTERS[0].0, &v);
                session = Some(api);
                break;
            }
            Err(e @ Error::Locked { .. }) => {
                println!("login ({label}): the camera blocks logins: {e}; stopping");
                return Ok(());
            }
            Err(e) => {
                println!("login ({label}, {:?}): {e}", api.known().await.login.map(Login::as_str));
                if !matches!(e, Error::Refused | Error::Forbidden | Error::Declined(_)) {
                    return Ok(());
                }
            }
        }
    }
    let Some(api) = session else {
        println!("no session: the Camera Account doesn't open the local API");
        return Ok(());
    };
    for (method, params) in GETTERS {
        match api.call(None, method, serde_json::from_str(params)?).await {
            Ok(v) => {
                let keys: Vec<String> = v.as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default();
                println!("{method}: ok ({})", keys.join(", "));
                save(method, &v);
            }
            Err(e) => println!("{method}: {e}"),
        }
    }
    let day = std::env::var("DAY").unwrap_or_default();
    if !day.is_empty() {
        let v = api
            .call(
                None,
                "searchDateWithVideo",
                json!({ "playback": { "search_year_utility": { "channel": [0], "date": &day[..6] } } }),
            )
            .await;
        println!(
            "searchDateWithVideo {}: {}",
            &day[..6],
            v.as_ref().map_or_else(|e| e.to_string(), |_| "ok".into())
        );
        if let Ok(v) = v {
            save("searchDateWithVideo", &v);
        }
    }
    api.logout().await;
    Ok(())
}
