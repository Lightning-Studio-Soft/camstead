//! Camera claims (`contracts/homes.md` §3, ADR 0014 §5): a camera belongs
//! to one home. The hub names a camera to Camstead cloud only by a salted
//! hash of its brand and serial (the serial stays here), when it's linked
//! or reached through Camstead cloud. A camera another account claims isn't
//! added (`409 claimed`, with a ticket to ask its owner to join) unless it
//! was factory reset (`takeOver`). The owner approves a request to join
//! with an invite from their hub, sealed to the asker's phone.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use camstead_core::api::{AuditAction, JoinApproval, Role, Scope};
use camstead_store::CodeGrant;
use chrono::Duration;
use serde_json::json;
use sha2::{Digest, Sha256};
use tracing::{info, warn};

use crate::api::{Authed, Body};
use crate::audit::Actor;
use crate::cameras::Adding;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// How long the invite of an approved request lasts (7 days, the most an
/// invite may).
pub const JOIN_INVITE_MINUTES: i64 = 10_080;

/// `base64url(SHA-256("camstead-camera-v1\n" + brand + "\n" + SERIAL))`, with
/// the serial trimmed and upper-cased.
pub fn camera_hash(brand: &str, serial: &str) -> String {
    let input = format!("camstead-camera-v1\n{brand}\n{}", serial.trim().to_uppercase());
    URL_SAFE_NO_PAD.encode(Sha256::digest(input.as_bytes()))
}

/// The serials that aren't one (`contracts/homes.md` §3,
/// `fixtures/homes/placeholder_serials.json`).
const MIN_SERIAL_LEN: usize = 4;
const PLACEHOLDER_WORDS: &[&str] = &[
    "UNKNOWN",
    "UNDEFINED",
    "NONE",
    "NULL",
    "N/A",
    "NA",
    "NOT AVAILABLE",
    "DEFAULT",
    "SERIAL",
    "SN",
    "TBD",
    "0X0",
    "00:00:00:00:00:00",
    "FF:FF:FF:FF:FF:FF",
];

/// Whether a camera's serial is a placeholder that many cameras report
/// (`0`, `000000`, `1234567890`, `unknown`): it names no one camera, so it is
/// never claimed or released (`contracts/homes.md` §3). Tested against the
/// shared fixture.
pub fn is_placeholder_serial(serial: &str) -> bool {
    let s = serial.trim().to_uppercase();
    let chars: Vec<char> = s.chars().collect();
    let Some(&first) = chars.first() else {
        return true;
    };
    if chars.len() < MIN_SERIAL_LEN || chars.iter().all(|&c| c == first) {
        return true;
    }
    // Digits, each the next (or the previous) one, 9 wrapping to 0.
    if chars.iter().all(char::is_ascii_digit) {
        let step = |a: char, b: char| (b as u8 + 10 - a as u8) % 10;
        if chars.windows(2).all(|w| step(w[0], w[1]) == 1) || chars.windows(2).all(|w| step(w[0], w[1]) == 9) {
            return true;
        }
    }
    PLACEHOLDER_WORDS.contains(&s.as_str())
}

/// What the cloud said about a camera.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Claim {
    Claimed,
    Unclaimed,
    /// Another account holds it; the ticket to ask its owner to join.
    Elsewhere(String),
    TakenOver,
}

/// `POST /v1/homes/claims`; `None` when the cloud didn't answer usefully
/// (never a reason to refuse a camera: rule 1).
async fn ask(s: &AppState, hash: &str, name: &str, reset: bool) -> Option<Claim> {
    let body = json!({ "camera": hash, "cameraName": name, "reset": reset });
    match s.homes.call(reqwest::Method::POST, "/v1/homes/claims", Some(&body)).await {
        Ok((200, v)) => match v["state"].as_str() {
            Some("claimed") => Some(Claim::Claimed),
            Some("unclaimed") => Some(Claim::Unclaimed),
            Some("takenOver") => Some(Claim::TakenOver),
            Some("elsewhere") => Some(Claim::Elsewhere(v["ask"].as_str().unwrap_or_default().to_string())),
            other => {
                warn!(?other, "claim: unknown answer");
                None
            }
        },
        Ok((status, _)) => {
            warn!(status, "claim: Camstead cloud answered");
            None
        }
        Err(e) => {
            warn!("claim: {e}");
            None
        }
    }
}

/// The check `POST /v1/cameras` runs once the camera answered (with the
/// right password), before adding it.
pub async fn check(s: &AppState, adding: Adding, take_over: bool) -> ApiResult<()> {
    if take_over && !adding.info.factory_login {
        return Err(ApiError::conflict(
            "not_reset",
            "the camera still has a password: reset it to its factory settings first",
        ));
    }
    let Some(serial) = adding.info.serial.as_deref().filter(|s| !s.trim().is_empty()) else {
        return Ok(());
    };
    if is_placeholder_serial(serial) {
        info!(camera = %adding.name, "serial is a placeholder: the camera isn't claimed");
        return Ok(());
    }
    if !s.homes.checks_claims() {
        return Ok(());
    }
    let hash = camera_hash(&adding.brand, serial);
    match ask(s, &hash, &adding.name, take_over).await {
        Some(Claim::Elsewhere(ticket)) => {
            info!(camera = %adding.name, "not added: another home claims this camera");
            Err(ApiError::claimed(ticket))
        }
        Some(Claim::TakenOver) => {
            info!(camera = %adding.name, "camera taken over after a factory reset");
            Ok(())
        }
        Some(_) => Ok(()),
        None => {
            warn!(camera = %adding.name, "claim not checked (Camstead cloud didn't answer); adding anyway");
            Ok(())
        }
    }
}

