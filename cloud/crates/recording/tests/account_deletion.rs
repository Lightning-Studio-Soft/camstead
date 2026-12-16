//! Deleting the account deletes its clips right away (2026-12-05,
//! `contracts/recording.md` → Deleting the account): the purge only queues
//! the account's camera folders; the purge pass deletes every object in
//! them, page by page, retrying what failed, and never touches another
//! account's clips. In memory, with the fake bucket.

use std::sync::Arc;

use camstead_domain::recording::RETENTION_DAYS;
use camstead_plans::MemoryHubOwners;
use camstead_platform::clock::{Clock, FakeClock};
use camstead_platform::hooks::AccountHooks as _;
use camstead_recording::{
    AccountRecording, FakeMinter, MemoryBucket, MemoryRecordingStore, MemoryRecordingSubscriptions,
    RecordingHooks, RecordingService, RecordingStore, StoredCamera, Sweeper,
};

const A: &str = "0192a8f0-0000-7000-8000-0000000000aa";
const B: &str = "0192a8f0-0000-7000-8000-0000000000bb";

struct World {
    store: Arc<MemoryRecordingStore>,
    owners: Arc<MemoryHubOwners>,
    bucket: Arc<MemoryBucket>,
    hooks: RecordingHooks,
    sweeper: Sweeper,
}

impl World {
    fn new(bucket: MemoryBucket) -> Self {
        let clock = Arc::new(FakeClock::at_rfc3339("2026-12-05T12:00:00Z"));
        let store = Arc::new(MemoryRecordingStore::default());
        let owners = Arc::new(MemoryHubOwners::default());
        let bucket = Arc::new(bucket);
        let service = Arc::new(RecordingService {
            store: store.clone(),
            subscriptions: Arc::new(MemoryRecordingSubscriptions::default()),
            owners: owners.clone(),
            minter: Arc::new(FakeMinter::default()),
            clock: clock.clone(),
        });
        Self {
            hooks: RecordingHooks {
                store: store.clone(),
                clock: clock.clone() as Arc<dyn Clock>,
            },
            sweeper: Sweeper {
                service,
                bucket: bucket.clone(),
            },
            store,
            owners,
            bucket,
        }
    }

    /// `account` has a plan for each `(hub, camera)`; its hubs are its own.
    async fn account(&self, account: &str, cameras: &[(&str, &str)]) {
        let mut doc = AccountRecording::default();
        for (hub, cam) in cameras {
            doc.cameras.push(StoredCamera::new(hub, cam, "Cam"));
            self.owners.link(hub, account);
        }
        assert!(self.store.save(account, &doc, None, 0).await.unwrap());
    }

    fn clips(&self, prefix: &str, n: usize) {
        for i in 0..n {
            self.bucket.put(&format!(
                "{prefix}2026-12-0{}/{i:06}_4000_e_x.mp4",
                i % 5 + 1
            ));
        }
    }

    fn under(&self, prefix: &str) -> usize {
        self.bucket
            .keys()
            .iter()
            .filter(|k| k.starts_with(prefix))
            .count()
    }

    async fn queued(&self) -> Vec<String> {
        self.store
            .purges(None, 1000)
            .await
            .unwrap()
            .into_iter()
            .flat_map(|j| j.prefixes)
            .collect()
    }
}

#[tokio::test]
async fn every_clip_goes_across_pages_and_retentions() {
    // Listings of 1000 (R2's most): many pages.
    let w = World::new(MemoryBucket::default());
    w.account(A, &[("h1", "c1"), ("h1", "c2")]).await;
    w.clips("r30/h1/c1/main/", 2500);
    w.clips("r7/h1/c1/sub/", 1200);
    w.clips("r180/h1/c2/sub/", 40);
    // A camera without a hub (FTPS) uploads plain `.mp4` under its plan.
    w.bucket
        .put("r14/h1/c2/main/2026-12-05/1764936000000_9000_c_ftps.mp4");
    let before = w.bucket.keys().len();

    w.hooks.purge(A).await.unwrap();
    // The request only queued: nothing deleted yet, the plans are gone.
    assert_eq!(w.bucket.keys().len(), before);
    assert!(w.store.load(A).await.unwrap().is_none());
    assert_eq!(w.queued().await.len(), 2 * RETENTION_DAYS.len());

    let r = w.sweeper.run_purges().await.unwrap();
    assert!(w.bucket.keys().is_empty(), "{:?}", &w.bucket.keys()[..3]);
    assert_eq!(r.objects_deleted, before);
    assert_eq!(r.prefixes_deleted, 2 * RETENTION_DAYS.len());
    assert_eq!((r.purged_accounts, r.purge_left, r.failures), (1, 0, 0));
    assert!(w.bucket.batches().iter().all(|&n| n <= 1000));
    assert_eq!(w.bucket.batches().iter().filter(|&&n| n == 1000).count(), 3);
    assert!(w.queued().await.is_empty(), "done: forgotten");
}

