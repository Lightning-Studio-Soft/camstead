//! The hub's SQLite database. Small and local: one connection behind a mutex.
//!
//! Secrets: camera passwords are stored here (the hub must log in to the
//! cameras); the file is created owner-only ([`private`]: 0600, or the hub's
//! user alone on Windows) and never leaves the hub. Device tokens
//! and pairing codes are stored only as SHA-256 hashes. Opened with the
//! phone's key ("Phone only", [`Store::open_with`]), every secret is sealed
//! with it (`sealed.rs`, ADR 0044).

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Mutex;

// Owner-only files: 0600, or an access list with only the hub's user on Windows.
mod event_ai;
pub mod private;
pub use event_ai::SearchRow;
mod sealed;
pub use sealed::SecretsKey;
use sealed::{DataKey, Place, Sealer};

use camstead_core::api::{
    AuditEntry, CameraPermissions, Detection, Group, GuestAccess, ModeKind, NotificationSettings, PairRequestState, Permissions, Platform,
    PushRegistration, Role, Scope, StreamId,
};
use camstead_core::local_ai::AiDescribe;
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, params};

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS cameras (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    brand TEXT NOT NULL,
    host TEXT NOT NULL,
    username TEXT NOT NULL,
    password TEXT NOT NULL,
    https_port INTEGER NOT NULL,
    rtsp_port INTEGER NOT NULL,
    info_json TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS devices (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    platform TEXT NOT NULL,
    role TEXT NOT NULL,
    token_hash TEXT NOT NULL UNIQUE,
    public_key TEXT,
    push_json TEXT,
    paired_at TEXT NOT NULL,
    last_seen_at TEXT
);
-- The activity log: who did what (AuditEntry as JSON), newest by id.
CREATE TABLE IF NOT EXISTS audit (
    id TEXT PRIMARY KEY,
    at TEXT NOT NULL,
    entry TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS presence (
    device_id TEXT PRIMARY KEY REFERENCES devices(id) ON DELETE CASCADE,
    home INTEGER NOT NULL,
    at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS pairing_codes (
    code_hash TEXT PRIMARY KEY,
    created_by TEXT,
    expires_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS events (
    id TEXT PRIMARY KEY,
    camera_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    started_at TEXT NOT NULL,
    ended_at TEXT,
    has_snapshot INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS events_by_camera ON events(camera_id, id);
-- What the hub's local AI found in an event's picture (ADR 0113).
CREATE TABLE IF NOT EXISTS event_ai (
    event_id TEXT PRIMARY KEY,
    by_hub INTEGER NOT NULL DEFAULT 0,
    labels TEXT,
    boxes TEXT,
    caption TEXT,
    model TEXT,
    embedding BLOB
);
CREATE TABLE IF NOT EXISTS clips (
    id TEXT PRIMARY KEY,
    camera_id TEXT NOT NULL,
    started_at TEXT NOT NULL,
    duration_ms INTEGER NOT NULL DEFAULT 0,
    size_bytes INTEGER NOT NULL DEFAULT 0,
    kinds TEXT NOT NULL DEFAULT '',
    kept INTEGER NOT NULL DEFAULT 0,
    title TEXT,
    recording INTEGER NOT NULL DEFAULT 1,
    thumbnail_event_id TEXT
);
CREATE INDEX IF NOT EXISTS clips_by_camera ON clips(camera_id, id);
-- A camera's day on the timeline (continuous segments, ADR 0036).
CREATE INDEX IF NOT EXISTS clips_by_camera_start ON clips(camera_id, started_at);
-- Continuous video the hub wanted and didn't get (recording to the hub,
-- ADR 0036): the camera sent nothing, privacy mode, a full disk.
CREATE TABLE IF NOT EXISTS recording_gaps (
    id TEXT PRIMARY KEY,
    camera_id TEXT NOT NULL,
    started_at TEXT NOT NULL,
    ended_at TEXT NOT NULL,
    reason TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS recording_gaps_by_camera ON recording_gaps(camera_id, started_at);
-- Where finished clips were copied (a NAS folder or a bucket). Targets stay
-- while a copy is on them, with their credentials (like camera passwords).
CREATE TABLE IF NOT EXISTS clip_targets (
    id TEXT PRIMARY KEY,
    -- Where it is, without credentials: one row per place.
    place TEXT NOT NULL UNIQUE,
    config TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS clip_copies (
    clip_id TEXT PRIMARY KEY REFERENCES clips(id) ON DELETE CASCADE,
    target_id TEXT NOT NULL REFERENCES clip_targets(id),
    copied_at TEXT NOT NULL,
    on_hub INTEGER NOT NULL DEFAULT 1
);
-- Copies of deleted clips, waiting to be removed from their target. Every
-- way a clip goes (deleted, expired, its event or camera removed) passes here.
CREATE TABLE IF NOT EXISTS copy_deletions (
    clip_id TEXT PRIMARY KEY,
    target_id TEXT NOT NULL,
    camera_id TEXT NOT NULL,
    started_at TEXT NOT NULL
);
CREATE TRIGGER IF NOT EXISTS clip_copy_deletion BEFORE DELETE ON clips
BEGIN
    INSERT OR REPLACE INTO copy_deletions(clip_id, target_id, camera_id, started_at)
    SELECT c.clip_id, c.target_id, OLD.camera_id, OLD.started_at FROM clip_copies c WHERE c.clip_id = OLD.id;
END;
CREATE TABLE IF NOT EXISTS mode (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    mode TEXT NOT NULL,
    since TEXT NOT NULL,
    changed_by TEXT
);
-- Camera groups (ADR 0009): named sets of cameras, in the owner's order.
CREATE TABLE IF NOT EXISTS groups (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    position INTEGER NOT NULL,
    created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS group_cameras (
    group_id TEXT NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    camera_id TEXT NOT NULL REFERENCES cameras(id) ON DELETE CASCADE,
    PRIMARY KEY (group_id, camera_id)
);
CREATE INDEX IF NOT EXISTS group_cameras_by_camera ON group_cameras(camera_id);
-- Automations ("when this, do that", ADR 0038): each rule as JSON
-- (webhook secrets in it, like camera passwords), in the owner's order,
-- and its last run.
CREATE TABLE IF NOT EXISTS automations (
    id TEXT PRIMARY KEY,
    position INTEGER NOT NULL,
    rule TEXT NOT NULL,
    last_run TEXT,
    created_at TEXT NOT NULL
);
-- Rejoin tokens already used (their `jti`), until they expire
-- (contracts/homes.md §2): a token works once.
CREATE TABLE IF NOT EXISTS used_tokens (
    jti TEXT PRIMARY KEY,
    expires_at TEXT NOT NULL
);
-- Access requests (ADR 0107): a phone scanned the console code of a hub
-- that has an owner, and waits for an owner or admin. Pending until
-- `expires_at`; answered and expired ones stay a day for the asking phone
-- to read. One per device key. Never in a backup (not a CONFIG_TABLE).
CREATE TABLE IF NOT EXISTS pair_requests (
    id TEXT PRIMARY KEY,
    token_hash TEXT NOT NULL UNIQUE,
    public_key TEXT NOT NULL,
    device_name TEXT NOT NULL,
    platform TEXT NOT NULL,
    away INTEGER NOT NULL DEFAULT 0,
    requested_at TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    state TEXT NOT NULL,
    closed_at TEXT,
    role TEXT,
    device_id TEXT
);
"#;

/// The tables a hub backup carries (`contracts/homes.md` §4): its
/// configuration, not its history (events, clips, the activity log).
pub const CONFIG_TABLES: &[&str] = &[
    "meta",
    "cameras",
    "devices",
    "groups",
    "group_cameras",
    "mode",
    "clip_targets",
    "automations",
];

/// Rows of a table as JSON objects, column name → value.
pub type Rows = Vec<serde_json::Map<String, serde_json::Value>>;

/// Columns added after the first release: (table, column, declaration).
/// Older databases get them on open; NULL keeps the old meaning.
const ADDED_COLUMNS: &[(&str, &str, &str)] = &[
    ("events", "clip_id", "TEXT"),
    // NULL: every camera.
    ("devices", "scope_json", "TEXT"),
    // NULL: not a guest.
    ("devices", "guest_json", "TEXT"),
    // NULL: every alert.
    ("devices", "notifications_json", "TEXT"),
    // NULL: nobody's account (ADR 0126).
    ("devices", "account_id", "TEXT"),
    // NULL: a console code (owner on a fresh hub, else a member who sees everything).
    ("pairing_codes", "role", "TEXT"),
    ("pairing_codes", "scope_json", "TEXT"),
    ("pairing_codes", "guest_json", "TEXT"),
    // NULL: a clip from before manual recordings were marked; one with no
    // kinds and no event picture was recorded with Record.
    ("clips", "manual", "INTEGER"),
    // NULL: an event clip or a manual recording; `main`/`sub`: a minute of
    // continuous video from that stream (ADR 0036).
    ("clips", "segment", "TEXT"),
    // NULL or 0: not a time lapse (ADR 0039).
    ("clips", "timelapse", "INTEGER"),
    // NULL: none. A new camera password the hub is setting ("Secure this
    // camera", 2026-10-17): kept until the camera is known to take it, so a
    // crash in between loses neither (crate camstead-hub, admin.rs).
    ("cameras", "pending_password", "TEXT"),
    // ---- share device v2 (2026-10-17, ADR 0042)
    // NULL: live view and history both (every device before it).
    ("devices", "permissions_json", "TEXT"),
    ("pairing_codes", "permissions_json", "TEXT"),
    // ---- secrets sealed with the phone's key (2026-10-17, ADR 0044)
    // NULL or 0: the hub has the camera's password. 1: it was sealed with a
    // key that's gone; the owner gives it again (`set_camera_password`).
    ("cameras", "password_lost", "INTEGER"),
    // ---- Tapo (2026-10-21, ADR 0059)
    // NULL: none. The owner's password with the camera's maker, which the
    // camera checks on the home network (TP-Link's for Tapo), sealed like
    // the camera's password and lost with it.
    ("cameras", "cloud_password", "TEXT"),
    // ---- access requests (2026-10-26, ADR 0107)
    // NULL: none. How many access requests a console code started (it
    // stays valid for a few, `insert_pair_request`).
    ("pairing_codes", "requests", "INTEGER"),
    // ---- hub zones (2026-12-04, ADR 0112)
    // NULL: never set (motion zones off, no privacy zones). JSON of
    // `camstead_core::hub_zones::ZonesConfig`.
    ("cameras", "hub_zones", "TEXT"),
    // ---- sound alerts heard by the hub (2026-12-04, ADR 0117)
    // NULL: off. The camera's choices as JSON (`SoundChoices`).
    ("cameras", "sound_json", "TEXT"),
    // ---- the local AI per camera (2026-12-05, ADR 0113)
    // NULL or 0: the hub's AI looks at the camera; 1: the owner turned it off.
    ("cameras", "ai_off", "INTEGER"),
    // ---- what Cloud AI describes per camera (2026-12-15, ADR 0123)
    // NULL: everything. `AiDescribe` by name.
    ("cameras", "ai_describe", "TEXT"),
];

/// `meta` keys whose values are secrets, sealed with the phone's key: the
/// hub's SMTP login (`mail.rs`), the clip copies' NAS or bucket login
/// (`archive.rs`), the cloud alert channels' addresses and keys
/// (`cloud_alerts.rs`), the backup, alert history and cloud recording keys.
/// camstead-hub's `secret_meta_keys_are_sealed` test keeps it in step.
pub const SECRET_META: &[&str] = &[
    "hub_email",
    "storage_target",
    "cloud_alerts",
    "backup_key",
    "history_key",
    "recording_key",
];

/// The store's own `meta` rows (`store_…`): never in a backup, never
/// replaced by a restore.
const OWN_META: &str = "store_";
/// The data key, wrapped with the phone's key.
const DATA_KEY_META: &str = "store_secrets_dek";
/// Set by the step that sealed plain values, cleared once the file was
/// rewritten without them (a crash in between scrubs at the next open).
const SCRUB_META: &str = "store_scrub_pending";

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("stored data is invalid: {0}")]
    Corrupt(String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    /// The database's secrets are sealed with a phone's key, and it was
    /// opened without one.
    #[error("this database's secrets are sealed: it opens with its phone's key")]
    NeedsKey,
}

pub type Result<T> = std::result::Result<T, StoreError>;

/// What opening the store did with its secrets ([`Store::open_with`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sealing {
    /// No key: plain values, as on a home hub.
    Plain,
    /// Opened with the key its secrets are sealed with.
    Sealed,
    /// The first open with a key: this many plain secrets were sealed, and
    /// the file rewritten without them.
    Migrated { secrets: usize },
    /// Sealed with another key that's gone (a phone restored without its
    /// Keychain item): what was sealed with it can't be read, so it was
    /// dropped and the new key seals from now on.
    KeyLost(KeyLoss),
}

/// What a lost key took with it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyLoss {
    /// Cameras whose password the owner gives again (`password_lost`).
    pub cameras: usize,
    /// Automations removed (their rule, webhook secrets in it, was sealed).
    pub automations: usize,
    /// Secret settings forgotten ([`SECRET_META`]; clip targets' logins).
    pub settings: usize,
}

/// A camera row, including what the hub needs to reconnect.
#[derive(Clone, PartialEq)]
pub struct CameraRecord {
    pub id: String,
    pub name: String,
    pub brand: String,
    pub host: String,
    pub username: String,
    pub password: String,
    pub https_port: u16,
    pub rtsp_port: u16,
    /// Driver-specific details (model, firmware, capabilities, streams) as JSON.
    pub info_json: String,
    pub created_at: DateTime<Utc>,
    /// The password was sealed with a key that's gone ([`Sealing::KeyLost`]):
    /// `password` is empty, and the hub doesn't log in until it's given
    /// again. Ignored by `insert_camera`.
    pub password_lost: bool,
    /// The owner's password with the camera's maker, which the camera
    /// checks on the home network (Tapo's TP-Link password, ADR 0059):
    /// sealed like `password`, lost with it.
    pub cloud_password: Option<String>,
}

impl std::fmt::Debug for CameraRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CameraRecord")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("host", &self.host)
            .field("password", &"<redacted>")
            .field("password_lost", &self.password_lost)
            .field("cloud_password", &self.cloud_password.as_ref().map(|_| "<redacted>"))
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeviceRecord {
    pub id: String,
    pub name: String,
    pub platform: Platform,
    pub role: Role,
    pub public_key: Option<String>,
    pub push: Option<PushRegistration>,
    pub paired_at: DateTime<Utc>,
    pub last_seen_at: Option<DateTime<Utc>>,
    /// Which cameras the role applies to (owners and admins: everything).
    pub scope: Scope,
    /// Guests only: the end date and set hours.
    pub guest: Option<GuestAccess>,
    /// What it hears about (default: every alert).
    pub notifications: NotificationSettings,
    /// Live view and history (ADR 0042; owners and admins: both, whatever
    /// is stored).
    pub permissions: Permissions,
    /// Per camera (ADR 0046): cameras that differ from `permissions`
    /// (owners and admins: none, whatever is stored).
    pub camera_permissions: CameraPermissions,
}

/// What a pairing code gives the device that uses it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CodeGrant {
    /// None: a console code (owner on a fresh hub, else a member who sees
    /// every camera).
    pub role: Option<Role>,
    pub scope: Scope,
    pub guest: Option<GuestAccess>,
    /// Live view and history (ADR 0042).
    pub permissions: Permissions,
    /// Per camera (ADR 0046).
    pub camera_permissions: CameraPermissions,
}

/// An access request (ADR 0107), as stored.
#[derive(Debug, Clone, PartialEq)]
pub struct PairRequestRecord {
    pub id: String,
    /// The asking phone's Ed25519 key: one request per key, and the key
    /// that signs its `pairStatus` through the rendezvous.
    pub public_key: String,
    pub device_name: String,
    pub platform: Platform,
    /// Asked through the rendezvous.
    pub away: bool,
    pub requested_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    /// As stored: a pending request past `expires_at` is expired whatever
    /// this says ([`PairRequestRecord::state_at`]).
    pub state: PairRequestState,
    pub closed_at: Option<DateTime<Utc>>,
    /// Approved: the role given and the new device.
    pub role: Option<Role>,
    pub device_id: Option<String>,
}

impl PairRequestRecord {
    /// Where it stands at `now`.
    pub fn state_at(&self, now: &DateTime<Utc>) -> PairRequestState {
        match self.state {
            PairRequestState::Pending if self.expires_at <= *now => PairRequestState::Expired,
            s => s,
        }
    }
}

/// What starting an access request did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairRequestStart {
    /// Stored; the pending requests it replaced (same key or token).
    Started { replaced: Vec<String> },
    /// The code is unknown, expired, not a console code, or has started
    /// all the requests it may.
    CodeInvalid,
    /// Too many requests are pending already.
    TooMany,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EventRecord {
    pub id: String,
    pub camera_id: String,
    pub kind: Detection,
    pub started_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
    pub has_snapshot: bool,
    /// The clip this event is in (events that happen together share one).
    pub clip_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModeRecord {
    pub mode: ModeKind,
    pub since: DateTime<Utc>,
    pub changed_by: Option<String>,
}

pub struct Store {
    conn: Mutex<Connection>,
    /// Opened with the phone's key: seals and opens the secrets.
    sealer: Option<Sealer>,
    sealing: Sealing,
}

/// id, public_key, device_name, platform, away, requested_at, expires_at,
/// state, closed_at, role, device_id.
type PairRequestRow = (
    String,
    String,
    String,
    String,
    i64,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
);

type DeviceRow = (
    String,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);
type EventRow = (String, String, String, String, Option<String>, bool, Option<String>);

fn code_grant(role: Option<String>, scope: Option<String>, guest: Option<String>, permissions: Option<String>) -> Result<CodeGrant> {
    let (permissions, camera_permissions) = parse_permissions(permissions)?;
    Ok(CodeGrant {
        role: role
            .map(|r| Role::parse(&r).ok_or_else(|| StoreError::Corrupt(format!("role {r}"))))
            .transpose()?,
        scope: parse_scope(scope)?,
        guest: parse_guest(guest)?,
        permissions,
        camera_permissions,
    })
}

fn insert_device_in(c: &Connection, dev: &DeviceRecord, token_hash: &str) -> Result<()> {
    let (scope, guest) = (scope_json(&dev.scope)?, guest_json(dev.guest.as_ref())?);
    let permissions = permissions_json(&dev.permissions, &dev.camera_permissions)?;
    c.execute(
        "INSERT INTO devices(id, name, platform, role, token_hash, public_key, push_json, paired_at, last_seen_at, scope_json, guest_json, permissions_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, ?7, ?8, ?9, ?10, ?11)",
        params![
            dev.id,
            dev.name,
            dev.platform.as_str(),
            dev.role.as_str(),
            token_hash,
            dev.public_key,
            ts(&dev.paired_at),
            dev.last_seen_at.as_ref().map(ts),
            scope,
            guest,
            permissions
        ],
    )?;
    Ok(())
}

fn ts(t: &DateTime<Utc>) -> String {
    camstead_core::time::format(t)
}

fn parse_ts(s: &str) -> Result<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .map(|t| t.with_timezone(&Utc))
        .map_err(|e| StoreError::Corrupt(format!("timestamp {s}: {e}")))
}

fn parse_ts_opt(s: Option<String>) -> Result<Option<DateTime<Utc>>> {
    s.map(|s| parse_ts(&s)).transpose()
}

/// NULL for "every camera", so older rows and new ones read the same.
fn scope_json(scope: &Scope) -> Result<Option<String>> {
    if scope.all {
        return Ok(None);
    }
    serde_json::to_string(scope)
        .map(Some)
        .map_err(|e| StoreError::Corrupt(e.to_string()))
}

fn parse_scope(json: Option<String>) -> Result<Scope> {
    match json {
        None => Ok(Scope::everything()),
        Some(j) => serde_json::from_str(&j).map_err(|e| StoreError::Corrupt(format!("scope: {e}"))),
    }
}

fn guest_json(guest: Option<&GuestAccess>) -> Result<Option<String>> {
    guest
        .map(serde_json::to_string)
        .transpose()
        .map_err(|e| StoreError::Corrupt(e.to_string()))
}

fn parse_guest(json: Option<String>) -> Result<Option<GuestAccess>> {
    json.map(|j| serde_json::from_str(&j).map_err(|e| StoreError::Corrupt(format!("guest: {e}"))))
        .transpose()
}

/// `permissions_json`: the device's live view and history (ADR 0042) and,
/// since ADR 0046, the cameras that differ (`cameras`, left out when none;
/// a hub from before reads only the first two).
#[derive(serde::Serialize, serde::Deserialize)]
struct StoredPermissions {
    #[serde(flatten)]
    default: Permissions,
    #[serde(default, skip_serializing_if = "CameraPermissions::is_empty")]
    cameras: CameraPermissions,
}

/// NULL for both on every camera (ADR 0042), so older rows and full ones
/// read the same.
fn permissions_json(p: &Permissions, cameras: &CameraPermissions) -> Result<Option<String>> {
    if p.is_full() && cameras.is_empty() {
        return Ok(None);
    }
    let stored = StoredPermissions {
        default: *p,
        cameras: cameras.clone(),
    };
    serde_json::to_string(&stored)
        .map(Some)
        .map_err(|e| StoreError::Corrupt(e.to_string()))
}

fn parse_permissions(json: Option<String>) -> Result<(Permissions, CameraPermissions)> {
    match json {
        None => Ok((Permissions::FULL, CameraPermissions::default())),
        Some(j) => serde_json::from_str::<StoredPermissions>(&j)
            .map(|p| (p.default, p.cameras))
            .map_err(|e| StoreError::Corrupt(format!("permissions: {e}"))),
    }
}

/// NULL for the default (every alert).
fn notifications_json(n: &NotificationSettings) -> Result<Option<String>> {
    if *n == NotificationSettings::default() {
        return Ok(None);
    }
    serde_json::to_string(n).map(Some).map_err(|e| StoreError::Corrupt(e.to_string()))
}

fn parse_notifications(json: Option<String>) -> Result<NotificationSettings> {
    json.map(|j| serde_json::from_str(&j).map_err(|e| StoreError::Corrupt(format!("notifications: {e}"))))
        .transpose()
        .map(Option::unwrap_or_default)
}

/// ` AND camera_id IN (?n, …)` for a set of cameras, numbered after `args`.
fn camera_in(only: &[String], args: &mut Vec<String>) -> String {
    let mut marks = Vec::with_capacity(only.len());
    for id in only {
        args.push(id.clone());
        marks.push(format!("?{}", args.len()));
    }
    format!(" AND camera_id IN ({})", marks.join(", "))
}

impl Store {
    /// Open (or create) the database file with owner-only permissions, its
    /// secrets plain (a home hub). One sealed with a phone's key is refused
    /// ([`StoreError::NeedsKey`]).
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_with(path, None)
    }

    /// [`Self::open`], with the phone's key when there is one ("Phone only",
    /// ADR 0044): its secrets are sealed with it, plain ones from before
    /// on this first open ([`Sealing`] says what happened).
    pub fn open_with(path: &Path, key: Option<&SecretsKey>) -> Result<Self> {
        if !path.exists() {
            drop(private::create(path)?);
        }
        let conn = Connection::open(path)?;
        private::restrict(path)?;
        let store = Self::init(conn, key)?;
        // SQLite gives the WAL and its index the database's mode on Unix; on
        // Windows they'd get the folder's access list, and the WAL holds
        // the same rows. They're made again at every open.
        #[cfg(windows)]
        for side in ["-wal", "-shm"] {
            let mut file = path.as_os_str().to_owned();
            file.push(side);
            let file = std::path::PathBuf::from(file);
            if file.exists() {
                private::restrict(&file)?;
            }
        }
        Ok(store)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?, None)
    }

    pub fn open_in_memory_with(key: &SecretsKey) -> Result<Self> {
        Self::init(Connection::open_in_memory()?, Some(key))
    }

    fn init(conn: Connection, key: Option<&SecretsKey>) -> Result<Self> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        // Safe with WAL (no corruption on power loss, at most the last commits lost) and far fewer fsyncs.
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.execute_batch(SCHEMA)?;
        Self::migrate(&conn)?;
        let wrapped: Option<String> = conn
            .query_row("SELECT value FROM meta WHERE key = ?1", [DATA_KEY_META], |r| r.get(0))
            .optional()?;
        let (sealer, sealing) = match (key, wrapped) {
            (None, None) => (None, Sealing::Plain),
            (None, Some(_)) => return Err(StoreError::NeedsKey),
            (Some(key), wrapped) => {
                // Deleted rows are zeroed, so nothing plain stays behind.
                conn.pragma_update(None, "secure_delete", "ON")?;
                let (data_key, sealing) = match wrapped.map(|w| (DataKey::unwrap(key, &w), w)) {
                    None => {
                        let data_key = DataKey::generate();
                        let secrets = Self::seal_plain(&conn, key, &data_key)?;
                        (data_key, Sealing::Migrated { secrets })
                    }
                    Some((Some(data_key), _)) => (data_key, Sealing::Sealed),
                    Some((None, _)) => {
                        let data_key = DataKey::generate();
                        let loss = Self::rekey(&conn, key, &data_key)?;
                        (data_key, Sealing::KeyLost(loss))
                    }
                };
                Self::scrub_if_pending(&conn)?;
                (Some(data_key.sealer()), sealing)
            }
        };
        Ok(Self {
            conn: Mutex::new(conn),
            sealer,
            sealing,
        })
    }

    /// What opening did with the secrets.
    pub fn sealing(&self) -> &Sealing {
        &self.sealing
    }

    /// Its secrets are sealed with the phone's key.
    pub fn is_sealed(&self) -> bool {
        self.sealer.is_some()
    }

    /// The first open with a key: every plain secret sealed with a new data
    /// key, in one transaction (a crash before the commit leaves them all
    /// plain, and the next start does it again), then the file rewritten
    /// without the old values ([`Self::scrub_if_pending`]).
    fn seal_plain(conn: &Connection, key: &SecretsKey, data_key: &DataKey) -> Result<usize> {
        let s = data_key.sealer();
        let tx = conn.unchecked_transaction()?;
        let mut n = 0;
        let cams: Vec<(String, String, Option<String>)> = tx
            .prepare("SELECT id, password, pending_password FROM cameras")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (id, password, pending) in cams {
            let place = Place::CameraPassword(&id);
            n += 1 + usize::from(pending.is_some());
            tx.execute(
                "UPDATE cameras SET password = ?2, pending_password = ?3 WHERE id = ?1",
                params![id, s.seal(place, &password), pending.map(|p| s.seal(place, &p))],
            )?;
        }
        let clouds: Vec<(String, String)> = tx
            .prepare("SELECT id, cloud_password FROM cameras WHERE cloud_password IS NOT NULL")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (id, cloud) in clouds {
            n += 1;
            tx.execute(
                "UPDATE cameras SET cloud_password = ?2 WHERE id = ?1",
                params![id, s.seal(Place::CameraCloudPassword(&id), &cloud)],
            )?;
        }
        let rules: Vec<(String, String)> = tx
            .prepare("SELECT id, rule FROM automations")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (id, rule) in rules {
            n += 1;
            tx.execute(
                "UPDATE automations SET rule = ?2 WHERE id = ?1",
                params![id, s.seal(Place::Automation(&id), &rule)],
            )?;
        }
        let targets: Vec<(String, String, String)> = tx
            .prepare("SELECT id, place, config FROM clip_targets")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (id, place, config) in targets {
            n += 1;
            tx.execute(
                "UPDATE clip_targets SET config = ?2 WHERE id = ?1",
                params![id, s.seal(Place::ClipTarget(&place), &config)],
            )?;
        }
        for key in SECRET_META {
            let value: Option<String> = tx
                .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
                .optional()?;
            if let Some(v) = value {
                n += 1;
                tx.execute(
                    "UPDATE meta SET value = ?2 WHERE key = ?1",
                    params![key, s.seal(Place::Meta(key), &v)],
                )?;
            }
        }
        #[cfg(test)]
        if tests::FAIL_SEALING.with(|f| f.get()) {
            // A crash before the commit: the transaction rolls back.
            return Err(StoreError::Corrupt("stopped while sealing (test)".into()));
        }
        Self::upsert_meta(&tx, DATA_KEY_META, &data_key.wrap(key))?;
        Self::upsert_meta(&tx, SCRUB_META, "1")?;
        tx.commit()?;
        Ok(n)
    }

    /// The key it was sealed with is gone: what it sealed can't be read, so
    /// it's dropped in one transaction (cameras keep everything but their
    /// password, marked lost), and a new data key, wrapped with the new
    /// key, seals from now on.
    fn rekey(conn: &Connection, key: &SecretsKey, data_key: &DataKey) -> Result<KeyLoss> {
        let s = data_key.sealer();
        let tx = conn.unchecked_transaction()?;
        let ids: Vec<String> = tx
            .prepare("SELECT id FROM cameras")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for id in &ids {
            tx.execute(
                "UPDATE cameras SET password = ?2, pending_password = NULL, password_lost = 1, cloud_password = NULL WHERE id = ?1",
                params![id, s.seal(Place::CameraPassword(id), "")],
            )?;
        }
        let automations = tx.execute("DELETE FROM automations", [])?;
        let places: Vec<String> = tx
            .prepare("SELECT place FROM clip_targets")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for place in &places {
            tx.execute(
                "UPDATE clip_targets SET config = ?2 WHERE place = ?1",
                params![place, s.seal(Place::ClipTarget(place), "")],
            )?;
        }
        let mut settings = places.len();
        for k in SECRET_META {
            settings += tx.execute("DELETE FROM meta WHERE key = ?1", [k])?;
        }
        Self::upsert_meta(&tx, DATA_KEY_META, &data_key.wrap(key))?;
        Self::upsert_meta(&tx, SCRUB_META, "1")?;
        tx.commit()?;
        Ok(KeyLoss {
            cameras: ids.len(),
            automations,
            settings,
        })
    }

    fn upsert_meta(c: &Connection, key: &str, value: &str) -> Result<()> {
        c.execute(
            "INSERT INTO meta(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// Rewrites the file without what sealing replaced: the write-ahead
    /// log checkpointed and emptied, then `VACUUM`, which also drops free
    /// pages that still held old values (a camera deleted long ago). Its
    /// temporary copy stays in memory: phones have no `/tmp`.
    fn scrub_if_pending(conn: &Connection) -> Result<()> {
        let pending: bool = conn.prepare("SELECT 1 FROM meta WHERE key = ?1")?.exists([SCRUB_META])?;
        if !pending {
            return Ok(());
        }
        let checkpoint = || conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
        conn.pragma_update(None, "temp_store", "MEMORY")?;
        checkpoint()?;
        conn.execute_batch("VACUUM")?;
        conn.execute("DELETE FROM meta WHERE key = ?1", [SCRUB_META])?;
        checkpoint()?;
        conn.pragma_update(None, "temp_store", "DEFAULT")?;
        Ok(())
    }

    /// A secret as stored: sealed with the phone's key, or as it is.
    fn seal(&self, place: Place<'_>, value: &str) -> String {
        match &self.sealer {
            Some(s) => s.seal(place, value),
            None => value.to_string(),
        }
    }

    /// A stored secret: `None` when it can't be opened (sealed elsewhere,
    /// or changed).
    fn open_secret(&self, place: Place<'_>, stored: &str) -> Option<String> {
        match &self.sealer {
            Some(s) => s.open(place, stored),
            None => Some(stored.to_string()),
        }
    }

    /// Additive column changes for databases created by older versions.
    fn migrate(conn: &Connection) -> Result<()> {
        for (table, column, decl) in ADDED_COLUMNS {
            let has: bool = conn
                .prepare(&format!("SELECT 1 FROM pragma_table_info('{table}') WHERE name = ?1"))?
                .exists([column])?;
            if !has {
                conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {decl}"))?;
            }
        }
        Ok(())
    }

    fn with<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        f(&conn)
    }

    // ------------------------------------------------------------ meta

    /// A [`SECRET_META`] value that can't be opened is an error.
    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        let stored: Option<String> = self.with(|c| {
            Ok(c.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
                .optional()?)
        })?;
        match stored {
            Some(v) if SECRET_META.contains(&key) => self
                .open_secret(Place::Meta(key), &v)
                .map(Some)
                .ok_or_else(|| StoreError::Corrupt(format!("{key} can't be opened"))),
            other => Ok(other),
        }
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        let value = if SECRET_META.contains(&key) {
            self.seal(Place::Meta(key), value)
        } else {
            value.to_string()
        };
        self.with(|c| Self::upsert_meta(c, key, &value))
    }

    pub fn delete_meta(&self, key: &str) -> Result<bool> {
        self.with(|c| Ok(c.execute("DELETE FROM meta WHERE key = ?1", [key])? > 0))
    }

    // ------------------------------------------------------------ cameras

    pub fn insert_camera(&self, cam: &CameraRecord) -> Result<()> {
        let password = self.seal(Place::CameraPassword(&cam.id), &cam.password);
        let cloud = cam
            .cloud_password
            .as_deref()
            .filter(|p| !p.is_empty())
            .map(|p| self.seal(Place::CameraCloudPassword(&cam.id), p));
        self.with(|c| {
            c.execute(
                "INSERT INTO cameras(id, name, brand, host, username, password, https_port, rtsp_port, info_json, created_at, cloud_password)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    cam.id,
                    cam.name,
                    cam.brand,
                    cam.host,
                    cam.username,
                    password,
                    cam.https_port,
                    cam.rtsp_port,
                    cam.info_json,
                    ts(&cam.created_at),
                    cloud,
                ],
            )?;
            Ok(())
        })
    }

    /// The camera's cloud password as the owner gave it (again); `None`
    /// forgets it.
    pub fn set_camera_cloud_password(&self, id: &str, password: Option<&str>) -> Result<bool> {
        let sealed = password
            .filter(|p| !p.is_empty())
            .map(|p| self.seal(Place::CameraCloudPassword(id), p));
        self.with(|c| Ok(c.execute("UPDATE cameras SET cloud_password = ?2 WHERE id = ?1", params![id, sealed])? > 0))
    }

    pub fn update_camera_info(&self, id: &str, info_json: &str) -> Result<()> {
        self.with(|c| {
            c.execute("UPDATE cameras SET info_json = ?2 WHERE id = ?1", params![id, info_json])?;
            Ok(())
        })
    }

    /// The hub's zones for a camera (ADR 0112), as JSON; `None` when never set.
    pub fn camera_zones(&self, id: &str) -> Result<Option<String>> {
        self.with(|c| {
            Ok(c.query_row("SELECT hub_zones FROM cameras WHERE id = ?1", params![id], |r| {
                r.get::<_, Option<String>>(0)
            })
            .optional()?
            .flatten())
        })
    }

    /// Keeps a camera's zones; false when there's no such camera.
    pub fn set_camera_zones(&self, id: &str, json: &str) -> Result<bool> {
        self.with(|c| Ok(c.execute("UPDATE cameras SET hub_zones = ?2 WHERE id = ?1", params![id, json])? > 0))
    }

    pub fn rename_camera(&self, id: &str, name: &str) -> Result<bool> {
        self.with(|c| Ok(c.execute("UPDATE cameras SET name = ?2 WHERE id = ?1", params![id, name])? > 0))
    }

    /// The camera's sound alert choices as stored (ADR 0117): JSON, `None`
    /// when never set (off) or the camera is gone.
    pub fn camera_sound(&self, id: &str) -> Result<Option<String>> {
        self.with(|c| {
            Ok(c.query_row("SELECT sound_json FROM cameras WHERE id = ?1", [id], |r| {
                r.get::<_, Option<String>>(0)
            })
            .optional()?
            .flatten())
        })
    }

    pub fn set_camera_sound(&self, id: &str, json: &str) -> Result<bool> {
        self.with(|c| Ok(c.execute("UPDATE cameras SET sound_json = ?2 WHERE id = ?1", params![id, json])? > 0))
    }

    /// Whether the owner turned the hub's AI off for this camera (ADR 0113).
    pub fn camera_ai_off(&self, id: &str) -> Result<bool> {
        self.with(|c| {
            Ok(
                c.query_row("SELECT ai_off FROM cameras WHERE id = ?1", [id], |r| r.get::<_, Option<i64>>(0))
                    .optional()?
                    .flatten()
                    .is_some_and(|v| v != 0),
            )
        })
    }

    pub fn set_camera_ai_off(&self, id: &str, off: bool) -> Result<bool> {
        self.with(|c| Ok(c.execute("UPDATE cameras SET ai_off = ?2 WHERE id = ?1", params![id, i64::from(off)])? > 0))
    }

    /// What Cloud AI describes on this camera (ADR 0123).
    pub fn camera_ai_describe(&self, id: &str) -> Result<AiDescribe> {
        self.with(|c| {
            let name = c
                .query_row("SELECT ai_describe FROM cameras WHERE id = ?1", [id], |r| {
                    r.get::<_, Option<String>>(0)
                })
                .optional()?
                .flatten();
            Ok(name.as_deref().and_then(AiDescribe::parse).unwrap_or_default())
        })
    }

    pub fn set_camera_ai_describe(&self, id: &str, describe: AiDescribe) -> Result<bool> {
        self.with(|c| Ok(c.execute("UPDATE cameras SET ai_describe = ?2 WHERE id = ?1", params![id, describe.as_str()])? > 0))
    }

    // ---- camera administration (2026-10-17, ADR 0041): a camera that
    // moved, and a new password the hub sets.

    /// The camera answers at a new address.
    pub fn set_camera_host(&self, id: &str, host: &str) -> Result<bool> {
        self.with(|c| Ok(c.execute("UPDATE cameras SET host = ?2 WHERE id = ?1", params![id, host])? > 0))
    }

    /// A password the hub is about to set on the camera (`None` forgets
    /// it): kept next to the one that works until the camera takes it.
    pub fn set_pending_password(&self, id: &str, password: Option<&str>) -> Result<bool> {
        let sealed = password.map(|p| self.seal(Place::CameraPassword(id), p));
        self.with(|c| Ok(c.execute("UPDATE cameras SET pending_password = ?2 WHERE id = ?1", params![id, sealed])? > 0))
    }

    /// `None` too when it can't be opened.
    pub fn pending_password(&self, id: &str) -> Result<Option<String>> {
        let stored = self.with(|c| {
            Ok(c.query_row("SELECT pending_password FROM cameras WHERE id = ?1", [id], |r| {
                r.get::<_, Option<String>>(0)
            })
            .optional()?
            .flatten())
        })?;
        Ok(stored.and_then(|p| self.open_secret(Place::CameraPassword(id), &p)))
    }

    /// The camera took the pending password: it becomes the camera's, in
    /// one statement (sealed, it moves as it is). False when none was
    /// pending.
    pub fn commit_pending_password(&self, id: &str) -> Result<bool> {
        self.with(|c| {
            Ok(c.execute(
                "UPDATE cameras SET password = pending_password, pending_password = NULL, password_lost = NULL
                 WHERE id = ?1 AND pending_password IS NOT NULL",
                [id],
            )? > 0)
        })
    }

    /// The camera's password as the owner gave it again (one the camera
    /// takes): it's no longer lost, and a pending one is forgotten.
    pub fn set_camera_password(&self, id: &str, password: &str) -> Result<bool> {
        let sealed = self.seal(Place::CameraPassword(id), password);
        self.with(|c| {
            Ok(c.execute(
                "UPDATE cameras SET password = ?2, pending_password = NULL, password_lost = NULL WHERE id = ?1",
                params![id, sealed],
            )? > 0)
        })
    }

    /// Cameras with a password still pending (a hub that stopped between
    /// setting it and keeping it).
    pub fn cameras_with_pending_password(&self) -> Result<Vec<String>> {
        self.with(|c| {
            let mut stmt = c.prepare("SELECT id FROM cameras WHERE pending_password IS NOT NULL ORDER BY id")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
    }

    pub fn delete_camera(&self, id: &str) -> Result<bool> {
        self.with(|c| {
            c.execute("DELETE FROM events WHERE camera_id = ?1", [id])?;
            c.execute(event_ai::ORPHANS, [])?;
            Ok(c.execute("DELETE FROM cameras WHERE id = ?1", [id])? > 0)
        })
    }

    /// A password that can't be opened reads as lost (empty, `password_lost`).
    pub fn cameras(&self) -> Result<Vec<CameraRecord>> {
        self.with(|c| {
            let mut stmt = c.prepare(
                "SELECT id, name, brand, host, username, password, https_port, rtsp_port, info_json, created_at, password_lost, cloud_password \
                 FROM cameras ORDER BY created_at, id",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    (
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                    ),
                    r.get::<_, u16>(6)?,
                    r.get::<_, u16>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, String>(9)?,
                    r.get::<_, Option<i64>>(10)?.unwrap_or(0) != 0,
                    r.get::<_, Option<String>>(11)?,
                ))
            })?;
            rows.map(|row| {
                let ((id, name, brand, host, username, stored), https_port, rtsp_port, info_json, created_at, lost, cloud) = row?;
                let opened = if lost {
                    None
                } else {
                    self.open_secret(Place::CameraPassword(&id), &stored)
                };
                // A cloud password that can't be opened is lost with the
                // camera's: the owner gives both again.
                let cloud_opened = cloud.as_deref().and_then(|c| self.open_secret(Place::CameraCloudPassword(&id), c));
                let cloud_lost = cloud.is_some() && cloud_opened.is_none();
                Ok(CameraRecord {
                    password_lost: opened.is_none() || cloud_lost,
                    cloud_password: cloud_opened,
                    password: opened.unwrap_or_default(),
                    id,
                    name,
                    brand,
                    host,
                    username,
                    https_port,
                    rtsp_port,
                    info_json,
                    created_at: parse_ts(&created_at)?,
                })
            })
            .collect()
        })
    }

    pub fn camera(&self, id: &str) -> Result<Option<CameraRecord>> {
        Ok(self.cameras()?.into_iter().find(|c| c.id == id))
    }

    // ------------------------------------------------------------ devices

    pub fn insert_device(&self, dev: &DeviceRecord, token_hash: &str) -> Result<()> {
        self.with(|c| insert_device_in(c, dev, token_hash))
    }

    /// Whose phone a device is (ADR 0126): the Camstead account it gave.
    pub fn device_account(&self, id: &str) -> Result<Option<String>> {
        self.with(|c| {
            Ok(c.query_row("SELECT account_id FROM devices WHERE id = ?1", [id], |r| r.get(0))
                .optional()?
                .flatten())
        })
    }

    pub fn set_device_account(&self, id: &str, account: &str) -> Result<bool> {
        self.with(|c| Ok(c.execute("UPDATE devices SET account_id = ?2 WHERE id = ?1", params![id, account])? > 0))
    }

    /// Every account a paired device has, each once.
    pub fn device_accounts(&self) -> Result<Vec<String>> {
        self.with(|c| {
            let mut stmt = c.prepare("SELECT DISTINCT account_id FROM devices WHERE account_id IS NOT NULL ORDER BY account_id")?;
            let rows = stmt.query_map([], |r| r.get(0))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// The account's device seen last: what its next one gets.
    pub fn device_of_account(&self, account: &str) -> Result<Option<DeviceRecord>> {
        self.with(|c| {
            let row = c
                .query_row(
                    &format!(
                        "SELECT {} FROM devices WHERE account_id = ?1 ORDER BY COALESCE(last_seen_at, paired_at) DESC, id DESC LIMIT 1",
                        Self::DEVICE_COLS
                    ),
                    [account],
                    Self::device_from_row,
                )
                .optional()?;
            row.map(Self::build_device).transpose()
        })
    }

    /// The hub has no owner account any more: it knows nobody's.
    pub fn forget_device_accounts(&self) -> Result<()> {
        self.with(|c| {
            c.execute("UPDATE devices SET account_id = NULL", [])?;
            Ok(())
        })
    }

    /// [`Store::insert_device`] for an account's phone, in one transaction.
    pub fn insert_device_of(&self, dev: &DeviceRecord, token_hash: &str, account: &str) -> Result<()> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            insert_device_in(&tx, dev, token_hash)?;
            tx.execute("UPDATE devices SET account_id = ?2 WHERE id = ?1", params![dev.id, account])?;
            tx.commit()?;
            Ok(())
        })
    }

    /// Change a device's role, scope, guest access and permissions, its
    /// cameras' too (all at once).
    pub fn set_device_access(
        &self,
        id: &str,
        role: Role,
        scope: &Scope,
        guest: Option<&GuestAccess>,
        permissions: &Permissions,
        camera_permissions: &CameraPermissions,
    ) -> Result<bool> {
        let (scope, guest) = (scope_json(scope)?, guest_json(guest)?);
        let permissions = permissions_json(permissions, camera_permissions)?;
        self.with(|c| {
            Ok(c.execute(
                "UPDATE devices SET role = ?2, scope_json = ?3, guest_json = ?4, permissions_json = ?5 WHERE id = ?1",
                params![id, role.as_str(), scope, guest, permissions],
            )? > 0)
        })
    }

    /// Hand the hub to `new_owner`; `old_owner` becomes an admin. One
    /// transaction, so there is always exactly one owner.
    pub fn hand_over(&self, old_owner: &str, new_owner: &str) -> Result<bool> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let demoted = tx.execute(
                "UPDATE devices SET role = 'admin', scope_json = NULL, guest_json = NULL, permissions_json = NULL WHERE id = ?1 AND role = 'owner'",
                [old_owner],
            )?;
            let promoted = tx.execute(
                "UPDATE devices SET role = 'owner', scope_json = NULL, guest_json = NULL, permissions_json = NULL WHERE id = ?1 AND id != ?2",
                params![new_owner, old_owner],
            )?;
            if demoted == 1 && promoted == 1 {
                tx.commit()?;
                Ok(true)
            } else {
                Ok(false)
            }
        })
    }

    pub fn device(&self, id: &str) -> Result<Option<DeviceRecord>> {
        self.with(|c| {
            let row = c
                .query_row(
                    &format!("SELECT {} FROM devices WHERE id = ?1", Self::DEVICE_COLS),
                    [id],
                    Self::device_from_row,
                )
                .optional()?;
            row.map(Self::build_device).transpose()
        })
    }

    pub fn device_count(&self) -> Result<u32> {
        self.with(|c| Ok(c.query_row("SELECT COUNT(*) FROM devices", [], |r| r.get(0))?))
    }

    fn device_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<DeviceRow> {
        Ok((
            r.get(0)?,
            r.get(1)?,
            r.get(2)?,
            r.get(3)?,
            r.get(4)?,
            r.get(5)?,
            r.get(6)?,
            r.get(7)?,
            r.get(8)?,
            r.get(9)?,
            r.get(10)?,
            r.get(11)?,
        ))
    }

    fn build_device(row: DeviceRow) -> Result<DeviceRecord> {
        let (id, name, platform, role, public_key, push_json, paired_at, last_seen_at, scope, guest, notifications, permissions) = row;
        let (permissions, camera_permissions) = parse_permissions(permissions)?;
        Ok(DeviceRecord {
            id,
            name,
            platform: Platform::parse(&platform).ok_or_else(|| StoreError::Corrupt(format!("platform {platform}")))?,
            role: Role::parse(&role).ok_or_else(|| StoreError::Corrupt(format!("role {role}")))?,
            public_key,
            push: push_json
                .map(|j| serde_json::from_str(&j))
                .transpose()
                .map_err(|e| StoreError::Corrupt(e.to_string()))?,
            paired_at: parse_ts(&paired_at)?,
            last_seen_at: parse_ts_opt(last_seen_at)?,
            scope: parse_scope(scope)?,
            guest: parse_guest(guest)?,
            notifications: parse_notifications(notifications)?,
            permissions,
            camera_permissions,
        })
    }

    const DEVICE_COLS: &'static str = "id, name, platform, role, public_key, push_json, paired_at, last_seen_at, scope_json, guest_json, notifications_json, permissions_json";

    pub fn devices(&self) -> Result<Vec<DeviceRecord>> {
        self.with(|c| {
            let mut stmt = c.prepare(&format!("SELECT {} FROM devices ORDER BY paired_at, id", Self::DEVICE_COLS))?;
            let rows = stmt.query_map([], Self::device_from_row)?;
            rows.map(|r| Self::build_device(r?)).collect()
        })
    }

    pub fn device_by_token_hash(&self, token_hash: &str) -> Result<Option<DeviceRecord>> {
        self.with(|c| {
            let row = c
                .query_row(
                    &format!("SELECT {} FROM devices WHERE token_hash = ?1", Self::DEVICE_COLS),
                    [token_hash],
                    Self::device_from_row,
                )
                .optional()?;
            row.map(Self::build_device).transpose()
        })
    }

    pub fn touch_device(&self, id: &str, at: &DateTime<Utc>) -> Result<()> {
        self.with(|c| {
            c.execute("UPDATE devices SET last_seen_at = ?2 WHERE id = ?1", params![id, ts(at)])?;
            Ok(())
        })
    }

    pub fn set_device_push(&self, id: &str, push: Option<&PushRegistration>) -> Result<()> {
        let json = push
            .map(serde_json::to_string)
            .transpose()
            .map_err(|e| StoreError::Corrupt(e.to_string()))?;
        self.with(|c| {
            c.execute("UPDATE devices SET push_json = ?2 WHERE id = ?1", params![id, json])?;
            Ok(())
        })
    }

    pub fn set_device_notifications(&self, id: &str, n: &NotificationSettings) -> Result<()> {
        let json = notifications_json(n)?;
        self.with(|c| {
            c.execute("UPDATE devices SET notifications_json = ?2 WHERE id = ?1", params![id, json])?;
            Ok(())
        })
    }

    pub fn delete_device(&self, id: &str) -> Result<bool> {
        self.with(|c| Ok(c.execute("DELETE FROM devices WHERE id = ?1", [id])? > 0))
    }

    // ------------------------------------------------------------ presence

    /// A device's latest presence report (home or away), for Home/Away.
    pub fn set_presence(&self, device_id: &str, home: bool, at: &DateTime<Utc>) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO presence(device_id, home, at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(device_id) DO UPDATE SET home = excluded.home, at = excluded.at",
                params![device_id, home, ts(at)],
            )?;
            Ok(())
        })
    }

    /// The device stops sharing its presence.
    pub fn clear_presence(&self, device_id: &str) -> Result<bool> {
        self.with(|c| Ok(c.execute("DELETE FROM presence WHERE device_id = ?1", [device_id])? > 0))
    }

    /// Every device sharing its presence: (device id, home, reported at).
    pub fn presences(&self) -> Result<Vec<(String, bool, DateTime<Utc>)>> {
        self.with(|c| {
            let mut stmt = c.prepare("SELECT device_id, home, at FROM presence ORDER BY device_id")?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?, r.get::<_, String>(2)?)))?;
            rows.map(|r| {
                let (id, home, at) = r?;
                Ok((id, home, parse_ts(&at)?))
            })
            .collect()
        })
    }

    // ------------------------------------------------------------ audit log

    pub fn insert_audit(&self, entry: &AuditEntry) -> Result<()> {
        let json = serde_json::to_string(entry).map_err(|e| StoreError::Corrupt(e.to_string()))?;
        self.with(|c| {
            c.execute(
                "INSERT INTO audit(id, at, entry) VALUES (?1, ?2, ?3)",
                params![entry.id, ts(&entry.at), json],
            )?;
            Ok(())
        })
    }

    /// Newest first; `before` is an entry id (paging).
    pub fn audit(&self, before: Option<&str>, limit: u32) -> Result<Vec<AuditEntry>> {
        self.with(|c| {
            let limit = limit.clamp(1, 200);
            let rows: Vec<String> = match before {
                Some(b) => {
                    let mut stmt = c.prepare("SELECT entry FROM audit WHERE id < ?1 ORDER BY id DESC LIMIT ?2")?;
                    stmt.query_map(params![b, limit], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
                }
                None => {
                    let mut stmt = c.prepare("SELECT entry FROM audit ORDER BY id DESC LIMIT ?1")?;
                    stmt.query_map([limit], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
                }
            };
            rows.iter()
                .map(|j| serde_json::from_str(j).map_err(|e| StoreError::Corrupt(e.to_string())))
                .collect()
        })
    }

    /// Drop entries older than `cutoff`; returns how many.
    pub fn prune_audit(&self, cutoff: &DateTime<Utc>) -> Result<usize> {
        self.with(|c| Ok(c.execute("DELETE FROM audit WHERE at < ?1", [ts(cutoff)])?))
    }

    // ------------------------------------------------------------ clip copies

    /// The id of the target at `place` (where it is, without credentials),
    /// saving `config` (with them). A place keeps its id when its
    /// credentials change, so earlier copies stay readable.
    pub fn save_clip_target(&self, place: &str, config: &str, new_id: &str, now: &DateTime<Utc>) -> Result<String> {
        let config = self.seal(Place::ClipTarget(place), config);
        let config = config.as_str();
        self.with(|c| {
            let existing: Option<String> = c
                .query_row("SELECT id FROM clip_targets WHERE place = ?1", [place], |r| r.get(0))
                .optional()?;
            match existing {
                Some(id) => {
                    c.execute("UPDATE clip_targets SET config = ?2 WHERE id = ?1", params![id, config])?;
                    Ok(id)
                }
                None => {
                    c.execute(
                        "INSERT INTO clip_targets(id, place, config, created_at) VALUES (?1, ?2, ?3, ?4)",
                        params![new_id, place, config, ts(now)],
                    )?;
                    Ok(new_id.to_string())
                }
            }
        })
    }

    /// A saved target's config (`None` too when it can't be opened).
    pub fn clip_target(&self, id: &str) -> Result<Option<String>> {
        let stored: Option<(String, String)> = self.with(|c| {
            Ok(c.query_row("SELECT place, config FROM clip_targets WHERE id = ?1", [id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?)
        })?;
        Ok(stored.and_then(|(place, config)| self.open_secret(Place::ClipTarget(&place), &config)))
    }

    /// Forget targets nothing is copied to any more, except `keep`.
    pub fn prune_clip_targets(&self, keep: &str) -> Result<usize> {
        self.with(|c| {
            Ok(c.execute(
                "DELETE FROM clip_targets WHERE id != ?1 AND id NOT IN (SELECT target_id FROM clip_copies) AND id NOT IN (SELECT target_id FROM copy_deletions)",
                [keep],
            )?)
        })
    }

    /// Finished clips not copied anywhere yet, oldest first.
    pub fn clips_to_copy(&self, limit: u32) -> Result<Vec<ClipRecord>> {
        self.with(|c| {
            let mut stmt = c.prepare(&format!(
                "SELECT {CLIP_COLS} FROM clips WHERE recording = 0 AND id NOT IN (SELECT clip_id FROM clip_copies) ORDER BY started_at, id LIMIT ?1"
            ))?;
            let rows = stmt.query_map([limit], clip_row)?;
            rows.map(|r| build_clip(r?)).collect()
        })
    }

    pub fn set_clip_copied(&self, clip_id: &str, target_id: &str, at: &DateTime<Utc>) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT OR REPLACE INTO clip_copies(clip_id, target_id, copied_at, on_hub) VALUES (?1, ?2, ?3, 1)",
                params![clip_id, target_id, ts(at)],
            )?;
            Ok(())
        })
    }

    pub fn clip_copy(&self, clip_id: &str) -> Result<Option<ClipCopy>> {
        self.with(|c| {
            let row: Option<(String, String, bool)> = c
                .query_row(
                    "SELECT target_id, copied_at, on_hub FROM clip_copies WHERE clip_id = ?1",
                    [clip_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            row.map(|(target_id, at, on_hub)| {
                Ok(ClipCopy {
                    clip_id: clip_id.to_string(),
                    target_id,
                    copied_at: parse_ts(&at)?,
                    on_hub,
                })
            })
            .transpose()
        })
    }

    /// The clip changed (trimmed in place): copy it again.
    pub fn forget_clip_copy(&self, clip_id: &str) -> Result<()> {
        self.with(|c| {
            c.execute("DELETE FROM clip_copies WHERE clip_id = ?1", [clip_id])?;
            Ok(())
        })
    }

    /// Clips copied before `cutoff` whose file is still on the hub.
    pub fn hub_files_to_drop(&self, cutoff: &DateTime<Utc>) -> Result<Vec<String>> {
        self.with(|c| {
            let mut stmt = c.prepare("SELECT clip_id FROM clip_copies WHERE on_hub = 1 AND copied_at < ?1 ORDER BY copied_at")?;
            let rows = stmt.query_map([ts(cutoff)], |r| r.get(0))?;
            Ok(rows.collect::<rusqlite::Result<Vec<String>>>()?)
        })
    }

    /// Copied clips whose file is still on the hub, oldest clip first: the
    /// first room to free when the disk is full (`disk.rs`).
    pub fn copied_on_hub(&self, limit: u32) -> Result<Vec<String>> {
        self.with(|c| {
            let mut stmt = c.prepare(
                "SELECT p.clip_id FROM clip_copies p JOIN clips k ON k.id = p.clip_id WHERE p.on_hub = 1 ORDER BY k.started_at, k.id LIMIT ?1",
            )?;
            let rows = stmt.query_map([limit], |r| r.get(0))?;
            Ok(rows.collect::<rusqlite::Result<Vec<String>>>()?)
        })
    }

    /// The oldest unsaved, finished clips whose video is on the hub, for
    /// "delete oldest" when the disk is full. Saved clips are never here.
    pub fn oldest_unkept_on_hub(&self, limit: u32) -> Result<Vec<String>> {
        self.with(|c| {
            let mut stmt = c.prepare(
                "SELECT id FROM clips WHERE kept = 0 AND recording = 0 AND segment IS NULL \
                 AND (id NOT IN (SELECT clip_id FROM clip_copies) OR id IN (SELECT clip_id FROM clip_copies WHERE on_hub = 1)) \
                 ORDER BY started_at, id LIMIT ?1",
            )?;
            let rows = stmt.query_map([limit], |r| r.get(0))?;
            Ok(rows.collect::<rusqlite::Result<Vec<String>>>()?)
        })
    }

    pub fn set_clip_on_hub(&self, clip_id: &str, on_hub: bool) -> Result<()> {
        self.with(|c| {
            c.execute("UPDATE clip_copies SET on_hub = ?2 WHERE clip_id = ?1", params![clip_id, on_hub])?;
            Ok(())
        })
    }

    /// Copies of deleted clips still on a target.
    pub fn copy_deletions(&self, limit: u32) -> Result<Vec<CopyDeletion>> {
        self.with(|c| {
            let mut stmt = c.prepare("SELECT clip_id, target_id, camera_id, started_at FROM copy_deletions LIMIT ?1")?;
            let rows = stmt.query_map([limit], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, String>(3)?)))?;
            let mut out = Vec::new();
            for row in rows {
                let (clip, target, camera, at) = row?;
                out.push(CopyDeletion {
                    clip_id: clip,
                    target_id: target,
                    camera_id: camera,
                    started_at: parse_ts(&at)?,
                });
            }
            Ok(out)
        })
    }

    pub fn copy_deleted(&self, clip_id: &str) -> Result<()> {
        self.with(|c| {
            c.execute("DELETE FROM copy_deletions WHERE clip_id = ?1", [clip_id])?;
            Ok(())
        })
    }

    /// (finished clips not copied yet, clips copied to `target_id`).
    pub fn copy_counts(&self, target_id: &str) -> Result<(u64, u64)> {
        self.with(|c| {
            let pending: i64 = c.query_row(
                "SELECT COUNT(*) FROM clips WHERE recording = 0 AND id NOT IN (SELECT clip_id FROM clip_copies)",
                [],
                |r| r.get(0),
            )?;
            let copied: i64 = c.query_row("SELECT COUNT(*) FROM clip_copies WHERE target_id = ?1", [target_id], |r| r.get(0))?;
            Ok((pending as u64, copied as u64))
        })
    }

    // ------------------------------------------------------------ pairing codes

    /// A console code: see [`CodeGrant::role`].
    pub fn insert_pairing_code(&self, code_hash: &str, created_by: Option<&str>, expires_at: &DateTime<Utc>) -> Result<()> {
        self.insert_invite(code_hash, created_by, expires_at, &CodeGrant::default())
    }

    /// A code that gives a role, a scope and guest access (`POST /v1/invites`).
    pub fn insert_invite(&self, code_hash: &str, created_by: Option<&str>, expires_at: &DateTime<Utc>, grant: &CodeGrant) -> Result<()> {
        let (scope, guest) = (scope_json(&grant.scope)?, guest_json(grant.guest.as_ref())?);
        let permissions = permissions_json(&grant.permissions, &grant.camera_permissions)?;
        self.with(|c| {
            c.execute(
                "INSERT INTO pairing_codes(code_hash, created_by, expires_at, role, scope_json, guest_json, permissions_json) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    code_hash,
                    created_by,
                    ts(expires_at),
                    grant.role.map(Role::as_str),
                    scope,
                    guest,
                    permissions
                ],
            )?;
            Ok(())
        })
    }

    /// Use up a pairing code: what it gives, if it existed and hadn't expired.
    pub fn take_pairing_code(&self, code_hash: &str, now: &DateTime<Utc>) -> Result<Option<CodeGrant>> {
        type Row = (String, Option<String>, Option<String>, Option<String>, Option<String>);
        self.with(|c| {
            let row: Option<Row> = c
                .query_row(
                    "SELECT expires_at, role, scope_json, guest_json, permissions_json FROM pairing_codes WHERE code_hash = ?1",
                    [code_hash],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                )
                .optional()?;
            let Some((expires, role, scope, guest, permissions)) = row else {
                return Ok(None);
            };
            c.execute("DELETE FROM pairing_codes WHERE code_hash = ?1", [code_hash])?;
            if parse_ts(&expires)? <= *now {
                return Ok(None);
            }
            Ok(Some(code_grant(role, scope, guest, permissions)?))
        })
    }

    /// What a code gives, without using it up: None when it's unknown or
    /// expired (an access request starts from a console code and leaves
    /// it for the next, ADR 0107).
    pub fn peek_pairing_code(&self, code_hash: &str, now: &DateTime<Utc>) -> Result<Option<CodeGrant>> {
        type Row = (Option<String>, Option<String>, Option<String>, Option<String>);
        self.with(|c| {
            let row: Option<Row> = c
                .query_row(
                    "SELECT role, scope_json, guest_json, permissions_json FROM pairing_codes WHERE code_hash = ?1 AND expires_at > ?2",
                    params![code_hash, ts(now)],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()?;
            row.map(|(role, scope, guest, permissions)| code_grant(role, scope, guest, permissions))
                .transpose()
        })
    }

    /// Hashes of the codes still valid at `now` (pairing away from home
    /// checks a proof against each).
    pub fn pairing_code_hashes(&self, now: &DateTime<Utc>) -> Result<Vec<String>> {
        self.with(|c| {
            let mut stmt = c.prepare("SELECT code_hash FROM pairing_codes WHERE expires_at > ?1 ORDER BY expires_at")?;
            let rows = stmt.query_map([ts(now)], |r| r.get(0))?;
            Ok(rows.collect::<rusqlite::Result<Vec<String>>>()?)
        })
    }

    pub fn prune_pairing_codes(&self, now: &DateTime<Utc>) -> Result<usize> {
        self.with(|c| Ok(c.execute("DELETE FROM pairing_codes WHERE expires_at <= ?1", [ts(now)])?))
    }

    // ------------------------------------------------------------ access requests

    const PAIR_REQUEST_COLS: &'static str =
        "id, public_key, device_name, platform, away, requested_at, expires_at, state, closed_at, role, device_id";

    fn pair_request_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<PairRequestRow> {
        Ok((
            r.get(0)?,
            r.get(1)?,
            r.get(2)?,
            r.get(3)?,
            r.get(4)?,
            r.get(5)?,
            r.get(6)?,
            r.get(7)?,
            r.get(8)?,
            r.get(9)?,
            r.get(10)?,
        ))
    }

    fn build_pair_request(row: PairRequestRow) -> Result<PairRequestRecord> {
        let (id, public_key, device_name, platform, away, requested_at, expires_at, state, closed_at, role, device_id) = row;
        Ok(PairRequestRecord {
            id,
            public_key,
            device_name,
            platform: Platform::parse(&platform).ok_or_else(|| StoreError::Corrupt(format!("platform {platform}")))?,
            away: away != 0,
            requested_at: parse_ts(&requested_at)?,
            expires_at: parse_ts(&expires_at)?,
            state: PairRequestState::parse(&state).ok_or_else(|| StoreError::Corrupt(format!("request state {state}")))?,
            closed_at: parse_ts_opt(closed_at)?,
            role: role
                .map(|r| Role::parse(&r).ok_or_else(|| StoreError::Corrupt(format!("role {r}"))))
                .transpose()?,
            device_id,
        })
    }

    /// Start an access request with a console code (ADR 0107), in one
    /// transaction: the code must be a console code, unexpired, that has
    /// started fewer than `per_code` requests (it isn't used up); a request
    /// with the same key or token is replaced; at most `max_pending` are
    /// pending at `now`.
    pub fn insert_pair_request(
        &self,
        code_hash: &str,
        req: &PairRequestRecord,
        token_hash: &str,
        now: &DateTime<Utc>,
        per_code: u32,
        max_pending: u32,
    ) -> Result<PairRequestStart> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let code: Option<(Option<String>, u32)> = tx
                .query_row(
                    "SELECT role, COALESCE(requests, 0) FROM pairing_codes WHERE code_hash = ?1 AND expires_at > ?2",
                    params![code_hash, ts(now)],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if !matches!(code, Some((None, started)) if started < per_code) {
                return Ok(PairRequestStart::CodeInvalid);
            }
            let replaced: Vec<String> = tx
                .prepare(
                    "SELECT id FROM pair_requests WHERE (public_key = ?1 OR token_hash = ?2) AND state = 'pending' AND expires_at > ?3",
                )?
                .query_map(params![req.public_key, token_hash, ts(now)], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            tx.execute(
                "DELETE FROM pair_requests WHERE public_key = ?1 OR token_hash = ?2",
                params![req.public_key, token_hash],
            )?;
            let pending: u32 = tx.query_row(
                "SELECT COUNT(*) FROM pair_requests WHERE state = 'pending' AND expires_at > ?1",
                [ts(now)],
                |r| r.get(0),
            )?;
            if pending >= max_pending {
                // Dropping the transaction rolls the replacement back.
                return Ok(PairRequestStart::TooMany);
            }
            tx.execute(
                "INSERT INTO pair_requests(id, token_hash, public_key, device_name, platform, away, requested_at, expires_at, state)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'pending')",
                params![
                    req.id,
                    token_hash,
                    req.public_key,
                    req.device_name,
                    req.platform.as_str(),
                    req.away,
                    ts(&req.requested_at),
                    ts(&req.expires_at)
                ],
            )?;
            tx.execute(
                "UPDATE pairing_codes SET requests = COALESCE(requests, 0) + 1 WHERE code_hash = ?1",
                [code_hash],
            )?;
            tx.commit()?;
            Ok(PairRequestStart::Started { replaced })
        })
    }

    pub fn pair_request(&self, id: &str) -> Result<Option<PairRequestRecord>> {
        self.with(|c| {
            let row = c
                .query_row(
                    &format!("SELECT {} FROM pair_requests WHERE id = ?1", Self::PAIR_REQUEST_COLS),
                    [id],
                    Self::pair_request_from_row,
                )
                .optional()?;
            row.map(Self::build_pair_request).transpose()
        })
    }

    /// The request `id` if `token_hash` is its token's (the asking phone).
    pub fn pair_request_for(&self, id: &str, token_hash: &str) -> Result<Option<PairRequestRecord>> {
        self.with(|c| {
            let row = c
                .query_row(
                    &format!(
                        "SELECT {} FROM pair_requests WHERE id = ?1 AND token_hash = ?2",
                        Self::PAIR_REQUEST_COLS
                    ),
                    params![id, token_hash],
                    Self::pair_request_from_row,
                )
                .optional()?;
            row.map(Self::build_pair_request).transpose()
        })
    }

    /// Requests still pending at `now`, oldest first.
    pub fn pending_pair_requests(&self, now: &DateTime<Utc>) -> Result<Vec<PairRequestRecord>> {
        self.with(|c| {
            let mut stmt = c.prepare(&format!(
                "SELECT {} FROM pair_requests WHERE state = 'pending' AND expires_at > ?1 ORDER BY requested_at, id",
                Self::PAIR_REQUEST_COLS
            ))?;
            let rows = stmt.query_map([ts(now)], Self::pair_request_from_row)?;
            rows.map(|r| Self::build_pair_request(r?)).collect()
        })
    }

    /// Approve a pending request: it closes and `dev` is added with the
    /// request's token, in one transaction. False when it wasn't pending
    /// (answered, cancelled or expired) at `now`.
    pub fn approve_pair_request(&self, id: &str, now: &DateTime<Utc>, dev: &DeviceRecord) -> Result<bool> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let token_hash: Option<String> = tx
                .query_row(
                    "SELECT token_hash FROM pair_requests WHERE id = ?1 AND state = 'pending' AND expires_at > ?2",
                    params![id, ts(now)],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(token_hash) = token_hash else {
                return Ok(false);
            };
            tx.execute(
                "UPDATE pair_requests SET state = 'approved', closed_at = ?2, role = ?3, device_id = ?4 WHERE id = ?1",
                params![id, ts(now), dev.role.as_str(), dev.id],
            )?;
            insert_device_in(&tx, dev, &token_hash)?;
            tx.commit()?;
            Ok(true)
        })
    }

    /// Deny a pending request. False when it wasn't pending at `now`.
    pub fn deny_pair_request(&self, id: &str, now: &DateTime<Utc>) -> Result<bool> {
        self.with(|c| {
            Ok(c.execute(
                "UPDATE pair_requests SET state = 'denied', closed_at = ?2 WHERE id = ?1 AND state = 'pending' AND expires_at > ?2",
                params![id, ts(now)],
            )? > 0)
        })
    }

    /// The asking phone gives up: the request is gone. Returns it as it was.
    pub fn cancel_pair_request(&self, id: &str, token_hash: &str) -> Result<Option<PairRequestRecord>> {
        let Some(req) = self.pair_request_for(id, token_hash)? else {
            return Ok(None);
        };
        self.with(|c| {
            c.execute(
                "DELETE FROM pair_requests WHERE id = ?1 AND token_hash = ?2",
                params![id, token_hash],
            )?;
            Ok(Some(req))
        })
    }

    /// Mark pending requests past their time as expired (kept a day like
    /// answered ones); returns their ids.
    pub fn expire_pair_requests(&self, now: &DateTime<Utc>) -> Result<Vec<String>> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let ids: Vec<String> = tx
                .prepare("SELECT id FROM pair_requests WHERE state = 'pending' AND expires_at <= ?1")?
                .query_map([ts(now)], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            tx.execute(
                "UPDATE pair_requests SET state = 'expired', closed_at = expires_at WHERE state = 'pending' AND expires_at <= ?1",
                [ts(now)],
            )?;
            tx.commit()?;
            Ok(ids)
        })
    }

    /// Forget requests closed before `cutoff`.
    pub fn prune_pair_requests(&self, cutoff: &DateTime<Utc>) -> Result<usize> {
        self.with(|c| {
            Ok(c.execute(
                "DELETE FROM pair_requests WHERE state != 'pending' AND closed_at <= ?1",
                [ts(cutoff)],
            )?)
        })
    }

    // ------------------------------------------------------------ events

    pub fn insert_event(&self, ev: &EventRecord) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO events(id, camera_id, kind, started_at, ended_at, has_snapshot, clip_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    ev.id,
                    ev.camera_id,
                    ev.kind.as_str(),
                    ts(&ev.started_at),
                    ev.ended_at.as_ref().map(ts),
                    ev.has_snapshot,
                    ev.clip_id
                ],
            )?;
            Ok(())
        })
    }

    pub fn end_event(&self, id: &str, at: &DateTime<Utc>) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE events SET ended_at = ?2 WHERE id = ?1 AND ended_at IS NULL",
                params![id, ts(at)],
            )?;
            Ok(())
        })
    }

    pub fn set_event_snapshot(&self, id: &str, has: bool) -> Result<()> {
        self.with(|c| {
            c.execute("UPDATE events SET has_snapshot = ?2 WHERE id = ?1", params![id, has])?;
            Ok(())
        })
    }

    /// Attach an event to a clip.
    pub fn set_event_clip(&self, id: &str, clip_id: &str) -> Result<()> {
        self.with(|c| {
            c.execute("UPDATE events SET clip_id = ?2 WHERE id = ?1", params![id, clip_id])?;
            Ok(())
        })
    }

    /// How many events still use a clip (its file can go when this is 0).
    pub fn clip_users(&self, clip_id: &str) -> Result<u32> {
        self.with(|c| Ok(c.query_row("SELECT COUNT(*) FROM events WHERE clip_id = ?1", [clip_id], |r| r.get(0))?))
    }

    /// A clip's events that have a picture, first first.
    pub fn clip_picture_events(&self, clip_id: &str) -> Result<Vec<String>> {
        self.with(|c| {
            let mut stmt = c.prepare("SELECT id FROM events WHERE clip_id = ?1 AND has_snapshot = 1 ORDER BY started_at, id")?;
            let rows = stmt.query_map([clip_id], |r| r.get(0))?;
            Ok(rows.collect::<rusqlite::Result<Vec<String>>>()?)
        })
    }

    pub fn event(&self, id: &str) -> Result<Option<EventRecord>> {
        self.with(|c| {
            let row = c
                .query_row(
                    "SELECT id, camera_id, kind, started_at, ended_at, has_snapshot, (SELECT c.id FROM clips c WHERE c.id = events.clip_id) FROM events WHERE id = ?1",
                    [id],
                    event_row,
                )
                .optional()?;
            row.map(build_event).transpose()
        })
    }

    /// Newest first. `before` is an event id (ids are time-ordered UUIDv7).
    pub fn events(&self, camera_id: Option<&str>, kind: Option<Detection>, before: Option<&str>, limit: u32) -> Result<Vec<EventRecord>> {
        self.events_in(None, camera_id, kind, before, limit)
    }

    /// [`Store::events`] limited to the `only` cameras (None: every camera),
    /// so a scoped device's pages stay full.
    pub fn events_in(
        &self,
        only: Option<&[String]>,
        camera_id: Option<&str>,
        kind: Option<Detection>,
        before: Option<&str>,
        limit: u32,
    ) -> Result<Vec<EventRecord>> {
        if only.is_some_and(<[String]>::is_empty) {
            return Ok(Vec::new());
        }
        self.with(|c| {
            let mut sql = String::from("SELECT id, camera_id, kind, started_at, ended_at, has_snapshot, (SELECT c.id FROM clips c WHERE c.id = events.clip_id) FROM events WHERE 1=1");
            let mut args: Vec<String> = Vec::new();
            if let Some(only) = only {
                sql.push_str(&camera_in(only, &mut args));
            }
            if let Some(cam) = camera_id {
                args.push(cam.to_string());
                sql.push_str(&format!(" AND camera_id = ?{}", args.len()));
            }
            if let Some(k) = kind {
                args.push(k.as_str().to_string());
                sql.push_str(&format!(" AND kind = ?{}", args.len()));
            }
            if let Some(b) = before {
                args.push(b.to_string());
                sql.push_str(&format!(" AND id < ?{}", args.len()));
            }
            sql.push_str(&format!(" ORDER BY id DESC LIMIT {}", limit.clamp(1, 200)));
            let mut stmt = c.prepare(&sql)?;
            let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), event_row)?;
            rows.map(|r| build_event(r?)).collect()
        })
    }

    /// How many events started in `since <= started_at < until`, by camera
    /// and kind (ADR 0123).
    pub fn event_counts(&self, since: &DateTime<Utc>, until: &DateTime<Utc>) -> Result<HashMap<String, BTreeMap<Detection, u32>>> {
        self.with(|c| {
            let mut stmt = c.prepare(
                "SELECT camera_id, kind, COUNT(*) FROM events WHERE started_at >= ?1 AND started_at < ?2 GROUP BY camera_id, kind",
            )?;
            let rows = stmt.query_map([ts(since), ts(until)], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, u32>(2)?))
            })?;
            let mut out: HashMap<String, BTreeMap<Detection, u32>> = HashMap::new();
            for row in rows {
                let (camera, kind, n) = row?;
                if let Some(kind) = Detection::parse(&kind) {
                    out.entry(camera).or_default().insert(kind, n);
                }
            }
            Ok(out)
        })
    }

    pub fn delete_event(&self, id: &str) -> Result<bool> {
        self.with(|c| {
            let gone = c.execute("DELETE FROM events WHERE id = ?1", [id])? > 0;
            c.execute(event_ai::ORPHANS, [])?;
            Ok(gone)
        })
    }

    /// Delete events that started before `cutoff`; returns their ids (to remove snapshots).
    /// Returns (event id, clip id) of what was deleted, to remove their files.
    /// Deletes events older than `cutoff`, except those whose clip still
    /// exists (a saved clip keeps its event). Returns the deleted ids.
    pub fn prune_events(&self, cutoff: &DateTime<Utc>) -> Result<Vec<(String, Option<String>)>> {
        const OLD: &str = "started_at < ?1 AND (clip_id IS NULL OR clip_id NOT IN (SELECT id FROM clips))";
        self.with(|c| {
            let mut stmt = c.prepare(&format!("SELECT id, clip_id FROM events WHERE {OLD}"))?;
            let ids: Vec<(String, Option<String>)> = stmt
                .query_map([ts(cutoff)], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            c.execute(&format!("DELETE FROM events WHERE {OLD}"), [ts(cutoff)])?;
            c.execute(event_ai::ORPHANS, [])?;
            Ok(ids)
        })
    }

    /// Close events left open by a crash or restart.
    pub fn close_open_events(&self, at: &DateTime<Utc>) -> Result<usize> {
        self.with(|c| Ok(c.execute("UPDATE events SET ended_at = ?1 WHERE ended_at IS NULL", [ts(at)])?))
    }

    // ------------------------------------------------------------ mode

    pub fn mode(&self) -> Result<Option<ModeRecord>> {
        self.with(|c| {
            let row: Option<(String, String, Option<String>)> = c
                .query_row("SELECT mode, since, changed_by FROM mode WHERE id = 1", [], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })
                .optional()?;
            row.map(|(mode, since, changed_by)| {
                let mode = match mode.as_str() {
                    "home" => ModeKind::Home,
                    "away" => ModeKind::Away,
                    other => return Err(StoreError::Corrupt(format!("mode {other}"))),
                };
                Ok(ModeRecord {
                    mode,
                    since: parse_ts(&since)?,
                    changed_by,
                })
            })
            .transpose()
        })
    }

    pub fn set_mode(&self, m: &ModeRecord) -> Result<()> {
        let mode = match m.mode {
            ModeKind::Home => "home",
            ModeKind::Away => "away",
        };
        self.with(|c| {
            c.execute(
                "INSERT INTO mode(id, mode, since, changed_by) VALUES (1, ?1, ?2, ?3)
                 ON CONFLICT(id) DO UPDATE SET mode = excluded.mode, since = excluded.since, changed_by = excluded.changed_by",
                params![mode, ts(&m.since), m.changed_by],
            )?;
            Ok(())
        })
    }
}

