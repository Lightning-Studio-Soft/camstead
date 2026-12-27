//! Behaviour every [`HomeStore`] must have: the memory store runs these in
//! unit tests, `camstead_aws::DdbHomes` against DynamoDB Local.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use camstead_domain::Timestamp;
use camstead_domain::homes::JoinState;
use camstead_platform::ids::new_id;
use chrono::{DateTime, Duration, Utc};

use crate::store::{
    BackupRecord, Claim, HistoryPurge, HistoryRecord, HomeStore, JoinRecord, Link, Member,
    SettingsRecord,
};

fn t(s: &str) -> Timestamp {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

pub fn link(hub: &str, account: &str, at: Timestamp) -> Link {
    Link {
        hub_id: hub.to_string(),
        account_id: account.to_string(),
        name: "Home".into(),
        public_key: "Zm9vYmFyYmF6cXV4Zm9vYmFyYmF6cXV4Zm9vYmFyYmE".into(),
        cert_fingerprint: "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789-_AbCdE".into(),
        lan_addresses: vec!["192.168.1.76:8443".into()],
        linked_at: at,
        updated_at: at,
    }
}

/// Runs every scenario. Ids are fresh, so stores may be shared.
pub async fn store_scenarios(store: &dyn HomeStore) {
    links(store).await;
    members(store).await;
    spending(store).await;
    claims(store).await;
    joins(store).await;
    backups(store).await;
    settings(store).await;
    history(store).await;
}

async fn members(store: &dyn HomeStore) {
    let (hub, other, a, b) = (new_id(), new_id(), new_id(), new_id());
    let since = DateTime::from_timestamp(1_791_820_800, 0).unwrap();
    let member = |hub: &str, account: &str| Member {
        hub_id: hub.into(),
        account_id: account.into(),
        since,
    };
    assert!(store.member(&hub, &a).await.unwrap().is_none());
    for m in [member(&hub, &a), member(&hub, &b), member(&other, &a)] {
        store.put_member(&m).await.unwrap();
        store.put_member(&m).await.unwrap();
    }
    assert_eq!(
        store.member(&hub, &a).await.unwrap(),
        Some(member(&hub, &a))
    );
    assert_eq!(store.members_of(&hub).await.unwrap().len(), 2);
    assert_eq!(store.memberships_of(&a).await.unwrap().len(), 2);
    // Members aren't owners.
    assert!(store.links_of(&a).await.unwrap().is_empty());
    store.delete_member(&hub, &a).await.unwrap();
    store.delete_member(&hub, &a).await.unwrap();
    assert!(store.member(&hub, &a).await.unwrap().is_none());
    assert_eq!(
        store.memberships_of(&a).await.unwrap(),
        vec![member(&other, &a)]
    );
    assert_eq!(
        store.members_of(&hub).await.unwrap(),
        vec![member(&hub, &b)]
    );
}

async fn links(store: &dyn HomeStore) {
    let (hub, a, b) = (new_id(), new_id(), new_id());
    let at = t("2026-10-12T16:00:00Z");
    assert_eq!(store.link(&hub).await.unwrap(), None);
    store.put_link(&link(&hub, &a, at)).await.unwrap();
    assert_eq!(store.link(&hub).await.unwrap().unwrap().account_id, a);
    assert_eq!(store.links_of(&a).await.unwrap().len(), 1);

    // An update keeps one link.
    let mut l = link(&hub, &a, at);
    l.name = "Cabin".into();
    l.updated_at = at + Duration::minutes(5);
    store.put_link(&l).await.unwrap();
    let homes = store.links_of(&a).await.unwrap();
    assert_eq!(homes.len(), 1);
    assert_eq!(homes[0].name, "Cabin");

    // Linking to another account moves it.
    store.put_link(&link(&hub, &b, at)).await.unwrap();
    assert!(store.links_of(&a).await.unwrap().is_empty());
    assert_eq!(store.links_of(&b).await.unwrap().len(), 1);

    let gone = store.delete_link(&hub).await.unwrap().unwrap();
    assert_eq!(gone.account_id, b);
    assert!(store.links_of(&b).await.unwrap().is_empty());
    assert_eq!(store.delete_link(&hub).await.unwrap(), None);
}

async fn spending(store: &dyn HomeStore) {
    let jti = new_id();
    assert!(store.spend(&jti, 2_000, 1_000).await.unwrap());
    assert!(
        !store.spend(&jti, 2_000, 1_500).await.unwrap(),
        "single use"
    );
    assert!(store.spend(&new_id(), 2_000, 1_000).await.unwrap());
}

async fn claims(store: &dyn HomeStore) {
    let (camera, hub, a, b) = (new_id(), new_id(), new_id(), new_id());
    let at = t("2026-10-12T16:00:00Z");
    let claim = |account: &str| Claim {
        camera: camera.clone(),
        account_id: account.to_string(),
        hub_id: hub.clone(),
        camera_name: "Front Door".into(),
        claimed_at: at,
    };
    assert_eq!(store.claim(&camera).await.unwrap(), None);
    assert!(
        !store.swap_claim(&claim(&a), Some(&b)).await.unwrap(),
        "nobody holds it"
    );
    assert!(store.swap_claim(&claim(&a), None).await.unwrap());
    assert!(
        !store.swap_claim(&claim(&b), None).await.unwrap(),
        "taken meanwhile"
    );
    assert_eq!(store.claims_of(&a).await.unwrap().len(), 1);
    // A move (take-over) to b.
    assert!(store.swap_claim(&claim(&b), Some(&a)).await.unwrap());
    assert!(store.claims_of(&a).await.unwrap().is_empty());
    assert_eq!(store.claim(&camera).await.unwrap().unwrap().account_id, b);
    // Only the holder releases it.
    assert!(!store.release_claim(&camera, &a).await.unwrap());
    assert!(store.release_claim(&camera, &b).await.unwrap());
    assert_eq!(store.claim(&camera).await.unwrap(), None);
    assert!(store.claims_of(&b).await.unwrap().is_empty());
}

async fn joins(store: &dyn HomeStore) {
    let (owner, asker, other) = (new_id(), new_id(), new_id());
    let at = t("2026-10-12T16:00:00Z");
    let mut j = JoinRecord {
        id: new_id(),
        camera: new_id(),
        home: false,
        owner_account: owner.clone(),
        owner_hub: new_id(),
        owner_camera_name: "Front Door".into(),
        asker_account: asker.clone(),
        asker_camera_name: "Porch".into(),
        public_key: "j0DFrbaPJWJK5bIU6nZ6bslNgp09e14a0bpvPiE4KF8".into(),
        device_name: "Sam's Pixel".into(),
        state: JoinState::Pending,
        created_at: at,
        expires_at: at + Duration::days(7),
        invite: None,
    };
    store.put_join(&j).await.unwrap();
    assert_eq!(store.joins_of(&owner).await.unwrap(), vec![j.clone()]);
    assert_eq!(store.joins_of(&asker).await.unwrap(), vec![j.clone()]);
    assert!(store.joins_of(&other).await.unwrap().is_empty());
    j.state = JoinState::Approved;
    j.invite = Some("sealed".into());
    store.put_join(&j).await.unwrap();
    assert_eq!(store.join(&j.id).await.unwrap().unwrap(), j);
    assert_eq!(
        store.joins_of(&asker).await.unwrap()[0].state,
        JoinState::Approved
    );
    store.delete_join(&j.id).await.unwrap();
    assert_eq!(store.join(&j.id).await.unwrap(), None);
    assert!(store.joins_of(&owner).await.unwrap().is_empty());
    assert!(store.joins_of(&asker).await.unwrap().is_empty());
}

async fn backups(store: &dyn HomeStore) {
    let (hub, a, b) = (new_id(), new_id(), new_id());
    let at = t("2026-10-12T03:00:00Z");
    let rec = |account: &str| BackupRecord {
        hub_id: hub.clone(),
        account_id: account.to_string(),
        hub_name: "Home".into(),
        key_id: "IDwHxneE3DPWEXdc".into(),
        cameras: 3,
        bytes: 6,
        sealed: "c2VhbGVk".into(),
        uploaded_at: at,
        paid_seen_at: at,
        paid_until: Some(at + Duration::days(30)),
        unlinked_at: None,
    };
    store.put_backup(&rec(&a)).await.unwrap();
    assert_eq!(store.backup(&hub).await.unwrap().unwrap(), rec(&a));
    let listed = store.backups_of(&a).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].sealed, "", "listings leave the backup out");
    assert_eq!(listed[0].key_id, "IDwHxneE3DPWEXdc");

    let later = at + Duration::days(2);
    let seen = BackupRecord {
        paid_seen_at: later,
        paid_until: None,
        unlinked_at: Some(later),
        ..store.backups_of(&a).await.unwrap().remove(0)
    };
    assert!(store.update_backup(&rec(&a), &seen).await.unwrap());
    let b0 = store.backup(&hub).await.unwrap().unwrap();
    assert_eq!((b0.paid_seen_at, b0.paid_until), (later, None));
    assert_eq!(b0.sealed, "c2VhbGVk", "the backup itself stays");
    assert_eq!(b0.unlinked_at, Some(later));
    assert_eq!(store.backups_of(&a).await.unwrap()[0].paid_seen_at, later);
    let all = every_backup(store).await;
    assert!(all.contains(&seen), "the sweep's list has the dates");

    // Only the backup that was looked at is dated or deleted.
    assert!(!store.update_backup(&rec(&a), &seen).await.unwrap());
    assert!(!store.expire_backup(&rec(&a)).await.unwrap());
    assert!(store.backup(&hub).await.unwrap().is_some());
    assert!(store.expire_backup(&seen).await.unwrap());
    assert_eq!(store.backup(&hub).await.unwrap(), None);
    assert!(store.backups_of(&a).await.unwrap().is_empty());
    assert!(!every_backup(store).await.iter().any(|b| b.hub_id == hub));
    assert!(!store.expire_backup(&seen).await.unwrap(), "already gone");
    store.put_backup(&rec(&a)).await.unwrap();

    // The hub's next owner replaces it.
    store.put_backup(&rec(&b)).await.unwrap();
    assert!(store.backups_of(&a).await.unwrap().is_empty());
    assert_eq!(store.backups_of(&b).await.unwrap().len(), 1);
    store.delete_backup(&hub).await.unwrap();
    assert_eq!(store.backup(&hub).await.unwrap(), None);
    assert!(store.backups_of(&b).await.unwrap().is_empty());
    assert!(!every_backup(store).await.iter().any(|b| b.hub_id == hub));
}