#[tokio::test]
async fn small_pages_reach_every_object_too() {
    let w = World::new(MemoryBucket::with_page(100));
    w.account(A, &[("h1", "c1")]).await;
    w.clips("r30/h1/c1/main/", 1050);
    w.hooks.purge(A).await.unwrap();
    let r = w.sweeper.run_purges().await.unwrap();
    assert_eq!(r.objects_deleted, 1050);
    assert!(w.bucket.keys().is_empty());
}

#[tokio::test]
async fn no_other_accounts_objects_match() {
    let w = World::new(MemoryBucket::with_page(50));
    w.account(A, &[("h1", "c1")]).await;
    // B: ids that start like A's (`h1…`, `c1…`), and A's camera id on B's hub.
    w.account(B, &[("h10", "c1"), ("h1x", "c1"), ("h2", "c1")])
        .await;
    w.clips("r30/h1/c1/main/", 120);
    for p in [
        "r30/h10/c1/main/",
        "r30/h1x/c1/main/",
        "r30/h2/c1/main/",
        "r3/h10/c1/sub/",
    ] {
        w.clips(p, 60);
    }
    // Another camera of A's hub with no plan of A's: not A's clips.
    w.clips("r30/h1/c10/main/", 60);
    w.clips("r30/h1/c1-old/main/", 60);
    let others = w.bucket.keys().len() - 120;

    w.hooks.purge(A).await.unwrap();
    w.sweeper.run_purges().await.unwrap();
    assert_eq!(w.under("r30/h1/c1/"), 0);
    assert_eq!(w.bucket.keys().len(), others);
    assert!(w.store.load(B).await.unwrap().is_some(), "B's plans stay");
}

#[tokio::test]
async fn a_camera_re_added_to_another_account_is_left_alone() {
    let w = World::new(MemoryBucket::default());
    w.account(A, &[("h1", "c1"), ("h2", "c2")]).await;
    w.clips("r30/h1/c1/main/", 30);
    w.clips("r30/h2/c2/main/", 30);
    w.hooks.purge(A).await.unwrap();
    // Before the pass runs, A's hub h1 (and so camera c1) is linked to B,
    // which records there again.
    w.owners.unlink("h1");
    w.owners.link("h1", B);
    w.account(B, &[("h1", "c1")]).await;
    w.clips("r30/h1/c1/sub/", 5);

    let r = w.sweeper.run_purges().await.unwrap();
    assert_eq!(
        w.under("r30/h1/c1/"),
        35,
        "the hub's folder follows the hub"
    );
    assert_eq!(w.under("r30/h2/"), 0, "A's other hub is emptied");
    assert_eq!(r.purge_skipped, RETENTION_DAYS.len());
    assert!(w.queued().await.is_empty(), "skipped, not retried");
}

#[tokio::test]
async fn what_fails_stays_queued_and_the_next_pass_finishes_it() {
    let w = World::new(MemoryBucket::default());
    w.account(A, &[("h1", "c1"), ("h1", "c2")]).await;
    w.clips("r30/h1/c1/main/", 1500);
    w.clips("r7/h1/c2/sub/", 20);
    let stuck = w
        .bucket
        .keys()
        .into_iter()
        .find(|k| k.starts_with("r30/h1/c1/"))
        .unwrap();
    // Every try of this pass fails (3 tries, batch and alone each).
    w.bucket.fail(&stuck, 6);
    w.hooks.purge(A).await.unwrap();

    let r = w.sweeper.run_purges().await.unwrap();
    assert_eq!((r.purge_left, r.purged_accounts), (1, 0));
    assert!(r.failures >= 1);
    assert_eq!(w.bucket.keys(), vec![stuck.clone()], "the rest is gone");
    assert_eq!(w.queued().await, vec!["r30/h1/c1/".to_string()]);

    // The next pass (an hour later).
    let r = w.sweeper.run_purges().await.unwrap();
    assert_eq!(
        (r.objects_deleted, r.purge_left, r.purged_accounts),
        (1, 0, 1)
    );
    assert!(w.bucket.keys().is_empty());
    assert!(w.queued().await.is_empty());
}

#[tokio::test]
async fn the_daily_sweep_runs_the_purge_pass_too() {
    let w = World::new(MemoryBucket::default());
    w.account(A, &[("h1", "c1")]).await;
    w.clips("r1/h1/c1/main/", 10);
    w.hooks.purge(A).await.unwrap();
    let r = w.sweeper.run_once().await.unwrap();
    assert_eq!((r.objects_deleted, r.purged_accounts), (10, 1));
    assert!(w.bucket.keys().is_empty());
}

#[tokio::test]
async fn a_purge_run_again_queues_nothing_new_and_loses_nothing() {
    let w = World::new(MemoryBucket::default());
    w.account(A, &[("h1", "c1")]).await;
    w.hooks.purge(A).await.unwrap();
    w.hooks.purge(A).await.unwrap();
    assert_eq!(w.queued().await.len(), RETENTION_DAYS.len());
    // An account that never recorded queues nothing.
    w.hooks.purge(B).await.unwrap();
    assert_eq!(w.store.purges(None, 10).await.unwrap().len(), 1);
}
