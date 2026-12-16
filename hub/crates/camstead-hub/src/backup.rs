//! Encrypted hub backups and restores (`contracts/homes.md` §4, ADR 0028).
//!
//! The hub's configuration (identity, cameras with their passwords, people,
//! groups, settings: [`CONFIG_TABLES`], not events, clips or the activity
//! log) is sealed here with a key `K` the owner's phone derives from the
//! account's recovery code and hands over (`PUT /v1/hub/backup`), then left
//! with Camstead cloud, which can't open it. The hub keeps `K` like a camera
//! password and never puts it in a backup.
//!
//! A restore (`POST /v1/hub/restore`, on a hub with no cameras) opens a
//! backup, stages it in the data folder with the calling phone as its
//! owner, answers that phone's new pairing, and restarts the hub
//! ([`Restart`]: `main` re-execs itself); [`apply_staged`] puts it in place
//! before anything opens, so the hub comes back with the old identity and
//! every phone paired to the old hub works with it.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use aws_lc_rs::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::hkdf::{HKDF_SHA256, KeyType, Salt};
use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use camstead_core::api::{BackupRequest, BackupSettings, Hub, ModeKind, Platform, RestoreRequest, RestoreResponse, Role, Scope};
use camstead_store::{CONFIG_TABLES, DeviceRecord, Rows, Store};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use tracing::{error, info, warn};

use crate::api::{Authed, Body};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

pub(crate) const KEY_META: &str = "backup_key";
const ENABLED_META: &str = "backup_enabled";
const LAST_AT_META: &str = "backup_last_at";
const LAST_ERROR_META: &str = "backup_last_error";
/// Meta keys that never go in a backup (the key above all).
const META_PREFIX: &str = "backup_";
/// The biggest sealed backup the cloud takes.
pub const MAX_SEALED: usize = 192 * 1024;
/// A backup 24 h after the last good one.
pub const EVERY: Duration = Duration::hours(24);
/// After the cloud didn't answer, try again sooner.
pub const RETRY_UNREACHABLE: Duration = Duration::hours(1);
/// Where a restore waits for the restart.
pub const STAGED_FILE: &str = "restore.json";
const AAD_PREFIX: &str = "camstead-backup-v1:";
const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

// ---------------------------------------------------------------- the key

/// The account's recovery code (32 Crockford base32 characters, case,
/// spaces and `-` ignored, `O` read as `0`, `I` and `L` as `1`) as its 20
/// bytes.
pub fn recovery_secret(code: &str) -> Option<[u8; 20]> {
    let mut values = Vec::with_capacity(32);
    for c in code.chars().filter(|c| !c.is_whitespace() && *c != '-') {
        let c = match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        };
        values.push(CROCKFORD.iter().position(|&a| a as char == c)? as u32);
    }
    if values.len() != 32 {
        return None;
    }
    // 32 × 5 bits = the 20 bytes, most significant first.
    let mut out = [0u8; 20];
    let (mut acc, mut bits, mut i) = (0u32, 0, 0);
    for v in values {
        acc = (acc << 5) | v;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out[i] = (acc >> bits) as u8;
            acc &= (1 << bits) - 1;
            i += 1;
        }
    }
    Some(out)
}

struct Len32;
impl KeyType for Len32 {
    fn len(&self) -> usize {
        32
    }
}

/// A hub's backup key: `HKDF-SHA256(code bytes, "camstead-backup-v1", hubId)`.
pub fn backup_key(secret: &[u8], hub_id: &str) -> [u8; 32] {
    let mut key = [0u8; 32];
    Salt::new(HKDF_SHA256, b"camstead-backup-v1")
        .extract(secret)
        .expand(&[hub_id.as_bytes()], Len32)
        .and_then(|okm| okm.fill(&mut key))
        .expect("HKDF-SHA256 of 32 bytes");
    key
}

/// Which code a backup needs: the first 16 characters of
/// `base64url(SHA-256(K))`.
pub fn key_id(key: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(key))[..16].to_string()
}

