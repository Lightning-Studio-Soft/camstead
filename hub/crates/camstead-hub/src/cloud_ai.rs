//! Cloud AI from the hub's side (ADR 0116, `contracts/ai.md`): when the
//! owner turned AI on for this home, each event's snapshot goes to the
//! helper's `POST /v1/ai/events` (hub-signed, over TLS, **not** sealed end
//! to end: that is what the switch's note tells the owner), shrunk to
//! [`FRAME_EDGE`] on its long edge. The helper keeps the caption; the hub
//! keeps nothing. With AI off, or no helper, nothing is sent and pictures
//! stay sealed (ADR 0019).
//!
//! **The hub decides** (2026-12-10): a frame goes only when all four hold:
//! the owner turned Cloud AI on on this hub ([`hub_on`], `PUT
//! /v1/ai/cloud`, off by default), the helper still says the home has it
//! on (`POST /v1/ai/hub`), the camera's AI switch is on
//! (`PUT /v1/cameras/{id}/ai`), and the helper is reached over https
//! ([`secure_helper`]). The helper's word alone never starts it.
//!
//! **Scenes, not events** (ADR 0123): the events of one moment are one
//! request, and a busy camera's cars and leaves are described once in a
//! while ([`Scenes`]), as the camera's `describe` says. What isn't sent is
//! counted (`skipped`), so the summary and Ask still know of it.
//!
//! A caption that is back within [`PUSH_BUDGET`] of the push asking goes
//! into the alert's text (`caption` in the push plaintext); later ones show
//! in the app's history only.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use camstead_core::api::{Camera, Detection, Event};
use camstead_core::clock::Clock;
use camstead_core::notify::{MOMENT_MS, Scene, Scenes};
use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{Value, json};
use tokio::sync::watch;
use tracing::{debug, info};

use camstead_store::Store;

use crate::identity::Identity;
use crate::push::{Snapshots, signing_input};

/// How long an answer from `POST /v1/ai/hub` holds (the contract's most).
const STATE_FOR: chrono::TimeDelta = chrono::TimeDelta::minutes(10);
/// How long a "no" or a failed ask holds before the hub asks again: short,
/// so a plan bought with no app near the hub works from the next events.
const RETRY_AFTER: chrono::TimeDelta = chrono::TimeDelta::minutes(1);
/// How long a snapshot may take to come from the camera.
const SNAPSHOT_WAIT: Duration = Duration::from_secs(10);
/// The frame's long edge, in pixels: enough to describe, 299 visual tokens
/// at 16:9 (ADR 0116 → Costs).
pub const FRAME_EDGE: usize = 640;
/// What a frame may weigh (the cloud's `maxFrameBytes`).
const FRAME_BYTES: usize = 200 * 1024;
/// How long a push waits for the caption (ADR 0116 §5). Rings never wait.
pub const PUSH_BUDGET: Duration = Duration::from_secs(2);
/// Events with a caption coming or just back; past it nothing new is
/// described.
const MAX_PENDING: usize = 256;
/// How long a doorbell ring waits for the moment it belongs to, which may
/// open as late as the window after it and stays open as long (the ring
/// itself alerted at once; its caption only shows in the history).
const RING_HOLD: Duration = Duration::from_millis(2 * MOMENT_MS + 250);
/// How long a finished caption stays for a late push to read.
const KEEP_FOR: Duration = Duration::from_secs(60);
const JPEG_QUALITY: u8 = 75;
/// What an answer from the helper may weigh (a caption is a few hundred
/// bytes).
const ANSWER_BYTES: usize = 64 * 1024;
/// Where the owner's switch on this hub is kept (`"1"`: on).
const SWITCH_META: &str = "cloud_ai_on";

/// Whether the owner turned Cloud AI on on this hub (off until they do).
pub fn hub_on(store: &Store) -> bool {
    store.meta(SWITCH_META).ok().flatten().as_deref() == Some("1")
}

/// The owner's switch on this hub; answers whether it changed.
pub fn set_hub_on(store: &Store, on: bool) -> camstead_store::Result<bool> {
    let was = hub_on(store);
    store.set_meta(SWITCH_META, if on { "1" } else { "0" })?;
    Ok(was != on)
}

