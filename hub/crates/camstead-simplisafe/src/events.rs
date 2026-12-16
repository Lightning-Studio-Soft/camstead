//! Motion and doorbell presses from SimpliSafe's event socket.
//!
//! Ported from simplisafe-python's `websocket.py` (MIT, see NOTICE): one
//! WebSocket per account to `socketlink.prd.aser.simplisafe.com`, which
//! the hub identifies on with the account's access token, joining the
//! user's channel (`uid:<id>`); SimpliSafe says `hello`, `registered`,
//! then `subscribed`, and sends its events as CloudEvents
//! (`com.simplisafe.event.standard`) with a code (`eventCid`), the system
//! (`sid`) and the camera: its uuid (`internal.mainCamera`,
//! `videoStartedBy`) or its 8-hex serial (`sensorSerial`). The hub keeps
//! only what a camera saw:
//!
//! - camera motion (`1170`) is `motion` for 15 s;
//! - a doorbell's press (`1458`) is a 5 s `visitor`.
//!
//! SimpliSafe names no person or object event (its motion says `pir`).
//! Every other event (the alarm's, an arming, a sensor) is left out, but
//! tells the cameras to read their system again: the alarm's mode decides
//! the privacy shutter. The socket is pinged every 30 s and ends after 75 s
//! with nothing back, and is opened again every 50 minutes with a fresh
//! token (SimpliSafe's last an hour).

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use camstead_core::api::Detection;
use camstead_core::driver::{DriverError, MakerCloudError};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::{broadcast, watch};
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tracing::{debug, info};

use crate::auth::{Account, MAKER, USER_AGENT};

pub const DING_PULSE: Duration = Duration::from_secs(5);
pub const MOTION_HOLD: Duration = Duration::from_secs(15);
const PING_EVERY: Duration = Duration::from_secs(30);
const QUIET_LIMIT: Duration = Duration::from_secs(75);
/// How long the socket may take to say the hub joined.
const JOIN_WAIT: Duration = Duration::from_secs(12);
/// A socket is opened again this often, with a fresh token.
const RENEW_EVERY: Duration = Duration::from_secs(50 * 60);
const SEEN: usize = 200;

pub const CID_CAMERA_MOTION: u64 = 1170;
pub const CID_DOORBELL: u64 = 1458;

/// What one event says about a camera.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraEvent {
    pub id: String,
    pub sid: Option<u64>,
    /// The camera's uuid or serial, as SimpliSafe gave them.
    pub names: Vec<String>,
    pub kind: Detection,
    /// The event's picture (`video.<uuid>._links["snapshot/jpg"]`), its
    /// width filled in: SimpliSafe uploads it a moment after the event.
    pub picture: Option<String>,
}

/// The picture link of an event's video, `{&width}` filled in.
pub fn picture_link(data: &Value, width: u32) -> Option<String> {
    let videos = data["video"].as_object()?;
    let preferred = data["videoStartedBy"].as_str().and_then(|u| videos.get(u));
    let v = preferred.or_else(|| videos.values().next())?;
    let href = v["_links"]["snapshot/jpg"]["href"].as_str()?;
    let filled = href
        .replace("{&width}", &format!("&width={width}"))
        .replace("{?width}", &format!("?width={width}"));
    (!filled.contains('{')).then_some(filled)
}

impl CameraEvent {
    /// Whether it's the camera with this uuid and serial on system `sid`.
    pub fn is(&self, uuid: &str, serial: &str, sid: u64) -> bool {
        self.sid.is_none_or(|s| s == sid)
            && self
                .names
                .iter()
                .any(|n| n.eq_ignore_ascii_case(uuid) || n.eq_ignore_ascii_case(serial))
    }
}

#[derive(Debug, Clone)]
pub enum Item {
    Event(CameraEvent),
    /// Another event of system `sid` (an arming, the alarm): its cameras
    /// read their system again (the privacy shutter follows the mode).
    System(Option<u64>),
    /// The socket ended; the hub subscribes again.
    Down(DriverError),
}