fn aead(key: &[u8]) -> Option<LessSafeKey> {
    Some(LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, key).ok()?))
}

/// `base64url(nonce(12) || ChaCha20-Poly1305(K, nonce, plaintext, aad))`,
/// `aad = "camstead-backup-v1:" + hubId`.
pub fn seal(key: &[u8], hub_id: &str, plaintext: &[u8]) -> anyhow::Result<String> {
    let sealing = aead(key).ok_or_else(|| anyhow::anyhow!("bad backup key"))?;
    let mut nonce = [0u8; 12];
    SystemRandom::new().fill(&mut nonce).map_err(|_| anyhow::anyhow!("rng"))?;
    let mut buf = plaintext.to_vec();
    sealing
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(format!("{AAD_PREFIX}{hub_id}").as_bytes()),
            &mut buf,
        )
        .map_err(|_| anyhow::anyhow!("seal"))?;
    let mut out = nonce.to_vec();
    out.extend_from_slice(&buf);
    Ok(URL_SAFE_NO_PAD.encode(out))
}

/// Opens a sealed backup of `hub_id`; `None` with the wrong key or hub, or
/// when it was changed.
pub fn open(key: &[u8], hub_id: &str, sealed: &str) -> Option<Vec<u8>> {
    let raw = URL_SAFE_NO_PAD.decode(sealed.trim()).ok()?;
    if raw.len() < 12 + 16 {
        return None;
    }
    let (nonce, ct) = raw.split_at(12);
    let opening = aead(key)?;
    let mut buf = ct.to_vec();
    let plain = opening
        .open_in_place(
            Nonce::try_assume_unique_for_key(nonce).ok()?,
            Aad::from(format!("{AAD_PREFIX}{hub_id}").as_bytes()),
            &mut buf,
        )
        .ok()?;
    Some(plain.to_vec())
}

fn decode_key(raw: &str) -> Option<[u8; 32]> {
    URL_SAFE_NO_PAD.decode(raw.trim()).ok()?.try_into().ok()
}

// ---------------------------------------------------------------- the backup

/// The hub's identity in a backup.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupIdentity {
    /// The Ed25519 key, PKCS#8, base64url.
    pub key: String,
    pub cert_pem: String,
    pub key_pem: String,
}

/// What a backup holds (the hub's own JSON; the cloud and the app never
/// open it).
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HubBackup {
    pub v: u32,
    pub hub_id: String,
    #[serde(with = "camstead_core::time")]
    pub created_at: DateTime<Utc>,
    pub identity: BackupIdentity,
    /// [`CONFIG_TABLES`]' rows.
    pub tables: BTreeMap<String, Rows>,
}

impl std::fmt::Debug for HubBackup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HubBackup")
            .field("hub_id", &self.hub_id)
            .field("created_at", &self.created_at)
            .finish_non_exhaustive()
    }
}

impl HubBackup {
    fn rows(&self, table: &str) -> &[serde_json::Map<String, serde_json::Value>] {
        self.tables.get(table).map(Vec::as_slice).unwrap_or_default()
    }

    fn meta(&self, key: &str) -> Option<String> {
        self.rows("meta")
            .iter()
            .find(|r| r["key"] == key)
            .and_then(|r| r["value"].as_str().map(str::to_string))
    }
}

/// The hub's configuration now.
pub fn export(s: &AppState) -> anyhow::Result<HubBackup> {
    let mut tables = s.store.export_tables(CONFIG_TABLES)?;
    if let Some(meta) = tables.get_mut("meta") {
        meta.retain(|row| !row["key"].as_str().is_some_and(|k| k.starts_with(META_PREFIX)));
    }
    let pkcs8 = std::fs::read(s.data_dir.join("identity.pk8"))?;
    Ok(HubBackup {
        v: 1,
        hub_id: s.identity.hub_id.clone(),
        created_at: s.clock.now(),
        identity: BackupIdentity {
            key: URL_SAFE_NO_PAD.encode(pkcs8),
            cert_pem: String::from_utf8(s.identity.cert_pem.clone())?,
            key_pem: String::from_utf8(s.identity.key_pem.clone())?,
        },
        tables,
    })
}

