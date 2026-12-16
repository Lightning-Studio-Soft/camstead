//! The server end to end over an in-memory pipe.

use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::json;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};

use super::*;

struct Toy {
    closed: Arc<AtomicUsize>,
}

struct ToyCamera {
    closed: Arc<AtomicUsize>,
}

#[async_trait]
impl Driver for Toy {
    fn about(&self) -> About {
        About {
            discovery_port: Some(9999),
            ..About::new("toy", "Toy cameras")
        }
    }
    async fn probe(&self, host: &str) -> bool {
        host == "10.0.0.7"
    }
    async fn connect(&self, req: Connect) -> Result<(Arc<dyn Camera>, CameraInfo), DriverError> {
        if req.password != "right" {
            return Err(DriverError::AuthFailed);
        }
        let info = CameraInfo {
            name: "Toy".into(),
            model: None,
            firmware: None,
            serial: None,
            capabilities: Capabilities {
                detections: vec![Detection::Person],
                ..Capabilities::default()
            },
            streams: vec![StreamInfo {
                id: StreamId::Sub,
                codec: "h264".into(),
                width: 640,
                height: 360,
                fps: 10,
                bitrate_kbps: 0,
            }],
            extra: json!({ "k": 1 }),
            factory_login: false,
        };
        Ok((
            Arc::new(ToyCamera {
                closed: Arc::clone(&self.closed),
            }),
            info,
        ))
    }
    async fn restore(&self, _req: Restore) -> Result<Arc<dyn Camera>, DriverError> {
        Ok(Arc::new(ToyCamera {
            closed: Arc::clone(&self.closed),
        }))
    }
}

#[async_trait]
impl Camera for ToyCamera {
    async fn stream_source(&self, stream: StreamId) -> Result<StreamSource, DriverError> {
        Ok(StreamSource {
            url: format!("rtsp://10.0.0.7/{}", stream.as_str()),
            username: String::new(),
            password: String::new(),
        })
    }
    async fn snapshot(&self, _stream: StreamId) -> Result<Vec<u8>, DriverError> {
        Ok(vec![0xff, 0xd8, 0xff, 0xd9])
    }
    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        panic!("the motor fell off");
    }
    async fn subscribe(&self, events: Events) -> Result<(), DriverError> {
        events.detections([Detection::Person]);
        Ok(())
    }
    async fn close(&self) {
        self.closed.fetch_add(1, Ordering::SeqCst);
    }
}

struct Pipe {
    to: DuplexStream,
    from: BufReader<DuplexStream>,
    next: u64,
    server: tokio::task::JoinHandle<std::io::Result<()>>,
    closed: Arc<AtomicUsize>,
}

impl Pipe {
    fn new() -> Self {
        let (to, driver_in) = tokio::io::duplex(1 << 16);
        let (driver_out, from) = tokio::io::duplex(1 << 16);
        let closed = Arc::new(AtomicUsize::new(0));
        let toy = Toy {
            closed: Arc::clone(&closed),
        };
        Self {
            to,
            from: BufReader::new(from),
            next: 1,
            server: tokio::spawn(serve(toy, driver_in, driver_out)),
            closed,
        }
    }

    async fn send_raw(&mut self, line: &str) {
        self.to.write_all(format!("{line}\n").as_bytes()).await.unwrap();
    }

    async fn read(&mut self) -> (Message, bool) {
        let mut line = String::new();
        tokio::time::timeout(Duration::from_secs(5), self.from.read_line(&mut line))
            .await
            .expect("an answer")
            .unwrap();
        Message::parse(line.trim_end()).unwrap()
    }

    /// A request and its response; notifications before it are returned too.
    async fn call(&mut self, method: &str, params: Value) -> (Result<Value, RpcError>, Vec<(String, Value)>) {
        let id = self.next;
        self.next += 1;
        self.send_raw(&Message::request(id, method, params).to_line()).await;
        let mut notes = Vec::new();
        loop {
            match self.read().await {
                (Message::Response { id: got, outcome }, true) if got == json!(id) => return (outcome, notes),
                (Message::Notification { method, params }, true) => notes.push((method, params)),
                other => panic!("unexpected {other:?}"),
            }
        }
    }
}

