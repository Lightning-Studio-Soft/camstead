//! The helper over real sockets, as a hub and a phone use it: keys survive a
//! restart, a signed push goes out through the configured sender, and the
//! rendezvous passes frames along.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use camstead_domain::push::push_signing_input;
use camstead_domain::rendezvous::hub_hello_message;
use camstead_platform::ed25519::{self, Keypair};
use camstead_relay::FakeFcm;
use camstead_selfhost::{Config, Helper};
use futures::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

struct Running {
    base: String,
    stop: tokio::task::JoinHandle<()>,
}

async fn start(dir: &std::path::Path, fcm: Option<Arc<FakeFcm>>) -> Running {
    let mut cfg = Config::new(dir);
    cfg.fcm = fcm.map(|f| f as _);
    let helper = Helper::open(cfg).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = helper
        .router()
        .into_make_service_with_connect_info::<SocketAddr>();
    let stop = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    Running {
        base: format!("127.0.0.1:{}", addr.port()),
        stop,
    }
}

async fn next(ws: &mut Ws) -> Value {
    loop {
        match tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("frame within 5 s")
        {
            Some(Ok(Message::Text(t))) => return serde_json::from_str(t.as_str()).unwrap(),
            Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return Value::Null,
            Some(Ok(_)) => {}
        }
    }
}

async fn send(ws: &mut Ws, v: Value) {
    ws.send(Message::Text(v.to_string().into())).await.unwrap();
}

