//! Secrets sealed with the phone's key (ADR 0044): the store's side.

use std::path::{Path, PathBuf};

use super::*;

fn t(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

fn cam(id: &str, password: &str) -> CameraRecord {
    CameraRecord {
        id: id.into(),
        name: format!("Camera {id}"),
        brand: "rtsp".into(),
        host: "10.0.0.5".into(),
        username: "qa".into(),
        password: password.into(),
        https_port: 0,
        rtsp_port: 554,
        info_json: "{}".into(),
        created_at: t("2026-10-17T12:00:00Z"),
        password_lost: false,
        cloud_password: None,
    }
}

fn automation(id: &str, secret: &str) -> AutomationRecord {
    AutomationRecord {
        id: id.into(),
        rule: format!(r#"{{"name":"Porch light","steps":[{{"kind":"webhook","url":"https://example.com/h","secret":"{secret}"}}]}}"#),
        last_run: None,
        created_at: t("2026-10-17T12:00:00Z"),
    }
}

/// A fresh folder for one test's database.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("camstead-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn db(&self) -> PathBuf {
        self.0.join("hub.db")
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Which of `needles` the database's files (the file, its write-ahead log
/// and shared memory) hold anywhere in their bytes.
fn found_in_files(db: &Path, needles: &[&str]) -> Vec<String> {
    let mut bytes = Vec::new();
    for ext in ["", "-wal", "-shm"] {
        let path = PathBuf::from(format!("{}{ext}", db.display()));
        if let Ok(b) = std::fs::read(&path) {
            bytes.extend_from_slice(&b);
            bytes.push(0);
        }
    }
    needles
        .iter()
        .filter(|n| bytes.windows(n.len()).any(|w| w == n.as_bytes()))
        .map(|n| n.to_string())
        .collect()
}

const P_CAMERA: &str = "garden-pw-7Hq2xV9rKt";
const P_GONE: &str = "deleted-pw-3Lm8Zc1Wq";
const P_PENDING: &str = "pending-pw-Xr5Tn2Bv8";
const S_WEBHOOK: &str = "webhook-secret-Ka4Pd9Ue";
const S_SMTP: &str = "smtp-secret-Qw7Ej3Ny";
const S_BUCKET: &str = "bucket-secret-Mf6Rz1Ho";
const S_TARGET: &str = "target-secret-Gy2Vb8Lc";
const S_RECORDING: &str = "recording-key-Td5Ws4Jx";
const S_OLD_RULE: &str = "old-rule-secret-Wc9Fs2Ra";
const EVERY_SECRET: &[&str] = &[
    P_CAMERA,
    P_GONE,
    P_PENDING,
    S_WEBHOOK,
    S_SMTP,
    S_BUCKET,
    S_TARGET,
    S_RECORDING,
    S_OLD_RULE,
];

/// One of each kind of secret, in a plain database (as a hub inside the
/// app before ADR 0044 left it), with a camera deleted before, and a big
/// automation deleted before (its pages wait on the free list).
fn fill_plain(db: &Path) -> String {
    let s = Store::open(db).unwrap();
    s.insert_camera(&cam("gone", P_GONE)).unwrap();
    s.delete_camera("gone").unwrap();
    let mut big = automation("old", S_OLD_RULE);
    big.rule = big.rule.replace("Porch light", &"long name ".repeat(1500));
    s.insert_automation(&big).unwrap();
    s.delete_automation("old").unwrap();
    s.insert_camera(&cam("c1", P_CAMERA)).unwrap();
    s.set_pending_password("c1", Some(P_PENDING)).unwrap();
    s.insert_automation(&automation("a1", S_WEBHOOK)).unwrap();
    s.set_meta("hub_email", &format!(r#"{{"server":"smtp.example.com","password":"{S_SMTP}"}}"#))
        .unwrap();
    s.set_meta("storage_target", &format!(r#"{{"kind":"s3","secretAccessKey":"{S_BUCKET}"}}"#))
        .unwrap();
    s.set_meta("recording_key", S_RECORDING).unwrap();
    s.set_meta("hub_name", "Home").unwrap();
    s.save_clip_target(
        "s3://bucket/clips",
        &format!(r#"{{"secret":"{S_TARGET}"}}"#),
        "t1",
        &t("2026-10-17T12:00:00Z"),
    )
    .unwrap()
}

/// Every secret [`fill_plain`] left, as the store gives them back.
fn assert_all_readable(s: &Store, target: &str) {
    let c = s.camera("c1").unwrap().unwrap();
    assert_eq!((c.password.as_str(), c.password_lost), (P_CAMERA, false));
    assert_eq!(s.pending_password("c1").unwrap().as_deref(), Some(P_PENDING));
    assert!(s.automation("a1").unwrap().unwrap().rule.contains(S_WEBHOOK));
    assert!(s.meta("hub_email").unwrap().unwrap().contains(S_SMTP));
    assert!(s.meta("storage_target").unwrap().unwrap().contains(S_BUCKET));
    assert_eq!(s.meta("recording_key").unwrap().as_deref(), Some(S_RECORDING));
    assert_eq!(s.meta("hub_name").unwrap().as_deref(), Some("Home"));
    assert!(s.clip_target(target).unwrap().unwrap().contains(S_TARGET));
}

#[test]
fn a_new_database_with_a_key_seals_every_secret_it_is_given() {
    let key = SecretsKey::generate();
    let s = Store::open_in_memory_with(&key).unwrap();
    assert!(s.is_sealed());
    assert_eq!(s.sealing(), &Sealing::Migrated { secrets: 0 });
    s.insert_camera(&cam("c1", "pw-one")).unwrap();
    s.set_pending_password("c1", Some("pw-two")).unwrap();
    assert_eq!(s.pending_password("c1").unwrap().as_deref(), Some("pw-two"));
    assert!(s.commit_pending_password("c1").unwrap());
    assert_eq!(
        s.camera("c1").unwrap().unwrap().password,
        "pw-two",
        "the sealed pending one moved as it is"
    );
    assert!(s.set_camera_password("c1", "pw-three").unwrap());
    assert_eq!(s.camera("c1").unwrap().unwrap().password, "pw-three");
    s.set_meta("history_key", "hk").unwrap();
    assert_eq!(s.meta("history_key").unwrap().as_deref(), Some("hk"));
    s.insert_automation(&automation("a1", "s")).unwrap();
    assert!(s.update_automation("a1", r#"{"name":"new"}"#).unwrap());
    assert_eq!(s.automations().unwrap()[0].rule, r#"{"name":"new"}"#);
    // What's stored is sealed; names, hosts and settings that aren't
    // secrets stay readable.
    let stored: (String, String) = s
        .with(|c| Ok(c.query_row("SELECT password, host FROM cameras", [], |r| Ok((r.get(0)?, r.get(1)?)))?))
        .unwrap();
    assert!(stored.0.starts_with(sealed::PREFIX), "{}", stored.0);
    assert_eq!(stored.1, "10.0.0.5");
    let stored_meta: String = s
        .with(|c| Ok(c.query_row("SELECT value FROM meta WHERE key = 'history_key'", [], |r| r.get(0))?))
        .unwrap();
    assert!(stored_meta.starts_with(sealed::PREFIX));
}

#[test]
fn the_first_start_with_a_key_seals_what_was_plain_and_the_file_keeps_none_of_it() {
    let dir = Dir::new("migrate");
    let target = fill_plain(&dir.db());
    assert!(
        !found_in_files(&dir.db(), &[P_CAMERA]).is_empty(),
        "the plain database holds the password (the test sees it)"
    );

    let key = SecretsKey::generate();
    let s = Store::open_with(&dir.db(), Some(&key)).unwrap();
    // c1's password and pending one, the rule, three secret settings, the target.
    assert_eq!(s.sealing(), &Sealing::Migrated { secrets: 7 });
    assert_all_readable(&s, &target);
    assert_eq!(
        found_in_files(&dir.db(), EVERY_SECRET),
        Vec::<String>::new(),
        "nothing plain in the file"
    );
    drop(s);
    assert_eq!(found_in_files(&dir.db(), EVERY_SECRET), Vec::<String>::new());

    // Again: nothing more to do, and nothing sealed twice.
    let s = Store::open_with(&dir.db(), Some(&key)).unwrap();
    assert_eq!(s.sealing(), &Sealing::Sealed);
    assert_all_readable(&s, &target);
    s.insert_camera(&cam("c2", "another-pw-Bn4Yh7")).unwrap();
    drop(s);
    assert_eq!(found_in_files(&dir.db(), &["another-pw-Bn4Yh7"]), Vec::<String>::new());
}

#[test]
fn a_crash_while_sealing_loses_nothing_and_the_next_start_seals() {
    let dir = Dir::new("crash");
    let target = fill_plain(&dir.db());
    let key = SecretsKey::generate();
    tests::FAIL_SEALING.with(|f| f.set(true));
    let failed = Store::open_with(&dir.db(), Some(&key));
    tests::FAIL_SEALING.with(|f| f.set(false));
    assert!(failed.is_err());
    drop(failed);
    // Rolled back: still plain, every value there, no data key.
    let s = Store::open(&dir.db()).expect("still a plain database");
    assert_all_readable(&s, &target);
    drop(s);
    let s = Store::open_with(&dir.db(), Some(&key)).unwrap();
    assert!(matches!(s.sealing(), Sealing::Migrated { .. }));
    assert_all_readable(&s, &target);
    drop(s);
    assert_eq!(found_in_files(&dir.db(), EVERY_SECRET), Vec::<String>::new());
}

#[test]
fn a_crash_before_the_rewrite_rewrites_at_the_next_start() {
    let dir = Dir::new("scrub");
    let target = fill_plain(&dir.db());
    let key = SecretsKey::generate();
    {
        // Sealed and committed, then "stopped" before the file was rewritten.
        let conn = Connection::open(dir.db()).unwrap();
        Store::seal_plain(&conn, &key, &DataKey::generate()).unwrap();
        let pending: bool = conn
            .prepare("SELECT 1 FROM meta WHERE key = ?1")
            .unwrap()
            .exists([SCRUB_META])
            .unwrap();
        assert!(pending);
    }
    let s = Store::open_with(&dir.db(), Some(&key)).unwrap();
    assert_eq!(s.sealing(), &Sealing::Sealed);
    assert_all_readable(&s, &target);
    let pending: bool = s
        .with(|c| Ok(c.prepare("SELECT 1 FROM meta WHERE key = ?1")?.exists([SCRUB_META])?))
        .unwrap();
    assert!(!pending, "rewritten, and marked so");
    drop(s);
    assert_eq!(found_in_files(&dir.db(), EVERY_SECRET), Vec::<String>::new());
}

#[test]
fn a_sealed_database_never_opens_without_its_key() {
    let dir = Dir::new("nokey");
    let key = SecretsKey::generate();
    Store::open_with(&dir.db(), Some(&key))
        .unwrap()
        .insert_camera(&cam("c1", P_CAMERA))
        .unwrap();
    assert!(matches!(Store::open(&dir.db()), Err(StoreError::NeedsKey)));
    // Refusing changed nothing.
    let s = Store::open_with(&dir.db(), Some(&key)).unwrap();
    assert_eq!(s.sealing(), &Sealing::Sealed);
    assert_eq!(s.camera("c1").unwrap().unwrap().password, P_CAMERA);
}

#[test]
fn a_lost_key_drops_what_it_sealed_and_the_new_key_seals_from_then_on() {
    let dir = Dir::new("lost");
    let target = fill_plain(&dir.db());
    let old = SecretsKey::generate();
    drop(Store::open_with(&dir.db(), Some(&old)).unwrap());

    // A phone restored without its Keychain item makes a new key.
    let new = SecretsKey::generate();
    let s = Store::open_with(&dir.db(), Some(&new)).unwrap();
    assert_eq!(
        s.sealing(),
        &Sealing::KeyLost(KeyLoss {
            cameras: 1,
            automations: 1,
            // hub_email, storage_target, recording_key and the clip target.
            settings: 4,
        })
    );
    let c = s.camera("c1").unwrap().unwrap();
    assert_eq!((c.password.as_str(), c.password_lost, c.name.as_str()), ("", true, "Camera c1"));
    assert_eq!(s.pending_password("c1").unwrap(), None);
    assert!(s.automations().unwrap().is_empty());
    assert_eq!(s.meta("hub_email").unwrap(), None);
    assert_eq!(s.meta("recording_key").unwrap(), None);
    assert_eq!(
        s.meta("hub_name").unwrap().as_deref(),
        Some("Home"),
        "settings that aren't secrets stay"
    );
    assert_eq!(s.clip_target(&target).unwrap().as_deref(), Some(""));

    // The owner gives the password again: kept, sealed with the new key.
    assert!(s.set_camera_password("c1", "given-again-Pz3Kd8").unwrap());
    drop(s);
    let s = Store::open_with(&dir.db(), Some(&new)).unwrap();
    assert_eq!(s.sealing(), &Sealing::Sealed, "the next start is an ordinary one");
    let c = s.camera("c1").unwrap().unwrap();
    assert_eq!((c.password.as_str(), c.password_lost), ("given-again-Pz3Kd8", false));
    drop(s);
    assert_eq!(
        found_in_files(&dir.db(), &[P_CAMERA, S_WEBHOOK, S_SMTP, "given-again-Pz3Kd8"]),
        Vec::<String>::new()
    );
}

#[test]
fn backups_carry_secrets_opened_and_a_sealing_store_seals_them_again() {
    let key = SecretsKey::generate();
    let s = Store::open_in_memory_with(&key).unwrap();
    s.insert_camera(&cam("c1", P_CAMERA)).unwrap();
    s.insert_automation(&automation("a1", S_WEBHOOK)).unwrap();
    s.set_meta("hub_email", S_SMTP).unwrap();
    s.set_meta("hub_name", "Home").unwrap();
    let target = s
        .save_clip_target("nas://share", S_TARGET, "t1", &t("2026-10-17T12:00:00Z"))
        .unwrap();
    let data = s.export_tables(CONFIG_TABLES).unwrap();
    assert_eq!(data["cameras"][0]["password"], P_CAMERA);
    assert!(data["automations"][0]["rule"].as_str().unwrap().contains(S_WEBHOOK));
    assert_eq!(data["clip_targets"][0]["config"], S_TARGET);
    let meta = |k: &str| data["meta"].iter().find(|r| r["key"] == k).map(|r| r["value"].clone());
    assert_eq!(meta("hub_email"), Some(serde_json::Value::from(S_SMTP)));
    assert!(
        data["meta"].iter().all(|r| !r["key"].as_str().unwrap().starts_with(OWN_META)),
        "the store's own rows (its wrapped key) never leave it"
    );

    // Restored on a home hub: plain, as it keeps them.
    let home = Store::open_in_memory().unwrap();
    home.import_tables(CONFIG_TABLES, &data).unwrap();
    assert_eq!(home.camera("c1").unwrap().unwrap().password, P_CAMERA);
    assert_eq!(home.meta("hub_email").unwrap().as_deref(), Some(S_SMTP));
    assert!(!home.is_sealed());

    // Restored where secrets are sealed: sealed with that store's key, which
    // the restore didn't replace.
    let other = Store::open_in_memory_with(&SecretsKey::generate()).unwrap();
    let wrapped = other.meta(DATA_KEY_META).unwrap();
    other.import_tables(CONFIG_TABLES, &data).unwrap();
    assert_eq!(other.meta(DATA_KEY_META).unwrap(), wrapped);
    assert_eq!(other.camera("c1").unwrap().unwrap().password, P_CAMERA);
    assert!(other.automation("a1").unwrap().unwrap().rule.contains(S_WEBHOOK));
    assert_eq!(other.clip_target(&target).unwrap().as_deref(), Some(S_TARGET));
    assert_eq!(other.meta("hub_email").unwrap().as_deref(), Some(S_SMTP));
    let stored: String = other
        .with(|c| Ok(c.query_row("SELECT password FROM cameras", [], |r| r.get(0))?))
        .unwrap();
    assert!(stored.starts_with(sealed::PREFIX));
}

#[test]
fn a_lost_password_stays_lost_through_a_backup() {
    let dir = Dir::new("lostbackup");
    drop(fill_plain(&dir.db()));
    drop(Store::open_with(&dir.db(), Some(&SecretsKey::generate())).unwrap());
    let s = Store::open_with(&dir.db(), Some(&SecretsKey::generate())).unwrap();
    let data = s.export_tables(CONFIG_TABLES).unwrap();
    assert_eq!(data["cameras"][0]["password"], "");
    assert_eq!(data["cameras"][0]["password_lost"], 1);
    let home = Store::open_in_memory().unwrap();
    home.import_tables(CONFIG_TABLES, &data).unwrap();
    assert!(home.camera("c1").unwrap().unwrap().password_lost);
}

const C_CLOUD: &str = "tp-link-cloud-Vn4Qs7Ld";

fn tapo(id: &str) -> CameraRecord {
    CameraRecord {
        brand: "tapo".into(),
        cloud_password: Some(C_CLOUD.into()),
        ..cam(id, "")
    }
}

/// Tapo's TP-Link password (ADR 0059) is kept like a camera password:
/// sealed with the phone's key, sealed when a plain database first gets a
/// key, lost with the key, carried by backups, and given again.
#[test]
fn a_cloud_password_is_sealed_lost_and_backed_up_like_a_camera_password() {
    let key = SecretsKey::generate();
    let s = Store::open_in_memory_with(&key).unwrap();
    s.insert_camera(&tapo("t1")).unwrap();
    s.insert_camera(&cam("c1", P_CAMERA)).unwrap();
    assert_eq!(s.camera("t1").unwrap().unwrap().cloud_password.as_deref(), Some(C_CLOUD));
    assert_eq!(s.camera("c1").unwrap().unwrap().cloud_password, None);
    let stored: String = s
        .with(|c| Ok(c.query_row("SELECT cloud_password FROM cameras WHERE id = 't1'", [], |r| r.get(0))?))
        .unwrap();
    assert!(stored.starts_with(sealed::PREFIX), "{stored}");
    assert!(format!("{:?}", s.camera("t1").unwrap().unwrap()).contains("<redacted>"));
    // Backups carry it opened; a sealing store seals it again.
    let data = s.export_tables(CONFIG_TABLES).unwrap();
    let row = data["cameras"].iter().find(|r| r["id"] == "t1").unwrap().clone();
    assert_eq!(row["cloud_password"], C_CLOUD);
    let other = Store::open_in_memory_with(&SecretsKey::generate()).unwrap();
    other.import_tables(CONFIG_TABLES, &data).unwrap();
    assert_eq!(other.camera("t1").unwrap().unwrap().cloud_password.as_deref(), Some(C_CLOUD));
    // Given again, and forgotten.
    assert!(s.set_camera_cloud_password("t1", Some("new-cloud-Hw3")).unwrap());
    assert_eq!(s.camera("t1").unwrap().unwrap().cloud_password.as_deref(), Some("new-cloud-Hw3"));
    assert!(s.set_camera_cloud_password("t1", None).unwrap());
    assert_eq!(s.camera("t1").unwrap().unwrap().cloud_password, None);

    // A plain database's first key seals it; a lost key loses it with the
    // camera's password.
    let dir = Dir::new("cloud");
    let plain = Store::open(&dir.db()).unwrap();
    plain.insert_camera(&tapo("t1")).unwrap();
    drop(plain);
    let first = SecretsKey::generate();
    let sealed_store = Store::open_with(&dir.db(), Some(&first)).unwrap();
    assert_eq!(sealed_store.camera("t1").unwrap().unwrap().cloud_password.as_deref(), Some(C_CLOUD));
    drop(sealed_store);
    assert_eq!(found_in_files(&dir.db(), &[C_CLOUD]), Vec::<String>::new());
    let s = Store::open_with(&dir.db(), Some(&SecretsKey::generate())).unwrap();
    let c = s.camera("t1").unwrap().unwrap();
    assert!(c.password_lost);
    assert_eq!(c.cloud_password, None);
}