// ---------------------------------------------------------------- restart

/// A restore asks the hub to restart; `main` waits for it, shuts the server
/// down and re-execs itself.
#[derive(Default)]
pub struct Restart {
    requested: AtomicBool,
    notify: tokio::sync::Notify,
}

impl Restart {
    pub fn request(&self) {
        self.requested.store(true, Ordering::SeqCst);
        self.notify.notify_one();
    }

    pub fn requested(&self) -> bool {
        self.requested.load(Ordering::SeqCst)
    }

    pub async fn wait(&self) {
        while !self.requested() {
            self.notify.notified().await;
        }
    }
}

// ---------------------------------------------------------------- state

/// Backups' runtime state: one upload at a time, the last try, and whether
/// this hub can restart itself (not the hub inside the app).
pub struct Backups {
    turn: tokio::sync::Mutex<()>,
    last_try: Mutex<Option<(DateTime<Utc>, Option<String>)>>,
    pub can_restart: bool,
    pub restart: Restart,
}

impl Backups {
    pub fn new(can_restart: bool) -> Self {
        Self {
            turn: tokio::sync::Mutex::new(()),
            last_try: Mutex::new(None),
            can_restart,
            restart: Restart::default(),
        }
    }
}

fn parse_ts(raw: Option<String>) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(&raw?).ok().map(|t| t.with_timezone(&Utc))
}

fn stored_key(store: &Store) -> Option<[u8; 32]> {
    decode_key(&store.meta(KEY_META).ok().flatten()?)
}

fn enabled(store: &Store) -> bool {
    store.meta(ENABLED_META).ok().flatten().as_deref() == Some("1")
}

/// `GET /v1/hub/backup`'s answer.
pub fn settings(s: &AppState) -> BackupSettings {
    BackupSettings {
        enabled: enabled(&s.store),
        key_id: stored_key(&s.store).map(|k| key_id(&k)),
        last_at: parse_ts(s.store.meta(LAST_AT_META).ok().flatten()),
        last_error: s.store.meta(LAST_ERROR_META).ok().flatten(),
        available: s.homes.available(),
    }
}

/// Whether a backup is due at `now`: 24 h after the last good one; after a
/// failed try, an hour later when the cloud didn't answer, else a day.
pub fn due(last_ok: Option<DateTime<Utc>>, last_try: Option<(DateTime<Utc>, Option<String>)>, now: DateTime<Utc>) -> bool {
    if let Some((at, Some(error))) = last_try {
        let wait = if error == "cloud_unreachable" { RETRY_UNREACHABLE } else { EVERY };
        if now - at < wait {
            return false;
        }
        if last_ok.is_none_or(|ok| ok < at) {
            return true;
        }
    }
    last_ok.is_none_or(|ok| now - ok >= EVERY)
}

fn sealed_now(s: &AppState, key: &[u8; 32]) -> Result<(String, u32), &'static str> {
    let backup = export(s).map_err(|e| {
        error!("backup: {e}");
        "internal"
    })?;
    let cameras = backup.rows("cameras").len() as u32;
    let plain = serde_json::to_vec(&backup).map_err(|_| "internal")?;
    let sealed = seal(key, &s.identity.hub_id, &plain).map_err(|_| "internal")?;
    // Base64url: 4 characters for 3 bytes.
    if sealed.len() / 4 * 3 > MAX_SEALED {
        return Err("too_large");
    }
    Ok((sealed, cameras))
}