/// Connects as a hub and says hello; returns the socket and the answer.
async fn hello(base: &str, hub_id: &str, key: &Keypair) -> (Ws, Value) {
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{base}/v1/hub"))
        .await
        .unwrap();
    let challenge = next(&mut ws).await;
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

#[tokio::test]
async fn hubs_register_once_and_push_through_the_helper() {
    let dir = std::env::temp_dir().join(format!("camstead-helper-{}", uuid::Uuid::now_v7()));
    let fcm = Arc::new(FakeFcm::new());
    let hub_id = uuid::Uuid::now_v7().to_string();
    let key = Keypair::generate();

    let first = start(&dir, Some(fcm.clone())).await;
    let (mut hub, ready) = hello(&first.base, &hub_id, &key).await;
    assert_eq!(ready, json!({ "type": "ready" }));

    // A phone's connect reaches the hub.
    let (mut phone, _) = tokio_tungstenite::connect_async(format!("ws://{}/v1/device", first.base))
        .await
        .unwrap();
    let envelope = json!({ "from": "d1", "seq": 1, "sentAt": "2026-10-09T20:15:12.345Z", "body": "e30", "signature": "c2ln" });
    send(
        &mut phone,
        json!({ "type": "connect", "hubId": hub_id, "sessionId": "s-1", "envelope": envelope }),
    )
    .await;
    assert_eq!(next(&mut hub).await["type"], "connect");

    let health: Value = reqwest::get(format!("http://{}/health", first.base))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(health["hubs"], 1);
    assert_eq!(health["rendezvous"]["connections"], 2);
    drop((hub, phone));
    first.stop.abort();

    // After a restart the key is still the hub's: an impostor is refused.
    let second = start(&dir, Some(fcm.clone())).await;
    let (_, refused) = hello(&second.base, &hub_id, &Keypair::generate()).await;
    assert_eq!(refused["code"], "hub_key_mismatch");
    let (_hub, ready) = hello(&second.base, &hub_id, &key).await;
    assert_eq!(ready, json!({ "type": "ready" }));

    // A signed push goes out; a bad signature doesn't.
    let body = json!({ "messages": [{ "provider": "fcm", "token": "phone-a", "priority": "high",
        "collapseKey": "camera-1", "ttlSeconds": 600, "ciphertext": ed25519::encode_b64url(&[7; 96]) }] })
    .to_string();
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        .to_string();
    let post = |signature: String| {
        reqwest::Client::new()
            .post(format!("http://{}/v1/relay/push", second.base))
            .header("content-type", "application/json")
            .header("x-camstead-hub", &hub_id)
            .header("x-camstead-timestamp", &ts)
            .header("x-camstead-signature", signature)
            .body(body.clone())
            .send()
    };
    let wrong = Keypair::generate().sign_b64(push_signing_input(&ts, body.as_bytes()).as_bytes());
    assert_eq!(post(wrong).await.unwrap().status(), 401);
    let resp = post(key.sign_b64(push_signing_input(&ts, body.as_bytes()).as_bytes()))
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let answer: Value = resp.json().await.unwrap();
    assert_eq!(answer, json!({ "results": [{ "status": "sent" }] }));
    assert_eq!(fcm.sent().len(), 1);
    assert_eq!(fcm.sent()[0]["token"], "phone-a");
    second.stop.abort();
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn without_firebase_pushes_answer_failed() {
    let dir = std::env::temp_dir().join(format!("camstead-helper-{}", uuid::Uuid::now_v7()));
    let running = start(&dir, None).await;
    let hub_id = uuid::Uuid::now_v7().to_string();
    let key = Keypair::generate();
    let (_hub, ready) = hello(&running.base, &hub_id, &key).await;
    assert_eq!(ready["type"], "ready");
    let body = json!({ "messages": [{ "provider": "fcm", "token": "phone-a",
        "ciphertext": ed25519::encode_b64url(&[7; 96]) }] })
    .to_string();
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        .to_string();
    let resp = reqwest::Client::new()
        .post(format!("http://{}/v1/relay/push", running.base))
        .header("x-camstead-hub", &hub_id)
        .header("x-camstead-timestamp", &ts)
        .header(
            "x-camstead-signature",
            key.sign_b64(push_signing_input(&ts, body.as_bytes()).as_bytes()),
        )
        .body(body)
        .send()
        .await
        .unwrap();
    let answer: Value = resp.json().await.unwrap();
    assert_eq!(answer, json!({ "results": [{ "status": "failed" }] }));
    running.stop.abort();
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn one_helper_url_is_enough() {
    let dir = std::env::temp_dir().join(format!("camstead-helper-{}", uuid::Uuid::now_v7()));
    let running = start(&dir, None).await;
    let info: Value = reqwest::get(format!("http://{}/v1/helper", running.base))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let rv = info["rendezvousUrl"].as_str().unwrap();
    assert_eq!(rv, format!("ws://{}/v1/rendezvous", running.base));

    // A hub connects to what the helper named, with ?role=.
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("{rv}?role=hub"))
        .await
        .unwrap();
    let challenge = next(&mut ws).await;
    assert_eq!(challenge["type"], "challenge");
    let key = Keypair::generate();
    let hub_id = uuid::Uuid::now_v7().to_string();
    let nonce = challenge["nonce"].as_str().unwrap();
    send(
        &mut ws,
        json!({ "type": "hello", "hubId": hub_id, "publicKey": key.public_key_b64(),
            "signature": key.sign_b64(hub_hello_message(nonce).as_bytes()), "version": "0.1.0" }),
    )
    .await;
    assert_eq!(next(&mut ws).await, json!({ "type": "ready" }));
    // Without a role it's refused.
    assert!(
        tokio_tungstenite::connect_async(rv.to_string())
            .await
            .is_err()
    );
    running.stop.abort();
    std::fs::remove_dir_all(dir).unwrap();
}

/// Camstead's metered relay is part of Camstead cloud only
/// (`contracts/relay.md`): a self-hosted helper answers 404, even to a
/// registered hub's signed request, and hubs use their own TURN.
#[tokio::test]
async fn no_metered_relay_here() {
    let dir = std::env::temp_dir().join(format!("camstead-helper-{}", uuid::Uuid::now_v7()));
    let running = start(&dir, None).await;
    let hub_id = uuid::Uuid::now_v7().to_string();
    let key = Keypair::generate();
    let (_hub, ready) = hello(&running.base, &hub_id, &key).await;
    assert_eq!(ready["type"], "ready");
    let body = json!({ "deviceId": "0192a8f0-0000-7000-8000-0000000000d2" }).to_string();
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        .to_string();
    let resp = reqwest::Client::new()
        .post(format!("http://{}/v1/relay/ice", running.base))
        .header("content-type", "application/json")
        .header("x-camstead-hub", &hub_id)
        .header("x-camstead-timestamp", &ts)
        .header(
            "x-camstead-signature",
            key.sign_b64(push_signing_input(&ts, body.as_bytes()).as_bytes()),
        )
        .body(body)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 404);
    let answer: Value = resp.json().await.unwrap();
    assert_eq!(answer["error"]["code"], "not_found");
    running.stop.abort();
    std::fs::remove_dir_all(dir).unwrap();
}

/// Purchases are Camstead cloud's only (`contracts/purchases.md`, ADR
/// 0110): the helper answers 404 to every store and Stripe route, so a
/// self-hosted setup never sells anything.
#[tokio::test]
async fn no_purchases_here_not_even_stripe() {
    let dir = std::env::temp_dir().join(format!("camstead-helper-{}", uuid::Uuid::now_v7()));
    let running = start(&dir, None).await;
    let client = reqwest::Client::new();
    for route in [
        "/v1/purchases/stripe/checkout",
        "/v1/purchases/stripe/portal",
        "/v1/store/stripe/notifications",
        "/v1/purchases/apple",
        "/v1/purchases/google",
        "/_local/stripe/pay",
    ] {
        let resp = client
            .post(format!("http://{}{route}", running.base))
            .header("content-type", "application/json")
            .header("stripe-signature", "t=1,v1=00")
            .body(json!({ "productId": "plus.monthly" }).to_string())
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 404, "{route}");
    }
    let resp = client
        .get(format!("http://{}/v1/plans/stripe/prices", running.base))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 404);
    running.stop.abort();
    std::fs::remove_dir_all(dir).unwrap();
}
