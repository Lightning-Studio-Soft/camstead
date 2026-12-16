//! Alert pictures (ADR 0019, `contracts/push.md` → Pictures), in memory and
//! in the self-hosted helper's folder: a hub leaves one, a phone fetches it.

use std::sync::Arc;

use bytes::Bytes;
use camstead_alerts::picture::{Picture, signing_input};
use camstead_platform::App;
use camstead_platform::clock::{Clock, FakeClock};
use camstead_platform::ed25519::{self, Keypair};
use camstead_platform::rate_limit::RateLimiter;
use camstead_relay::{
    FilePictures, MemoryPictures, PictureLimits, PictureStore, PicturesState, pictures,
};
use camstead_rendezvous::{HubKeys, MemoryHubKeys};
use chrono::Duration;
use http::StatusCode;
use serde_json::{Value, json};

struct Hub {
    id: String,
    key: Keypair,
}

struct Harness {
    app: App,
    clock: Arc<FakeClock>,
    hubs: [Hub; 2],
}

impl Harness {
    async fn new(store: Arc<dyn PictureStore>, limits: PictureLimits) -> Self {
        let clock = Arc::new(FakeClock::at_rfc3339("2026-10-12T12:00:00Z"));
        let keys = Arc::new(MemoryHubKeys::default());
        let hubs = [0, 1].map(|_| Hub {
            id: uuid::Uuid::new_v4().to_string(),
            key: Keypair::generate(),
        });
        for h in &hubs {
            keys.register_or_check(&h.id, &h.key.public_key_b64(), clock.now_secs())
                .await
                .unwrap();
        }
        let dyn_clock: Arc<dyn Clock> = clock.clone();
        let state = Arc::new(PicturesState {
            pictures: store,
            hub_keys: keys,
            rate: RateLimiter::memory(),
            clock: dyn_clock,
            limits,
            plans: None,
        });
        Self {
            app: App::new().mount(pictures::router(state).into_service()),
            clock,
            hubs,
        }
    }

    async fn call(
        &self,
        method: &str,
        id: &str,
        body: &[u8],
        headers: &[(&str, String)],
    ) -> (StatusCode, Value) {
        let mut b = http::Request::builder()
            .method(method)
            .uri(format!("/v1/relay/pictures/{id}"))
            .header("x-camstead-source-ip", "203.0.113.7");
        for (k, v) in headers {
            b = b.header(*k, v);
        }
        let resp = self
            .app
            .handle(b.body(Bytes::copy_from_slice(body)).unwrap())
            .await;
        let status = resp.status();
        let raw = resp.into_body().collect().await.unwrap();
        (status, serde_json::from_slice(&raw).unwrap_or(Value::Null))
    }

    /// `hub` leaves `sealed` under `id`, signed as the hub does.
    async fn leave(&self, hub: usize, id: &str, sealed: &[u8]) -> StatusCode {
        let body = json!({ "picture": ed25519::encode_b64url(sealed) }).to_string();
        let ts = self.clock.now_secs().to_string();
        let h = &self.hubs[hub];
        let sig = h
            .key
            .sign_b64(signing_input(&ts, id, body.as_bytes()).as_bytes());
        let headers = [
            ("x-camstead-hub", h.id.clone()),
            ("x-camstead-timestamp", ts),
            ("x-camstead-signature", sig),
        ];
        self.call("PUT", id, body.as_bytes(), &headers).await.0
    }

    async fn fetch(&self, id: &str) -> (StatusCode, Option<Vec<u8>>) {
        let (status, body) = self.call("GET", id, b"", &[]).await;
        let bytes = body["picture"].as_str().and_then(ed25519::decode_b64url);
        (status, bytes)
    }
}

