//! The metering pass when there are many hubs: what each one relayed is
//! read, stopped and counted on the next pass, whatever their ids and
//! however many there are (`contracts/relay.md` → Metering).

use std::sync::Arc;

use camstead_metering::status::{CLOUDFLARE_FREE_BYTES, FREE_RELAY_BYTES, month_key};
use camstead_metering::store::Issued;
use camstead_metering::{
    FakeTurn, FakeUsage, FreeAllowances, MemoryStore, MeteringStore, PollReport, Poller,
};
use camstead_platform::clock::{Clock, FakeClock};
use chrono::Duration;

/// Sorts after every [`light`] one.
const HEAVY: &str = "ffffffff-0000-7000-8000-000000000001";

fn light(i: u32) -> String {
    format!("00000000-0000-7000-8000-{i:012}")
}

struct Pass {
    store: Arc<MemoryStore>,
    usage: Arc<FakeUsage>,
    turn: Arc<FakeTurn>,
    clock: Arc<FakeClock>,
    poller: Poller,
}

impl Pass {
    async fn new() -> Self {
        let store = Arc::new(MemoryStore::new());
        let usage = Arc::new(FakeUsage::new());
        let turn = Arc::new(FakeTurn::new());
        let clock = Arc::new(FakeClock::at_rfc3339("2026-10-09T12:00:00Z"));
        let poller = Poller::new(
            store.clone(),
            usage.clone(),
            turn.clone(),
            Arc::new(FreeAllowances),
            clock.clone(),
        );
        Self {
            store,
            usage,
            turn,
            clock,
            poller,
        }
    }

    async fn issue(&self, hub: &str) {
        let now = self.clock.now();
        self.store
            .record_issued(
                &month_key(now),
                hub,
                &[Issued {
                    username: format!("cred-{hub}"),
                    expires_at: now.timestamp() + 6 * 3600,
                }],
                now.timestamp(),
            )
            .await
            .unwrap();
    }

    async fn run(&self) -> PollReport {
        self.clock.advance(Duration::minutes(2));
        self.poller.run_once().await.unwrap()
    }
}

#[tokio::test]
async fn a_heavy_hub_behind_a_thousand_new_ones_is_read_stopped_and_counted() {
    let t = Pass::new().await;
    for i in 0..1_000 {
        t.issue(&light(i)).await;
        t.usage.set(&light(i), 1_000);
    }
    t.issue(HEAVY).await;
    t.usage.set(HEAVY, 50 * FREE_RELAY_BYTES);

    let r = t.run().await;
    assert_eq!((r.hubs, r.deferred), (1_001, 0));
    assert_eq!(r.total_bytes, 50 * FREE_RELAY_BYTES + 1_000_000);
    assert_eq!(t.turn.revoked(), vec![format!("cred-{HEAVY}")]);
    let u = t.store.usage("2026-10", HEAVY).await.unwrap().unwrap();
    assert_eq!(u.used_bytes, 50 * FREE_RELAY_BYTES);
    // One request for everyone, and one alone for the exact number.
    let alone: Vec<String> = t.usage.calls().into_iter().map(|c| c.0).collect();
    assert_eq!(alone, vec![HEAVY]);
}

#[tokio::test]
async fn relay_of_no_known_hub_counts_towards_the_budget() {
    let t = Pass::new().await;
    t.issue(HEAVY).await;
    t.usage
        .set("someone-else", 2 * CLOUDFLARE_FREE_BYTES + 1_000_000_000);
    let r = t.run().await;
    assert!(r.paused);
    assert_eq!(r.unattributed_bytes, r.total_bytes);
    assert_eq!(t.turn.revoked(), vec![format!("cred-{HEAVY}")]);
}

#[tokio::test]
async fn when_the_account_cant_be_read_every_hub_gets_its_turn() {
    let t = Pass::new().await;
    for i in 0..1_000 {
        t.issue(&light(i)).await;
    }
    t.issue(HEAVY).await;
    t.usage.set(HEAVY, 50 * FREE_RELAY_BYTES);
    t.usage.fail_account(true);
    let mut passes = 0;
    while t.turn.revoked().is_empty() {
        let r = t.run().await;
        assert_eq!(r.read, 90);
        passes += 1;
        assert!(passes <= 1_001usize.div_ceil(90), "still unread");
    }
}

#[tokio::test]
async fn hubs_left_out_of_a_full_page_are_read_alone() {
    let t = Pass::new().await;
    for i in 0..5 {
        t.issue(&light(i)).await;
        t.usage.set(&light(i), 1_000 + u64::from(i));
    }
    t.usage.page(3);
    let r = t.run().await;
    assert_eq!((r.read, r.deferred), (5, 0));
    assert_eq!(t.usage.calls().len(), 2);
    assert_eq!(t.store.meter().await.unwrap().read_at, None);
}

#[tokio::test]
async fn last_months_credentials_are_metered_this_month() {
    let t = Pass::new().await;
    t.clock.advance(Duration::days(22) + Duration::hours(11));
    t.issue(HEAVY).await; // 31 October, 23:00
    t.clock.advance(Duration::hours(2));
    t.usage.set(HEAVY, 2 * FREE_RELAY_BYTES);
    let r = t.run().await;
    assert_eq!((r.month.as_str(), r.hubs), ("2026-11", 1));
    assert_eq!(r.unattributed_bytes, 0);
    assert_eq!(t.turn.revoked(), vec![format!("cred-{HEAVY}")]);
}
