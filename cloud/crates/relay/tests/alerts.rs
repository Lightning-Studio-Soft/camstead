//! Camera alerts (`contracts/alerts.md`), in memory: a channel opened by the
//! hub inside the app, the camera's webhook, and what reaches FCM.

use std::sync::Arc;

use bytes::Bytes;
use camstead_alerts::push::{decrypt, public_key};
use camstead_platform::App;
use camstead_platform::clock::{Clock, FakeClock};
use camstead_platform::rate_limit::RateLimiter;
use camstead_relay::alert_store::AlertChannels;
use camstead_relay::{AlertLimits, AlertsState, FakeFcm, MemoryAlertChannels};
use chrono::Duration;
use http::StatusCode;
use serde_json::{Value, json};

const HUB: &str = "0192a8f0-0000-7000-8000-000000000001";
const CAMERA: &str = "0192a8f0-0000-7000-8000-0000000000c1";
const SEED: [u8; 32] = [5; 32];

fn reolink(kind: &str) -> Vec<u8> {
    let test = std::fs::read_to_string(format!(
        "{}/../../../contracts/fixtures/alerts/reolink_test.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    test.replace("\"type\":\"TEST\"", &format!("\"type\":\"{kind}\""))
        .into_bytes()
}

struct Harness {
    app: App,
    fcm: Arc<FakeFcm>,
    clock: Arc<FakeClock>,
    channels: Arc<MemoryAlertChannels>,
}

struct Answer {
    status: StatusCode,
    body: Value,
}

struct Channel {
    id: String,
    path: String,
    key: String,
}

impl Harness {
    fn new(limits: AlertLimits) -> Self {
        let fcm = Arc::new(FakeFcm::new());
        let clock = Arc::new(FakeClock::at_rfc3339("2026-10-11T23:00:00Z"));
        let channels = Arc::new(MemoryAlertChannels::new());
        let state = Arc::new(AlertsState {
            channels: channels.clone(),
            fcm: fcm.clone(),
            rate: RateLimiter::memory(),
            clock: clock.clone(),
            limits,
        });
        Self {
            app: App::new().mount(camstead_relay::alerts::router(state).into_service()),
            fcm,
            clock,
            channels,
        }
    }

    async fn call(&self, method: &str, uri: &str, key: Option<&str>, body: &[u8]) -> Answer {
        let mut b = http::Request::builder()
            .method(method)
            .uri(uri)
            .header("x-camstead-source-ip", "203.0.113.9");
        if let Some(key) = key {
            b = b.header("authorization", format!("Bearer {key}"));
        }
        let resp = self
            .app
            .handle(b.body(Bytes::copy_from_slice(body)).unwrap())
            .await;
        let status = resp.status();
        let raw = resp.into_body().collect().await.unwrap();
        Answer {
            status,
            body: serde_json::from_slice(&raw).unwrap_or(Value::Null),
        }
    }

    async fn open(&self, token: &str) -> Channel {
        let body = json!({
            "hubId": HUB,
            "cameraId": CAMERA,
            "cameraName": "Garden",
            "targets": [{"provider": "fcm", "token": token, "publicKey": public_key(&SEED).unwrap()}],
        });
        let a = self
            .call(
                "POST",
                "/v1/alerts/channels",
                None,
                body.to_string().as_bytes(),
            )
            .await;
        assert_eq!(a.status, StatusCode::CREATED, "{}", a.body);
        Channel {
            id: a.body["id"].as_str().unwrap().into(),
            path: a.body["path"].as_str().unwrap().into(),
            key: a.body["key"].as_str().unwrap().into(),
        }
    }

    /// What the phone reads from the last FCM message.
    fn last_alert(&self) -> Value {
        let sent = self.fcm.sent();
        let message = sent.last().expect("a push");
        let plain = decrypt(&SEED, HUB, message["data"]["ciphertext"].as_str().unwrap()).unwrap();
        serde_json::from_slice(&plain).unwrap()
    }
}

#[tokio::test]
async fn a_camera_alert_reaches_the_phone_sealed_as_from_its_hub() {
    let h = Harness::new(AlertLimits::default());
    let ch = h.open("fcm-token-1").await;
    assert!(ch.path.starts_with(&format!("/v1/alerts/in/{}/", ch.id)));

    // The camera's own test, when its address is set: answered, not sent.
    let a = h.call("POST", &ch.path, None, &reolink("TEST")).await;
    assert_eq!(
        (a.status, a.body.clone()),
        (StatusCode::OK, json!({"test": true, "sent": 0}))
    );
    assert!(h.fcm.sent().is_empty());

    let a = h.call("POST", &ch.path, None, &reolink("PEOPLE")).await;
    assert_eq!(
        (a.status, a.body.clone()),
        (StatusCode::OK, json!({"test": false, "sent": 1}))
    );
    let message = &h.fcm.sent()[0];
    assert_eq!(message["token"], "fcm-token-1");
    assert_eq!(message["android"]["priority"], "HIGH");
    assert_eq!(message["apns"]["payload"]["aps"]["mutable-content"], 1);
    let alert = h.last_alert();
    assert_eq!(alert["v"], 1);
    assert_eq!(alert["hubId"], HUB);
    assert_eq!(alert["kind"], "event");
    assert_eq!(
        alert["cameraName"], "Garden",
        "the registered name, not the camera's"
    );
    assert_eq!(alert["event"]["cameraId"], CAMERA);
    assert_eq!(alert["event"]["kind"], "person");
    assert_eq!(alert["event"]["startedAt"], "2026-10-11T23:00:00.000Z");
    assert_eq!(alert["event"]["hasClip"], false);
}

#[tokio::test]
async fn only_the_secret_address_takes_alerts() {
    let h = Harness::new(AlertLimits::default());
    let ch = h.open("fcm-token-1").await;
    let wrong = format!("/v1/alerts/in/{}/{}", ch.id, "A".repeat(43));
    assert_eq!(
        h.call("POST", &wrong, None, &reolink("MD")).await.status,
        StatusCode::NOT_FOUND
    );
    let unknown = ch.path.replace(&ch.id, "01kotherchannel");
    assert_eq!(
        h.call("POST", &unknown, None, &reolink("MD")).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        h.call("POST", &ch.path, None, b"not an alert").await.status,
        StatusCode::BAD_REQUEST
    );
    assert!(h.fcm.sent().is_empty());
}

#[tokio::test]
async fn the_hub_renames_repoints_and_closes_its_channel() {
    let h = Harness::new(AlertLimits::default());
    let ch = h.open("fcm-token-1").await;
    let uri = format!("/v1/alerts/channels/{}", ch.id);
    let update = json!({
        "cameraName": "Porch",
        "targets": [{"provider": "fcm", "token": "fcm-token-2", "publicKey": public_key(&SEED).unwrap()}],
    })
    .to_string();
    // Without its key (or with another), there's no such channel.
    assert_eq!(
        h.call("PUT", &uri, None, update.as_bytes()).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        h.call("PUT", &uri, Some("nope"), update.as_bytes())
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        h.call("PUT", &uri, Some(&ch.key), update.as_bytes())
            .await
            .status,
        StatusCode::NO_CONTENT
    );

    assert_eq!(
        h.call("POST", &ch.path, None, &reolink("MD")).await.status,
        StatusCode::OK
    );
    assert_eq!(h.fcm.sent()[0]["token"], "fcm-token-2");
    assert_eq!(h.last_alert()["cameraName"], "Porch");
    assert_eq!(h.last_alert()["event"]["kind"], "motion");

    assert_eq!(
        h.call("DELETE", &uri, Some("nope"), b"").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        h.call("DELETE", &uri, Some(&ch.key), b"").await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        h.call("POST", &ch.path, None, &reolink("MD")).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn a_phone_fcm_dropped_is_forgotten() {
    let h = Harness::new(AlertLimits::default());
    let ch = h.open("invalid-token").await;
    let a = h.call("POST", &ch.path, None, &reolink("MD")).await;
    assert_eq!(a.body["sent"], 0);
    h.fcm.clear();
    // The target is gone: nothing is even tried.
    assert_eq!(
        h.call("POST", &ch.path, None, &reolink("MD")).await.body["sent"],
        0
    );
    assert!(h.fcm.sent().is_empty());
}

#[tokio::test]
async fn bad_channels_are_refused() {
    let h = Harness::new(AlertLimits::default());
    let key = public_key(&SEED).unwrap();
    for body in [
        json!({"hubId": HUB, "cameraId": CAMERA, "cameraName": "Garden", "targets": []}),
        json!({"hubId": "no spaces", "cameraId": CAMERA, "cameraName": "Garden",
               "targets": [{"provider": "fcm", "token": "t", "publicKey": key}]}),
        json!({"hubId": HUB, "cameraId": CAMERA, "cameraName": " ",
               "targets": [{"provider": "fcm", "token": "t", "publicKey": key}]}),
        json!({"hubId": HUB, "cameraId": CAMERA, "cameraName": "Garden",
               "targets": [{"provider": "fcm", "token": "t", "publicKey": "AAAA"}]}),
        json!({"hubId": HUB, "cameraId": CAMERA, "cameraName": "Garden",
               "targets": [{"provider": "unifiedpush", "token": "t", "publicKey": key}]}),
        json!({"hubId": HUB, "cameraId": CAMERA, "cameraName": "Garden",
               "targets": vec![json!({"provider": "fcm", "token": "t", "publicKey": key}); 6]}),
    ] {
        let a = h
            .call(
                "POST",
                "/v1/alerts/channels",
                None,
                body.to_string().as_bytes(),
            )
            .await;
        assert_eq!(a.status, StatusCode::BAD_REQUEST, "{body}");
    }
}

#[tokio::test]
async fn a_chatty_camera_is_held_back() {
    let h = Harness::new(AlertLimits {
        in_per_hour: 2,
        ..AlertLimits::default()
    });
    let ch = h.open("fcm-token-1").await;
    for _ in 0..2 {
        assert_eq!(
            h.call("POST", &ch.path, None, &reolink("MD")).await.status,
            StatusCode::OK
        );
    }
    assert_eq!(
        h.call("POST", &ch.path, None, &reolink("MD")).await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
    // The camera's test still answers (setting it up again isn't counted).
    assert_eq!(
        h.call("POST", &ch.path, None, &reolink("TEST"))
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(h.fcm.sent().len(), 2);
}

#[tokio::test]
async fn each_phone_hears_only_what_it_asked_for() {
    let h = Harness::new(AlertLimits::default());
    let key = public_key(&SEED).unwrap();
    let every_day = json!(["mon", "tue", "wed", "thu", "fri", "sat", "sun"]);
    let body = json!({
        "hubId": HUB, "cameraId": CAMERA, "cameraName": "Garden",
        "targets": [
            {"provider": "fcm", "token": "no-motion", "publicKey": key, "mutedKinds": ["motion"]},
            // 23:00 UTC, the harness's clock, is inside these quiet hours.
            {"provider": "fcm", "token": "asleep", "publicKey": key, "quietHours":
                {"days": every_day, "start": "22:00", "end": "07:00", "timeZone": "UTC"}},
        ],
    });
    let a = h
        .call(
            "POST",
            "/v1/alerts/channels",
            None,
            body.to_string().as_bytes(),
        )
        .await;
    assert_eq!(a.status, StatusCode::CREATED, "{}", a.body);
    let path = a.body["path"].as_str().unwrap().to_string();

    let a = h.call("POST", &path, None, &reolink("MD")).await;
    assert_eq!(
        a.body,
        json!({"test": false, "sent": 0}),
        "motion: muted on one, quiet hours on the other"
    );
    let a = h.call("POST", &path, None, &reolink("PEOPLE")).await;
    assert_eq!(a.body["sent"], 1);
    let sent = h.fcm.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["token"], "no-motion");
}

#[tokio::test]
async fn quiet_hours_that_cant_be_read_are_refused() {
    let h = Harness::new(AlertLimits::default());
    let key = public_key(&SEED).unwrap();
    for hours in [
        json!({"days": ["mon"], "start": "22:00", "end": "07:00", "timeZone": "Mars/Olympus"}),
        json!({"days": [], "start": "22:00", "end": "07:00", "timeZone": "UTC"}),
        json!({"days": ["mon"], "start": "22:00", "end": "22:00", "timeZone": "UTC"}),
    ] {
        let body = json!({
            "hubId": HUB, "cameraId": CAMERA, "cameraName": "Garden",
            "targets": [{"provider": "fcm", "token": "t", "publicKey": key, "quietHours": hours}],
        });
        let a = h
            .call(
                "POST",
                "/v1/alerts/channels",
                None,
                body.to_string().as_bytes(),
            )
            .await;
        assert_eq!(a.status, StatusCode::BAD_REQUEST, "{hours}");
    }
}

impl Harness {
    async fn alert(&self, ch: &Channel, kind: &str) -> StatusCode {
        self.call("POST", &ch.path, None, &reolink(kind))
            .await
            .status
    }

    async fn expires_at(&self, ch: &Channel) -> i64 {
        self.channels.get(&ch.id).await.unwrap().unwrap().expires_at
    }
}

/// Nobody opens the app for three years: the camera's own alerts keep the
/// channel, so they never stop.
#[tokio::test]
async fn a_camera_that_alerts_keeps_its_channel() {
    let h = Harness::new(AlertLimits::default());
    let ch = h.open("fcm-token-1").await;
    for _ in 0..4 {
        h.clock.advance(Duration::days(300));
        assert_eq!(h.alert(&ch, "PEOPLE").await, StatusCode::OK);
    }
    // Its test counts as well: what Away's alerts being turned on sends.
    h.clock.advance(Duration::days(300));
    assert_eq!(h.alert(&ch, "TEST").await, StatusCode::OK);
    h.clock.advance(Duration::days(399));
    assert_eq!(h.alert(&ch, "PEOPLE").await, StatusCode::OK);
    assert_eq!(h.fcm.sent().len(), 5);
    // Written at most once a day.
    let until = h.expires_at(&ch).await;
    h.clock.advance(Duration::hours(23));
    h.alert(&ch, "PEOPLE").await;
    assert_eq!(h.expires_at(&ch).await, until);
    h.clock.advance(Duration::hours(1));
    h.alert(&ch, "PEOPLE").await;
    assert_eq!(h.expires_at(&ch).await, until + 86_400);
}

/// The app opens now and then, the camera sees nothing.
#[tokio::test]
async fn an_app_that_opens_keeps_its_channel_and_an_unused_one_goes() {
    let h = Harness::new(AlertLimits::default());
    let ch = h.open("fcm-token-1").await;
    let uri = format!("/v1/alerts/channels/{}", ch.id);
    let update = json!({
        "cameraName": "Garden",
        "targets": [{"provider": "fcm", "token": "fcm-token-1", "publicKey": public_key(&SEED).unwrap()}],
    })
    .to_string();
    h.clock.advance(Duration::days(399));
    let a = h.call("PUT", &uri, Some(&ch.key), update.as_bytes()).await;
    assert_eq!(a.status, StatusCode::NO_CONTENT);
    h.clock.advance(Duration::days(400) - Duration::seconds(1));
    // Someone who doesn't hold its secret doesn't keep it.
    let wrong = format!("/v1/alerts/in/{}/{}", ch.id, "A".repeat(43));
    h.call("POST", &wrong, None, &reolink("MD")).await;
    assert!(h.channels.get(&ch.id).await.unwrap().is_some());
    h.clock.advance(Duration::seconds(1));
    // 400 days without a word: gone, and deleted.
    let a = h.call("PUT", &uri, Some(&ch.key), update.as_bytes()).await;
    assert_eq!(a.status, StatusCode::NOT_FOUND);
    assert!(h.channels.get(&ch.id).await.unwrap().is_none());
    assert_eq!(h.alert(&ch, "PEOPLE").await, StatusCode::NOT_FOUND);
}

/// The app was removed: a camera that keeps posting doesn't keep it.
#[tokio::test]
async fn a_channel_with_no_phone_left_goes() {
    let h = Harness::new(AlertLimits::default());
    let ch = h.open("invalid-token").await;
    assert_eq!(h.alert(&ch, "MD").await, StatusCode::OK);
    for _ in 0..4 {
        h.clock.advance(Duration::days(99));
        assert_eq!(h.alert(&ch, "MD").await, StatusCode::OK);
    }
    h.clock.advance(Duration::days(4));
    assert_eq!(h.alert(&ch, "MD").await, StatusCode::NOT_FOUND);
    assert!(h.channels.get(&ch.id).await.unwrap().is_none());
}

#[tokio::test]
async fn a_channel_from_before_they_expired_is_dated_at_its_next_use() {
    let h = Harness::new(AlertLimits::default());
    let ch = h.open("fcm-token-1").await;
    let mut old = h.channels.get(&ch.id).await.unwrap().unwrap();
    old.expires_at = 0;
    h.channels.put(&old).await.unwrap();
    assert_eq!(h.alert(&ch, "MD").await, StatusCode::OK);
    assert_eq!(h.expires_at(&ch).await, h.clock.now_secs() + 400 * 86_400);
}
