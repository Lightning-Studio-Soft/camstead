//! Read-only capability/configuration audit (more `Get…` commands after
//! the output path). `chimes`: a doorbell's paired chimes too (`DingDongOpt`
//! option 2 each, Baichuan 486); `hardwired`: its wired-chime setting
//! (Baichuan 483 `machineStateGet`, which reolink_aio says can make a wired
//! chime rattle: ask first). Never a ring (option 4). Raw replies must stay in an
//! ignored `private/` directory; they can contain network/account settings.
use camstead_reolink::baichuan::{BaichuanClient, Credentials};
use camstead_reolink::http::HttpApi;
use serde_json::{Value, json};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let host = args.next().unwrap_or_else(|| "192.0.2.157".into());
    let path = std::path::PathBuf::from(args.next().ok_or("provide an ignored private/ output path")?);
    if !path.components().any(|part| part.as_os_str() == "private") {
        return Err("raw camera settings must be saved under private/".into());
    }
    let creds = Credentials {
        username: std::env::var("CAM_USER").unwrap_or_else(|_| "admin".into()),
        password: std::env::var("CAM_PASS")?,
    };
    let http = HttpApi::new(&host, 443, creds.clone())?;
    // More read-only commands to add to the list (`GetAiState GetDingDongList`).
    let mut extra: Vec<String> = args.collect();
    let chimes = take(&mut extra, "chimes");
    let hardwired = take(&mut extra, "hardwired");
    if let Some(bad) = extra.iter().find(|c| !c.starts_with("Get")) {
        return Err(format!("{bad}: only Get commands").into());
    }
    let mut raw = serde_json::Map::new();
    for cmd in [
        "GetAbility",
        "GetDevInfo",
        "GetAudioCfg",
        "GetEnc",
        "GetIsp",
        "GetOsd",
        "GetMask",
        "GetIrLights",
        "GetPowerLed",
        "GetWhiteLed",
        "GetAudioAlarmV20",
        "GetAudioAlarm",
        "GetMdAlarm",
        "GetAiCfg",
        "GetRecV20",
        "GetRec",
        "GetRecPack",
        "GetPushV20",
        "GetEmailV20",
        "GetFtpV20",
        "GetWebHook",
        "GetPushCfg",
        "GetHddInfo",
        "GetNetPort",
        "GetLocalLink",
        "GetWifi",
        "GetWifiSignal",
        "GetNtp",
        "GetTime",
        "GetAutoMaint",
        "GetPtzPreset",
        "GetPtzPatrol",
        "GetPtzGuard",
        "GetPtzCurPos",
        "GetAutoFocus",
        "GetZoomFocus",
        "GetAutoTrackLimit",
        "GetDevName",
        "GetUser",
        "GetPerformance",
        "GetLinkage",
        "GetPrivacyMode",
        "GetTimeLapse",
    ]
    .into_iter()
    .chain(extra.iter().map(String::as_str))
    {
        let param = if cmd == "GetAbility" {
            json!({"User":{"userName":http.username()}})
        } else {
            json!({"channel":0})
        };
        match http.cmd_full(cmd, 1, param).await {
            Ok(value) => {
                let keys: Vec<_> = value["value"].as_object().map(|v| v.keys().cloned().collect()).unwrap_or_default();
                println!("{cmd}: supported ({})", keys.join(", "));
                raw.insert(cmd.into(), value);
            }
            Err(camstead_reolink::error::Error::Api { code, .. }) => {
                println!("{cmd}: API {code}");
                raw.insert(cmd.into(), json!({"errorCode":code}));
            }
            Err(_) => {
                println!("{cmd}: unavailable");
                raw.insert(cmd.into(), Value::Null);
            }
        }
    }
    if chimes {
        let list = http.cmd_full("GetDingDongList", 0, json!({"channel":0})).await?;
        let ids: Vec<i64> = list["value"]["DingDongList"]["pairedlist"]
            .as_array()
            .map(|l| l.iter().filter_map(|d| d["deviceId"].as_i64()).collect())
            .unwrap_or_default();
        for id in ids {
            let r = http
                .cmd_full("DingDongOpt", 0, json!({"DingDong":{"channel":0,"option":2,"id":id}}))
                .await
                .unwrap_or_else(|e| json!({"error": e.to_string()}));
            println!(
                "DingDongOpt 2 ({id}): {}",
                r["value"]
                    .as_object()
                    .map(|v| v.keys().cloned().collect::<Vec<_>>().join(", "))
                    .unwrap_or_default()
            );
            raw.insert(format!("DingDongOpt2_{id}"), r);
        }
    }
    if chimes || hardwired {
        let bc = BaichuanClient::connect(&host, 9000, &creds).await?;
        if chimes {
            let body = bc.request(486, Some(0), "").await;
            println!("Baichuan 486: {}", if body.is_ok() { "read" } else { "failed" });
            raw.insert("bc486".into(), json!(body.map_err(|e| e.to_string())));
        }
        if hardwired {
            let get = format!("{HEADER}<body>\n<dingdongCtrl version=\"1.1\">\n<opt>machineStateGet</opt>\n</dingdongCtrl>\n</body>\n");
            let body = bc.request(483, Some(0), &get).await;
            println!("Baichuan 483: {}", if body.is_ok() { "read" } else { "failed" });
            raw.insert("bc483".into(), json!(body.map_err(|e| e.to_string())));
        }
    }
    http.logout().await;
    std::fs::write(&path, serde_json::to_vec_pretty(&Value::Object(raw))?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

const HEADER: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" ?>\n";

/// Whether `word` was asked for (and takes it out of `extra`).
fn take(extra: &mut Vec<String>, word: &str) -> bool {
    let n = extra.len();
    extra.retain(|c| c != word);
    extra.len() != n
}