#[tokio::test]
async fn serves_the_protocol() {
    let mut p = Pipe::new();
    let (r, _) = p.call("initialize", json!({ "protocol": 1, "hub": "test" })).await;
    assert_eq!(
        r.unwrap(),
        json!({ "protocol": 1, "brand": "toy", "name": "Toy cameras", "discoveryPort": 9999 })
    );

    // Unknown methods, bad params and broken lines get errors, not silence.
    let (r, _) = p.call("teleport", json!({})).await;
    assert_eq!(r.unwrap_err().code, codes::METHOD_NOT_FOUND);
    let (r, _) = p.call("probe", json!({ "host": 42 })).await;
    assert_eq!(r.unwrap_err().code, codes::INVALID_PARAMS);
    p.send_raw("this is not json").await;
    match p.read().await {
        (Message::Response { id, outcome: Err(e) }, true) => assert_eq!((id, e.code), (Value::Null, codes::PARSE_ERROR)),
        other => panic!("{other:?}"),
    }
    let (r, _) = p.call("discover", json!({})).await;
    assert_eq!(r.unwrap_err().kind(), Some(protocol::ErrorKind::Unsupported));
    let (r, _) = p.call("probe", json!({ "host": "10.0.0.7" })).await;
    assert_eq!(r.unwrap(), json!({ "match": true }));

    let connect = |pw: &str| json!({ "camera": "c1", "host": "10.0.0.7", "username": "admin", "password": pw, "options": {} });
    let (r, _) = p.call("connect", connect("wrong")).await;
    assert_eq!(r.unwrap_err().kind(), Some(protocol::ErrorKind::AuthFailed));
    let (r, _) = p.call("connect", connect("right")).await;
    let info: CameraInfo = serde_json::from_value(r.unwrap()).unwrap();
    assert_eq!((info.name.as_str(), info.extra.clone()), ("Toy", json!({ "k": 1 })));

    // Empty credentials are left out: the hub uses the camera's.
    let (r, _) = p.call("streamSource", json!({ "camera": "c1", "stream": "sub" })).await;
    assert_eq!(r.unwrap(), json!({ "url": "rtsp://10.0.0.7/sub" }));
    let (r, _) = p.call("snapshot", json!({ "camera": "c1", "stream": "sub" })).await;
    assert_eq!(r.unwrap(), json!({ "jpeg": "/9j/2Q==" }));
    let (r, _) = p.call("snapshot", json!({ "camera": "nope", "stream": "sub" })).await;
    assert_eq!(r.unwrap_err().kind(), Some(protocol::ErrorKind::UnknownCamera));
    let (r, _) = p.call("siren", json!({ "camera": "c1", "on": true })).await;
    assert_eq!(r.unwrap_err().kind(), Some(protocol::ErrorKind::Unsupported));
    // A panicking driver still answers.
    let (r, _) = p.call("ptz", json!({ "camera": "c1", "request": { "action": "stop" } })).await;
    assert_eq!(r.unwrap_err().code, codes::INTERNAL_ERROR);

    // Events arrive as notifications, possibly before the subscribe answer.
    let (r, mut notes) = p.call("subscribe", json!({ "camera": "c1" })).await;
    r.unwrap();
    if notes.is_empty() {
        let (m, _) = p.read().await;
        let Message::Notification { method, params } = m else {
            panic!("{m:?}")
        };
        notes.push((method, params));
    }
    assert_eq!(notes, vec![("event".into(), json!({ "camera": "c1", "detections": ["person"] }))]);

    let (r, _) = p
        .call(
            "restore",
            json!({ "camera": "c2", "host": "10.0.0.8", "username": "a", "password": "b", "extra": { "k": 1 } }),
        )
        .await;
    assert_eq!(r.unwrap(), json!({}));
    let (r, _) = p.call("close", json!({ "camera": "c2" })).await;
    r.unwrap();
    assert_eq!(p.closed.load(Ordering::SeqCst), 1);

    // Shutdown closes what's left and ends the server.
    let (r, _) = p.call("shutdown", json!({})).await;
    r.unwrap();
    assert_eq!(p.closed.load(Ordering::SeqCst), 2);
    tokio::time::timeout(Duration::from_secs(5), p.server)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn ends_when_stdin_closes() {
    let p = Pipe::new();
    let Pipe { to, server, .. } = p;
    drop(to);
    tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn a_new_subscription_ends_the_old_one() {
    let (out, _rx) = mpsc::unbounded_channel();
    let first = Arc::new(watch::Sender::new(true));
    let ev = Events {
        camera: "c".into(),
        out,
        active: Arc::clone(&first),
    };
    assert!(ev.is_active() && ev.detections([Detection::Motion]));
    first.send_replace(false);
    assert!(!ev.is_active() && !ev.detections([]));
    tokio::time::timeout(Duration::from_secs(1), ev.ended()).await.unwrap();
}