/// Seals the configuration and leaves it with Camstead cloud
/// (`PUT /v1/homes/backup`); records how it went.
pub async fn upload(s: &AppState) -> BackupSettings {
    let _turn = s.backups.turn.lock().await;
    let now = s.clock.now();
    let outcome: Result<(), &'static str> = async {
        // Turned off while it waited for its turn.
        let key = stored_key(&s.store).filter(|_| enabled(&s.store)).ok_or("not_enabled")?;
        if !s.homes.available() {
            return Err("cloud_unreachable");
        }
        if s.homes.link().is_none() {
            return Err("not_linked");
        }
        let (sealed, cameras) = sealed_now(s, &key)?;
        let body = json!({ "keyId": key_id(&key), "hubName": s.hub_name(), "cameras": cameras, "sealed": sealed });
        match s.homes.call(reqwest::Method::PUT, "/v1/homes/backup", Some(&body)).await {
            Ok((status, _)) if status < 300 => Ok(()),
            Ok((403, _)) => Err("plan_required"),
            Ok((409, _)) => Err("not_linked"),
            Ok((413, _)) => Err("too_large"),
            Ok((status, _)) => {
                warn!(status, "backup: Camstead cloud answered");
                Err("cloud_unreachable")
            }
            Err(e) => {
                info!("backup: {e}");
                Err("cloud_unreachable")
            }
        }
    }
    .await;
    match outcome {
        Ok(()) => {
            info!("hub backed up to Camstead cloud");
            let _ = s.store.set_meta(LAST_AT_META, &camstead_core::time::format(&now));
            let _ = s.store.delete_meta(LAST_ERROR_META);
            *s.backups.last_try.lock().expect("poisoned") = Some((now, None));
        }
        Err(error) => {
            info!(error, "hub backup didn't go through");
            let _ = s.store.set_meta(LAST_ERROR_META, error);
            *s.backups.last_try.lock().expect("poisoned") = Some((now, Some(error.to_string())));
        }
    }
    settings(s)
}

/// The plan or the link changed: a backup the cloud last refused for lack of
/// one is tried now, not a day later.
pub async fn retry_refused(s: &AppState) {
    let refused = s.store.meta(LAST_ERROR_META).ok().flatten();
    if enabled(&s.store) && matches!(refused.as_deref(), Some("plan_required" | "not_linked")) {
        upload(s).await;
    }
}

/// Every hour: a backup when one is due.
pub fn spawn(state: AppState) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(3600));
        loop {
            tick.tick().await;
            if !enabled(&state.store) || stored_key(&state.store).is_none() {
                continue;
            }
            let last_ok = parse_ts(state.store.meta(LAST_AT_META).ok().flatten());
            let last_try = state.backups.last_try.lock().expect("poisoned").clone();
            if due(last_ok, last_try, state.clock.now()) {
                upload(&state).await;
            }
        }
    });
}

// ---------------------------------------------------------------- routes

/// `GET /v1/hub/backup` (owner).
pub async fn get_backup(State(s): State<AppState>, auth: Authed) -> ApiResult<Json<BackupSettings>> {
    auth.owner()?;
    Ok(Json(settings(&s)))
}

/// `PUT /v1/hub/backup` (owner): on or off, and the key. Turning it on
/// answers after the first upload.
pub async fn put_backup(State(s): State<AppState>, auth: Authed, Body(req): Body<BackupRequest>) -> ApiResult<Json<BackupSettings>> {
    auth.owner()?;
    if !s.homes.available() {
        return Err(ApiError::conflict("locked", "the hub runs with --no-cloud"));
    }
    if let Some(raw) = &req.key {
        let key = decode_key(raw).ok_or_else(|| ApiError::bad_request("key is 32 bytes, base64url"))?;
        s.store.set_meta(KEY_META, &URL_SAFE_NO_PAD.encode(key))?;
    }
    if req.enabled && stored_key(&s.store).is_none() {
        return Err(ApiError::bad_request("turning backups on needs a key"));
    }
    s.store.set_meta(ENABLED_META, if req.enabled { "1" } else { "0" })?;
    info!(by = %auth.0.name, enabled = req.enabled, "hub backups changed");
    if req.enabled {
        return Ok(Json(upload(&s).await));
    }
    // An upload on its way ends first: once this answers, the app may delete
    // the cloud's copy and nothing puts it back.
    drop(s.backups.turn.lock().await);
    Ok(Json(settings(&s)))
}