fn event_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<EventRow> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?))
}

fn build_event(row: EventRow) -> Result<EventRecord> {
    let (id, camera_id, kind, started_at, ended_at, has_snapshot, clip_id) = row;
    Ok(EventRecord {
        id,
        camera_id,
        kind: Detection::parse(&kind).ok_or_else(|| StoreError::Corrupt(format!("event kind {kind}")))?,
        started_at: parse_ts(&started_at)?,
        ended_at: parse_ts_opt(ended_at)?,
        has_snapshot,
        clip_id,
    })
}

// ---------------------------------------------------------------- clips

/// A recorded clip (history video).
#[derive(Debug, Clone, PartialEq)]
pub struct ClipRecord {
    pub id: String,
    pub camera_id: String,
    pub started_at: DateTime<Utc>,
    pub duration_ms: u64,
    pub size_bytes: u64,
    pub kinds: Vec<Detection>,
    pub kept: bool,
    pub title: Option<String>,
    pub recording: bool,
    pub thumbnail_event_id: Option<String>,
    /// Recorded with Record, not for an event.
    pub manual: bool,
    /// A minute of continuous video from this stream (recording to the
    /// hub, ADR 0036); None for event clips and manual recordings.
    pub segment: Option<StreamId>,
    /// A time lapse (ADR 0039): kept, in History, not on the timeline.
    pub timelapse: bool,
}

