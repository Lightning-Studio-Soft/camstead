//! Rendezvous e2e (contracts/signaling.md) over real WebSockets.

use camstead_e2e::{Api, TestHub, signed_envelope};
use serde_json::{Value, json};

#[tokio::test]
#[ignore = "needs a running cloud (make e2e)"]
async fn device_connects_and_hub_answers_through_the_rendezvous() {
    let api = Api::from_env();
    let hub = TestHub::new();
    let (mut hub_ws, ready) = hub.connect(&api).await;
    assert_eq!(ready, json!({ "type": "ready" }));
    hub_ws.send(json!({ "type": "ping" })).await;
    assert_eq!(hub_ws.next().await, json!({ "type": "pong" }));

    // The device's offer, signed with its own key (the server never checks it).
    let device = TestHub::new();
    let session = uuid::Uuid::new_v4().to_string();
    let offer = json!({ "kind": "offer", "sdp": "v=0 e2e-offer", "iceServers": [{ "urls": ["stun:stun.cloudflare.com:3478"] }] });
    let offer_env = signed_envelope(&device.id, &session, 1, &offer, |m| device.sign(m));
    let mut dev_ws = api.ws("device").await;
    dev_ws
        .send(json!({ "type": "connect", "hubId": hub.id, "sessionId": session, "envelope": offer_env }))
        .await;
    let got = hub_ws.next().await;
    assert_eq!(
        got,
        json!({ "type": "connect", "sessionId": session, "envelope": offer_env }),
        "the envelope arrives untouched"
    );

    // The hub answers; the device gets the signal.
    let answer_env = hub.envelope(
        &session,
        1,
        &json!({ "kind": "answer", "sdp": "v=0 e2e-answer" }),
    );
    hub_ws
        .send(json!({ "type": "signal", "sessionId": session, "envelope": answer_env }))
        .await;
    assert_eq!(
        dev_ws.next().await,
        json!({ "type": "signal", "sessionId": session, "envelope": answer_env })
    );
    // More signals both ways (ICE restart).
    let bye = signed_envelope(
        &device.id,
        &session,
        2,
        &json!({ "kind": "bye", "reason": "user" }),
        |m| device.sign(m),
    );
    dev_ws
        .send(json!({ "type": "signal", "sessionId": session, "envelope": bye }))
        .await;
    assert_eq!(hub_ws.next().await["envelope"], bye);

    // The hub leaves: the device hears it.
    hub_ws.close().await;
    assert_eq!(
        dev_ws.next().await,
        json!({ "type": "error", "sessionId": session, "code": "hub_offline" })
    );
    dev_ws.close().await;
}

#[tokio::test]
#[ignore = "needs a running cloud (make e2e)"]
async fn offline_hub() {
    let api = Api::from_env();
    let mut dev_ws = api.ws("device").await;
    let session = uuid::Uuid::new_v4().to_string();
    dev_ws
        .send(json!({ "type": "connect", "hubId": uuid::Uuid::new_v4().to_string(), "sessionId": session, "envelope": { "seq": 1 } }))
        .await;
    assert_eq!(
        dev_ws.next().await,
        json!({ "type": "error", "sessionId": session, "code": "hub_offline" })
    );
    dev_ws.close().await;
}

#[tokio::test]
#[ignore = "needs a running cloud (make e2e)"]
async fn hub_key_mismatch_is_refused_and_closed() {
    let api = Api::from_env();
    let hub = TestHub::new();
    let (first, ready) = hub.connect(&api).await;
    assert_eq!(ready["type"], "ready");
    let (mut imposter, err) = hub.imposter().connect(&api).await;
    assert_eq!(err, json!({ "type": "error", "code": "hub_key_mismatch" }));
    assert_eq!(imposter.next().await, Value::Null, "the server closed it");
    // A bad signature with a fresh hub id is refused too.
    let mut ws = api.ws("hub").await;
    let challenge = ws.next().await;
    assert_eq!(challenge["type"], "challenge");
    let stranger = TestHub::new();
    ws.send(
        json!({ "type": "hello", "hubId": stranger.id, "publicKey": stranger.public_key(),
        "signature": stranger.sign(b"camstead-rv-hub:some-other-nonce") }),
    )
    .await;
    assert_eq!(ws.next().await["code"], "bad_signature");
    first.close().await;
}