async fn a_picture_goes_from_hub_to_phone(store: Arc<dyn PictureStore>) {
    let h = Harness::new(store, PictureLimits::default()).await;
    let p = Picture::new().unwrap();
    let sealed = p.seal(b"\xff\xd8 the porch").unwrap();
    assert_eq!(h.fetch(&p.id).await.0, StatusCode::NOT_FOUND, "not yet");
    assert_eq!(h.leave(0, &p.id, &sealed).await, StatusCode::NO_CONTENT);
    let (status, got) = h.fetch(&p.id).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(p.open(&got.unwrap()).unwrap(), b"\xff\xd8 the porch");

    // The same hub again (a retry) is fine; another hub can't take the id.
    assert_eq!(h.leave(0, &p.id, &sealed).await, StatusCode::NO_CONTENT);
    assert_eq!(
        h.leave(1, &p.id, b"another hub's bytes, long enough").await,
        StatusCode::CONFLICT
    );
    assert_eq!(
        p.open(&h.fetch(&p.id).await.1.unwrap()).unwrap(),
        b"\xff\xd8 the porch"
    );

    // Gone after an hour.
    h.clock.advance(Duration::seconds(3599));
    assert_eq!(h.fetch(&p.id).await.0, StatusCode::OK);
    h.clock.advance(Duration::seconds(1));
    assert_eq!(h.fetch(&p.id).await.0, StatusCode::NOT_FOUND);
    // Then the id is free again.
    assert_eq!(h.leave(1, &p.id, &sealed).await, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn in_memory() {
    a_picture_goes_from_hub_to_phone(Arc::new(MemoryPictures::new())).await;
}

#[tokio::test]
async fn in_the_self_hosted_helpers_folder() {
    let dir = std::env::temp_dir().join(format!("camstead-pictures-{}", uuid::Uuid::new_v4()));
    a_picture_goes_from_hub_to_phone(Arc::new(FilePictures::new(&dir).unwrap())).await;
    std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn only_signed_well_formed_pictures_are_kept() {
    let h = Harness::new(Arc::new(MemoryPictures::new()), PictureLimits::default()).await;
    let p = Picture::new().unwrap();
    let body = json!({ "picture": ed25519::encode_b64url(&p.seal(b"x").unwrap()) }).to_string();
    let ts = h.clock.now_secs().to_string();
    // Signed for another id: a signature can't be moved.
    let other = Picture::new().unwrap();
    let sig = h.hubs[0]
        .key
        .sign_b64(signing_input(&ts, &other.id, body.as_bytes()).as_bytes());
    let headers = [
        ("x-camstead-hub", h.hubs[0].id.clone()),
        ("x-camstead-timestamp", ts.clone()),
        ("x-camstead-signature", sig),
    ];
    assert_eq!(
        h.call("PUT", &p.id, body.as_bytes(), &headers).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        h.call("PUT", &p.id, body.as_bytes(), &[]).await.0,
        StatusCode::UNAUTHORIZED
    );
    // Not an id we make, too short to be sealed, or too big.
    assert_eq!(
        h.leave(0, "not-an-id", &p.seal(b"x").unwrap()).await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(h.leave(0, &p.id, b"short").await, StatusCode::BAD_REQUEST);
    let huge = vec![0u8; camstead_alerts::picture::MAX_SEALED + 1];
    assert_ne!(h.leave(0, &p.id, &huge).await, StatusCode::NO_CONTENT);
    assert_eq!(h.fetch("not-an-id").await.0, StatusCode::NOT_FOUND);
    assert_eq!(h.fetch(&p.id).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_hub_leaves_as_many_pictures_as_it_sends_alerts() {
    let h = Harness::new(
        Arc::new(MemoryPictures::new()),
        PictureLimits {
            per_minute: 2,
            ..PictureLimits::default()
        },
    )
    .await;
    for _ in 0..2 {
        let p = Picture::new().unwrap();
        assert_eq!(
            h.leave(0, &p.id, &p.seal(b"x").unwrap()).await,
            StatusCode::NO_CONTENT
        );
    }
    let p = Picture::new().unwrap();
    assert_eq!(
        h.leave(0, &p.id, &p.seal(b"x").unwrap()).await,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        h.leave(1, &p.id, &p.seal(b"x").unwrap()).await,
        StatusCode::NO_CONTENT,
        "per hub"
    );
}