/// Continuous video the hub wanted and didn't get (ADR 0036).
#[derive(Debug, Clone, PartialEq)]
pub struct GapRecord {
    pub id: String,
    pub camera_id: String,
    pub started_at: DateTime<Utc>,
    pub ended_at: DateTime<Utc>,
    /// `camstead_core::timeline::GapReason` as its wire name.
    pub reason: String,
}

/// A camera's continuous video: how many segments, their bytes, the oldest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SegmentStats {
    pub count: u64,
    pub bytes: u64,
    pub oldest: Option<DateTime<Utc>>,
}

/// A clip's copy on a target (a NAS folder or a bucket).
#[derive(Debug, Clone, PartialEq)]
pub struct ClipCopy {
    pub clip_id: String,
    pub target_id: String,
    pub copied_at: DateTime<Utc>,
    /// The hub still has its own file too.
    pub on_hub: bool,
}

/// A deleted clip's copy still to remove from its target.
#[derive(Debug, Clone, PartialEq)]
pub struct CopyDeletion {
    pub clip_id: String,
    pub target_id: String,
    pub camera_id: String,
    pub started_at: DateTime<Utc>,
}

/// Totals for `GET /v1/storage`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ClipStats {
    pub count: u64,
    pub bytes: u64,
    pub kept_count: u64,
    pub kept_bytes: u64,
}