/// Whether this camera's pictures may go: the owner's switch on this hub,
/// and the camera's AI switch (a camera that can't be read stays home).
pub fn camera_allowed(store: &Store, camera_id: &str) -> bool {
    hub_on(store) && store.camera_ai_off(camera_id).is_ok_and(|off| !off)
}

/// Pictures go to a helper only over https; plain http only to this
/// machine (tests, `make local`).
pub fn secure_helper(base: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(base) else { return false };
    match url.scheme() {
        "https" => true,
        "http" => match url.host() {
            Some(url::Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            None => false,
        },
        _ => false,
    }
}

type Pending = watch::Receiver<Option<Option<String>>>;

/// How a description went.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    /// The cloud took the request, and maybe wrote a line.
    Answered(Option<String>),
    /// Cloud AI is off here: nothing to count.
    Off,
    /// No picture, or the cloud couldn't be reached.
    Failed,
}

/// A moment to describe: its events, the one it goes by and what came before.
struct Request {
    events: Vec<Event>,
    scene: Scene,
}

#[derive(Default)]
struct Moments {
    scenes: Scenes,
    /// The ring each camera's next moment may belong to ([`RING_HOLD`]).
    rings: HashMap<String, Event>,
}

pub struct CloudAi {
    http: reqwest::Client,
    relay: watch::Receiver<Option<String>>,
    identity: Arc<Identity>,
    clock: Arc<dyn Clock>,
    snapshots: Snapshots,
    store: Arc<Store>,
    /// The last answer from `POST /v1/ai/hub`, and until when it holds.
    state: Mutex<Option<(DateTime<Utc>, bool)>>,
    pending: Mutex<HashMap<String, Pending>>,
    moments: Mutex<Moments>,
}