/// What one of SimpliSafe's messages is, for the cameras.
pub fn item(msg: &Value) -> Option<Item> {
    if msg["type"].as_str() != Some("com.simplisafe.event.standard") {
        return None;
    }
    let d = &msg["data"];
    let sid = d["sid"].as_u64();
    let kind = match d["eventCid"].as_u64() {
        Some(CID_CAMERA_MOTION) => Detection::Motion,
        Some(CID_DOORBELL) => Detection::Visitor,
        _ => return Some(Item::System(sid)),
    };
    let names: Vec<String> = [&d["internal"]["mainCamera"], &d["videoStartedBy"], &d["sensorSerial"]]
        .into_iter()
        .filter_map(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if names.is_empty() {
        return Some(Item::System(sid));
    }
    let id = d["eventUuid"]
        .as_str()
        .map(str::to_string)
        .or(d["eventId"].as_u64().map(|n| n.to_string()))
        .or(msg["id"].as_str().map(str::to_string))
        .unwrap_or_default();
    Some(Item::Event(CameraEvent {
        id,
        sid,
        names,
        kind,
        picture: picture_link(d, 1280),
    }))
}

/// The message the hub identifies with (simplisafe-python's
/// `com.simplisafe.connection.identify`).
pub fn identify(token: &str, user: u64, now_ms: i64) -> Value {
    json!({
        "datacontenttype": "application/json",
        "type": "com.simplisafe.connection.identify",
        "time": chrono::DateTime::from_timestamp_millis(now_ms).unwrap_or_default().to_rfc3339(),
        "id": format!("ts:{now_ms}"),
        "specversion": "1.0",
        "source": USER_AGENT,
        "data": { "auth": { "schema": "bearer", "token": token }, "join": [format!("uid:{user}")] },
    })
}

#[derive(Default)]
pub struct Feeds {
    running: Mutex<HashMap<String, Running>>,
}

struct Running {
    tx: broadcast::Sender<Item>,
    ready: watch::Receiver<Option<Result<(), DriverError>>>,
}

impl Feeds {
    /// A camera's view of its account's events, once the socket joined.
    pub async fn subscribe(self: &Arc<Self>, key: &str, account: Arc<Account>) -> Result<broadcast::Receiver<Item>, DriverError> {
        let (rx, mut ready) = {
            let mut map = self.running.lock().expect("poisoned");
            match map.get(key) {
                Some(r) => (r.tx.subscribe(), r.ready.clone()),
                None => {
                    let (tx, rx) = broadcast::channel(64);
                    let (ready_tx, ready) = watch::channel(None);
                    map.insert(
                        key.to_string(),
                        Running {
                            tx: tx.clone(),
                            ready: ready.clone(),
                        },
                    );
                    let feeds = Arc::clone(self);
                    let key = key.to_string();
                    tokio::spawn(async move {
                        let why = run(&account, &tx, &ready_tx).await;
                        if ready_tx.borrow().is_none() {
                            let _ = ready_tx.send(Some(Err(why.clone())));
                        }
                        debug!("SimpliSafe's event socket ended: {why}");
                        {
                            let mut map = feeds.running.lock().expect("poisoned");
                            if map.get(&key).is_some_and(|r| r.tx.same_channel(&tx)) {
                                map.remove(&key);
                            }
                        }
                        let _ = tx.send(Item::Down(why));
                    });
                    (rx, ready)
                }
            }
        };
        let first = ready
            .wait_for(Option::is_some)
            .await
            .map_err(|_| DriverError::Offline("SimpliSafe's events stopped".into()))?
            .clone();
        first.expect("waited for it")?;
        Ok(rx)
    }

    pub fn running(&self) -> usize {
        self.running.lock().expect("poisoned").len()
    }
}

fn down(m: impl Into<String>) -> DriverError {
    DriverError::maker(MAKER, MakerCloudError::Unreachable(m.into()))
}

pub(crate) use camstead_cloudkeys::webrtc::ws_error;

/// One socket's life: identify, join, then events until it ends; why it
/// ended.
async fn run(account: &Account, tx: &broadcast::Sender<Item>, ready: &watch::Sender<Option<Result<(), DriverError>>>) -> DriverError {
    let token = match account.access_token().await {
        Ok(t) => t,
        Err(e) => return e.into(),
    };
    let mut req = match account.endpoints().socket.as_str().into_client_request() {
        Ok(r) => r,
        Err(_) => return down("SimpliSafe's event socket address"),
    };
    req.headers_mut().insert("User-Agent", USER_AGENT.parse().expect("a header value"));
    let (ws, _) = match tokio::time::timeout(
        JOIN_WAIT,
        tokio_tungstenite::connect_async_tls_with_config(
            req,
            None,
            false,
            camstead_core::tls::client_config().ok().map(tokio_tungstenite::Connector::Rustls),
        ),
    )
    .await
    {
        Err(_) => return down("SimpliSafe's event socket didn't answer"),
        Ok(Err(e)) => return down(format!("SimpliSafe's event socket: {}", ws_error(&e))),
        Ok(Ok(ws)) => ws,
    };
    let (mut sink, mut stream) = ws.split();
    let now_ms = chrono::Utc::now().timestamp_millis();
    if sink
        .send(Message::Text(identify(&token, account.user_id(), now_ms).to_string().into()))
        .await
        .is_err()
    {
        return down("SimpliSafe's event socket closed");
    }
    drop(token);
    let opened = Instant::now();
    let mut joined = false;
    let mut last_heard = Instant::now();
    let mut ping = tokio::time::interval_at(Instant::now() + PING_EVERY, PING_EVERY);
    let join_by = tokio::time::sleep(JOIN_WAIT);
    tokio::pin!(join_by);
    let mut seen: VecDeque<String> = VecDeque::new();
    loop {
        tokio::select! {
            m = stream.next() => {
                let m = match m {
                    Some(Ok(m)) => m,
                    Some(Err(e)) => return down(format!("SimpliSafe's event socket: {}", ws_error(&e))),
                    None => return down("SimpliSafe's event socket closed"),
                };
                last_heard = Instant::now();
                let text = match m {
                    Message::Text(t) => t.to_string(),
                    Message::Close(_) => return down("SimpliSafe closed its event socket"),
                    _ => continue,
                };
                let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
                match v["type"].as_str().unwrap_or_default() {
                    "com.simplisafe.namespace.subscribed" => {
                        if !joined {
                            joined = true;
                            info!(user = account.user_id(), "SimpliSafe's events: joined");
                            let _ = ready.send(Some(Ok(())));
                        }
                    }
                    t if t.ends_with(".error") || t.ends_with(".unauthorized") => {
                        // A refused or expired token: the next socket refreshes.
                        return DriverError::Offline("SimpliSafe's event socket refused the token".into());
                    }
                    _ => match item(&v) {
                        Some(Item::Event(e)) => {
                            if !e.id.is_empty() {
                                if seen.contains(&e.id) {
                                    continue;
                                }
                                seen.push_back(e.id.clone());
                                if seen.len() > SEEN {
                                    seen.pop_front();
                                }
                            }
                            debug!(kind = ?e.kind, "SimpliSafe camera event");
                            let _ = tx.send(Item::Event(e));
                        }
                        Some(other) => {
                            let _ = tx.send(other);
                        }
                        None => {}
                    },
                }
            }
            () = &mut join_by, if !joined => return down("SimpliSafe's event socket didn't let the hub join"),
            _ = ping.tick() => {
                if last_heard.elapsed() > QUIET_LIMIT {
                    return down("SimpliSafe's event socket went quiet");
                }
                if tx.receiver_count() == 0 {
                    let _ = sink.send(Message::Close(None)).await;
                    return DriverError::Offline("nobody listens".into());
                }
                if opened.elapsed() > RENEW_EVERY {
                    let _ = sink.send(Message::Close(None)).await;
                    return DriverError::Offline("the event socket is opened again with a fresh token".into());
                }
                if sink.send(Message::Ping(Vec::new().into())).await.is_err() {
                    return down("SimpliSafe's event socket closed");
                }
            }
        }
    }
}

/// One camera's detections from its events.
#[derive(Debug, Default)]
pub struct Tracker {
    until: HashMap<Detection, Instant>,
}

impl Tracker {
    pub fn event(&mut self, kind: Detection, now: Instant) -> bool {
        let before = self.current();
        let hold = if kind == Detection::Visitor { DING_PULSE } else { MOTION_HOLD };
        let t = self.until.entry(kind).or_insert(now);
        *t = (*t).max(now + hold);
        self.current() != before
    }

    pub fn tick(&mut self, now: Instant) -> bool {
        let n = self.until.len();
        self.until.retain(|_, t| *t > now);
        self.until.len() != n
    }

    pub fn current(&self) -> BTreeSet<Detection> {
        self.until.keys().copied().collect()
    }

    pub fn clear(&mut self) -> bool {
        let had = !self.until.is_empty();
        self.until.clear();
        had
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UUID: &str = "6172311af9da430ab2e11c59f11b6abd";

    fn msg(cid: u64, serial: &str) -> Value {
        // The shape of a real motion event (homebridge-simplisafe3 discussion 240).
        json!({"id": "id:37774838924", "type": "com.simplisafe.event.standard", "source": "messagequeue", "specversion": "1.0",
               "data": {"eventUuid": format!("ev-{cid}"), "eventId": 38552328826u64, "eventCid": cid, "sensorType": 17,
                        "sensorSerial": serial, "sid": 6720379, "info": "\"Back Yard\" Camera Detected Motion",
                        "internal": {"type": "pir", "mainCamera": UUID}, "videoStartedBy": UUID,
                        "video": {UUID: {"clipId": "26361666077", "_links": {
                            "snapshot/jpg": {"href": "https://chronicle.us-east-1.prd.cam.simplisafe.com/v1/recordings/26361666077/snapshot?x=1{&width}", "method": "GET", "templated": true}}}}}})
    }

    #[test]
    fn an_events_picture() {
        let Some(Item::Event(e)) = item(&msg(1170, "f11b6abd")) else {
            panic!()
        };
        assert_eq!(
            e.picture.as_deref(),
            Some("https://chronicle.us-east-1.prd.cam.simplisafe.com/v1/recordings/26361666077/snapshot?x=1&width=1280")
        );
        assert_eq!(
            picture_link(
                &json!({"video": {"a": {"_links": {"snapshot/jpg": {"href": "https://x/{y}"}}}}}),
                640
            ),
            None
        );
    }

    #[test]
    fn what_an_event_means() {
        let Some(Item::Event(e)) = item(&msg(1170, "f11b6abd")) else {
            panic!()
        };
        assert_eq!((e.kind, e.id.as_str(), e.sid), (Detection::Motion, "ev-1170", Some(6720379)));
        assert!(e.is(UUID, "f11b6abd", 6720379));
        assert!(!e.is(UUID, "f11b6abd", 1), "another system's");
        assert!(!e.is("00000000000000000000000000000000", "0badf00d", 6720379));
        let Some(Item::Event(d)) = item(&msg(1458, "f11b6abd")) else {
            panic!()
        };
        assert_eq!(d.kind, Detection::Visitor);
        // By its serial alone.
        let mut only_serial = msg(1170, "F11B6ABD");
        only_serial["data"]["internal"] = json!({});
        only_serial["data"]["videoStartedBy"] = Value::Null;
        let Some(Item::Event(s)) = item(&only_serial) else { panic!() };
        assert!(s.is(UUID, "f11b6abd", 6720379));
        // An arming, or the alarm: the system's cameras read it again.
        assert!(matches!(item(&msg(3401, "")), Some(Item::System(Some(6720379)))));
        assert!(item(&json!({"type": "com.simplisafe.service.hello"})).is_none());
    }

    #[test]
    fn the_identify_message() {
        let v = identify("tok", 1234, 1_761_152_000_000);
        assert_eq!(v["type"], "com.simplisafe.connection.identify");
        assert_eq!(v["data"]["join"][0], "uid:1234");
        assert_eq!(v["data"]["auth"]["token"], "tok");
        assert_eq!(v["id"], "ts:1761152000000");
    }

    #[tokio::test(start_paused = true)]
    async fn motion_holds_and_a_press_is_a_pulse() {
        let mut t = Tracker::default();
        let now = Instant::now();
        assert!(t.event(Detection::Motion, now));
        assert!(t.event(Detection::Visitor, now));
        assert!(!t.event(Detection::Motion, now), "already moving");
        assert!(t.tick(now + DING_PULSE + Duration::from_millis(1)));
        assert_eq!(t.current(), BTreeSet::from([Detection::Motion]));
        assert!(t.tick(now + MOTION_HOLD + Duration::from_millis(1)));
        assert!(t.current().is_empty());
    }
}