type ClipRow = (
    String,
    String,
    String,
    i64,
    i64,
    String,
    bool,
    Option<String>,
    bool,
    Option<String>,
    Option<bool>,
    Option<String>,
    Option<bool>,
);

const CLIP_COLS: &str =
    "id, camera_id, started_at, duration_ms, size_bytes, kinds, kept, title, recording, thumbnail_event_id, manual, segment, timelapse";

fn clip_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ClipRow> {
    Ok((
        r.get(0)?,
        r.get(1)?,
        r.get(2)?,
        r.get(3)?,
        r.get(4)?,
        r.get(5)?,
        r.get(6)?,
        r.get(7)?,
        r.get(8)?,
        r.get(9)?,
        r.get(10)?,
        r.get(11)?,
        r.get(12)?,
    ))
}

fn build_clip(row: ClipRow) -> Result<ClipRecord> {
    let (id, camera_id, started_at, duration_ms, size_bytes, kinds, kept, title, recording, thumbnail_event_id, manual, segment, timelapse) =
        row;
    // Event clips always got a kind and an event picture; manual recordings
    // from before the column got neither.
    let manual = manual.unwrap_or(kinds.is_empty() && thumbnail_event_id.is_none());
    Ok(ClipRecord {
        id,
        camera_id,
        started_at: parse_ts(&started_at)?,
        duration_ms: duration_ms.max(0) as u64,
        size_bytes: size_bytes.max(0) as u64,
        kinds: kinds.split(',').filter_map(Detection::parse).collect(),
        kept,
        title,
        recording,
        thumbnail_event_id,
        manual,
        segment: match segment.as_deref() {
            Some("main") => Some(StreamId::Main),
            Some(_) => Some(StreamId::Sub),
            None => None,
        },
        timelapse: timelapse.unwrap_or(false),
    })
}