/// `POST /v1/hub/backup/now` (owner).
pub async fn backup_now(State(s): State<AppState>, auth: Authed) -> ApiResult<Json<BackupSettings>> {
    auth.owner()?;
    if !enabled(&s.store) || stored_key(&s.store).is_none() {
        return Err(ApiError::conflict("backup_off", "turn backups on first"));
    }
    Ok(Json(upload(&s).await))
}

fn bad_backup(why: &str) -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, "bad_backup", why.to_string())
}

/// The phone that restores, as the restored hub's owner.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StagedDevice {
    pub id: String,
    pub name: String,
    pub platform: Platform,
    pub public_key: Option<String>,
    pub token_hash: String,
}

/// A restore waiting for the restart (`STAGED_FILE`, 0600).
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StagedRestore {
    pub backup: HubBackup,
    pub device: StagedDevice,
    /// The backup key, so the restored hub keeps backing up.
    pub key: String,
}

/// The public key and certificate fingerprint of a backup's identity.
fn identity_of(backup: &HubBackup) -> Option<(String, String)> {
    use rustls::pki_types::CertificateDer;
    use rustls::pki_types::pem::PemObject;
    let pkcs8 = URL_SAFE_NO_PAD.decode(&backup.identity.key).ok()?;
    let key = Ed25519KeyPair::from_pkcs8(&pkcs8).ok()?;
    let der = CertificateDer::from_pem_slice(backup.identity.cert_pem.as_bytes()).ok()?;
    Some((
        URL_SAFE_NO_PAD.encode(key.public_key().as_ref()),
        URL_SAFE_NO_PAD.encode(Sha256::digest(der.as_ref())),
    ))
}

/// `POST /v1/hub/restore` (owner, a hub with no cameras).
pub async fn restore(State(s): State<AppState>, auth: Authed, Body(req): Body<RestoreRequest>) -> ApiResult<Json<RestoreResponse>> {
    auth.owner()?;
    if !s.backups.can_restart {
        return Err(ApiError::conflict("unsupported", "this hub can't restore a backup"));
    }
    if s.cameras.count() > 0 || !s.store.cameras()?.is_empty() {
        return Err(ApiError::conflict("not_fresh", "restore onto a hub with no cameras"));
    }
    let key = decode_key(&req.key).ok_or_else(|| bad_backup("the key is 32 bytes, base64url"))?;
    let plain = open(&key, &req.hub_id, &req.sealed).ok_or_else(|| bad_backup("the backup doesn't open with this key"))?;
    let backup: HubBackup = serde_json::from_slice(&plain).map_err(|_| bad_backup("not a hub backup"))?;
    if backup.v != 1 {
        return Err(bad_backup("a backup from a newer hub"));
    }
    if backup.hub_id != req.hub_id {
        return Err(bad_backup("the backup is another hub's"));
    }
    let (public_key, fingerprint) = identity_of(&backup).ok_or_else(|| bad_backup("the backup's identity is damaged"))?;
    let token = crate::pairing::random_secret();
    let device = StagedDevice {
        id: camstead_core::ids::new_id(),
        name: auth.0.name.clone(),
        platform: auth.0.platform,
        public_key: auth.0.public_key.clone(),
        token_hash: crate::pairing::hash_secret(&token),
    };
    let staged = StagedRestore {
        backup: backup.clone(),
        device: device.clone(),
        key: URL_SAFE_NO_PAD.encode(key),
    };
    let raw = serde_json::to_vec(&staged).map_err(ApiError::internal)?;
    crate::identity::write_private(&s.data_dir.join(STAGED_FILE), &raw).map_err(ApiError::internal)?;
    let mode = backup
        .rows("mode")
        .first()
        .and_then(|r| r["mode"].as_str())
        .and_then(|m| match m {
            "away" => Some(ModeKind::Away),
            "home" => Some(ModeKind::Home),
            _ => None,
        })
        .unwrap_or(ModeKind::Home);
    let hub = Hub {
        id: backup.hub_id.clone(),
        name: backup.meta("hub_name").unwrap_or_else(|| "Home".into()),
        version: crate::state::VERSION.to_string(),
        time: s.clock.now(),
        camera_count: backup.rows("cameras").len() as u32,
        mode,
        public_key,
        lan_addresses: s.reach.lan_addresses(),
        vpn_addresses: s.reach.vpn_addresses(),
        helper_url: s.reach.helper_url(),
    };
    info!(by = %auth.0.name, from = %camstead_core::time::format(&backup.created_at), "restoring a backup; restarting");
    // Answer first, then restart.
    let state = s.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        state.backups.restart.request();
    });
    Ok(Json(RestoreResponse {
        device_id: device.id,
        token,
        role: Role::Owner,
        hub,
        cert_fingerprint: fingerprint,
    }))
}

