//! `DdbAiStore`'s daily caps against DynamoDB Local: a reservation is one
//! conditional add, so parallel callers never pass a cap, and a release
//! gives one back. `make test-integration`.

use std::sync::Arc;

use camstead_aws::ddb::{self, testing};
use camstead_cloud_ai::store::{Counted, DayUsage};
use camstead_cloud_ai::{AiStore, DdbAiStore};
use camstead_domain::ai::AiLimits;

const DAY: &str = "2026-12-04";
const PERSON: Counted = Counted::Described { busy: false };
const CAR: Counted = Counted::Described { busy: true };
const LIMITS: AiLimits = AiLimits {
    descriptions: 5,
    questions: 50,
    spend_nano_usd: 1_000,
};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn reservations_never_pass_a_cap() {
    let (client, tables) = testing::isolated_tables().await;
    let store = Arc::new(DdbAiStore::new(client.clone(), tables.hubs.clone()));

    // Parallel reservations of a busy kind, which may use 3 of the 5:
    // exactly 3 win.
    let tries: Vec<_> = (0..8)
        .map(|_| {
            let s = store.clone();
            tokio::spawn(async move { s.reserve("a1", DAY, CAR, &LIMITS).await })
        })
        .collect();
    let mut won = 0;
    for t in tries {
        if t.await.unwrap().unwrap().is_some() {
            won += 1;
        }
    }
    assert_eq!(won, 3);
    let u = store.usage("a1", DAY).await.unwrap();
    assert_eq!((u.described, u.busy_described), (3, 3));
    // People still have the other two, and no more.
    for left in [true, true, false] {
        let r = store.reserve("a1", DAY, PERSON, &LIMITS).await.unwrap();
        assert_eq!(r.is_some(), left);
    }

    // A release gives one back, never below zero.
    store.release("a1", DAY, CAR).await.unwrap();
    let u = store.usage("a1", DAY).await.unwrap();
    assert_eq!((u.described, u.busy_described), (4, 2));
    store.release("a2", DAY, Counted::Question).await.unwrap();
    assert_eq!(store.usage("a2", DAY).await.unwrap().questions, 0);

    // The day's spend caps too, whatever the count.
    store
        .add_usage(
            "a1",
            DAY,
            &DayUsage {
                nano_usd: 1_000,
                busy_nano_usd: 400,
                ..DayUsage::default()
            },
        )
        .await
        .unwrap();
    assert!(
        store
            .reserve("a1", DAY, Counted::Question, &LIMITS)
            .await
            .unwrap()
            .is_none()
    );
    let u = store
        .reserve("a2", DAY, Counted::Question, &LIMITS)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(u.questions, 1);

    // Busy kinds' part of the spend (600 of 1,000) holds them alone.
    let spent = DayUsage {
        nano_usd: 600,
        busy_nano_usd: 600,
        ..DayUsage::default()
    };
    store.add_usage("a3", DAY, &spent).await.unwrap();
    assert!(
        store
            .reserve("a3", DAY, CAR, &LIMITS)
            .await
            .unwrap()
            .is_none()
    );
    let u = store.reserve("a3", DAY, PERSON, &LIMITS).await.unwrap();
    assert_eq!(u.map(|u| (u.described, u.busy_described)), Some((1, 0)));
    ddb::drop_tables(&client, &tables).await;
}