/// Every backup there is, in pages of two.
async fn every_backup(store: &dyn HomeStore) -> Vec<BackupRecord> {
    let mut all: Vec<BackupRecord> = vec![];
    loop {
        let after = all.last().map(|b| b.hub_id.clone());
        let page = store.backups_page(after.as_deref(), 2).await.unwrap();
        if page.is_empty() {
            return all;
        }
        all.extend(page);
    }
}

async fn settings(store: &dyn HomeStore) {
    let a = new_id();
    let at = t("2026-10-12T16:00:00Z");
    let rec = |revision: u64, theme: &str| SettingsRecord {
        account_id: a.clone(),
        settings: serde_json::json!({ "appearance": { "themeId": theme } }),
        revision,
        updated_at: at,
    };
    assert_eq!(store.settings(&a).await.unwrap(), None);
    assert!(!store.put_settings(&rec(1, "x"), 3).await.unwrap());
    assert!(store.put_settings(&rec(1, "lagoon"), 0).await.unwrap());
    assert!(
        !store.put_settings(&rec(1, "sunrise"), 0).await.unwrap(),
        "another phone wrote first"
    );
    assert!(store.put_settings(&rec(2, "sunrise"), 1).await.unwrap());
    let s = store.settings(&a).await.unwrap().unwrap();
    assert_eq!(s.revision, 2);
    assert_eq!(s.settings["appearance"]["themeId"], "sunrise");
    store.delete_settings(&a).await.unwrap();
    assert_eq!(store.settings(&a).await.unwrap(), None);
}