fn kinds_str(kinds: &[Detection]) -> String {
    kinds.iter().map(|k| k.as_str()).collect::<Vec<_>>().join(",")
}

impl Store {
    pub fn insert_clip(&self, c: &ClipRecord) -> Result<()> {
        self.with(|conn| {
            conn.execute(
                &format!("INSERT INTO clips({CLIP_COLS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)"),
                params![
                    c.id,
                    c.camera_id,
                    ts(&c.started_at),
                    c.duration_ms as i64,
                    c.size_bytes as i64,
                    kinds_str(&c.kinds),
                    c.kept,
                    c.title,
                    c.recording,
                    c.thumbnail_event_id,
                    c.manual,
                    c.segment.map(StreamId::as_str),
                    c.timelapse
                ],
            )?;
            Ok(())
        })
    }

    pub fn clip(&self, id: &str) -> Result<Option<ClipRecord>> {
        self.with(|c| {
            let row = c
                .query_row(&format!("SELECT {CLIP_COLS} FROM clips WHERE id = ?1"), [id], clip_row)
                .optional()?;
            row.map(build_clip).transpose()
        })
    }

    /// Newest first. `before` is a clip id (UUIDv7, time-ordered).
    pub fn clips(
        &self,
        camera_id: Option<&str>,
        kind: Option<Detection>,
        kept: Option<bool>,
        before: Option<&str>,
        limit: u32,
    ) -> Result<Vec<ClipRecord>> {
        self.clips_in(None, camera_id, kind, kept, before, limit)
    }

    /// [`Store::clips`] limited to the `only` cameras (None: every camera).
    pub fn clips_in(
        &self,
        only: Option<&[String]>,
        camera_id: Option<&str>,
        kind: Option<Detection>,
        kept: Option<bool>,
        before: Option<&str>,
        limit: u32,
    ) -> Result<Vec<ClipRecord>> {
        if only.is_some_and(<[String]>::is_empty) {
            return Ok(Vec::new());
        }
        self.with(|c| {
            // Continuous segments are on the timeline, not in History,
            // unless someone saved one.
            let mut sql = format!("SELECT {CLIP_COLS} FROM clips WHERE (segment IS NULL OR kept = 1)");
            let mut args: Vec<String> = Vec::new();
            if let Some(only) = only {
                sql.push_str(&camera_in(only, &mut args));
            }
            if let Some(cam) = camera_id {
                args.push(cam.to_string());
                sql.push_str(&format!(" AND camera_id = ?{}", args.len()));
            }
            if let Some(k) = kind {
                args.push(format!("%{}%", k.as_str()));
                sql.push_str(&format!(" AND kinds LIKE ?{}", args.len()));
            }
            if let Some(kept) = kept {
                sql.push_str(if kept { " AND kept = 1" } else { " AND kept = 0" });
            }
            if let Some(b) = before {
                args.push(b.to_string());
                sql.push_str(&format!(" AND id < ?{}", args.len()));
            }
            sql.push_str(&format!(" ORDER BY id DESC LIMIT {}", limit.clamp(1, 200)));
            let mut stmt = c.prepare(&sql)?;
            let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), clip_row)?;
            rows.map(|r| build_clip(r?)).collect()
        })
    }

    /// Progress of a clip being recorded (or done when `recording` is false).
    pub fn update_clip_progress(&self, id: &str, duration_ms: u64, size_bytes: u64, recording: bool) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE clips SET duration_ms = ?2, size_bytes = ?3, recording = ?4 WHERE id = ?1",
                params![id, duration_ms as i64, size_bytes as i64, recording],
            )?;
            Ok(())
        })
    }

    /// Add a detection kind; the first event linked becomes the thumbnail source.
    pub fn add_clip_kind(&self, id: &str, kind: Detection, event_id: &str) -> Result<()> {
        let Some(clip) = self.clip(id)? else { return Ok(()) };
        let mut kinds = clip.kinds.clone();
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
        self.with(|c| {
            c.execute(
                "UPDATE clips SET kinds = ?2, thumbnail_event_id = COALESCE(thumbnail_event_id, ?3) WHERE id = ?1",
                params![id, kinds_str(&kinds), event_id],
            )?;
            Ok(())
        })
    }

    pub fn set_clip_title(&self, id: &str, title: Option<&str>) -> Result<()> {
        self.with(|c| {
            c.execute("UPDATE clips SET title = ?2 WHERE id = ?1", params![id, title])?;
            Ok(())
        })
    }

    pub fn set_clip_kept(&self, id: &str, kept: bool) -> Result<()> {
        self.with(|c| {
            c.execute("UPDATE clips SET kept = ?2 WHERE id = ?1", params![id, kept])?;
            Ok(())
        })
    }

    pub fn set_clip_started_at(&self, id: &str, at: &DateTime<Utc>) -> Result<()> {
        self.with(|c| {
            c.execute("UPDATE clips SET started_at = ?2 WHERE id = ?1", params![id, ts(at)])?;
            Ok(())
        })
    }

    /// Delete a clip row; events that pointed at it keep their snapshot.
    pub fn delete_clip(&self, id: &str) -> Result<bool> {
        self.with(|c| {
            c.execute("UPDATE events SET clip_id = NULL WHERE clip_id = ?1", [id])?;
            Ok(c.execute("DELETE FROM clips WHERE id = ?1", [id])? > 0)
        })
    }

    /// Unkept clips that started before `cutoff` (to delete).
    pub fn expired_clips(&self, cutoff: &DateTime<Utc>) -> Result<Vec<String>> {
        self.with(|c| {
            // Continuous segments have their camera's own retention.
            let mut stmt = c.prepare("SELECT id FROM clips WHERE kept = 0 AND recording = 0 AND segment IS NULL AND started_at < ?1")?;
            let ids = stmt.query_map([ts(cutoff)], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            Ok(ids)
        })
    }

    /// A camera's finished clips since `since`: how many, their total
    /// length in ms, and when the oldest started (cloud recording's usage).
    pub fn clip_activity(&self, camera_id: &str, since: &DateTime<Utc>) -> Result<(u64, u64, Option<DateTime<Utc>>)> {
        self.with(|c| {
            let (n, ms, first): (i64, i64, Option<String>) = c.query_row(
                "SELECT COUNT(*), COALESCE(SUM(duration_ms), 0), MIN(started_at) FROM clips \
                 WHERE camera_id = ?1 AND recording = 0 AND segment IS NULL AND COALESCE(timelapse, 0) = 0 AND started_at >= ?2",
                rusqlite::params![camera_id, ts(since)],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
            let first = first.and_then(|s| DateTime::parse_from_rfc3339(&s).ok().map(|t| t.with_timezone(&Utc)));
            Ok((n.max(0) as u64, ms.max(0) as u64, first))
        })
    }

    pub fn clip_ids_for_camera(&self, camera_id: &str) -> Result<Vec<String>> {
        self.with(|c| {
            let mut stmt = c.prepare("SELECT id FROM clips WHERE camera_id = ?1")?;
            let ids = stmt.query_map([camera_id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            Ok(ids)
        })
    }

    /// Clips left open by a crash or restart are finished as they are.
    pub fn close_recording_clips(&self) -> Result<usize> {
        self.with(|c| Ok(c.execute("UPDATE clips SET recording = 0 WHERE recording = 1", [])?))
    }

    pub fn clip_stats(&self) -> Result<ClipStats> {
        self.with(|c| {
            Ok(c.query_row(
                "SELECT COUNT(*), COALESCE(SUM(size_bytes), 0), COALESCE(SUM(kept), 0), COALESCE(SUM(CASE WHEN kept = 1 THEN size_bytes ELSE 0 END), 0) FROM clips WHERE segment IS NULL OR kept = 1",
                [],
                |r| {
                    Ok(ClipStats {
                        count: r.get::<_, i64>(0)? as u64,
                        bytes: r.get::<_, i64>(1)? as u64,
                        kept_count: r.get::<_, i64>(2)? as u64,
                        kept_bytes: r.get::<_, i64>(3)? as u64,
                    })
                },
            )?)
        })
    }
}

// ---------------------------------------------------------------- automations (ADR 0038)

/// A stored automation: the rule as JSON (`camstead_core::automation::
/// AutomationRequest`, secrets included) and its last run (JSON too).
#[derive(Clone, PartialEq)]
pub struct AutomationRecord {
    pub id: String,
    pub rule: String,
    pub last_run: Option<String>,
    pub created_at: DateTime<Utc>,
}

impl std::fmt::Debug for AutomationRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AutomationRecord")
            .field("id", &self.id)
            .field("rule", &"<may hold a secret>")
            .finish_non_exhaustive()
    }
}

impl Store {
    /// Every automation, in order (one whose rule can't be opened is left
    /// out: only a changed file has one).
    pub fn automations(&self) -> Result<Vec<AutomationRecord>> {
        self.with(|c| {
            let mut stmt = c.prepare("SELECT id, rule, last_run, created_at FROM automations ORDER BY position, id")?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?;
            let mut out = Vec::new();
            for row in rows {
                let (id, stored, last_run, created_at) = row?;
                let Some(rule) = self.open_secret(Place::Automation(&id), &stored) else {
                    continue;
                };
                out.push(AutomationRecord {
                    id,
                    rule,
                    last_run,
                    created_at: parse_ts(&created_at)?,
                });
            }
            Ok(out)
        })
    }

    pub fn automation(&self, id: &str) -> Result<Option<AutomationRecord>> {
        Ok(self.automations()?.into_iter().find(|a| a.id == id))
    }

    /// A new automation, last in order.
    pub fn insert_automation(&self, a: &AutomationRecord) -> Result<()> {
        let rule = self.seal(Place::Automation(&a.id), &a.rule);
        self.with(|c| {
            c.execute(
                "INSERT INTO automations(id, position, rule, last_run, created_at) \
                 VALUES (?1, (SELECT COALESCE(MAX(position), 0) + 1 FROM automations), ?2, ?3, ?4)",
                params![a.id, rule, a.last_run, ts(&a.created_at)],
            )?;
            Ok(())
        })
    }

    /// A rule's new JSON; false when there's no such automation.
    pub fn update_automation(&self, id: &str, rule: &str) -> Result<bool> {
        let rule = self.seal(Place::Automation(id), rule);
        self.with(|c| Ok(c.execute("UPDATE automations SET rule = ?2 WHERE id = ?1", params![id, rule])? > 0))
    }

    pub fn set_automation_run(&self, id: &str, last_run: &str) -> Result<bool> {
        self.with(|c| Ok(c.execute("UPDATE automations SET last_run = ?2 WHERE id = ?1", params![id, last_run])? > 0))
    }

    pub fn delete_automation(&self, id: &str) -> Result<bool> {
        self.with(|c| Ok(c.execute("DELETE FROM automations WHERE id = ?1", [id])? > 0))
    }

    pub fn automation_count(&self) -> Result<usize> {
        self.with(|c| Ok(c.query_row("SELECT COUNT(*) FROM automations", [], |r| r.get::<_, i64>(0))?.max(0) as usize))
    }
}

// ---------------------------------------------------------------- continuous video (ADR 0036)

impl Store {
    /// A camera's clips and continuous segments that started in
    /// `[from, to)`, oldest first (the timeline). Time lapses are left out:
    /// their length isn't the time they cover.
    pub fn clips_between(&self, camera_id: &str, from: &DateTime<Utc>, to: &DateTime<Utc>) -> Result<Vec<ClipRecord>> {
        self.with(|c| {
            let mut stmt = c.prepare(&format!(
                "SELECT {CLIP_COLS} FROM clips WHERE camera_id = ?1 AND started_at >= ?2 AND started_at < ?3 \
                 AND COALESCE(timelapse, 0) = 0 ORDER BY started_at, id"
            ))?;
            let rows = stmt.query_map(params![camera_id, ts(from), ts(to)], clip_row)?;
            rows.map(|r| build_clip(r?)).collect()
        })
    }

    /// A camera's continuous segments that started at or after `from`,
    /// oldest first.
    pub fn segments_from(&self, camera_id: &str, from: &DateTime<Utc>, limit: u32) -> Result<Vec<ClipRecord>> {
        self.with(|c| {
            let mut stmt = c.prepare(&format!(
                "SELECT {CLIP_COLS} FROM clips WHERE camera_id = ?1 AND segment IS NOT NULL AND started_at >= ?2 \
                 ORDER BY started_at, id LIMIT ?3"
            ))?;
            let rows = stmt.query_map(params![camera_id, ts(from), limit], clip_row)?;
            rows.map(|r| build_clip(r?)).collect()
        })
    }

    /// A camera's continuous video (saved segments left out: they're
    /// History clips now).
    pub fn segment_stats(&self, camera_id: &str) -> Result<SegmentStats> {
        self.with(|c| {
            let (n, bytes, oldest): (i64, i64, Option<String>) = c.query_row(
                "SELECT COUNT(*), COALESCE(SUM(size_bytes), 0), MIN(started_at) FROM clips \
                 WHERE camera_id = ?1 AND segment IS NOT NULL AND kept = 0",
                [camera_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
            Ok(SegmentStats {
                count: n.max(0) as u64,
                bytes: bytes.max(0) as u64,
                oldest: parse_ts_opt(oldest)?,
            })
        })
    }

    /// Every camera's continuous video: (segments, bytes).
    pub fn continuous_totals(&self) -> Result<(u64, u64)> {
        self.with(|c| {
            let (n, bytes): (i64, i64) = c.query_row(
                "SELECT COUNT(*), COALESCE(SUM(size_bytes), 0) FROM clips WHERE segment IS NOT NULL AND kept = 0",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            Ok((n.max(0) as u64, bytes.max(0) as u64))
        })
    }

    /// Segments still marked as being written (after a crash or hard stop).
    pub fn open_segments(&self) -> Result<Vec<String>> {
        self.with(|c| {
            let mut stmt = c.prepare("SELECT id FROM clips WHERE segment IS NOT NULL AND recording = 1")?;
            let ids = stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            Ok(ids)
        })
    }

    /// A camera's unsaved, finished segments that started before `cutoff`.
    pub fn expired_segments(&self, camera_id: &str, cutoff: &DateTime<Utc>, limit: u32) -> Result<Vec<String>> {
        self.with(|c| {
            let mut stmt = c.prepare(
                "SELECT id FROM clips WHERE camera_id = ?1 AND segment IS NOT NULL AND kept = 0 AND recording = 0 \
                 AND started_at < ?2 ORDER BY started_at LIMIT ?3",
            )?;
            let ids = stmt
                .query_map(params![camera_id, ts(cutoff), limit], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(ids)
        })
    }

    /// The oldest unsaved, finished segments whose video is on the hub:
    /// what "delete oldest" frees before any event clip (`disk.rs`).
    pub fn oldest_segments_on_hub(&self, limit: u32) -> Result<Vec<String>> {
        self.with(|c| {
            let mut stmt = c.prepare(
                "SELECT id FROM clips WHERE kept = 0 AND recording = 0 AND segment IS NOT NULL \
                 AND (id NOT IN (SELECT clip_id FROM clip_copies) OR id IN (SELECT clip_id FROM clip_copies WHERE on_hub = 1)) \
                 ORDER BY started_at, id LIMIT ?1",
            )?;
            let rows = stmt.query_map([limit], |r| r.get(0))?;
            Ok(rows.collect::<rusqlite::Result<Vec<String>>>()?)
        })
    }

    pub fn insert_gap(&self, g: &GapRecord) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT OR REPLACE INTO recording_gaps(id, camera_id, started_at, ended_at, reason) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![g.id, g.camera_id, ts(&g.started_at), ts(&g.ended_at), g.reason],
            )?;
            Ok(())
        })
    }

    /// A camera's gaps that overlap `[from, to)`, oldest first.
    pub fn gaps_between(&self, camera_id: &str, from: &DateTime<Utc>, to: &DateTime<Utc>) -> Result<Vec<GapRecord>> {
        self.with(|c| {
            let mut stmt = c.prepare(
                "SELECT id, camera_id, started_at, ended_at, reason FROM recording_gaps \
                 WHERE camera_id = ?1 AND started_at < ?3 AND ended_at > ?2 ORDER BY started_at",
            )?;
            let rows = stmt.query_map(params![camera_id, ts(from), ts(to)], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })?;
            let mut out = Vec::new();
            for row in rows {
                let (id, camera_id, started_at, ended_at, reason) = row?;
                out.push(GapRecord {
                    id,
                    camera_id,
                    started_at: parse_ts(&started_at)?,
                    ended_at: parse_ts(&ended_at)?,
                    reason,
                });
            }
            Ok(out)
        })
    }

    /// Gaps of `camera_id` that ended before `cutoff`, and those of cameras
    /// that are gone.
    pub fn prune_gaps(&self, camera_id: &str, cutoff: &DateTime<Utc>) -> Result<usize> {
        self.with(|c| {
            let n = c.execute(
                "DELETE FROM recording_gaps WHERE camera_id = ?1 AND ended_at < ?2",
                params![camera_id, ts(cutoff)],
            )?;
            let gone = c.execute("DELETE FROM recording_gaps WHERE camera_id NOT IN (SELECT id FROM cameras)", [])?;
            Ok(n + gone)
        })
    }

    /// A camera's events that started in `[from, to)`, oldest first.
    pub fn events_between(&self, camera_id: &str, from: &DateTime<Utc>, to: &DateTime<Utc>) -> Result<Vec<EventRecord>> {
        self.with(|c| {
            let mut stmt = c.prepare(
                "SELECT id, camera_id, kind, started_at, ended_at, has_snapshot, (SELECT c.id FROM clips c WHERE c.id = events.clip_id) \
                 FROM events WHERE camera_id = ?1 AND started_at >= ?2 AND started_at < ?3 ORDER BY started_at, id",
            )?;
            let rows = stmt.query_map(params![camera_id, ts(from), ts(to)], event_row)?;
            rows.map(|r| build_event(r?)).collect()
        })
    }
}

// ---------------------------------------------------------------- groups

