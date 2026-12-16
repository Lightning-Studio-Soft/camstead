//! Safe metadata probe for the typed settings boundary. Optional --roundtrip
//! changes only the status LED, then restores it even if readback fails;
//! --record-always flips around-the-clock recording to the card and back.
use camstead_core::settings::SettingPatch;
use camstead_reolink::{baichuan::Credentials, http::HttpApi, settings};
use serde_json::json;
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let host = args.first().map_or("192.0.2.157", String::as_str);
    let http = HttpApi::new(
        host,
        443,
        Credentials {
            username: std::env::var("CAM_USER").unwrap_or_else(|_| "admin".into()),
            password: std::env::var("CAM_PASS")?,
        },
    )?;
    for section in [
        "sounds",
        "display",
        "lights",
        "recording",
        "tracking",
        "maintenance",
        "time",
        "device",
        "network",
        "storage",
    ] {
        match settings::get(&http, 0, section).await {
            Ok(result) => println!(
                "{section}: {} fields, {} editable",
                result.fields.len(),
                result.fields.iter().filter(|f| f.writable).count()
            ),
            Err(_) => println!("{section}: unavailable"),
        }
    }
    if args.iter().any(|a| a == "--roundtrip") {
        let before = settings::get(&http, 0, "lights").await?;
        let field = before
            .fields
            .iter()
            .find(|f| f.id == "statusLight" && f.writable)
            .ok_or("no status LED control")?;
        let next = if field.value == "On" { json!("Off") } else { json!("On") };
        let patch = SettingPatch {
            field: field.id.clone(),
            value: next.clone(),
            expected: field.value.clone(),
        };
        let changed = settings::set(&http, 0, "lights", &patch).await;
        // Read current state regardless of whether the write response arrived.
        let current = settings::get(&http, 0, "lights").await?;
        let value = current
            .fields
            .iter()
            .find(|f| f.id == field.id)
            .ok_or("LED readback missing")?
            .value
            .clone();
        let restore = SettingPatch {
            field: field.id.clone(),
            value: field.value.clone(),
            expected: value,
        };
        settings::set(&http, 0, "lights", &restore).await?;
        changed?;
        println!("status LED: changed, read back, restored");
    }
    if args.iter().any(|a| a == "--record-always") {
        // Recording around the clock on the camera's card: on, read back,
        // then back to what it was even if the readback fails.
        let before = settings::get(&http, 0, "recording").await?;
        let field = before
            .fields
            .iter()
            .find(|f| f.id == "recordAlways")
            .ok_or("no around-the-clock schedule")?;
        println!(
            "recordAlways: {} ({})",
            field.value,
            if field.writable { "editable" } else { "read-only" }
        );
        if field.writable {
            let patch = SettingPatch {
                field: field.id.clone(),
                value: json!(field.value != true),
                expected: field.value.clone(),
            };
            let changed = settings::set(&http, 0, "recording", &patch).await;
            let current = settings::get(&http, 0, "recording").await?;
            let value = current
                .fields
                .iter()
                .find(|f| f.id == field.id)
                .ok_or("schedule readback missing")?
                .value
                .clone();
            println!("recordAlways after the change: {value}");
            let restore = SettingPatch {
                field: field.id.clone(),
                value: field.value.clone(),
                expected: value,
            };
            settings::set(&http, 0, "recording", &restore).await?;
            changed?;
            let restored = settings::get(&http, 0, "recording").await?;
            let value = restored.fields.iter().find(|f| f.id == field.id).map(|f| f.value.clone());
            println!("recordAlways restored: {}", value.unwrap_or_default());
        }
    }
    http.logout().await;
    Ok(())
}