/// A removed camera's claim is released (in the background, best effort).
pub fn release(s: &AppState, brand: &str, serial: &str) {
    if is_placeholder_serial(serial) || !s.homes.checks_claims() {
        return;
    }
    let hash = camera_hash(brand, serial);
    let homes = Arc::clone(&s.homes);
    tokio::spawn(async move {
        match homes.call(reqwest::Method::DELETE, &format!("/v1/homes/claims/{hash}"), None).await {
            Ok((status, _)) if status < 300 || status == 404 => info!("camera claim released"),
            Ok((status, _)) => warn!(status, "releasing the camera's claim: Camstead cloud answered"),
            Err(e) => warn!("releasing the camera's claim: {e}"),
        }
    });
}

/// After linking (and each link refresh): claim the cameras already here.
/// One another home claims is only logged; nothing is removed.
pub async fn claim_all(s: &AppState) {
    if s.homes.link().is_none() {
        return;
    }
    for cam in s.cameras.serials().into_iter().filter(|c| !is_placeholder_serial(&c.serial)) {
        match ask(s, &camera_hash(&cam.brand, &cam.serial), &cam.name, false).await {
            Some(Claim::Elsewhere(_)) => warn!(camera = %cam.name, "another home claims this camera"),
            Some(_) => {}
            None => return, // the cloud is away: next refresh
        }
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// `POST /v1/join-requests/{id}/approve` (owner, admin): an invite to the
/// requested camera, sealed to the asker's phone and left with the cloud.
pub async fn approve_join(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(req): Body<JoinApproval>,
) -> ApiResult<StatusCode> {
    auth.manages()?;
    if !matches!(req.role, Role::Viewer | Role::Member) {
        return Err(ApiError::bad_request("a request to join makes a viewer or a member"));
    }
    if !auth.0.role.can_grant(req.role) {
        return Err(ApiError::forbidden());
    }
    if !valid_id(&id) {
        return Err(ApiError::not_found("join request"));
    }
    if s.homes.link().is_none() {
        return Err(ApiError::conflict("not_linked", "the hub isn't linked to a Camstead account"));
    }
    let unreachable = |e: crate::account::CloudError| {
        warn!("join request: {e}");
        ApiError::cloud_unreachable()
    };
    let (status, request) = s
        .homes
        .call(reqwest::Method::GET, &format!("/v1/homes/join-requests/{id}"), None)
        .await
        .map_err(unreachable)?;
    match status {
        200 => {}
        404 | 403 => return Err(ApiError::not_found("join request")),
        _ => {
            warn!(status, "join request: Camstead cloud answered");
            return Err(ApiError::cloud_unreachable());
        }
    }
    let text = |k: &str| request[k].as_str().unwrap_or_default().to_string();
    if request["state"] != "pending" {
        return Err(ApiError::not_found("join request"));
    }
    let (hash, public_key) = (text("camera"), text("publicKey"));
    let camera = s
        .cameras
        .serials()
        .into_iter()
        .find(|c| camera_hash(&c.brand, &c.serial) == hash)
        .ok_or_else(|| ApiError::not_found("camera"))?;
    let grant = CodeGrant {
        role: Some(req.role),
        scope: Scope {
            all: false,
            groups: Vec::new(),
            cameras: vec![camera.camera_id.clone()],
        }
        .normalized(),
        guest: None,
        permissions: Default::default(),
        camera_permissions: Default::default(),
    };
    let code = crate::people::new_code(&s, Some(&auth.0.id), &grant, Duration::minutes(JOIN_INVITE_MINUTES))?;
    // The invite works once and only for that phone: the cloud never sees it.
    let forget = |s: &AppState| {
        if let Some(c) = code.uri.split("&c=").nth(1).map(|r| r.split('&').next().unwrap_or(r)) {
            let _ = s.store.take_pairing_code(&crate::pairing::hash_secret(c), &s.clock.now());
        }
    };
    let sealed = match camstead_alerts::push::encrypt(&public_key, &format!("camstead-join:{id}"), code.uri.as_bytes()) {
        Ok(sealed) => sealed,
        Err(e) => {
            forget(&s);
            warn!("join request: the asker's key: {e}");
            return Err(ApiError::bad_request("the request's key is invalid"));
        }
    };
    let left = s
        .homes
        .call(
            reqwest::Method::POST,
            &format!("/v1/homes/join-requests/{id}/invite"),
            Some(&json!({ "invite": sealed })),
        )
        .await;
    match left {
        Ok((status, _)) if status < 300 => {}
        Ok((404 | 403, _)) => {
            forget(&s);
            return Err(ApiError::not_found("join request"));
        }
        Ok((status, _)) => {
            forget(&s);
            warn!(status, "join invite: Camstead cloud answered");
            return Err(ApiError::cloud_unreachable());
        }
        Err(e) => {
            forget(&s);
            return Err(unreachable(e));
        }
    }
    s.audit(Actor::Device(&auth.0), AuditAction::InviteCreated, None, Some(req.role.as_str()));
    s.audit(
        Actor::Device(&auth.0),
        AuditAction::JoinApproved,
        Some((&camera.camera_id, &camera.name)),
        Some(req.role.as_str()),
    );
    info!(by = %auth.0.name, camera = %camera.name, role = req.role.as_str(), "request to join approved");
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn hash_matches_the_contract_vector() {
        assert_eq!(
            camera_hash("reolink", " abc123def456 "),
            "QO71oyWRt6NFE9YyebwmuOox1dTU4Duy2H7Y746rdAc"
        );
        assert_eq!(camera_hash("reolink", "ABC123DEF456"), camera_hash("reolink", "abc123def456"));
        assert_ne!(camera_hash("onvif", "ABC123DEF456"), camera_hash("reolink", "ABC123DEF456"));
    }

    fn placeholders() -> Value {
        serde_json::from_str(include_str!("../../../../contracts/fixtures/homes/placeholder_serials.json")).unwrap()
    }

    #[test]
    fn placeholder_serials_follow_the_shared_fixture() {
        let f = placeholders();
        assert_eq!(f["minLength"], MIN_SERIAL_LEN);
        let words: Vec<&str> = f["words"].as_array().unwrap().iter().map(|w| w.as_str().unwrap()).collect();
        assert_eq!(words, PLACEHOLDER_WORDS, "the words are the fixture's, in its order");
        for w in &words {
            assert!(is_placeholder_serial(w), "word {w}");
        }
        let samples = f["serials"].as_array().unwrap();
        assert!(samples.len() > 40);
        for s in samples {
            let (serial, want) = (s["serial"].as_str().unwrap(), s["placeholder"].as_bool().unwrap());
            assert_eq!(is_placeholder_serial(serial), want, "serial {serial:?}");
        }
        assert!(is_placeholder_serial(""));
        assert!(is_placeholder_serial("   "));
    }

    /// Every brand id the hub has is in the fixture, which the cloud reads to
    /// know the hashes of the placeholders of each: a new driver crate fails
    /// here until its brand is listed there.
    #[test]
    fn every_brand_is_in_the_fixture() {
        let listed: Vec<String> = placeholders()["brands"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b.as_str().unwrap().to_string())
            .collect();
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut found: Vec<String> = vec!["reolink".into(), "rtsp".into()]; // `fn brand()` only
        let mut dirs = vec![crates];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if entry.file_name() != "target" {
                        dirs.push(path);
                    }
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let src = std::fs::read_to_string(&path).unwrap();
                    for line in src.lines() {
                        if let Some(rest) = line.trim().strip_prefix("pub const BRAND: &str = \"") {
                            found.push(rest.split('"').next().unwrap().to_string());
                        }
                    }
                }
            }
        }
        assert!(found.len() > 30, "found only {found:?}: did the crates move?");
        for brand in &found {
            assert!(listed.contains(brand), "brand {brand:?} isn't in placeholder_serials.json `brands`");
        }
        for brand in &listed {
            assert!(found.contains(brand), "{brand:?} in the fixture's `brands` has no driver");
        }
    }

    #[test]
    fn the_sealed_invite_vector_opens() {
        let v: Value = serde_json::from_str(include_str!("../../../../contracts/fixtures/homes/join_invite_vector.json")).unwrap();
        let seed = URL_SAFE_NO_PAD.decode(v["deviceSeed"].as_str().unwrap()).unwrap();
        let info = format!("camstead-join:{}", v["requestId"].as_str().unwrap());
        let uri = camstead_alerts::push::decrypt(&seed, &info, v["invite"].as_str().unwrap()).unwrap();
        assert_eq!(String::from_utf8(uri).unwrap(), v["uri"]);
        // And what the hub seals opens the same way, only for that request.
        let sealed = camstead_alerts::push::encrypt(v["devicePublicKey"].as_str().unwrap(), &info, b"camstead://pair?v=1").unwrap();
        assert_eq!(
            camstead_alerts::push::decrypt(&seed, &info, &sealed).unwrap(),
            b"camstead://pair?v=1"
        );
        assert!(camstead_alerts::push::decrypt(&seed, "camstead-join:other", &sealed).is_err());
    }

    #[test]
    fn request_ids_are_plain() {
        assert!(valid_id("01k7a8m2x4q9r5t6v7w8y9z0ab"));
        assert!(!valid_id("../x"));
        assert!(!valid_id(""));
    }
}