impl Store {
    /// Every group in the owner's order, each with its cameras in the
    /// cameras' order.
    pub fn groups(&self) -> Result<Vec<Group>> {
        self.with(|c| {
            let mut stmt = c.prepare("SELECT id, name FROM groups ORDER BY position, id")?;
            let mut groups: Vec<Group> = stmt
                .query_map([], |r| {
                    Ok(Group {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        camera_ids: Vec::new(),
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            let index: std::collections::HashMap<String, usize> = groups.iter().enumerate().map(|(i, g)| (g.id.clone(), i)).collect();
            let mut stmt = c.prepare(
                "SELECT gc.group_id, gc.camera_id FROM group_cameras gc JOIN cameras c ON c.id = gc.camera_id ORDER BY c.created_at, c.id",
            )?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            for row in rows {
                let (group, camera) = row?;
                if let Some(&i) = index.get(&group) {
                    groups[i].camera_ids.push(camera);
                }
            }
            Ok(groups)
        })
    }

    fn set_group_cameras(c: &Connection, group_id: &str, camera_ids: &[String]) -> Result<()> {
        c.execute("DELETE FROM group_cameras WHERE group_id = ?1", [group_id])?;
        for camera in camera_ids {
            c.execute(
                "INSERT OR IGNORE INTO group_cameras(group_id, camera_id) VALUES (?1, ?2)",
                params![group_id, camera],
            )?;
        }
        Ok(())
    }

    /// A new group, last in the order. Its cameras must exist.
    pub fn insert_group(&self, group: &Group, created_at: &DateTime<Utc>) -> Result<()> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            tx.execute(
                "INSERT INTO groups(id, name, position, created_at)
                 VALUES (?1, ?2, (SELECT COALESCE(MAX(position), -1) + 1 FROM groups), ?3)",
                params![group.id, group.name, ts(created_at)],
            )?;
            Self::set_group_cameras(&tx, &group.id, &group.camera_ids)?;
            tx.commit()?;
            Ok(())
        })
    }

    /// Replace a group's name and cameras; false when there's no such group.
    pub fn update_group(&self, group: &Group) -> Result<bool> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            if tx.execute("UPDATE groups SET name = ?2 WHERE id = ?1", params![group.id, group.name])? == 0 {
                return Ok(false);
            }
            Self::set_group_cameras(&tx, &group.id, &group.camera_ids)?;
            tx.commit()?;
            Ok(true)
        })
    }

    pub fn delete_group(&self, id: &str) -> Result<bool> {
        self.with(|c| Ok(c.execute("DELETE FROM groups WHERE id = ?1", [id])? > 0))
    }

    /// `ids` in their new order (the caller checks it names every group once).
    pub fn set_group_order(&self, ids: &[String]) -> Result<()> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            for (position, id) in ids.iter().enumerate() {
                tx.execute("UPDATE groups SET position = ?2 WHERE id = ?1", params![id, position as i64])?;
            }
            tx.commit()?;
            Ok(())
        })
    }

    /// Forget deleted groups and cameras in every device's scope and every
    /// unused invite's, and deleted cameras in their per-camera permissions
    /// (ADR 0046). Returns the devices whose scope or permissions changed.
    pub fn drop_from_scopes(&self, group_ids: &[String], camera_ids: &[String]) -> Result<Vec<String>> {
        if group_ids.is_empty() && camera_ids.is_empty() {
            return Ok(Vec::new());
        }
        let prune = |json: String| -> Result<Option<String>> {
            let mut scope = parse_scope(Some(json))?;
            let before = (scope.groups.len(), scope.cameras.len());
            scope.groups.retain(|g| !group_ids.contains(g));
            scope.cameras.retain(|c| !camera_ids.contains(c));
            if before == (scope.groups.len(), scope.cameras.len()) {
                return Ok(None);
            }
            scope_json(&scope)
        };
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let mut changed = Vec::new();
            for (table, key) in [("devices", "id"), ("pairing_codes", "code_hash")] {
                let rows: Vec<(String, String)> = tx
                    .prepare(&format!("SELECT {key}, scope_json FROM {table} WHERE scope_json IS NOT NULL"))?
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<rusqlite::Result<_>>()?;
                for (id, json) in rows {
                    if let Some(json) = prune(json)? {
                        tx.execute(&format!("UPDATE {table} SET scope_json = ?2 WHERE {key} = ?1"), params![id, json])?;
                        if table == "devices" {
                            changed.push(id);
                        }
                    }
                }
                if camera_ids.is_empty() {
                    continue;
                }
                let rows: Vec<(String, String)> = tx
                    .prepare(&format!(
                        "SELECT {key}, permissions_json FROM {table} WHERE permissions_json IS NOT NULL"
                    ))?
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<rusqlite::Result<_>>()?;
                for (id, json) in rows {
                    let (default, mut cameras) = parse_permissions(Some(json))?;
                    let before = cameras.0.len();
                    cameras.0.retain(|c, _| !camera_ids.contains(c));
                    if cameras.0.len() == before {
                        continue;
                    }
                    let json = permissions_json(&default, &cameras)?;
                    tx.execute(
                        &format!("UPDATE {table} SET permissions_json = ?2 WHERE {key} = ?1"),
                        params![id, json],
                    )?;
                    if table == "devices" && !changed.contains(&id) {
                        changed.push(id);
                    }
                }
            }
            tx.commit()?;
            Ok(changed)
        })
    }
}

// ---------------------------------------------------------------- homes

impl Store {
    /// Remember a rejoin token's `jti` until `expires_at`. False when it was
    /// used before (a replay).
    pub fn use_token(&self, jti: &str, expires_at: &DateTime<Utc>) -> Result<bool> {
        self.with(|c| {
            Ok(c.execute(
                "INSERT OR IGNORE INTO used_tokens(jti, expires_at) VALUES (?1, ?2)",
                params![jti, ts(expires_at)],
            )? > 0)
        })
    }

    /// Forget tokens that expired before `now` (they can't be used anyway).
    pub fn prune_used_tokens(&self, now: &DateTime<Utc>) -> Result<usize> {
        self.with(|c| Ok(c.execute("DELETE FROM used_tokens WHERE expires_at < ?1", [ts(now)])?))
    }