/// Puts a staged restore in place before the hub opens: the configuration,
/// the identity files, the restoring phone as owner (whoever was owner
/// becomes admin) and the backup key. The staged file is gone afterwards,
/// whatever happens; a restore that fails leaves the fresh hub as it was.
pub fn apply_staged(data_dir: &Path, store: &Store, now: DateTime<Utc>) -> Option<StagedRestore> {
    let path = data_dir.join(STAGED_FILE);
    let raw = std::fs::read(&path).ok()?;
    if let Err(e) = std::fs::remove_file(&path) {
        error!("removing the staged restore: {e}");
    }
    let staged: StagedRestore = match serde_json::from_slice(&raw) {
        Ok(s) => s,
        Err(e) => {
            error!("the staged restore can't be read: {e}");
            return None;
        }
    };
    let applied = (|| -> anyhow::Result<()> {
        let pkcs8 = URL_SAFE_NO_PAD.decode(&staged.backup.identity.key)?;
        Ed25519KeyPair::from_pkcs8(&pkcs8).map_err(|e| anyhow::anyhow!("identity key: {e}"))?;
        store.import_tables(CONFIG_TABLES, &staged.backup.tables)?;
        crate::identity::write_private(&data_dir.join("identity.pk8"), &pkcs8)?;
        let tls = data_dir.join("tls");
        std::fs::create_dir_all(&tls)?;
        std::fs::write(tls.join("cert.pem"), staged.backup.identity.cert_pem.as_bytes())?;
        crate::identity::write_private(&tls.join("key.pem"), staged.backup.identity.key_pem.as_bytes())?;

        let d = &staged.device;
        let dev = DeviceRecord {
            id: d.id.clone(),
            name: d.name.clone(),
            platform: d.platform,
            role: Role::Owner,
            public_key: d.public_key.clone(),
            push: None,
            paired_at: now,
            last_seen_at: Some(now),
            scope: Scope::everything(),
            guest: None,
            notifications: Default::default(),
            permissions: Default::default(),
            camera_permissions: Default::default(),
        };
        store.rejoin_owner(&dev, &d.token_hash)?;
        store.set_meta(KEY_META, &staged.key)?;
        store.set_meta(ENABLED_META, "1")?;
        Ok(())
    })();
    match applied {
        Ok(()) => {
            info!(hub = %staged.backup.hub_id, "backup restored");
            Some(staged)
        }
        Err(e) => {
            error!("restoring the backup failed; the hub stays as it was: {e}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn vector() -> Value {
        serde_json::from_str(include_str!("../../../../contracts/fixtures/homes/backup_vector.json")).unwrap()
    }

    #[test]
    fn the_contract_vector_derives_and_opens() {
        let v = vector();
        let secret = recovery_secret(v["recoveryCode"].as_str().unwrap()).unwrap();
        assert_eq!(URL_SAFE_NO_PAD.encode(secret), v["secret"]);
        let hub = v["hubId"].as_str().unwrap();
        let key = backup_key(&secret, hub);
        assert_eq!(URL_SAFE_NO_PAD.encode(key), v["key"]);
        assert_eq!(key_id(&key), v["keyId"]);
        let plain = open(&key, hub, v["sealed"].as_str().unwrap()).unwrap();
        assert_eq!(String::from_utf8(plain).unwrap(), v["plaintext"]);
        // Wrong hub, wrong key, a changed byte: nothing.
        assert!(open(&key, "0192a8f0-0000-7000-8000-000000000002", v["sealed"].as_str().unwrap()).is_none());
        assert!(open(&backup_key(&[0u8; 20], hub), hub, v["sealed"].as_str().unwrap()).is_none());
        let mut raw = URL_SAFE_NO_PAD.decode(v["sealed"].as_str().unwrap()).unwrap();
        raw[20] ^= 1;
        assert!(open(&key, hub, &URL_SAFE_NO_PAD.encode(raw)).is_none());
    }

    #[test]
    fn seal_and_open_round_trip() {
        let key = backup_key(b"0123456789abcdefghij", "hub-1");
        let sealed = seal(&key, "hub-1", b"{\"v\":1}").unwrap();
        assert_eq!(open(&key, "hub-1", &sealed).unwrap(), b"{\"v\":1}");
        assert_ne!(seal(&key, "hub-1", b"{\"v\":1}").unwrap(), sealed, "a fresh nonce each time");
        assert!(open(&key, "hub-2", &sealed).is_none(), "the hub id is bound in");
    }

    #[test]
    fn recovery_codes_read_loosely() {
        let v = vector();
        let code = v["recoveryCode"].as_str().unwrap();
        let secret = recovery_secret(code).unwrap();
        let loose = code.replace('-', " ").to_lowercase();
        assert_eq!(recovery_secret(&loose), Some(secret));
        // O for 0, I and L for 1.
        let zeros = "0000-0000-0000-0000-0000-0000-0000-0001";
        assert_eq!(recovery_secret(zeros), recovery_secret("OOOO OOOO OOOO OOOO OOOO OOOO OOOO OOOL"));
        assert_eq!(recovery_secret(zeros).unwrap()[19], 1);
        assert_eq!(recovery_secret("ZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZ"), Some([0xff; 20]));
        assert_eq!(recovery_secret("0000"), None, "too short");
        assert_eq!(
            recovery_secret("UUUU-0000-0000-0000-0000-0000-0000-0000"),
            None,
            "U isn't Crockford"
        );
    }

    #[test]
    fn backups_are_due_a_day_after_the_last_good_one() {
        let t = |s: &str| DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc);
        // US clocks spring forward at 2026-03-08 07:00Z: a day is still 24 h.
        let ok = t("2026-03-07T22:30:00Z");
        assert!(due(None, None, ok));
        assert!(!due(Some(ok), Some((ok, None)), t("2026-03-08T22:29:59Z")));
        assert!(due(Some(ok), Some((ok, None)), t("2026-03-08T22:30:00Z")));
        // After the cloud didn't answer: an hour; after a refusal: a day.
        let failed = t("2026-03-08T23:00:00Z");
        let unreachable = Some((failed, Some("cloud_unreachable".to_string())));
        assert!(!due(Some(ok), unreachable.clone(), t("2026-03-08T23:59:59Z")));
        assert!(due(Some(ok), unreachable, t("2026-03-09T00:00:00Z")), "across midnight");
        let refused = Some((failed, Some("plan_required".to_string())));
        assert!(!due(Some(ok), refused.clone(), t("2026-03-09T22:59:59Z")));
        assert!(due(Some(ok), refused, t("2026-03-09T23:00:00Z")));
    }
}
