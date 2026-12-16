//! Test helpers shared by the unit tests (memory registry) and the
//! DynamoDB Local integration tests (DynamoDB registry): a recording
//! [`Outbox`], a harness that plays hubs and devices, and protocol
//! scenarios that any [`Registry`] must pass.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use camstead_domain::rendezvous::hub_hello_message;
use camstead_platform::clock::{Clock, FakeClock};
use camstead_platform::ed25519::Keypair;
use serde_json::{Value, json};

use crate::engine::{Flow, Limits, Outbox, Registry, Rendezvous, Role};
use crate::hub_keys::HubKeys;

#[derive(Default)]
struct Recorded {
    frames: HashMap<String, Vec<Value>>,
    closed: HashSet<String>,
    gone: HashSet<String>,
}

/// Records frames per connection instead of sending them.
#[derive(Default)]
pub struct CollectingOutbox(Mutex<Recorded>);

impl CollectingOutbox {
    pub fn new() -> Self {
        Self::default()
    }

    /// Frames sent to `conn` since the last call (oldest first).
    pub fn take(&self, conn: &str) -> Vec<Value> {
        self.0
            .lock()
            .map(|mut r| r.frames.remove(conn).unwrap_or_default())
            .unwrap_or_default()
    }

    pub fn is_closed(&self, conn: &str) -> bool {
        self.0
            .lock()
            .map(|r| r.closed.contains(conn))
            .unwrap_or(false)
    }

    /// Makes sends to `conn` fail, as for a connection that vanished.
    pub fn vanish(&self, conn: &str) {
        if let Ok(mut r) = self.0.lock() {
            r.gone.insert(conn.to_string());
        }
    }
}

#[async_trait]
impl Outbox for CollectingOutbox {
    async fn send(&self, conn_id: &str, text: String) -> bool {
        let Ok(mut r) = self.0.lock() else {
            return false;
        };
        if r.gone.contains(conn_id) {
            return false;
        }
        let v = serde_json::from_str(&text).unwrap_or(Value::String(text));
        r.frames.entry(conn_id.to_string()).or_default().push(v);
        true
    }

    async fn close(&self, conn_id: &str) {
        if let Ok(mut r) = self.0.lock() {
            r.closed.insert(conn_id.to_string());
        }
    }
}

/// A rendezvous with a recording outbox and a fake clock.
pub struct Harness {
    pub rv: Rendezvous,
    pub outbox: Arc<CollectingOutbox>,
    pub clock: Arc<FakeClock>,
    pub hub_keys: Arc<dyn HubKeys>,
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

impl Harness {
    pub fn new(
        registry: Arc<dyn Registry>,
        hub_keys: Arc<dyn HubKeys>,
        clock: Arc<FakeClock>,
    ) -> Self {
        let outbox = Arc::new(CollectingOutbox::new());
        let dyn_clock: Arc<dyn Clock> = clock.clone();
        Self {
            rv: Rendezvous::new(
                registry,
                outbox.clone(),
                hub_keys.clone(),
                dyn_clock,
                Limits::default(),
            ),
            outbox,
            clock,
            hub_keys,
        }
    }

    pub async fn send(&self, conn: &str, frame: Value) -> Flow {
        self.rv.frame(conn, &frame.to_string()).await
    }

    pub fn take(&self, conn: &str) -> Vec<Value> {
        self.outbox.take(conn)
    }

    /// The single frame `conn` got since the last look.
    pub fn one(&self, conn: &str) -> Value {
        let frames = self.take(conn);
        assert_eq!(frames.len(), 1, "expected one frame for {conn}: {frames:?}");
        frames.into_iter().next().unwrap_or(Value::Null)
    }