    /// A phone rejoins as owner: every owner becomes an admin and `dev`
    /// is added as the owner, in one transaction (one owner per hub).
    /// Returns the devices that were demoted.
    pub fn rejoin_owner(&self, dev: &DeviceRecord, token_hash: &str) -> Result<Vec<String>> {
        let (scope, guest) = (scope_json(&Scope::everything())?, guest_json(None)?);
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let demoted: Vec<String> = tx
                .prepare("SELECT id FROM devices WHERE role = 'owner'")?
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            tx.execute(
                "UPDATE devices SET role = 'admin', scope_json = NULL, guest_json = NULL, permissions_json = NULL WHERE role = 'owner'",
                [],
            )?;
            tx.execute(
                "INSERT INTO devices(id, name, platform, role, token_hash, public_key, push_json, paired_at, last_seen_at, scope_json, guest_json)
                 VALUES (?1, ?2, ?3, 'owner', ?4, ?5, NULL, ?6, ?7, ?8, ?9)",
                params![
                    dev.id,
                    dev.name,
                    dev.platform.as_str(),
                    token_hash,
                    dev.public_key,
                    ts(&dev.paired_at),
                    dev.last_seen_at.as_ref().map(ts),
                    scope,
                    guest
                ],
            )?;
            tx.commit()?;
            Ok(demoted)
        })
    }

    /// Every row of `tables` (a backup's configuration). Blobs aren't kept
    /// (none of the configuration tables has any). Secrets come out opened
    /// (a backup is sealed with the owner's own key; the hub it's restored
    /// on keeps them its way), the store's own rows not at all.
    pub fn export_tables(&self, tables: &[&str]) -> Result<std::collections::BTreeMap<String, Rows>> {
        use rusqlite::types::ValueRef;
        self.with(|c| {
            let mut out = std::collections::BTreeMap::new();
            for table in tables {
                let mut stmt = c.prepare(&format!("SELECT * FROM {table}"))?;
                let names: Vec<String> = stmt.column_names().into_iter().map(str::to_string).collect();
                let mut rows = stmt.query([])?;
                let mut list = Rows::new();
                while let Some(row) = rows.next()? {
                    let mut obj = serde_json::Map::new();
                    for (i, name) in names.iter().enumerate() {
                        let v = match row.get_ref(i)? {
                            ValueRef::Null | ValueRef::Blob(_) => serde_json::Value::Null,
                            ValueRef::Integer(n) => serde_json::Value::from(n),
                            ValueRef::Real(f) => serde_json::Value::from(f),
                            ValueRef::Text(t) => serde_json::Value::from(String::from_utf8_lossy(t).into_owned()),
                        };
                        obj.insert(name.clone(), v);
                    }
                    if self.open_row(table, &mut obj) {
                        list.push(obj);
                    }
                }
                out.insert((*table).to_string(), list);
            }
            Ok(out)
        })
    }

    /// An exported row with its secrets opened; false to leave it out (the
    /// store's own rows, and secrets that can't be opened where the row is
    /// nothing without them).
    fn open_row(&self, table: &str, row: &mut serde_json::Map<String, serde_json::Value>) -> bool {
        use serde_json::Value;
        let text = |row: &serde_json::Map<String, Value>, k: &str| row.get(k).and_then(Value::as_str).map(str::to_string);
        match table {
            "meta" => {
                let Some(key) = text(row, "key") else { return false };
                if key.starts_with(OWN_META) {
                    return false;
                }
                if !SECRET_META.contains(&key.as_str()) {
                    return true;
                }
                match text(row, "value").and_then(|v| self.open_secret(Place::Meta(&key), &v)) {
                    Some(v) => {
                        row.insert("value".into(), Value::from(v));
                        true
                    }
                    None => false,
                }
            }
            "cameras" => {
                let id = text(row, "id").unwrap_or_default();
                let place = Place::CameraPassword(&id);
                let lost = row.get("password_lost").and_then(Value::as_i64).unwrap_or(0) != 0;
                match text(row, "password").filter(|_| !lost).and_then(|p| self.open_secret(place, &p)) {
                    Some(p) => {
                        row.insert("password".into(), Value::from(p));
                    }
                    None => {
                        row.insert("password".into(), Value::from(""));
                        row.insert("password_lost".into(), Value::from(1));
                    }
                }
                let pending = text(row, "pending_password").and_then(|p| self.open_secret(place, &p));
                row.insert("pending_password".into(), pending.map_or(Value::Null, Value::from));
                if let Some(sealed) = text(row, "cloud_password") {
                    match self.open_secret(Place::CameraCloudPassword(&id), &sealed) {
                        Some(c) => {
                            row.insert("cloud_password".into(), Value::from(c));
                        }
                        None => {
                            row.insert("cloud_password".into(), Value::Null);
                            row.insert("password_lost".into(), Value::from(1));
                        }
                    }
                }
                true
            }
            "automations" => {
                let id = text(row, "id").unwrap_or_default();
                match text(row, "rule").and_then(|r| self.open_secret(Place::Automation(&id), &r)) {
                    Some(rule) => {
                        row.insert("rule".into(), Value::from(rule));
                        true
                    }
                    None => false,
                }
            }
            "clip_targets" => {
                let place = text(row, "place").unwrap_or_default();
                let config = text(row, "config").and_then(|c| self.open_secret(Place::ClipTarget(&place), &c));
                row.insert("config".into(), Value::from(config.unwrap_or_default()));
                true
            }
            _ => true,
        }
    }

    /// A row to import, its secrets sealed the way this store keeps them;
    /// false to leave it out (another store's own rows).
    fn seal_row(&self, table: &str, row: &mut serde_json::Map<String, serde_json::Value>) -> bool {
        use serde_json::Value;
        let text = |row: &serde_json::Map<String, Value>, k: &str| row.get(k).and_then(Value::as_str).map(str::to_string);
        let seal = |row: &mut serde_json::Map<String, Value>, column: &str, place: Place<'_>| {
            if let Some(v) = text(row, column) {
                row.insert(column.into(), Value::from(self.seal(place, &v)));
            }
        };
        match table {
            "meta" => {
                let key = text(row, "key").unwrap_or_default();
                if key.starts_with(OWN_META) {
                    return false;
                }
                if SECRET_META.contains(&key.as_str()) {
                    seal(row, "value", Place::Meta(&key));
                }
            }
            "cameras" => {
                let id = text(row, "id").unwrap_or_default();
                seal(row, "password", Place::CameraPassword(&id));
                seal(row, "pending_password", Place::CameraPassword(&id));
                seal(row, "cloud_password", Place::CameraCloudPassword(&id));
            }
            "automations" => {
                let id = text(row, "id").unwrap_or_default();
                seal(row, "rule", Place::Automation(&id));
            }
            "clip_targets" => {
                let place = text(row, "place").unwrap_or_default();
                seal(row, "config", Place::ClipTarget(&place));
            }
            _ => {}
        }
        true
    }

    /// Replace `tables` with `data`'s rows (restoring a backup), in one
    /// transaction. Columns this version doesn't have are left out; missing
    /// ones take their default. Tables absent from `data` are emptied too.
    /// Secrets come in plain ([`Self::export_tables`]) and are sealed when
    /// this store seals; its own `meta` rows stay.
    pub fn import_tables(&self, tables: &[&str], data: &std::collections::BTreeMap<String, Rows>) -> Result<()> {
        let data: std::collections::BTreeMap<String, Rows> = data
            .iter()
            .map(|(table, rows)| {
                let rows = rows
                    .iter()
                    .cloned()
                    .filter_map(|mut row| self.seal_row(table, &mut row).then_some(row))
                    .collect();
                (table.clone(), rows)
            })
            .collect();
        let data = &data;
        use rusqlite::types::Value as Sql;
        let to_sql = |v: &serde_json::Value| -> Sql {
            match v {
                serde_json::Value::Null => Sql::Null,
                serde_json::Value::Bool(b) => Sql::Integer(i64::from(*b)),
                serde_json::Value::Number(n) => match n.as_i64() {
                    Some(i) => Sql::Integer(i),
                    None => Sql::Real(n.as_f64().unwrap_or_default()),
                },
                serde_json::Value::String(s) => Sql::Text(s.clone()),
                other => Sql::Text(other.to_string()),
            }
        };
        self.with(|c| {
            // Rows reference each other (devices ← presence, cameras ←
            // group_cameras): checked again once everything is in.
            c.pragma_update(None, "foreign_keys", "OFF")?;
            let done = (|| -> Result<()> {
                let tx = c.unchecked_transaction()?;
                for table in tables {
                    let columns: Vec<String> = tx
                        .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))?
                        .query_map([], |r| r.get(0))?
                        .collect::<rusqlite::Result<_>>()?;
                    if *table == "devices" {
                        tx.execute("DELETE FROM presence", [])?;
                    }
                    if *table == "meta" {
                        tx.execute(
                            "DELETE FROM meta WHERE substr(key, 1, ?1) != ?2",
                            params![OWN_META.len() as i64, OWN_META],
                        )?;
                    } else {
                        tx.execute(&format!("DELETE FROM {table}"), [])?;
                    }
                    for row in data.get(*table).into_iter().flatten() {
                        let cols: Vec<&String> = row.keys().filter(|k| columns.contains(k)).collect();
                        if cols.is_empty() {
                            continue;
                        }
                        let names = cols.iter().map(|c| c.as_str()).collect::<Vec<_>>().join(", ");
                        let marks = (1..=cols.len()).map(|i| format!("?{i}")).collect::<Vec<_>>().join(", ");
                        let values: Vec<Sql> = cols.iter().map(|k| to_sql(&row[k.as_str()])).collect();
                        tx.execute(
                            &format!("INSERT INTO {table}({names}) VALUES ({marks})"),
                            rusqlite::params_from_iter(values),
                        )?;
                    }
                }
                for table in tables {
                    let broken = tx
                        .prepare(&format!("SELECT 1 FROM pragma_foreign_key_check('{table}') LIMIT 1"))?
                        .exists([])?;
                    if broken {
                        return Err(StoreError::Corrupt(format!("restored rows of {table} reference missing rows")));
                    }
                }
                tx.commit()?;
                Ok(())
            })();
            c.pragma_update(None, "foreign_keys", "ON")?;
            done
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use camstead_core::api::PushProvider;
    use chrono::Duration;

    thread_local! {
        /// Stops [`Store::seal_plain`] before its commit (a crash there).
        pub(super) static FAIL_SEALING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    fn t(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn cam(id: &str) -> CameraRecord {
        CameraRecord {
            id: id.into(),
            name: "Living Room".into(),
            brand: "reolink".into(),
            host: "192.0.2.157".into(),
            username: "admin".into(),
            password: "pw".into(),
            https_port: 443,
            rtsp_port: 554,
            info_json: "{}".into(),
            created_at: t("2026-10-04T20:00:00Z"),
            password_lost: false,
            cloud_password: None,
        }
    }

    #[test]
    fn automations_keep_their_order_and_their_last_run() {
        let s = Store::open_in_memory().unwrap();
        let at = chrono::DateTime::parse_from_rfc3339("2026-10-17T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        for (id, rule) in [("b", r#"{"name":"second"}"#), ("a", r#"{"name":"first"}"#)] {
            s.insert_automation(&AutomationRecord {
                id: id.into(),
                rule: rule.into(),
                last_run: None,
                created_at: at,
            })
            .unwrap();
        }
        let ids: Vec<String> = s.automations().unwrap().into_iter().map(|a| a.id).collect();
        assert_eq!(ids, ["b", "a"], "the order they were made in");
        assert!(s.set_automation_run("a", r#"{"ok":true}"#).unwrap());
        assert!(s.update_automation("a", r#"{"name":"renamed"}"#).unwrap());
        let a = s.automation("a").unwrap().unwrap();
        assert_eq!(
            (a.rule.as_str(), a.last_run.as_deref()),
            (r#"{"name":"renamed"}"#, Some(r#"{"ok":true}"#))
        );
        assert!(!format!("{a:?}").contains("renamed"), "the rule may hold a secret: never printed");
        // A backup carries them.
        let data = s.export_tables(CONFIG_TABLES).unwrap();
        let b = Store::open_in_memory().unwrap();
        b.import_tables(CONFIG_TABLES, &data).unwrap();
        assert_eq!(b.automation_count().unwrap(), 2);
        assert!(s.delete_automation("a").unwrap() && !s.delete_automation("a").unwrap());
        assert!(!s.update_automation("a", "{}").unwrap());
    }

    #[test]
    fn a_time_lapse_is_kept_out_of_the_timeline_and_event_activity() {
        let s = Store::open_in_memory().unwrap();
        let at = chrono::DateTime::parse_from_rfc3339("2026-10-17T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        for (id, timelapse) in [("clip", false), ("lapse", true)] {
            s.insert_clip(&ClipRecord {
                id: id.into(),
                camera_id: "c".into(),
                started_at: at,
                duration_ms: 2000,
                size_bytes: 10,
                kinds: vec![],
                kept: true,
                title: None,
                recording: false,
                thumbnail_event_id: None,
                manual: false,
                segment: None,
                timelapse,
            })
            .unwrap();
        }
        assert!(s.clip("lapse").unwrap().unwrap().timelapse);
        assert!(!s.clip("clip").unwrap().unwrap().timelapse);
        let day = s
            .clips_between("c", &(at - chrono::Duration::hours(1)), &(at + chrono::Duration::hours(1)))
            .unwrap();
        assert_eq!(day.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["clip"]);
        assert_eq!(s.clip_activity("c", &(at - chrono::Duration::hours(1))).unwrap().0, 1);
        // History lists both.
        assert_eq!(s.clips(None, None, None, None, 10).unwrap().len(), 2);
    }

    #[test]
    fn camera_crud() {
        let s = Store::open_in_memory().unwrap();
        s.insert_camera(&cam("c1")).unwrap();
        assert_eq!(s.cameras().unwrap().len(), 1);
        assert!(s.rename_camera("c1", "Porch").unwrap());
        assert_eq!(s.camera("c1").unwrap().unwrap().name, "Porch");
        assert!(!format!("{:?}", s.camera("c1").unwrap().unwrap()).contains("pw\""));
        // Sound alert choices (ADR 0117): none until set.
        assert_eq!(s.camera_sound("c1").unwrap(), None);
        assert!(s.set_camera_sound("c1", r#"{"loud":true}"#).unwrap());
        assert_eq!(s.camera_sound("c1").unwrap().as_deref(), Some(r#"{"loud":true}"#));
        assert!(!s.set_camera_sound("nope", "{}").unwrap());
        assert_eq!(s.camera_sound("nope").unwrap(), None);
        // The hub's AI per camera (ADR 0113): on until turned off.
        assert_eq!(s.camera_ai_describe("c1").unwrap(), AiDescribe::Everything);
        assert!(s.set_camera_ai_describe("c1", AiDescribe::People).unwrap());
        assert_eq!(s.camera_ai_describe("c1").unwrap(), AiDescribe::People);
        assert!(!s.camera_ai_off("c1").unwrap());
        assert!(s.set_camera_ai_off("c1", true).unwrap());
        assert!(s.camera_ai_off("c1").unwrap());
        assert!(s.set_camera_ai_off("c1", false).unwrap());
        assert!(!s.camera_ai_off("c1").unwrap());
        assert!(s.delete_camera("c1").unwrap());
        assert!(s.cameras().unwrap().is_empty());
    }

    #[test]
    fn a_new_password_waits_beside_the_old_one_until_it_is_kept() {
        let s = Store::open_in_memory().unwrap();
        s.insert_camera(&cam("c1")).unwrap();
        assert_eq!(s.pending_password("c1").unwrap(), None);
        assert!(!s.commit_pending_password("c1").unwrap());
        s.set_pending_password("c1", Some("n3w-strong")).unwrap();
        assert_eq!(s.pending_password("c1").unwrap().as_deref(), Some("n3w-strong"));
        assert_eq!(s.cameras_with_pending_password().unwrap(), vec!["c1".to_string()]);
        // Until it's kept, the camera's password is the old one.
        assert_eq!(s.camera("c1").unwrap().unwrap().password, "pw");
        assert!(s.commit_pending_password("c1").unwrap());
        assert_eq!(s.camera("c1").unwrap().unwrap().password, "n3w-strong");
        assert_eq!(s.pending_password("c1").unwrap(), None);
        assert!(s.cameras_with_pending_password().unwrap().is_empty());
        // Forgotten instead: the old one stays.
        s.set_pending_password("c1", Some("other-one")).unwrap();
        s.set_pending_password("c1", None).unwrap();
        assert_eq!(s.camera("c1").unwrap().unwrap().password, "n3w-strong");
        assert!(s.set_camera_host("c1", "192.168.1.60").unwrap());
        assert_eq!(s.camera("c1").unwrap().unwrap().host, "192.168.1.60");
    }

    #[test]
    fn devices_by_token_hash_and_push() {
        let s = Store::open_in_memory().unwrap();
        let dev = DeviceRecord {
            id: "d1".into(),
            name: "Pixel 9".into(),
            platform: Platform::Android,
            role: Role::Owner,
            public_key: Some("pk".into()),
            push: None,
            paired_at: t("2026-10-04T20:00:00Z"),
            last_seen_at: None,
            scope: Scope::everything(),
            guest: None,
            notifications: Default::default(),
            permissions: Default::default(),
            camera_permissions: Default::default(),
        };
        s.insert_device(&dev, "hash1").unwrap();
        assert_eq!(s.device_by_token_hash("hash1").unwrap().unwrap().id, "d1");
        assert!(s.device_by_token_hash("nope").unwrap().is_none());
        let push = PushRegistration {
            provider: Some(PushProvider::Fcm),
            token: Some("tok".into()),
            public_key: None,
            web_push: None,
        };
        s.set_device_push("d1", Some(&push)).unwrap();
        assert_eq!(s.devices().unwrap()[0].push, Some(push));
        assert_eq!(s.device_count().unwrap(), 1);

        // What it hears about: every alert until it says otherwise.
        assert_eq!(s.devices().unwrap()[0].notifications, NotificationSettings::default());
        let quiet = NotificationSettings {
            cameras: None,
            muted_kinds: vec![Detection::Motion],
            muted_cameras: vec!["c1".into()],
            home_cameras: vec!["c2".into()],
            camera_muted_kinds: [("c2".to_string(), vec![Detection::Pet])].into(),
            quiet_hours: Some(camstead_core::api::QuietHours {
                days: vec![camstead_core::api::Weekday::Mon],
                start: "22:00".into(),
                end: "07:00".into(),
                time_zone: "Europe/Paris".into(),
            }),
            pictures: false,
        };
        s.set_device_notifications("d1", &quiet).unwrap();
        assert_eq!(s.device_by_token_hash("hash1").unwrap().unwrap().notifications, quiet);
        // Switches per camera, with a snooze (ADR 0019, 2026-12-13).
        let switches = NotificationSettings {
            cameras: Some(
                [(
                    "c1".to_string(),
                    camstead_core::api::CameraAlerts {
                        home: [(Detection::Person, true)].into(),
                        away: [(Detection::Pet, false)].into(),
                        snoozed_until: Some(DateTime::from_timestamp(1_797_000_000, 0).unwrap()),
                    },
                )]
                .into(),
            ),
            ..NotificationSettings::default()
        };
        s.set_device_notifications("d1", &switches).unwrap();
        assert_eq!(s.devices().unwrap()[0].notifications, switches);
        s.set_device_notifications("d1", &NotificationSettings::default()).unwrap();
        assert_eq!(s.devices().unwrap()[0].notifications, NotificationSettings::default());
        let stored: Option<String> = s
            .with(|c| Ok(c.query_row("SELECT notifications_json FROM devices", [], |r| r.get(0))?))
            .unwrap();
        assert_eq!(stored, None, "the default is stored as NULL");
    }

    #[test]
    fn presence_is_kept_per_device_and_goes_with_it() {
        let s = Store::open_in_memory().unwrap();
        for id in ["d1", "d2"] {
            let dev = DeviceRecord {
                id: id.into(),
                name: id.into(),
                platform: Platform::Ios,
                role: Role::Member,
                public_key: None,
                push: None,
                paired_at: t("2026-10-04T20:00:00Z"),
                last_seen_at: None,
                scope: Scope::everything(),
                guest: None,
                notifications: Default::default(),
                permissions: Default::default(),
                camera_permissions: Default::default(),
            };
            s.insert_device(&dev, &format!("hash-{id}")).unwrap();
        }
        let (at, later) = (t("2026-10-08T08:00:00Z"), t("2026-10-08T09:00:00Z"));
        s.set_presence("d1", true, &at).unwrap();
        s.set_presence("d2", true, &at).unwrap();
        s.set_presence("d1", false, &later).unwrap();
        assert_eq!(s.presences().unwrap(), vec![("d1".into(), false, later), ("d2".into(), true, at)]);
        assert!(s.clear_presence("d2").unwrap());
        assert!(!s.clear_presence("d2").unwrap());
        assert!(s.delete_device("d1").unwrap());
        assert!(s.presences().unwrap().is_empty(), "removed with its device");
    }

    #[test]
    fn pairing_codes_are_single_use_and_expire() {
        let s = Store::open_in_memory().unwrap();
        let now = t("2026-10-04T20:00:00Z");
        s.insert_pairing_code("h", None, &(now + Duration::minutes(10))).unwrap();
        assert_eq!(s.pairing_code_hashes(&now).unwrap(), ["h"]);
        assert_eq!(s.take_pairing_code("h", &now).unwrap(), Some(CodeGrant::default()));
        assert_eq!(s.take_pairing_code("h", &now).unwrap(), None, "single use");
        s.insert_pairing_code("old", None, &(now - Duration::minutes(1))).unwrap();
        assert!(s.pairing_code_hashes(&now).unwrap().is_empty(), "expired codes aren't offered");
        assert_eq!(s.take_pairing_code("old", &now).unwrap(), None, "expired");
    }

    fn ask(id: &str, key: &str, now: DateTime<Utc>) -> PairRequestRecord {
        PairRequestRecord {
            id: id.into(),
            public_key: key.into(),
            device_name: format!("Phone {id}"),
            platform: Platform::Android,
            away: false,
            requested_at: now,
            expires_at: now + Duration::hours(24),
            state: PairRequestState::Pending,
            closed_at: None,
            role: None,
            device_id: None,
        }
    }

    /// ADR 0107: a console code starts a few requests and stays; one per
    /// key; a cap on pending ones; never from an invite.
    #[test]
    fn access_requests_start_from_console_codes() {
        let s = Store::open_in_memory().unwrap();
        let now = t("2026-10-26T10:00:00Z");
        s.insert_pairing_code("console", None, &(now + Duration::minutes(10))).unwrap();
        let invite = CodeGrant {
            role: Some(Role::Viewer),
            ..CodeGrant::default()
        };
        s.insert_invite("invite", None, &(now + Duration::minutes(10)), &invite).unwrap();
        let start = |id: &str, key: &str, code: &str| {
            s.insert_pair_request(code, &ask(id, key, now), &format!("t-{id}"), &now, 3, 2)
                .unwrap()
        };

        assert_eq!(start("r0", "k0", "invite"), PairRequestStart::CodeInvalid, "invites pair directly");
        assert_eq!(start("r0", "k0", "nope"), PairRequestStart::CodeInvalid);
        assert_eq!(start("r1", "k1", "console"), PairRequestStart::Started { replaced: vec![] });
        // The same key asks again: the old request goes.
        assert_eq!(
            start("r2", "k1", "console"),
            PairRequestStart::Started {
                replaced: vec!["r1".into()]
            }
        );
        assert!(s.pair_request("r1").unwrap().is_none());
        assert_eq!(start("r3", "k3", "console"), PairRequestStart::Started { replaced: vec![] });
        // Two pending is the cap here; the code has started three (its limit).
        assert_eq!(start("r4", "k4", "console"), PairRequestStart::CodeInvalid);
        s.insert_pairing_code("console2", None, &(now + Duration::minutes(10))).unwrap();
        assert_eq!(start("r4", "k4", "console2"), PairRequestStart::TooMany);
        assert!(s.pair_request("r2").unwrap().is_some(), "a refused start replaces nothing");
        let pending: Vec<String> = s.pending_pair_requests(&now).unwrap().into_iter().map(|r| r.id).collect();
        assert_eq!(pending, ["r2", "r3"]);
        // The code is still there for the next phone's own pairing.
        assert!(s.peek_pairing_code("console", &now).unwrap().is_some());
        assert_eq!(s.peek_pairing_code("invite", &now).unwrap(), Some(invite));
        assert!(s.peek_pairing_code("console", &(now + Duration::minutes(11))).unwrap().is_none());
    }

    #[test]
    fn access_requests_close_once_and_are_pruned() {
        let s = Store::open_in_memory().unwrap();
        let now = t("2026-10-26T10:00:00Z");
        s.insert_pairing_code("c", None, &(now + Duration::minutes(10))).unwrap();
        for (id, key) in [("a", "ka"), ("d", "kd"), ("x", "kx"), ("gone", "kg")] {
            let started = s
                .insert_pair_request("c", &ask(id, key, now), &format!("t-{id}"), &now, 5, 5)
                .unwrap();
            assert!(matches!(started, PairRequestStart::Started { .. }));
        }
        let dev = device("dev-a", Role::Viewer, Scope::everything(), None);
        assert!(s.approve_pair_request("a", &now, &dev).unwrap());
        assert!(!s.approve_pair_request("a", &now, &dev).unwrap(), "answered once");
        assert_eq!(
            s.device_by_token_hash("t-a").unwrap().unwrap().id,
            "dev-a",
            "its token is the device's"
        );
        let a = s.pair_request_for("a", "t-a").unwrap().unwrap();
        assert_eq!(
            (a.state, a.role, a.device_id.as_deref()),
            (PairRequestState::Approved, Some(Role::Viewer), Some("dev-a"))
        );
        assert!(s.pair_request_for("a", "t-d").unwrap().is_none(), "another phone's token");
        assert!(s.deny_pair_request("d", &now).unwrap());
        assert!(!s.deny_pair_request("d", &now).unwrap());
        assert!(!s.deny_pair_request("a", &now).unwrap(), "approved already");
        assert_eq!(s.cancel_pair_request("gone", "t-gone").unwrap().map(|r| r.id), Some("gone".into()));
        assert!(s.pair_request("gone").unwrap().is_none());

        // A day later the pending one expires; answered ones stay a day.
        let later = now + Duration::hours(24);
        assert_eq!(s.pair_request("x").unwrap().unwrap().state_at(&later), PairRequestState::Expired);
        assert!(
            !s.approve_pair_request("x", &later, &device("dev-x", Role::Viewer, Scope::everything(), None))
                .unwrap()
        );
        assert_eq!(s.expire_pair_requests(&later).unwrap(), ["x"]);
        assert!(s.expire_pair_requests(&later).unwrap().is_empty());
        assert_eq!(
            s.prune_pair_requests(&(later - Duration::hours(24))).unwrap(),
            2,
            "approved and denied at `now`"
        );
        assert_eq!(s.prune_pair_requests(&later).unwrap(), 1, "expired at `later`");
        assert!(!CONFIG_TABLES.contains(&"pair_requests"), "never in a backup");
    }

    fn device(id: &str, role: Role, scope: Scope, guest: Option<GuestAccess>) -> DeviceRecord {
        DeviceRecord {
            id: id.into(),
            name: id.into(),
            platform: Platform::Android,
            role,
            public_key: None,
            push: None,
            paired_at: t("2026-10-04T20:00:00Z"),
            last_seen_at: None,
            scope,
            guest,
            notifications: Default::default(),
            permissions: Default::default(),
            camera_permissions: Default::default(),
        }
    }

    fn some(groups: &[&str], cameras: &[&str]) -> Scope {
        Scope {
            all: false,
            groups: groups.iter().map(|g| g.to_string()).collect(),
            cameras: cameras.iter().map(|c| c.to_string()).collect(),
        }
    }

    #[test]
    fn invites_carry_role_scope_and_guest_access() {
        let s = Store::open_in_memory().unwrap();
        let now = t("2026-10-04T20:00:00Z");
        let grant = CodeGrant {
            role: Some(Role::Guest),
            scope: some(&["g1"], &["c1"]),
            guest: Some(GuestAccess {
                until: t("2026-10-31T00:00:00Z"),
                hours: None,
            }),
            permissions: Permissions {
                live: true,
                history: false,
            },
            camera_permissions: CameraPermissions([("c1".to_string(), Permissions { live: true, history: true })].into()),
        };
        s.insert_invite("inv", Some("d1"), &(now + Duration::days(1)), &grant).unwrap();
        assert_eq!(s.take_pairing_code("inv", &now).unwrap(), Some(grant));
    }

    #[test]
    fn permissions_are_kept_and_full_ones_stored_as_null() {
        let s = Store::open_in_memory().unwrap();
        let mut d = device("p", Role::Viewer, Scope::everything(), None);
        d.permissions = Permissions {
            live: false,
            history: true,
        };
        s.insert_device(&d, "hp").unwrap();
        assert_eq!(s.device("p").unwrap().unwrap().permissions, d.permissions);
        let live_only = Permissions {
            live: true,
            history: false,
        };
        let none = CameraPermissions::default();
        assert!(
            s.set_device_access("p", Role::Member, &Scope::everything(), None, &live_only, &none)
                .unwrap()
        );
        assert_eq!(s.device("p").unwrap().unwrap().permissions, live_only);
        s.set_device_access("p", Role::Member, &Scope::everything(), None, &Permissions::FULL, &none)
            .unwrap();
        let stored: Option<String> = s
            .with(|c| Ok(c.query_row("SELECT permissions_json FROM devices WHERE id = 'p'", [], |r| r.get(0))?))
            .unwrap();
        assert_eq!(stored, None, "both: NULL, as before");
    }

    // ---- per-camera permissions (2026-10-18, ADR 0046)

    #[test]
    fn camera_permissions_share_the_column_and_older_rows_read_the_same() {
        let s = Store::open_in_memory().unwrap();
        let history_only = Permissions {
            live: false,
            history: true,
        };
        let porch_garden = CameraPermissions([("garden".to_string(), history_only)].into());
        let mut d = device("p", Role::Viewer, some(&[], &["porch", "garden"]), None);
        d.camera_permissions = porch_garden.clone();
        s.insert_device(&d, "hp").unwrap();
        let read = s.device("p").unwrap().unwrap();
        assert_eq!((read.permissions, &read.camera_permissions), (Permissions::FULL, &porch_garden));
        let raw = |s: &Store| -> Option<String> {
            s.with(|c| Ok(c.query_row("SELECT permissions_json FROM devices WHERE id = 'p'", [], |r| r.get(0))?))
                .unwrap()
        };
        assert_eq!(
            raw(&s).as_deref(),
            Some(r#"{"live":true,"history":true,"cameras":{"garden":{"live":false,"history":true}}}"#),
            "both on the default, one camera that differs"
        );
        // A row an older hub wrote has no cameras; one this hub writes
        // without any reads as before.
        s.with(|c| {
            Ok(c.execute(
                r#"UPDATE devices SET permissions_json = '{"live":true,"history":false}' WHERE id = 'p'"#,
                [],
            )?)
        })
        .unwrap();
        let read = s.device("p").unwrap().unwrap();
        assert!(!read.permissions.history && read.camera_permissions.is_empty());
        s.set_device_access("p", Role::Viewer, &d.scope, None, &Permissions::FULL, &porch_garden)
            .unwrap();
        assert_eq!(s.device("p").unwrap().unwrap().camera_permissions, porch_garden);
        // Handing over clears them with the rest.
        s.insert_device(&device("o", Role::Owner, Scope::everything(), None), "ho").unwrap();
        assert!(s.hand_over("o", "p").unwrap());
        assert_eq!(raw(&s), None);
    }

    #[test]
    fn a_deleted_camera_leaves_every_camera_permission() {
        let s = Store::open_in_memory().unwrap();
        let live_only = Permissions {
            live: true,
            history: false,
        };
        let mut d = device("a", Role::Viewer, Scope::everything(), None);
        d.camera_permissions = CameraPermissions([("c1".to_string(), live_only), ("c2".to_string(), live_only)].into());
        s.insert_device(&d, "h1").unwrap();
        let now = t("2026-10-18T10:00:00Z");
        let invite = CodeGrant {
            role: Some(Role::Viewer),
            scope: Scope::everything(),
            guest: None,
            permissions: Default::default(),
            camera_permissions: CameraPermissions([("c1".to_string(), live_only)].into()),
        };
        s.insert_invite("inv", None, &(now + Duration::hours(1)), &invite).unwrap();
        assert_eq!(s.drop_from_scopes(&[], &["c1".into()]).unwrap(), ["a"]);
        assert_eq!(
            s.device("a").unwrap().unwrap().camera_permissions,
            CameraPermissions([("c2".to_string(), live_only)].into())
        );
        let grant = s.take_pairing_code("inv", &now).unwrap().unwrap();
        assert!(grant.camera_permissions.is_empty(), "{grant:?}");
    }

    #[test]
    fn devices_keep_scope_and_guest_access_and_hand_over_ownership() {
        let s = Store::open_in_memory().unwrap();
        let guest = GuestAccess {
            until: t("2026-10-31T00:00:00Z"),
            hours: None,
        };
        s.insert_device(&device("owner", Role::Owner, Scope::everything(), None), "h1")
            .unwrap();
        s.insert_device(&device("g", Role::Guest, some(&["g1"], &[]), Some(guest.clone())), "h2")
            .unwrap();
        let g = s.device("g").unwrap().unwrap();
        assert_eq!(
            (g.role, g.scope.clone(), g.guest.clone()),
            (Role::Guest, some(&["g1"], &[]), Some(guest))
        );

        assert!(
            s.set_device_access(
                "g",
                Role::Viewer,
                &some(&[], &["c1"]),
                None,
                &Permissions::FULL,
                &Default::default()
            )
            .unwrap()
        );
        let g = s.device("g").unwrap().unwrap();
        assert_eq!((g.role, g.scope, g.guest), (Role::Viewer, some(&[], &["c1"]), None));
        assert!(
            !s.set_device_access(
                "nope",
                Role::Viewer,
                &Scope::everything(),
                None,
                &Permissions::FULL,
                &Default::default()
            )
            .unwrap()
        );

        assert!(!s.hand_over("g", "owner").unwrap(), "only the owner hands over");
        assert!(s.hand_over("owner", "g").unwrap());
        let roles: Vec<_> = s.devices().unwrap().into_iter().map(|d| (d.id, d.role, d.scope.all)).collect();
        assert_eq!(roles, [("g".into(), Role::Owner, true), ("owner".into(), Role::Admin, true)]);
    }

    /// A database from before roles and groups opens, keeps its rows, and
    /// reads them as before (every camera, no guest, console codes).
    #[test]
    fn older_databases_migrate() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE devices (
                id TEXT PRIMARY KEY, name TEXT NOT NULL, platform TEXT NOT NULL, role TEXT NOT NULL,
                token_hash TEXT NOT NULL UNIQUE, public_key TEXT, push_json TEXT, paired_at TEXT NOT NULL, last_seen_at TEXT);
             CREATE TABLE pairing_codes (code_hash TEXT PRIMARY KEY, created_by TEXT, expires_at TEXT NOT NULL);
             CREATE TABLE events (id TEXT PRIMARY KEY, camera_id TEXT NOT NULL, kind TEXT NOT NULL,
                started_at TEXT NOT NULL, ended_at TEXT, has_snapshot INTEGER NOT NULL DEFAULT 0);
             INSERT INTO devices VALUES ('d1', 'Old phone', 'ios', 'member', 'h', NULL, NULL, '2026-01-01T00:00:00.000Z', NULL);
             INSERT INTO pairing_codes VALUES ('c', NULL, '2026-10-04T20:10:00.000Z');",
        )
        .unwrap();
        let s = Store::init(conn, None).unwrap();
        let d = s.device("d1").unwrap().unwrap();
        assert_eq!((d.role, d.scope, d.guest), (Role::Member, Scope::everything(), None));
        assert_eq!(
            s.take_pairing_code("c", &t("2026-10-04T20:00:00Z")).unwrap(),
            Some(CodeGrant::default())
        );
        assert!(s.groups().unwrap().is_empty());
        // Opening it again is a no-op.
        let conn = s.conn.into_inner().unwrap();
        let s = Store::init(conn, None).unwrap();
        assert_eq!(s.device_count().unwrap(), 1);
    }

    #[test]
    fn groups_order_cameras_and_cascade() {
        let s = Store::open_in_memory().unwrap();
        for (i, id) in ["c1", "c2", "c3"].into_iter().enumerate() {
            let mut c = cam(id);
            c.created_at += Duration::seconds(i as i64);
            s.insert_camera(&c).unwrap();
        }
        let at = t("2026-10-04T20:00:00Z");
        let group = |id: &str, name: &str, cams: &[&str]| Group {
            id: id.into(),
            name: name.into(),
            camera_ids: cams.iter().map(|c| c.to_string()).collect(),
        };
        s.insert_group(&group("g1", "Outside", &["c3", "c1"]), &at).unwrap();
        s.insert_group(&group("g2", "Inside", &["c2"]), &at).unwrap();
        assert_eq!(
            s.groups().unwrap(),
            [group("g1", "Outside", &["c1", "c3"]), group("g2", "Inside", &["c2"])],
            "in order, cameras in the cameras' order"
        );
        assert!(s.insert_group(&group("g3", "Ghost", &["nope"]), &at).is_err(), "cameras must exist");
        assert_eq!(s.groups().unwrap().len(), 2, "nothing half-saved");

        s.set_group_order(&["g2".into(), "g1".into()]).unwrap();
        assert_eq!(s.groups().unwrap()[0].id, "g2");
        assert!(s.update_group(&group("g1", "Garden", &["c2"])).unwrap());
        assert!(!s.update_group(&group("nope", "x", &[])).unwrap());
        assert_eq!(s.groups().unwrap()[1], group("g1", "Garden", &["c2"]));

        // A removed camera leaves every group.
        s.delete_camera("c2").unwrap();
        assert_eq!(s.groups().unwrap(), [group("g2", "Inside", &[]), group("g1", "Garden", &[])]);
        assert!(s.delete_group("g2").unwrap());
        assert!(!s.delete_group("g2").unwrap());
        // A new group goes last.
        s.insert_group(&group("g4", "Last", &[]), &at).unwrap();
        let ids: Vec<_> = s.groups().unwrap().into_iter().map(|g| g.id).collect();
        assert_eq!(ids, ["g1", "g4"]);
    }

    #[test]
    fn deleted_groups_and_cameras_leave_every_scope() {
        let s = Store::open_in_memory().unwrap();
        s.insert_device(&device("a", Role::Viewer, some(&["g1", "g2"], &["c1", "c2"]), None), "h1")
            .unwrap();
        s.insert_device(&device("b", Role::Member, some(&["g2"], &[]), None), "h2").unwrap();
        s.insert_device(&device("c", Role::Member, Scope::everything(), None), "h3")
            .unwrap();
        let now = t("2026-10-04T20:00:00Z");
        let invite = CodeGrant {
            role: Some(Role::Viewer),
            scope: some(&["g1"], &["c1"]),
            guest: None,
            permissions: Default::default(),
            camera_permissions: Default::default(),
        };
        s.insert_invite("inv", None, &(now + Duration::hours(1)), &invite).unwrap();

        let changed = s.drop_from_scopes(&["g1".into()], &["c1".into()]).unwrap();
        assert_eq!(changed, ["a"]);
        assert_eq!(s.device("a").unwrap().unwrap().scope, some(&["g2"], &["c2"]));
        assert_eq!(s.device("b").unwrap().unwrap().scope, some(&["g2"], &[]));
        assert!(s.device("c").unwrap().unwrap().scope.all);
        assert_eq!(
            s.take_pairing_code("inv", &now).unwrap().unwrap().scope,
            some(&[], &[]),
            "left with nothing: sees no camera"
        );
    }

    #[test]
    fn events_and_clips_for_some_cameras_page_fully() {
        let s = Store::open_in_memory().unwrap();
        let at = t("2026-10-04T20:00:00Z");
        // Interleaved: c1, c2, c3, c1, c2, c3 …
        for i in 0..9 {
            let camera = format!("c{}", i % 3 + 1);
            s.insert_event(&EventRecord {
                id: format!("0192a8f0-0000-7000-8000-0000000000{i:02}"),
                camera_id: camera.clone(),
                kind: Detection::Person,
                started_at: at + Duration::seconds(i),
                ended_at: None,
                has_snapshot: false,
                clip_id: None,
            })
            .unwrap();
            s.insert_clip(&ClipRecord {
                id: format!("0192a8f0-0000-7000-8000-0000000001{i:02}"),
                camera_id: camera,
                started_at: at + Duration::seconds(i),
                duration_ms: 1000,
                size_bytes: 10,
                kinds: vec![Detection::Person],
                kept: false,
                title: None,
                recording: false,
                thumbnail_event_id: None,
                manual: false,
                segment: None,
                timelapse: false,
            })
            .unwrap();
        }
        let only = ["c1".to_string(), "c3".to_string()];
        let page = s.events_in(Some(&only), None, None, None, 4).unwrap();
        assert_eq!(page.len(), 4, "a full page of visible events");
        assert!(page.iter().all(|e| e.camera_id != "c2"));
        let rest = s.events_in(Some(&only), None, None, Some(&page[3].id), 4).unwrap();
        assert_eq!(rest.len(), 2);
        assert!(s.events_in(Some(&[]), None, None, None, 4).unwrap().is_empty());
        assert_eq!(s.events_in(Some(&only), Some("c2"), None, None, 4).unwrap().len(), 0);
        assert_eq!(s.events_in(None, None, None, None, 50).unwrap().len(), 9);

        let clips = s.clips_in(Some(&only), None, None, None, None, 50).unwrap();
        assert_eq!(clips.len(), 6);
        assert!(clips.iter().all(|c| c.camera_id != "c2"));
        assert_eq!(s.clips_in(Some(&only), Some("c3"), None, None, None, 50).unwrap().len(), 3);
        assert!(s.clips_in(Some(&[]), None, None, None, None, 50).unwrap().is_empty());
    }

    #[test]
    fn events_page_newest_first_with_filters() {
        let s = Store::open_in_memory().unwrap();
        s.insert_camera(&cam("c1")).unwrap();
        for (i, kind) in [Detection::Motion, Detection::Person, Detection::Person].into_iter().enumerate() {
            s.insert_event(&EventRecord {
                id: format!("0192a8f0-0000-7000-8000-00000000000{i}"),
                camera_id: "c1".into(),
                kind,
                started_at: t("2026-10-04T20:00:00Z") + Duration::seconds(i as i64),
                ended_at: None,
                has_snapshot: false,
                clip_id: None,
            })
            .unwrap();
        }
        let all = s.events(None, None, None, 50).unwrap();
        assert_eq!(all.len(), 3);
        assert!(all[0].id > all[1].id);
        let people = s.events(Some("c1"), Some(Detection::Person), None, 50).unwrap();
        assert_eq!(people.len(), 2);
        let page2 = s.events(None, None, Some(&all[0].id), 50).unwrap();
        assert_eq!(page2.len(), 2);
        s.end_event(&all[0].id, &t("2026-10-04T20:01:00Z")).unwrap();
        assert!(s.event(&all[0].id).unwrap().unwrap().ended_at.is_some());
        assert_eq!(s.close_open_events(&t("2026-10-04T20:02:00Z")).unwrap(), 2);
        let pruned = s.prune_events(&t("2026-10-04T20:00:01Z")).unwrap();
        assert_eq!(pruned.len(), 1);
    }

    /// The owner kept clips 90 days, but their events went at 30
    /// (2026-10-11): an event now lives as long as its clip.
    #[test]
    fn an_event_stays_while_its_clip_does() {
        let s = Store::open_in_memory().unwrap();
        s.insert_camera(&cam("c1")).unwrap();
        let at = t("2026-10-04T20:00:00Z");
        s.insert_clip(&ClipRecord {
            id: "kept".into(),
            camera_id: "c1".into(),
            started_at: at,
            duration_ms: 1000,
            size_bytes: 10,
            kinds: vec![],
            kept: true,
            title: None,
            recording: false,
            thumbnail_event_id: None,
            manual: false,
            segment: None,
            timelapse: false,
        })
        .unwrap();
        let event = |id: &str, clip: Option<&str>| EventRecord {
            id: id.into(),
            camera_id: "c1".into(),
            kind: Detection::Person,
            started_at: at,
            ended_at: None,
            has_snapshot: false,
            clip_id: clip.map(Into::into),
        };
        s.insert_event(&event("with-kept-clip", Some("kept"))).unwrap();
        s.insert_event(&event("clip-gone", Some("deleted"))).unwrap();
        s.insert_event(&event("no-clip", None)).unwrap();
        let mut pruned: Vec<_> = s
            .prune_events(&t("2026-10-05T00:00:00Z"))
            .unwrap()
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        pruned.sort();
        assert_eq!(pruned, ["clip-gone", "no-clip"]);
        assert!(s.event("with-kept-clip").unwrap().is_some());
    }

    #[test]
    fn mode_round_trip() {
        let s = Store::open_in_memory().unwrap();
        assert!(s.mode().unwrap().is_none());
        let m = ModeRecord {
            mode: ModeKind::Away,
            since: t("2026-10-04T20:00:00Z"),
            changed_by: Some("Pixel 9".into()),
        };
        s.set_mode(&m).unwrap();
        assert_eq!(s.mode().unwrap(), Some(m));
    }

    #[test]
    fn audit_pages_newest_first_and_ages_out() {
        let s = Store::open_in_memory().unwrap();
        let entry = |id: &str, at: &str| AuditEntry {
            id: id.into(),
            at: t(at),
            actor: "Pixel 9".into(),
            device_id: Some("d1".into()),
            action: camstead_core::api::AuditAction::Mode,
            subject: None,
            subject_id: None,
            detail: Some("away".into()),
        };
        s.insert_audit(&entry("01", "2026-07-01T00:00:00Z")).unwrap();
        s.insert_audit(&entry("02", "2026-10-01T00:00:00Z")).unwrap();
        s.insert_audit(&entry("03", "2026-10-02T00:00:00Z")).unwrap();
        let ids = |v: Vec<AuditEntry>| v.into_iter().map(|e| e.id).collect::<Vec<_>>();
        assert_eq!(ids(s.audit(None, 2).unwrap()), ["03", "02"]);
        assert_eq!(ids(s.audit(Some("02"), 10).unwrap()), ["01"]);
        assert_eq!(s.audit(None, 1).unwrap()[0], entry("03", "2026-10-02T00:00:00Z"));
        assert_eq!(s.prune_audit(&t("2026-09-01T00:00:00Z")).unwrap(), 1);
        assert_eq!(ids(s.audit(None, 10).unwrap()), ["03", "02"]);
    }

    #[test]
    fn clip_copies_follow_their_target_and_clip() {
        let s = Store::open_in_memory().unwrap();
        let at = t("2026-10-04T20:00:00Z");
        let clip = |id: &str, recording: bool| ClipRecord {
            id: id.into(),
            camera_id: "c1".into(),
            started_at: at,
            duration_ms: 1000,
            size_bytes: 10,
            kinds: vec![],
            kept: false,
            title: None,
            recording,
            thumbnail_event_id: None,
            manual: false,
            segment: None,
            timelapse: false,
        };
        s.insert_clip(&clip("a", false)).unwrap();
        s.insert_clip(&clip("b", false)).unwrap();
        s.insert_clip(&clip("live", true)).unwrap();

        // One id per place; new credentials update it.
        let nas = s.save_clip_target("folder:/mnt/nas", "{\"v\":1}", "t1", &at).unwrap();
        assert_eq!(s.save_clip_target("folder:/mnt/nas", "{\"v\":2}", "t9", &at).unwrap(), nas);
        assert_eq!(s.clip_target(&nas).unwrap().as_deref(), Some("{\"v\":2}"));

        let todo: Vec<_> = s.clips_to_copy(10).unwrap().into_iter().map(|c| c.id).collect();
        assert_eq!(todo, ["a", "b"], "never a clip still recording");
        s.set_clip_copied("a", &nas, &t("2026-10-04T20:05:00Z")).unwrap();
        assert_eq!(s.copy_counts(&nas).unwrap(), (1, 1));
        let copy = s.clip_copy("a").unwrap().unwrap();
        assert!(copy.on_hub);
        assert_eq!(copy.target_id, nas);

        assert!(s.hub_files_to_drop(&t("2026-10-04T20:05:00Z")).unwrap().is_empty());
        assert_eq!(s.hub_files_to_drop(&t("2026-10-06T00:00:00Z")).unwrap(), ["a"]);
        s.set_clip_on_hub("a", false).unwrap();
        assert!(s.hub_files_to_drop(&t("2026-10-06T00:00:00Z")).unwrap().is_empty());
        assert!(!s.clip_copy("a").unwrap().unwrap().on_hub);

        // A target with copies stays; an unused one goes.
        let bucket = s.save_clip_target("s3:bucket", "{}", "t2", &at).unwrap();
        assert_eq!(s.prune_clip_targets(&bucket).unwrap(), 0);
        s.forget_clip_copy("a").unwrap();
        assert_eq!(s.prune_clip_targets(&bucket).unwrap(), 1);
        assert!(s.clip_target(&nas).unwrap().is_none());

        // Deleting the clip queues its copy for removal from the target,
        // which stays until that's done.
        s.set_clip_copied("b", &bucket, &at).unwrap();
        s.delete_clip("b").unwrap();
        assert!(s.clip_copy("b").unwrap().is_none());
        let queued = s.copy_deletions(10).unwrap();
        assert_eq!(
            queued,
            [CopyDeletion {
                clip_id: "b".into(),
                target_id: bucket.clone(),
                camera_id: "c1".into(),
                started_at: at,
            }]
        );
        assert_eq!(s.prune_clip_targets("").unwrap(), 0);
        s.copy_deleted("b").unwrap();
        assert!(s.copy_deletions(10).unwrap().is_empty());
        assert_eq!(s.prune_clip_targets("").unwrap(), 1);
    }

    #[test]
    fn clips_lifecycle() {
        let s = Store::open_in_memory().unwrap();
        let at = t("2026-10-04T20:00:00Z");
        let clip = ClipRecord {
            id: "0192a8f0-0000-7000-8000-0000000000f1".into(),
            camera_id: "c1".into(),
            started_at: at,
            duration_ms: 0,
            size_bytes: 0,
            kinds: vec![],
            kept: false,
            title: None,
            recording: true,
            thumbnail_event_id: None,
            manual: false,
            segment: None,
            timelapse: false,
        };
        s.insert_clip(&clip).unwrap();
        s.add_clip_kind(&clip.id, Detection::Person, "e1").unwrap();
        s.add_clip_kind(&clip.id, Detection::Pet, "e2").unwrap();
        s.add_clip_kind(&clip.id, Detection::Person, "e3").unwrap();
        s.update_clip_progress(&clip.id, 14_674, 358_256, false).unwrap();
        let got = s.clip(&clip.id).unwrap().unwrap();
        assert_eq!(got.kinds, vec![Detection::Person, Detection::Pet]);
        assert_eq!(got.thumbnail_event_id.as_deref(), Some("e1"), "first event wins");
        assert!(!got.recording);

        // An event pointing at it reports the clip; after deletion it doesn't.
        s.insert_event(&EventRecord {
            id: "0192a8f0-0000-7000-8000-0000000000e1".into(),
            camera_id: "c1".into(),
            kind: Detection::Person,
            started_at: at,
            ended_at: None,
            has_snapshot: true,
            clip_id: Some(clip.id.clone()),
        })
        .unwrap();
        assert_eq!(
            s.events(None, None, None, 10).unwrap()[0].clip_id.as_deref(),
            Some(clip.id.as_str())
        );

        assert_eq!(s.clips(None, Some(Detection::Pet), None, None, 10).unwrap().len(), 1);
        assert_eq!(s.clips(None, None, Some(true), None, 10).unwrap().len(), 0);
        s.set_clip_kept(&clip.id, true).unwrap();
        s.set_clip_title(&clip.id, Some("Cat")).unwrap();
        assert_eq!(s.clips(None, None, Some(true), None, 10).unwrap()[0].title.as_deref(), Some("Cat"));
        assert!(
            s.expired_clips(&t("2026-12-01T00:00:00Z")).unwrap().is_empty(),
            "kept clips never expire"
        );
        s.set_clip_kept(&clip.id, false).unwrap();
        assert_eq!(s.expired_clips(&t("2026-12-01T00:00:00Z")).unwrap().len(), 1);
        let stats = s.clip_stats().unwrap();
        assert_eq!((stats.count, stats.bytes, stats.kept_count), (1, 358_256, 0));

        assert!(s.delete_clip(&clip.id).unwrap());
        assert_eq!(s.events(None, None, None, 10).unwrap()[0].clip_id, None);
    }

    #[test]
    fn manual_recordings_are_marked_and_older_ones_recognised() {
        let s = Store::open_in_memory().unwrap();
        let clip = |id: &str, manual: bool| ClipRecord {
            id: id.into(),
            camera_id: "c1".into(),
            started_at: t("2026-10-04T20:00:00Z"),
            duration_ms: 1000,
            size_bytes: 82_900,
            kinds: vec![],
            kept: true,
            title: None,
            recording: false,
            thumbnail_event_id: None,
            manual,
            segment: None,
            timelapse: false,
        };
        s.insert_clip(&clip("m", true)).unwrap();
        s.insert_clip(&clip("e", false)).unwrap();
        assert!(s.clip("m").unwrap().unwrap().manual);
        assert!(!s.clip("e").unwrap().unwrap().manual);
        // Rows from before the column: NULL. No kinds and no event picture
        // was a manual recording; an event clip always has both.
        s.insert_clip(&clip("old-manual", false)).unwrap();
        s.insert_clip(&clip("old-event", false)).unwrap();
        s.add_clip_kind("old-event", Detection::Motion, "e1").unwrap();
        s.with(|c| Ok(c.execute("UPDATE clips SET manual = NULL WHERE id LIKE 'old-%'", [])?))
            .unwrap();
        assert!(s.clip("old-manual").unwrap().unwrap().manual);
        assert!(!s.clip("old-event").unwrap().unwrap().manual);
    }

    fn phone(id: &str, role: Role) -> DeviceRecord {
        device(id, role, Scope::everything(), None)
    }

    #[test]
    fn rejoin_tokens_work_once_until_they_expire() {
        let s = Store::open_in_memory().unwrap();
        let exp = t("2026-03-08T07:05:00Z");
        assert!(s.use_token("j1", &exp).unwrap());
        assert!(!s.use_token("j1", &exp).unwrap(), "a replay");
        assert!(s.use_token("j2", &exp).unwrap());
        // Pruned only once expired (UTC, whatever the local DST change at 07:00Z).
        assert_eq!(s.prune_used_tokens(&t("2026-03-08T07:04:59Z")).unwrap(), 0);
        assert_eq!(s.prune_used_tokens(&t("2026-03-08T07:05:01Z")).unwrap(), 2);
    }

    #[test]
    fn rejoin_makes_one_owner() {
        let s = Store::open_in_memory().unwrap();
        s.insert_device(&phone("old", Role::Owner), "h-old").unwrap();
        s.insert_device(&phone("adm", Role::Admin), "h-adm").unwrap();
        let demoted = s.rejoin_owner(&phone("new", Role::Owner), "h-new").unwrap();
        assert_eq!(demoted, vec!["old".to_string()]);
        let roles: Vec<(String, Role)> = s.devices().unwrap().into_iter().map(|d| (d.id, d.role)).collect();
        assert!(roles.contains(&("old".into(), Role::Admin)));
        assert!(roles.contains(&("adm".into(), Role::Admin)));
        assert!(roles.contains(&("new".into(), Role::Owner)));
        assert_eq!(s.device_by_token_hash("h-new").unwrap().unwrap().role, Role::Owner);
    }

    #[test]
    fn config_tables_export_and_import() {
        let a = Store::open_in_memory().unwrap();
        a.set_meta("hub_name", "Cabin").unwrap();
        a.insert_camera(&cam("c1")).unwrap();
        a.insert_device(&phone("d1", Role::Owner), "h1").unwrap();
        a.insert_group(
            &Group {
                id: "g1".into(),
                name: "Outside".into(),
                camera_ids: vec!["c1".into()],
            },
            &t("2026-10-04T20:00:00Z"),
        )
        .unwrap();
        let data = a.export_tables(CONFIG_TABLES).unwrap();
        assert_eq!(data["cameras"][0]["password"], "pw");

        let b = Store::open_in_memory().unwrap();
        b.set_meta("hub_name", "Fresh").unwrap();
        b.insert_device(&phone("fresh", Role::Owner), "hf").unwrap();
        b.import_tables(CONFIG_TABLES, &data).unwrap();
        assert_eq!(b.meta("hub_name").unwrap().as_deref(), Some("Cabin"));
        assert_eq!(b.cameras().unwrap(), a.cameras().unwrap());
        assert_eq!(b.devices().unwrap(), a.devices().unwrap());
        assert_eq!(b.groups().unwrap(), a.groups().unwrap());
        assert!(
            b.device_by_token_hash("hf").unwrap().is_none(),
            "the fresh hub's pairing is replaced"
        );

        // A row pointing at nothing is refused, and nothing changes.
        let mut broken = data.clone();
        broken.get_mut("cameras").unwrap().clear();
        assert!(b.import_tables(CONFIG_TABLES, &broken).is_err());
        assert_eq!(b.cameras().unwrap().len(), 1);
        // Columns this version doesn't know are left out.
        let mut newer = data;
        newer.get_mut("meta").unwrap()[0].insert("future".into(), serde_json::json!(1));
        b.import_tables(CONFIG_TABLES, &newer).unwrap();
    }
}

#[cfg(test)]
mod tests_sealed;
