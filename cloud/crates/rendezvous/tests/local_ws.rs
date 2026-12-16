//! The axum adapter over real sockets (no DynamoDB: memory hub keys).

use std::sync::Arc;
use std::time::Duration;

use camstead_domain::rendezvous::hub_hello_message;
use camstead_platform::clock::SystemClock;
use camstead_platform::ed25519::Keypair;
use camstead_rendezvous::local::LocalRendezvous;
use camstead_rendezvous::{Limits, MemoryHubKeys};
use futures::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn server(limits: Limits) -> (String, Arc<LocalRendezvous>) {
    let rv = LocalRendezvous::new(
        Arc::new(MemoryHubKeys::new()),
        Arc::new(SystemClock),
        limits,
    );
    let app = rv.clone().router();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (format!("ws://{addr}"), rv)
}

async fn connect(base: &str, path: &str) -> Ws {
    tokio_tungstenite::connect_async(format!("{base}{path}"))
        .await
        .unwrap()
        .0
}

/// The next text frame as JSON (fails after 5 s); `Null` when closed.
async fn next(ws: &mut Ws) -> Value {
    loop {
        let msg = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("frame within 5 s");
        match msg {
            Some(Ok(Message::Text(t))) => return serde_json::from_str(t.as_str()).unwrap(),
            Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return Value::Null,
            Some(Ok(_)) => {}
        }
    }
}

async fn send(ws: &mut Ws, v: Value) {
    ws.send(Message::Text(v.to_string().into())).await.unwrap();
}

async fn hub(base: &str, hub_id: &str, key: &Keypair) -> (Ws, Value) {
    let mut ws = connect(base, "/v1/hub").await;
    let challenge = next(&mut ws).await;
    assert_eq!(challenge["type"], "challenge");
    let nonce = challenge["nonce"].as_str().unwrap();
    send(
        &mut ws,
        json!({ "type": "hello", "hubId": hub_id, "publicKey": key.public_key_b64(),
            "signature": key.sign_b64(hub_hello_message(nonce).as_bytes()), "version": "0.1.0" }),
    )
    .await;
    let answer = next(&mut ws).await;
    (ws, answer)
}

fn envelope(seq: u64) -> Value {
    json!({ "from": "d1", "seq": seq, "sentAt": "2026-10-04T20:15:12.345Z", "body": "e30", "signature": "c2ln" })
}

#[tokio::test]
async fn hub_and_device_exchange_signals_over_websockets() {
    let (base, rv) = server(Limits::default()).await;
    let hub_id = uuid::Uuid::new_v4().to_string();
    let key = Keypair::generate();
    let (mut h, ready) = hub(&base, &hub_id, &key).await;
    assert_eq!(ready, json!({ "type": "ready" }));

    let mut d = connect(&base, "/v1/device").await;
    send(
        &mut d,
        json!({ "type": "connect", "hubId": hub_id, "sessionId": "s-1", "envelope": envelope(1) }),
    )
    .await;
    assert_eq!(
        next(&mut h).await,
        json!({ "type": "connect", "sessionId": "s-1", "envelope": envelope(1) })
    );
    send(
        &mut h,
        json!({ "type": "signal", "sessionId": "s-1", "envelope": envelope(2) }),
    )
    .await;
    assert_eq!(
        next(&mut d).await,
        json!({ "type": "signal", "sessionId": "s-1", "envelope": envelope(2) })
    );
    send(&mut d, json!({ "type": "ping" })).await;
    assert_eq!(next(&mut d).await, json!({ "type": "pong" }));
    assert_eq!(rv.stats(), (2, 1));

    // The hub goes away: the device hears hub_offline.
    h.close(None).await.unwrap();
    assert_eq!(
        next(&mut d).await,
        json!({ "type": "error", "sessionId": "s-1", "code": "hub_offline" })
    );
    send(
        &mut d,
        json!({ "type": "connect", "hubId": hub_id, "sessionId": "s-2", "envelope": envelope(1) }),
    )
    .await;
    assert_eq!(next(&mut d).await["code"], "hub_offline");
}

#[tokio::test]
async fn key_mismatch_and_replaced_connections_are_closed() {
    let (base, _) = server(Limits::default()).await;
    let hub_id = uuid::Uuid::new_v4().to_string();
    let key = Keypair::generate();
    let (mut first, ready) = hub(&base, &hub_id, &key).await;
    assert_eq!(ready["type"], "ready");

    let (mut imposter, err) = hub(&base, &hub_id, &Keypair::generate()).await;
    assert_eq!(err, json!({ "type": "error", "code": "hub_key_mismatch" }));
    assert_eq!(next(&mut imposter).await, Value::Null, "closed");

    let (_second, ready) = hub(&base, &hub_id, &key).await;
    assert_eq!(ready["type"], "ready");
    assert_eq!(next(&mut first).await["code"], "replaced");
    assert_eq!(next(&mut first).await, Value::Null, "closed");
}

#[tokio::test]
async fn oversized_frames_and_idle_connections() {
    let (base, rv) = server(Limits {
        idle_timeout_ms: 300,
        ..Limits::default()
    })
    .await;
    let mut d = connect(&base, "/v1/device").await;
    let big = format!(
        "{{\"type\":\"ping\",\"pad\":\"{}\"}}",
        "x".repeat(70 * 1024)
    );
    d.send(Message::Text(big.into())).await.unwrap();
    assert_eq!(next(&mut d).await["code"], "frame_too_large");
    // Silence past the idle timeout closes the socket.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(next(&mut d).await, Value::Null);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(rv.stats(), (0, 0));
}