impl CloudAi {
    pub fn new(
        relay: watch::Receiver<Option<String>>,
        identity: Arc<Identity>,
        clock: Arc<dyn Clock>,
        snapshots: Snapshots,
        store: Arc<Store>,
    ) -> anyhow::Result<Self> {
        let http = crate::http::client_builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(20))
            .build()?;
        Ok(Self {
            http,
            relay,
            identity,
            clock,
            snapshots,
            store,
            state: Mutex::new(None),
            pending: Mutex::new(HashMap::new()),
            moments: Mutex::default(),
        })
    }

    /// The helper, when pictures may go to it ([`secure_helper`]).
    fn helper(&self) -> Option<String> {
        let base = self.relay.borrow().as_deref().map(|b| b.trim_end_matches('/').to_string())?;
        if secure_helper(&base) {
            Some(base)
        } else {
            debug!("cloud AI: the helper isn't https; nothing is sent");
            None
        }
    }

    /// Signed like a push (`contracts/push.md` §signature).
    async fn post(&self, base: &str, path: &str, body: Vec<u8>) -> anyhow::Result<Value> {
        let ts = self.clock.now().timestamp().to_string();
        let sig = self.identity.sign(signing_input(&ts, &body).as_bytes());
        let resp = self
            .http
            .post(format!("{base}{path}"))
            .header("content-type", "application/json")
            .header("X-Camstead-Hub", &self.identity.hub_id)
            .header("X-Camstead-Timestamp", &ts)
            .header("X-Camstead-Signature", sig)
            .body(body)
            .send()
            .await?;
        let status = resp.status();
        if !status.is_success() {
            anyhow::bail!("{path} answered {status}");
        }
        let body = crate::http::read_capped(resp, ANSWER_BYTES).await?;
        Ok(serde_json::from_slice(&body)?)
    }

    /// Whether this home sends frames now: the owner's switch on this hub,
    /// then the helper (asked at most every 10 minutes, every minute while
    /// it says no).
    pub async fn enabled(&self) -> bool {
        if !hub_on(&self.store) {
            return false;
        }
        let now = self.clock.now();
        if let Some((until, on)) = *self.state.lock().unwrap_or_else(|p| p.into_inner())
            && now < until
        {
            return on;
        }
        let Some(base) = self.helper() else { return false };
        let (on, holds) = match self.post(&base, "/v1/ai/hub", b"{}".to_vec()).await {
            Ok(v) if v["enabled"].as_bool() == Some(true) => (true, STATE_FOR),
            Ok(_) => (false, RETRY_AFTER),
            Err(e) => {
                debug!("cloud AI state: {e}");
                (false, RETRY_AFTER)
            }
        };
        *self.state.lock().unwrap_or_else(|p| p.into_inner()) = Some((now + holds, on));
        on
    }

    /// Forgets the helper's last answer: the plan or the owner's switch may
    /// have changed, so the next event asks.
    pub fn ask_again(&self) {
        *self.state.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }

    /// The events of one moment on `cam` (a ring, crying or a sound: one),
    /// every one of them once: described in the background when AI is on for
    /// this hub and camera and the scene is worth it ([`Scenes`]).
    pub fn moment(self: &Arc<Self>, cam: &Camera, events: &[Event]) {
        let Some(first) = events.first() else { return };
        if !camera_allowed(&self.store, &cam.id) {
            self.forget(&cam.id);
            return;
        }
        if let [ring] = events
            && ring.kind == Detection::Visitor
        {
            let before = self.moments().rings.insert(cam.id.clone(), ring.clone());
            // Pressed twice: the first press is on its own.
            if let Some(before) = before {
                self.start(cam, vec![before]);
            }
            let (ai, cam, id) = (Arc::clone(self), cam.clone(), ring.id.clone());
            tokio::spawn(async move {
                tokio::time::sleep(RING_HOLD).await;
                let alone = ai.take_ring(&cam.id, |r| r.id == id);
                if let Some(ring) = alone {
                    ai.start(&cam, vec![ring]);
                }
            });
            return;
        }
        // A ring and who rang are one moment, though the ring alerted first.
        let mut all = Vec::new();
        if camstead_core::notify::moment_rank(first.kind).is_some() {
            let near = |r: &Event| (r.started_at - first.started_at).num_milliseconds().unsigned_abs() <= MOMENT_MS;
            all.extend(self.take_ring(&cam.id, near));
        }
        all.extend_from_slice(events);
        self.start(cam, all);
    }

    fn moments(&self) -> std::sync::MutexGuard<'_, Moments> {
        self.moments.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn forget(&self, camera_id: &str) {
        let mut m = self.moments();
        m.scenes.forget(camera_id);
        m.rings.remove(camera_id);
    }

    fn take_ring(&self, camera_id: &str, is: impl Fn(&Event) -> bool) -> Option<Event> {
        let mut m = self.moments();
        let found = m.rings.get(camera_id).is_some_and(is);
        if found { m.rings.remove(camera_id) } else { None }
    }

    fn start(self: &Arc<Self>, cam: &Camera, events: Vec<Event>) {
        let describe = self.store.camera_ai_describe(&cam.id).unwrap_or_default();
        let at: Vec<_> = events.iter().map(|e| (e.kind, e.started_at)).collect();
        let Some(scene) = self.moments().scenes.moment(&cam.id, &at, describe) else {
            return;
        };
        let req = Request { events, scene };
        let (tx, rx) = watch::channel(None);
        // Whichever event of the moment alerts, its push finds the caption.
        let ids: Vec<String> = req.events.iter().map(|e| e.id.clone()).collect();
        {
            let mut pending = self.pending.lock().unwrap_or_else(|p| p.into_inner());
            if pending.len() >= MAX_PENDING {
                drop(pending);
                self.undelivered(&cam.id, &req);
                return;
            }
            pending.extend(ids.iter().map(|id| (id.clone(), rx.clone())));
        }
        let (ai, cam) = (Arc::clone(self), cam.clone());
        tokio::spawn(async move {
            let caption = match ai.describe(&cam, &req).await {
                Outcome::Answered(caption) => caption,
                Outcome::Off => {
                    ai.forget(&cam.id);
                    None
                }
                Outcome::Failed => {
                    ai.undelivered(&cam.id, &req);
                    None
                }
            };
            let _ = tx.send(Some(caption));
            tokio::time::sleep(KEEP_FOR).await;
            let mut pending = ai.pending.lock().unwrap_or_else(|p| p.into_inner());
            pending.retain(|id, _| !ids.contains(id));
        });
    }

    /// Nobody has `req`'s events: they count in the camera's next one.
    fn undelivered(&self, camera_id: &str, req: &Request) {
        let sent = std::iter::once(req.scene.lead).chain(req.scene.also.iter().copied());
        let kinds = sent.map(|i| req.events[i].kind);
        self.moments().scenes.undelivered(camera_id, kinds, &req.scene.skipped);
    }

    /// The caption of an event whose moment is being described, if it is
    /// back within `budget`.
    pub async fn caption_within(&self, event_id: &str, budget: Duration) -> Option<String> {
        let mut rx = self.pending.lock().unwrap_or_else(|p| p.into_inner()).get(event_id)?.clone();
        let got = tokio::time::timeout(budget, rx.wait_for(Option::is_some)).await.ok()?.ok()?.clone();
        got.flatten()
    }

    async fn describe(&self, cam: &Camera, req: &Request) -> Outcome {
        if !self.enabled().await || !camera_allowed(&self.store, &cam.id) {
            return Outcome::Off;
        }
        let ev = &req.events[req.scene.lead];
        let Some(jpeg) = self.snapshots.wait(&ev.id, SNAPSHOT_WAIT).await else {
            return Outcome::Failed;
        };
        let frame = match tokio::task::spawn_blocking(move || shrink(&jpeg, FRAME_EDGE)).await {
            Ok(Ok(f)) if f.len() <= FRAME_BYTES => f,
            Ok(Ok(f)) => {
                info!(bytes = f.len(), "snapshot too large for Cloud AI");
                return Outcome::Failed;
            }
            Ok(Err(e)) => {
                info!("snapshot for Cloud AI: {e}");
                return Outcome::Failed;
            }
            Err(_) => return Outcome::Failed,
        };
        let mut body = json!({
            "eventId": ev.id,
            "cameraId": ev.camera_id,
            "cameraName": cam.name,
            "kind": ev.kind.as_str(),
            "at": ev.started_at.to_rfc3339_opts(SecondsFormat::Millis, true),
            "frames": [STANDARD.encode(&frame)],
        });
        // Both left out when empty; an older cloud ignores them.
        if !req.scene.also.is_empty() {
            let also: Vec<&str> = req.scene.also.iter().map(|i| req.events[*i].id.as_str()).collect();
            body["also"] = json!(also);
        }
        if !req.scene.skipped.is_empty() {
            let skipped: BTreeMap<&str, u32> = req.scene.skipped.iter().map(|(k, n)| (k.as_str(), *n)).collect();
            body["skipped"] = json!(skipped);
        }
        let Some(base) = self.helper() else {
            return Outcome::Off;
        };
        match self.post(&base, "/v1/ai/events", body.to_string().into_bytes()).await {
            Ok(v) if matches!(v["status"].as_str(), Some("off" | "not_entitled")) => Outcome::Off,
            Ok(v) => Outcome::Answered(caption_of(&v)),
            Err(e) => {
                debug!("cloud AI describe: {e}");
                Outcome::Failed
            }
        }
    }
}

