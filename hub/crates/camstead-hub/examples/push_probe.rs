//! Sends a synthetic event to registered devices on an ISOLATED QA hub.
//! No camera access. Never pass the owner's normal hub data directory.
//!
//! `push_probe <dir> --apns-payload <file>` writes instead the APNs payload
//! FCM would hand to an iPhone (the relay's `fcm_message`), to send straight
//! to Apple (docs/qa/2026-10-11-ios-push/apns_send.swift).
//!
//! `... --apns-payload <file> --picture <jpeg> <helper URL>`: the alert names
//! a picture (ADR 0019), sealed and left at that helper as the hub would
//! (the hub must have registered there: run it with `--cloud-url`).
use std::sync::Arc;

use camstead_core::api::{Camera, Event};
use camstead_core::clock::{Clock, SystemClock};
use camstead_hub::identity::Identity;
use camstead_hub::push::{PushClient, encrypt, plaintext};
use camstead_store::Store;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let dir = std::path::PathBuf::from(
        args.next()
            .ok_or_else(|| anyhow::anyhow!("usage: push_probe <isolated QA data dir> [relay URL]"))?,
    );
    // Without a relay only UnifiedPush phones are reached (straight from the hub).
    let relay = args.next();
    let store = Arc::new(Store::open(&dir.join("hub.db"))?);
    let devices = store.devices()?;
    anyhow::ensure!(
        !devices.is_empty() && devices.iter().all(|d| d.name == "Push QA"),
        "only a dedicated Push QA hub is allowed"
    );
    let identity = Arc::new(Identity::load_or_create(&dir, &store)?);
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let mut camera: Camera = serde_json::from_str(include_str!("../../../../contracts/fixtures/hub/camera.json"))?;
    camera.name = "Test camera".into();
    let mut event: Event = serde_json::from_str(include_str!("../../../../contracts/fixtures/hub/event.json"))?;
    event.id = camstead_core::ids::new_id();
    event.started_at = clock.now();
    event.ended_at = None;
    event.has_snapshot = false;
    event.has_clip = false;
    if relay.as_deref() == Some("--apns-payload") {
        let out = args.next().ok_or_else(|| anyhow::anyhow!("--apns-payload <file>"))?;
        let key = devices
            .iter()
            .find_map(|d| d.push.as_ref()?.public_key.clone())
            .ok_or_else(|| anyhow::anyhow!("no device registered for push"))?;
        let picture = match args.next().as_deref() {
            Some("--picture") => {
                let (jpeg, helper) = (args.next(), args.next());
                let (Some(jpeg), Some(helper)) = (jpeg, helper) else {
                    anyhow::bail!("--picture <jpeg> <helper URL>");
                };
                Some(leave_picture(&identity, clock.as_ref(), &std::fs::read(jpeg)?, &helper).await?)
            }
            _ => None,
        };
        let ciphertext = encrypt(
            &key,
            &identity.hub_id,
            plaintext(&identity.hub_id, &camera, &event, picture.as_ref()).as_bytes(),
        )?;
        // As FCM delivers it: the relay's generic alert, the data keys at the
        // top level, and FCM's message id.
        let payload = serde_json::json!({
            "aps": { "alert": { "title": "Camstead" }, "mutable-content": 1 },
            "v": "1", "ciphertext": ciphertext, "gcm.message_id": camstead_core::ids::new_id(),
        });
        std::fs::write(&out, payload.to_string())?;
        println!("APNs payload for the Push QA device written");
        return Ok(());
    }
    let client = PushClient::new(relay.as_deref(), identity, store, clock)?;
    let sent = client.send(&camera, &event).await?;
    anyhow::ensure!(sent > 0, "no device accepted the notification");
    println!("Synthetic encrypted event accepted for {sent} device(s)");
    Ok(())
}

/// Seals `jpeg` and leaves it at `helper` as the hub does after an event.
async fn leave_picture(
    identity: &Identity,
    clock: &dyn Clock,
    jpeg: &[u8],
    helper: &str,
) -> anyhow::Result<camstead_alerts::picture::Picture> {
    use base64::Engine;
    let picture = camstead_alerts::picture::Picture::new()?;
    let sealed = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(picture.seal(jpeg)?);
    let body = serde_json::json!({ "picture": sealed }).to_string();
    let ts = clock.now().timestamp().to_string();
    let sig = identity.sign(camstead_alerts::picture::signing_input(&ts, &picture.id, body.as_bytes()).as_bytes());
    let resp = reqwest::Client::new()
        .put(format!("{}/v1/relay/pictures/{}", helper.trim_end_matches('/'), picture.id))
        .header("content-type", "application/json")
        .header("X-Camstead-Hub", &identity.hub_id)
        .header("X-Camstead-Timestamp", &ts)
        .header("X-Camstead-Signature", sig)
        .body(body)
        .send()
        .await?;
    anyhow::ensure!(resp.status().is_success(), "the helper answered {}", resp.status());
    println!("picture left at the helper ({} bytes)", jpeg.len());
    Ok(picture)
}