    /// Opens a hub connection and answers the challenge with `key`.
    /// Returns the server's answer to `hello`.
    pub async fn hub(&self, conn: &str, hub_id: &str, key: &Keypair) -> (Flow, Value) {
        self.rv.open(conn, Role::Hub).await.expect("open hub");
        assert!(self.rv.greet(conn).await.expect("greet"));
        let challenge = self.one(conn);
        assert_eq!(challenge["type"], "challenge", "{challenge}");
        let nonce = challenge["nonce"].as_str().unwrap_or_default().to_string();
        let flow = self
            .send(
                conn,
                json!({
                    "type": "hello", "hubId": hub_id, "publicKey": key.public_key_b64(),
                    "signature": key.sign_b64(hub_hello_message(&nonce).as_bytes()), "version": "0.1.0"
                }),
            )
            .await;
        (flow, self.one(conn))
    }

    pub async fn device(&self, conn: &str) {
        self.rv.open(conn, Role::Device).await.expect("open device");
        assert!(self.rv.greet(conn).await.expect("greet"));
        assert!(self.take(conn).is_empty(), "devices get no challenge");
    }
}

fn envelope(seq: u64) -> Value {
    json!({ "from": "x", "seq": seq, "sentAt": "2026-10-04T20:15:12.345Z", "body": "e30", "signature": "sig" })
}

/// Challenge/hello, key pinning, bad signatures, reconnects.
pub async fn scenario_hub_hello_and_key_pinning(h: &Harness) {
    let hub_id = new_id();
    let key = Keypair::generate();
    let c1 = format!("hub-{}", new_id());
    let (flow, ready) = h.hub(&c1, &hub_id, &key).await;
    assert_eq!(
        (flow, ready["type"].as_str()),
        (Flow::Continue, Some("ready"))
    );
    assert_eq!(
        h.hub_keys.get(&hub_id).await.expect("get key"),
        Some(key.public_key_b64())
    );
    // Ping/pong once ready.
    h.send(&c1, json!({ "type": "ping" })).await;
    assert_eq!(h.one(&c1)["type"], "pong");

    // Another key for the same hub id: refused and closed.
    let c2 = format!("hub-{}", new_id());
    let (flow, err) = h.hub(&c2, &hub_id, &Keypair::generate()).await;
    assert_eq!(flow, Flow::Close);
    assert_eq!(err, json!({ "type": "error", "code": "hub_key_mismatch" }));

    // A signature over the wrong nonce: refused and closed.
    let c3 = format!("hub-{}", new_id());
    h.rv.open(&c3, Role::Hub).await.expect("open");
    h.rv.greet(&c3).await.expect("greet");
    h.take(&c3);
    let flow = h
        .send(
            &c3,
            json!({ "type": "hello", "hubId": new_id(), "publicKey": key.public_key_b64(),
                "signature": key.sign_b64(b"camstead-rv-hub:not-the-nonce") }),
        )
        .await;
    assert_eq!(flow, Flow::Close);
    assert_eq!(h.one(&c3)["code"], "bad_signature");

    // Before hello: signal is refused, ping re-sends the same challenge.
    let c4 = format!("hub-{}", new_id());
    h.rv.open(&c4, Role::Hub).await.expect("open");
    h.rv.greet(&c4).await.expect("greet");
    let first = h.one(&c4);
    h.send(
        &c4,
        json!({ "type": "signal", "sessionId": "s1", "envelope": envelope(1) }),
    )
    .await;
    assert_eq!(h.one(&c4)["code"], "not_ready");
    h.send(&c4, json!({ "type": "ping" })).await;
    assert_eq!(h.one(&c4), first);

    // The same hub reconnects with its key: the old connection is replaced.
    let c5 = format!("hub-{}", new_id());
    let (_, ready) = h.hub(&c5, &hub_id, &key).await;
    assert_eq!(ready["type"], "ready");
    assert_eq!(h.one(&c1)["code"], "replaced");
    assert!(h.outbox.is_closed(&c1));
    // The replaced socket closing later doesn't unbind the new one.
    h.rv.close(&c1).await;
    let d = format!("dev-{}", new_id());
    h.device(&d).await;
    let sid = new_id();
    h.send(
        &d,
        json!({ "type": "connect", "hubId": hub_id, "sessionId": sid, "envelope": envelope(1) }),
    )
    .await;
    assert_eq!(h.one(&c5)["type"], "connect");
    for c in [&c2, &c3, &c4, &c5, &d] {
        h.rv.close(c).await;
    }
}

/// connect → hub, signal both ways, unknown sessions, wrong endpoints.
pub async fn scenario_session_routing(h: &Harness) {
    let hub_id = new_id();
    let key = Keypair::generate();
    let hub = format!("hub-{}", new_id());
    h.hub(&hub, &hub_id, &key).await;
    let dev = format!("dev-{}", new_id());
    h.device(&dev).await;
    let sid = new_id();

    h.send(
        &dev,
        json!({ "type": "connect", "hubId": hub_id, "sessionId": sid, "envelope": envelope(1) }),
    )
    .await;
    assert_eq!(
        h.one(&hub),
        json!({ "type": "connect", "sessionId": sid, "envelope": envelope(1) })
    );
    assert!(h.take(&dev).is_empty());
    h.send(
        &hub,
        json!({ "type": "signal", "sessionId": sid, "envelope": envelope(2) }),
    )
    .await;
    assert_eq!(
        h.one(&dev),
        json!({ "type": "signal", "sessionId": sid, "envelope": envelope(2) })
    );
    h.send(
        &dev,
        json!({ "type": "signal", "sessionId": sid, "envelope": envelope(3) }),
    )
    .await;
    assert_eq!(h.one(&hub)["envelope"]["seq"], 3);

    // Unknown session; a stranger can't speak in someone else's session.
    h.send(
        &dev,
        json!({ "type": "signal", "sessionId": new_id(), "envelope": envelope(1) }),
    )
    .await;
    assert_eq!(h.one(&dev)["code"], "unknown_session");
    let stranger = format!("dev-{}", new_id());
    h.device(&stranger).await;
    h.send(
        &stranger,
        json!({ "type": "signal", "sessionId": sid, "envelope": envelope(9) }),
    )
    .await;
    assert_eq!(h.one(&stranger)["code"], "unknown_session");
    h.send(
        &stranger,
        json!({ "type": "connect", "hubId": hub_id, "sessionId": sid, "envelope": envelope(1) }),
    )
    .await;
    assert_eq!(h.one(&stranger)["code"], "session_taken");
    assert!(h.take(&hub).is_empty());

    // Wrong endpoint, bad frames, unknown types.
    h.send(
        &dev,
        json!({ "type": "hello", "hubId": hub_id, "publicKey": "k", "signature": "s" }),
    )
    .await;
    assert_eq!(h.one(&dev)["code"], "wrong_endpoint");
    h.send(
        &hub,
        json!({ "type": "connect", "hubId": hub_id, "sessionId": sid, "envelope": envelope(1) }),
    )
    .await;
    assert_eq!(h.one(&hub)["code"], "wrong_endpoint");
    h.rv.frame(&dev, "not json").await;
    assert_eq!(h.one(&dev)["code"], "bad_frame");
    h.send(&dev, json!({ "type": "connect", "hubId": "not-a-uuid", "sessionId": sid, "envelope": envelope(1) }))
        .await;
    assert_eq!(h.one(&dev)["code"], "bad_frame");
    h.send(
        &dev,
        json!({ "type": "signal", "sessionId": sid, "envelope": "not an object" }),
    )
    .await;
    assert_eq!(h.one(&dev)["code"], "bad_frame");
    h.send(&dev, json!({ "type": "some-future-frame", "x": 1 }))
        .await;
    assert!(h.take(&dev).is_empty());

    // The device leaves: the session is gone for the hub.
    h.rv.close(&dev).await;
    h.send(
        &hub,
        json!({ "type": "signal", "sessionId": sid, "envelope": envelope(4) }),
    )
    .await;
    assert_eq!(h.one(&hub)["code"], "unknown_session");
    h.rv.close(&hub).await;
    h.rv.close(&stranger).await;
}

/// Offline hubs, hubs leaving mid-session, stale hub bindings.
pub async fn scenario_hub_offline(h: &Harness) {
    let dev = format!("dev-{}", new_id());
    h.device(&dev).await;
    let sid = new_id();
    h.send(
        &dev,
        json!({ "type": "connect", "hubId": new_id(), "sessionId": sid, "envelope": envelope(1) }),
    )
    .await;
    assert_eq!(
        h.one(&dev),
        json!({ "type": "error", "sessionId": sid, "code": "hub_offline" })
    );

    // The hub leaves mid-session: the device hears hub_offline.
    let hub_id = new_id();
    let hub = format!("hub-{}", new_id());
    h.hub(&hub, &hub_id, &Keypair::generate()).await;
    let sid2 = new_id();
    h.send(
        &dev,
        json!({ "type": "connect", "hubId": hub_id, "sessionId": sid2, "envelope": envelope(1) }),
    )
    .await;
    h.take(&hub);
    h.rv.close(&hub).await;
    assert_eq!(
        h.one(&dev),
        json!({ "type": "error", "sessionId": sid2, "code": "hub_offline" })
    );
    let sid3 = new_id();
    h.send(
        &dev,
        json!({ "type": "connect", "hubId": hub_id, "sessionId": sid3, "envelope": envelope(1) }),
    )
    .await;
    assert_eq!(h.one(&dev)["code"], "hub_offline");

    // A hub that vanished without a close: the first connect finds out.
    let hub_id2 = new_id();
    let hub2 = format!("hub-{}", new_id());
    h.hub(&hub2, &hub_id2, &Keypair::generate()).await;
    h.outbox.vanish(&hub2);
    let sid4 = new_id();
    h.send(
        &dev,
        json!({ "type": "connect", "hubId": hub_id2, "sessionId": sid4, "envelope": envelope(1) }),
    )
    .await;
    assert_eq!(h.one(&dev)["code"], "hub_offline");
    h.rv.close(&hub2).await;
    h.rv.close(&dev).await;
}

/// Sessions are forgotten after 2 minutes of silence; activity extends them.
pub async fn scenario_session_expiry(h: &Harness) {
    let hub_id = new_id();
    let hub = format!("hub-{}", new_id());
    h.hub(&hub, &hub_id, &Keypair::generate()).await;
    let dev = format!("dev-{}", new_id());
    h.device(&dev).await;
    let sid = new_id();
    h.send(
        &dev,
        json!({ "type": "connect", "hubId": hub_id, "sessionId": sid, "envelope": envelope(1) }),
    )
    .await;
    h.take(&hub);
    h.clock.advance(chrono::Duration::seconds(90));
    h.send(
        &hub,
        json!({ "type": "signal", "sessionId": sid, "envelope": envelope(2) }),
    )
    .await;
    assert_eq!(h.one(&dev)["type"], "signal");
    h.clock.advance(chrono::Duration::seconds(90));
    h.send(
        &dev,
        json!({ "type": "signal", "sessionId": sid, "envelope": envelope(3) }),
    )
    .await;
    assert_eq!(h.one(&hub)["type"], "signal");
    h.clock.advance(chrono::Duration::seconds(121));
    h.rv.sweep().await;
    h.send(
        &dev,
        json!({ "type": "signal", "sessionId": sid, "envelope": envelope(4) }),
    )
    .await;
    assert_eq!(h.one(&dev)["code"], "unknown_session");
    // An expired session id can be reused.
    let other = format!("dev-{}", new_id());
    h.device(&other).await;
    h.send(
        &other,
        json!({ "type": "connect", "hubId": hub_id, "sessionId": sid, "envelope": envelope(1) }),
    )
    .await;
    assert_eq!(h.one(&hub)["type"], "connect");
    for c in [&hub, &dev, &other] {
        h.rv.close(c).await;
    }
}

/// 64 KiB per frame and 20 frames per second per connection.
pub async fn scenario_limits(h: &Harness) {
    let dev = format!("dev-{}", new_id());
    h.device(&dev).await;
    let big = format!(
        "{{\"type\":\"ping\",\"pad\":\"{}\"}}",
        "x".repeat(64 * 1024)
    );
    h.rv.frame(&dev, &big).await;
    assert_eq!(h.one(&dev)["code"], "frame_too_large");
    // Start a fresh second so the window is predictable.
    h.clock.advance(chrono::Duration::seconds(1));
    for _ in 0..19 {
        h.send(&dev, json!({ "type": "ping" })).await;
    }
    assert_eq!(h.take(&dev).len(), 19);
    for _ in 0..5 {
        h.send(&dev, json!({ "type": "ping" })).await;
    }
    let frames = h.take(&dev);
    assert_eq!(
        frames,
        vec![
            json!({ "type": "pong" }),
            json!({ "type": "error", "code": "rate_limited" })
        ],
        "the 20th frame passes, the 21st is refused once, the rest are dropped"
    );
    h.clock.advance(chrono::Duration::seconds(1));
    h.send(&dev, json!({ "type": "ping" })).await;
    assert_eq!(h.one(&dev)["type"], "pong");
    h.rv.close(&dev).await;
}

/// Plan notices: `{"type":"plan"}` to each connected hub, nothing to the
/// others or to devices, at most 10 a minute per hub, a vanished hub
/// counted offline and forgotten.
pub async fn scenario_plan_notices(h: &Harness) {
    let (on, off, gone) = (new_id(), new_id(), new_id());
    let hub = format!("hub-{}", new_id());
    h.hub(&hub, &on, &Keypair::generate()).await;
    let hub2 = format!("hub-{}", new_id());
    h.hub(&hub2, &gone, &Keypair::generate()).await;
    let dev = format!("dev-{}", new_id());
    h.device(&dev).await;
    // A fresh minute, so the window is predictable.
    h.clock.advance(chrono::Duration::seconds(60));
    h.outbox.vanish(&hub2);
    let n =
        h.rv.notify_plan(&[on.clone(), off.clone(), gone.clone()])
            .await;
    assert_eq!((n.sent, n.offline, n.limited, n.failed), (1, 2, 0, 0));
    assert_eq!(h.one(&hub), json!({ "type": "plan" }));
    assert!(h.take(&dev).is_empty(), "devices hear nothing");
    // The vanished hub's binding is gone: the next notice skips it at once.
    let n = h.rv.notify_plan(std::slice::from_ref(&gone)).await;
    assert_eq!(n.offline, 1);
    // A burst: 10 a minute (one sent above), the rest dropped.
    let mut sent = 1;
    for _ in 0..12 {
        sent += h.rv.notify_plan(std::slice::from_ref(&on)).await.sent;
    }
    assert_eq!(sent, 10);
    assert_eq!(h.take(&hub).len(), 9);
    h.clock.advance(chrono::Duration::seconds(60));
    assert_eq!(h.rv.notify_plan(std::slice::from_ref(&on)).await.sent, 1);
    assert_eq!(h.one(&hub)["type"], "plan");
    // The hub still talks: a notice changes nothing on its connection.
    h.send(&hub, json!({ "type": "ping" })).await;
    assert_eq!(h.one(&hub)["type"], "pong");
    for c in [&hub, &hub2, &dev] {
        h.rv.close(c).await;
    }
}

/// Every scenario, in order.
pub async fn run_all(h: &Harness) {
    scenario_hub_hello_and_key_pinning(h).await;
    scenario_session_routing(h).await;
    scenario_hub_offline(h).await;
    scenario_session_expiry(h).await;
    scenario_limits(h).await;
    scenario_plan_notices(h).await;
}