/// The caption text from a `DescribeResponse`, when `described`.
pub fn caption_of(v: &Value) -> Option<String> {
    if v["status"].as_str() != Some("described") {
        return None;
    }
    let text = v["caption"]["text"].as_str()?.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// The JPEG, its long edge at most `edge` (box-averaged by a whole factor,
/// then re-encoded); one already small enough is returned as it was.
pub fn shrink(jpeg: &[u8], edge: usize) -> anyhow::Result<Vec<u8>> {
    use zune_jpeg::JpegDecoder;
    use zune_jpeg::zune_core::bytestream::ZCursor;
    use zune_jpeg::zune_core::colorspace::ColorSpace;
    use zune_jpeg::zune_core::options::DecoderOptions;

    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGB)
        .set_max_width(8192)
        .set_max_height(8192);
    let mut d = JpegDecoder::new_with_options(ZCursor::new(jpeg), options);
    d.decode_headers().map_err(|e| anyhow::anyhow!("not a JPEG: {e:?}"))?;
    let info = d.info().ok_or_else(|| anyhow::anyhow!("no JPEG header"))?;
    let (w, h) = (usize::from(info.width), usize::from(info.height));
    if w.max(h) <= edge {
        return Ok(jpeg.to_vec());
    }
    let rgb = d.decode().map_err(|e| anyhow::anyhow!("JPEG: {e:?}"))?;
    let f = w.max(h).div_ceil(edge);
    let (ow, oh) = (w / f, h / f);
    let mut out = vec![0u8; ow * oh * 3];
    let n = (f * f) as u32;
    for y in 0..oh {
        for x in 0..ow {
            let mut sum = [0u32; 3];
            for dy in 0..f {
                let row = (y * f + dy) * w;
                for dx in 0..f {
                    let at = (row + x * f + dx) * 3;
                    for c in 0..3 {
                        sum[c] += u32::from(rgb[at + c]);
                    }
                }
            }
            let o = (y * ow + x) * 3;
            for c in 0..3 {
                out[o + c] = (sum[c] / n) as u8;
            }
        }
    }
    let mut bytes = Vec::with_capacity(ow * oh / 4);
    let encoder = jpeg_encoder::Encoder::new(&mut bytes, JPEG_QUALITY);
    encoder.encode(&out, u16::try_from(ow)?, u16::try_from(oh)?, jpeg_encoder::ColorType::Rgb)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jpeg(w: u16, h: u16) -> Vec<u8> {
        let rgb: Vec<u8> = (0..usize::from(w) * usize::from(h))
            .flat_map(|i| [(i % 251) as u8, 90, 200])
            .collect();
        let mut bytes = Vec::new();
        jpeg_encoder::Encoder::new(&mut bytes, 80)
            .encode(&rgb, w, h, jpeg_encoder::ColorType::Rgb)
            .unwrap();
        bytes
    }

    fn size(j: &[u8]) -> (u16, u16) {
        let mut d = zune_jpeg::JpegDecoder::new(zune_jpeg::zune_core::bytestream::ZCursor::new(j));
        d.decode_headers().unwrap();
        let i = d.info().unwrap();
        (i.width, i.height)
    }

    #[test]
    fn shrinks_the_long_edge_and_keeps_small_frames() {
        let big = jpeg(1920, 1080);
        let small = shrink(&big, FRAME_EDGE).unwrap();
        assert_eq!(size(&small), (640, 360));
        assert!(small.len() < FRAME_BYTES);
        let portrait = shrink(&jpeg(1080, 1920), FRAME_EDGE).unwrap();
        assert_eq!(size(&portrait), (360, 640));
        let tiny = jpeg(320, 180);
        assert_eq!(shrink(&tiny, FRAME_EDGE).unwrap(), tiny);
        assert!(shrink(b"not a jpeg", FRAME_EDGE).is_err());
    }

    fn store_with_camera() -> Arc<Store> {
        let store = Arc::new(Store::open_in_memory().unwrap());
        store
            .insert_camera(&camstead_store::CameraRecord {
                id: "c1".into(),
                name: "Garden".into(),
                brand: "rtsp".into(),
                host: String::new(),
                username: String::new(),
                password: String::new(),
                https_port: 0,
                rtsp_port: 554,
                info_json: "{}".into(),
                created_at: "2026-12-01T00:00:00Z".parse().unwrap(),
                password_lost: false,
                cloud_password: None,
            })
            .unwrap();
        store
    }

    /// A helper on loopback answering `answer` to every POST, counting them.
    async fn fake_helper(answer: String) -> (String, Arc<std::sync::atomic::AtomicUsize>) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let hits = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&hits);
        let app = axum::Router::new().fallback(axum::routing::post(move || {
            counted.fetch_add(1, Ordering::SeqCst);
            let answer = answer.clone();
            async move { ([("content-type", "application/json")], answer) }
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), hits)
    }

    fn cloud_ai(store: &Arc<Store>, helper: &str) -> CloudAi {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("cs-cloud-ai-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let identity = Arc::new(Identity::load_or_create(&dir, store).unwrap());
        let (ws, _) = tokio::sync::broadcast::channel(4);
        let (_, relay) = watch::channel(Some(helper.to_string()));
        let clock = Arc::new(camstead_core::clock::FakeClock::new("2026-12-10T12:00:00Z".parse().unwrap()));
        let snapshots = Snapshots::new(ws, Arc::clone(store), dir.join("snapshots"));
        CloudAi::new(relay, identity, clock, snapshots, Arc::clone(store)).unwrap()
    }

    /// What a fake helper was asked to describe, and how it answers: the
    /// caption, or a 500 while `down`.
    #[derive(Default)]
    struct Asked {
        bodies: Mutex<Vec<serde_json::Value>>,
        down: std::sync::atomic::AtomicBool,
    }

    impl Asked {
        fn all(&self) -> Vec<serde_json::Value> {
            self.bodies.lock().unwrap().clone()
        }

        async fn until(&self, n: usize) -> Vec<serde_json::Value> {
            for _ in 0..500 {
                if self.all().len() >= n {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert_eq!(self.all().len(), n);
            self.all()
        }
    }

    /// Cloud AI on, with a helper that reads only what a cloud from before
    /// ADR 0123 knew (`also` and `skipped` mean nothing to it).
    async fn describing() -> (Arc<CloudAi>, Arc<Store>, Arc<Asked>) {
        use std::sync::atomic::Ordering;
        let asked = Arc::new(Asked::default());
        let state = Arc::clone(&asked);
        let app = axum::Router::new().fallback(axum::routing::post(
            move |uri: axum::http::Uri, body: axum::body::Bytes| async move {
                if !uri.path().ends_with("/ai/events") {
                    return (axum::http::StatusCode::OK, json!({ "enabled": true }).to_string());
                }
                let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
                state.bodies.lock().unwrap().push(v.clone());
                if state.down.load(Ordering::SeqCst) {
                    return (axum::http::StatusCode::INTERNAL_SERVER_ERROR, "{}".into());
                }
                let text = format!("A {}.", v["kind"].as_str().unwrap());
                let caption = json!({ "eventId": v["eventId"], "text": text, "tags": [], "source": "cloud" });
                (
                    axum::http::StatusCode::OK,
                    json!({ "status": "described", "caption": caption }).to_string(),
                )
            },
        ));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let store = store_with_camera();
        set_hub_on(&store, true).unwrap();
        (Arc::new(cloud_ai(&store, &base)), store, asked)
    }

    fn garden() -> Camera {
        let raw = include_str!("../../../../contracts/fixtures/hub/camera.json");
        Camera {
            id: "c1".into(),
            ..serde_json::from_str(raw).unwrap()
        }
    }

    /// An event `ms` after noon, stored with its picture (or without one).
    fn event(ai: &CloudAi, kind: Detection, ms: i64, picture: bool) -> Event {
        let rec = camstead_store::EventRecord {
            id: camstead_core::ids::new_id(),
            camera_id: "c1".into(),
            kind,
            started_at: ai.clock.now() + chrono::TimeDelta::milliseconds(ms),
            ended_at: None,
            has_snapshot: picture,
            clip_id: None,
        };
        ai.store.insert_event(&rec).unwrap();
        if picture {
            let dir = ai.snapshots.dir();
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(format!("{}.jpg", rec.id)), jpeg(64, 36)).unwrap();
        }
        crate::cameras::api_event(&ai.store, &rec)
    }

    /// One request for a moment, and its caption for whichever of its
    /// events alerts; also from a cloud older than `also`.
    #[tokio::test]
    async fn a_moment_is_one_request_and_every_event_of_it_has_the_caption() {
        let (ai, _store, asked) = describing().await;
        let m = [
            event(&ai, Detection::Motion, 0, true),
            event(&ai, Detection::Vehicle, 100, true),
            event(&ai, Detection::Person, 300, true),
        ];
        ai.moment(&garden(), &m);
        for ev in &m {
            let caption = ai.caption_within(&ev.id, Duration::from_secs(5)).await;
            assert_eq!(caption.as_deref(), Some("A person."), "{:?}", ev.kind);
        }
        let sent = asked.until(1).await;
        assert_eq!((&sent[0]["eventId"], &sent[0]["kind"]), (&json!(m[2].id), &json!("person")));
        assert_eq!(sent[0]["also"], json!([m[0].id, m[1].id]));
        assert!(sent[0].get("skipped").is_none());
        // Cars right after it: one is described, the next ones counted.
        ai.moment(&garden(), &[event(&ai, Detection::Vehicle, 2_000, true)]);
        asked.until(2).await;
        for i in 0..3 {
            let car = event(&ai, Detection::Vehicle, 4_000 + i * 2_000, true);
            ai.moment(&garden(), std::slice::from_ref(&car));
            assert_eq!(ai.caption_within(&car.id, Duration::from_secs(5)).await, None);
        }
        ai.moment(&garden(), &[event(&ai, Detection::Person, 40_000, true)]);
        let sent = asked.until(3).await;
        assert!(sent[1].get("also").is_none() && sent[1].get("skipped").is_none());
        assert_eq!(sent[2]["skipped"], json!({ "vehicle": 3 }));
    }

    /// A picture that never came or a cloud that was down: the events count
    /// in the next description, and its push waits no longer.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_never_arrived_counts_in_the_next_one() {
        use std::sync::atomic::Ordering;
        let (ai, _store, asked) = describing().await;
        asked.down.store(true, Ordering::SeqCst);
        let lost = [event(&ai, Detection::Motion, 0, true), event(&ai, Detection::Person, 100, true)];
        ai.moment(&garden(), &lost);
        assert_eq!(ai.caption_within(&lost[1].id, Duration::from_secs(5)).await, None);
        asked.down.store(false, Ordering::SeqCst);
        asked.until(1).await;
        ai.moment(&garden(), &[event(&ai, Detection::Person, 5_000, true)]);
        let sent = asked.until(2).await;
        assert_eq!(sent[1]["skipped"], json!({ "motion": 1, "person": 1 }));
    }

    /// The ring alerts at once and the person a moment later: one
    /// description of both. A ring alone gets its own.
    #[tokio::test]
    async fn a_ring_and_who_rang_are_one_description() {
        let (ai, _store, asked) = describing().await;
        let ring = event(&ai, Detection::Visitor, 0, true);
        let person = event(&ai, Detection::Person, 900, true);
        ai.moment(&garden(), std::slice::from_ref(&ring));
        ai.moment(&garden(), std::slice::from_ref(&person));
        let sent = asked.until(1).await;
        assert_eq!((&sent[0]["kind"], &sent[0]["also"]), (&json!("visitor"), &json!([person.id])));
        let alone = event(&ai, Detection::Visitor, 60_000, true);
        ai.moment(&garden(), std::slice::from_ref(&alone));
        let sent = asked.until(2).await;
        assert_eq!(sent[1]["eventId"], json!(alone.id));
        tokio::time::sleep(RING_HOLD).await;
        assert_eq!(asked.all().len(), 2, "no second one for the first ring");
        // Pressed twice in a row: one description, the other press counted.
        for ms in [120_000, 121_000] {
            ai.moment(&garden(), &[event(&ai, Detection::Visitor, ms, true)]);
        }
        asked.until(3).await;
        tokio::time::sleep(RING_HOLD + Duration::from_millis(300)).await;
        ai.moment(&garden(), &[event(&ai, Detection::Person, 180_000, true)]);
        let sent = asked.until(4).await;
        assert_eq!(sent[3]["skipped"], json!({ "visitor": 1 }));
    }

    /// Off for the camera: nothing goes, and nothing is counted for later.
    #[tokio::test]
    async fn a_camera_with_ai_off_is_neither_described_nor_counted() {
        let (ai, store, asked) = describing().await;
        ai.moment(&garden(), &[event(&ai, Detection::Person, 0, true)]);
        asked.until(1).await;
        ai.moment(&garden(), &[event(&ai, Detection::Person, 2_000, true)]);
        store.set_camera_ai_off("c1", true).unwrap();
        ai.moment(&garden(), &[event(&ai, Detection::Person, 60_000, true)]);
        store.set_camera_ai_off("c1", false).unwrap();
        // The owner's choice: cars aren't wanted, people always are.
        store
            .set_camera_ai_describe("c1", camstead_core::local_ai::AiDescribe::People)
            .unwrap();
        ai.moment(&garden(), &[event(&ai, Detection::Vehicle, 120_000, true)]);
        ai.moment(&garden(), &[event(&ai, Detection::Person, 180_000, true)]);
        let sent = asked.until(2).await;
        assert_eq!(sent[1]["skipped"], json!({ "vehicle": 1 }));
    }

    #[test]
    fn pictures_go_only_to_an_https_helper() {
        assert!(secure_helper("https://cloud.mycamstead.com"));
        assert!(secure_helper("https://192.168.1.5:8443"));
        assert!(secure_helper("http://127.0.0.1:9000"));
        assert!(secure_helper("http://localhost:9000"));
        assert!(secure_helper("http://[::1]:9000"));
        assert!(!secure_helper("http://192.168.1.5:9000"));
        assert!(!secure_helper("http://cloud.mycamstead.com"));
        assert!(!secure_helper("ftp://cloud.mycamstead.com"));
        assert!(!secure_helper("not a url"));
    }

    #[test]
    fn the_hub_switch_is_off_until_the_owner_turns_it_on() {
        let store = store_with_camera();
        assert!(!hub_on(&store));
        assert!(!camera_allowed(&store, "c1"));
        assert!(set_hub_on(&store, true).unwrap());
        assert!(!set_hub_on(&store, true).unwrap(), "no change, nothing to audit");
        assert!(camera_allowed(&store, "c1"));
        // The camera's AI switch keeps its pictures home.
        store.set_camera_ai_off("c1", true).unwrap();
        assert!(!camera_allowed(&store, "c1"));
        store.set_camera_ai_off("c1", false).unwrap();
        assert!(set_hub_on(&store, false).unwrap());
        assert!(!camera_allowed(&store, "c1"));
    }

    #[tokio::test]
    async fn the_helper_alone_never_turns_it_on() {
        use std::sync::atomic::Ordering;
        let store = store_with_camera();
        let (base, hits) = fake_helper(r#"{"enabled":true}"#.into()).await;
        let ai = cloud_ai(&store, &base);
        // Off on the hub: the helper isn't even asked.
        assert!(!ai.enabled().await);
        assert_eq!(hits.load(Ordering::SeqCst), 0);
        set_hub_on(&store, true).unwrap();
        assert!(ai.enabled().await);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        // Turned off on the hub: off at once, whatever the helper said.
        set_hub_on(&store, false).unwrap();
        assert!(!ai.enabled().await);
    }

    /// A plan bought later: the "no" is forgotten when the app says so, and
    /// after a minute by itself.
    #[tokio::test]
    async fn a_no_is_asked_again() {
        use std::sync::atomic::Ordering;
        let store = store_with_camera();
        set_hub_on(&store, true).unwrap();
        let (base, hits) = fake_helper(r#"{"enabled":false}"#.into()).await;
        let mut ai = cloud_ai(&store, &base);
        assert!(!ai.enabled().await);
        assert!(!ai.enabled().await);
        assert_eq!(hits.load(Ordering::SeqCst), 1, "held");
        ai.ask_again();
        assert!(!ai.enabled().await);
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        let later = camstead_core::clock::FakeClock::new("2026-12-10T12:01:00Z".parse().unwrap());
        ai.clock = Arc::new(later);
        assert!(!ai.enabled().await);
        assert_eq!(hits.load(Ordering::SeqCst), 3, "a minute later");
    }

    #[tokio::test]
    async fn an_insecure_or_oversized_helper_gets_nothing() {
        use std::sync::atomic::Ordering;
        let store = store_with_camera();
        set_hub_on(&store, true).unwrap();
        // Plain http off this machine: not asked.
        let ai = cloud_ai(&store, "http://192.0.2.1:9");
        assert!(!ai.enabled().await);
        // An answer past the cap is refused.
        let big = format!(r#"{{"enabled":true,"pad":"{}"}}"#, "x".repeat(ANSWER_BYTES));
        let (base, hits) = fake_helper(big).await;
        assert!(!cloud_ai(&store, &base).enabled().await);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn only_described_answers_carry_a_caption() {
        let ok: Value = serde_json::from_str(include_str!("../../../../contracts/fixtures/ai/describe_response.json")).unwrap();
        assert_eq!(
            caption_of(&ok).as_deref(),
            Some("A person in a dark jacket walks up to the front door carrying a box.")
        );
        let capped: Value = serde_json::from_str(include_str!("../../../../contracts/fixtures/ai/describe_response_capped.json")).unwrap();
        assert_eq!(caption_of(&capped), None);
    }
}