async fn history(store: &dyn HomeStore) {
    let (stream, hub, other) = (new_id(), new_id(), new_id());
    let base = t("2026-10-04T20:15:12.829Z");
    // Far ahead of any real clock, so DynamoDB's own ttl keeps out of it.
    let until = t("2099-01-01T00:00:00Z").timestamp();
    assert!(store.bind_stream(&stream, &hub, until).await.unwrap());
    assert!(store.bind_stream(&stream, &hub, until + 60).await.unwrap());
    assert!(
        store
            .bind_stream(&stream, &hub, until + 30 * 86_400)
            .await
            .unwrap()
    );
    assert!(!store.bind_stream(&stream, &other, until).await.unwrap());
    assert_eq!(
        store.streams_of(&hub).await.unwrap(),
        std::slice::from_ref(&stream)
    );
    assert!(store.streams_of(&other).await.unwrap().is_empty());

    let entry = |i: i64, expires_at: i64| HistoryRecord {
        id: format!("e{i}"),
        at: base + Duration::seconds(i),
        sealed: format!("sealed-{i}"),
        expires_at,
    };
    let now = base.timestamp() + 100;
    let entries: Vec<_> = (0..5).map(|i| entry(i, now + 1_000)).collect();
    store.put_history(&stream, &entries).await.unwrap();
    // One already expired, one that expires at exactly `now`.
    store
        .put_history(&stream, &[entry(10, now - 5), entry(11, now)])
        .await
        .unwrap();
    // Uploading the same entry twice keeps one.
    store
        .put_history(&stream, &[entry(4, now + 1_000)])
        .await
        .unwrap();

    let all = store.history(&stream, None, 10, now).await.unwrap();
    let ids: Vec<_> = all.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(
        ids,
        ["e4", "e3", "e2", "e1", "e0"],
        "newest first, unexpired"
    );
    let page = store.history(&stream, None, 2, now).await.unwrap();
    assert_eq!(page.len(), 2);
    let before = page[1].at.timestamp_millis();
    let next = store.history(&stream, Some(before), 2, now).await.unwrap();
    let ids: Vec<_> = next.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["e2", "e1"]);
    assert!(
        store
            .history(&new_id(), None, 10, now)
            .await
            .unwrap()
            .is_empty()
    );

    // A deleted account: what was there goes, what comes after stays.
    let purge = |before: Timestamp| HistoryPurge {
        stream: stream.clone(),
        hub_id: hub.clone(),
        before,
    };
    let p = purge(base + Duration::seconds(3));
    store.queue_history_purge(&p).await.unwrap();
    assert!(store.history_purges().await.unwrap().contains(&p));
    assert_eq!(store.purge_history(&p).await.unwrap(), 3);
    assert!(!store.history_purges().await.unwrap().contains(&p));
    let left = store.history(&stream, None, 10, now).await.unwrap();
    let ids: Vec<_> = left.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["e4", "e3"]);
    assert_eq!(
        store.streams_of(&hub).await.unwrap(),
        std::slice::from_ref(&stream)
    );

    // All of it: the stream is nobody's again. More than one batch.
    let many: Vec<_> = (20..80).map(|i| entry(i, now + 1_000)).collect();
    store.put_history(&stream, &many).await.unwrap();
    let p = purge(base + Duration::days(1));
    store.queue_history_purge(&p).await.unwrap();
    assert!(store.purge_history(&p).await.unwrap() >= 62);
    assert!(
        store
            .history(&stream, None, 10, now)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(store.streams_of(&hub).await.unwrap().is_empty());
    assert!(store.bind_stream(&stream, &other, until).await.unwrap());
}
