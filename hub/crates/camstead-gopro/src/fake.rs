//! A fake GoPro (feature `fake`) for tests, the example and QA: the Open
//! GoPro HTTP calls the driver makes, answered as the specification says
//! (`200` with JSON or nothing, `501` for what the model lacks), and the
//! stream as MPEG-TS over UDP to the asker's address (on `port=` or 8554),
//! the test pattern (`camstead_cloudkeys::testing`) at 10 a second in
//! datagrams of seven packets. Every path asked is kept, so tests can
//! check the driver asked nothing else (never the shutter or a setting).

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::{ConnectInfo, Query, State};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use camstead_cloudkeys::VideoCodec;
use camstead_mpegts::{Muxer, PACKET, stream_type};
use serde_json::json;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

#[derive(Debug, Clone)]
pub struct Options {
    /// `/gopro/camera/info`'s model (HERO12 and later answer it), or `None`
    /// for an older one (404).
    pub model: Option<String>,
    /// Whether the webcam is offered this way (HERO9 to HERO11 over Wi-Fi
    /// answer `501`).
    pub webcam: bool,
    /// The preview in H.265 (HERO13), else H.264.
    pub hevc_preview: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            model: Some("HERO12 Black".into()),
            webcam: true,
            hevc_preview: false,
        }
    }
}

#[derive(Debug, Default)]
pub struct Stats {
    pub starts: AtomicU32,
    pub stops: AtomicU32,
    pub keep_alives: AtomicU32,
    pub datagrams: AtomicU64,
    /// Every path asked, in order.
    pub paths: Mutex<Vec<String>>,
    /// Where the last stream went.
    pub sent_to: Mutex<Option<SocketAddr>>,
}

struct Inner {
    opts: Options,
    stats: Arc<Stats>,
    /// The webcam's state: 0 off, 1 idle, 2 streaming.
    status: AtomicU32,
    sender: Mutex<Option<JoinHandle<()>>>,
}

pub struct FakeGopro {
    pub addr: SocketAddr,
    pub stats: Arc<Stats>,
    inner: Arc<Inner>,
}

impl FakeGopro {
    pub async fn start(opts: Options) -> Self {
        Self::start_on("127.0.0.1:0".parse().expect("an address"), opts).await
    }

    pub async fn start_on(bind: SocketAddr, opts: Options) -> Self {
        let listener = TcpListener::bind(bind).await.expect("the fake's port");
        let addr = listener.local_addr().expect("bound");
        let stats = Arc::new(Stats::default());
        let inner = Arc::new(Inner {
            opts,
            stats: Arc::clone(&stats),
            status: AtomicU32::new(1),
            sender: Mutex::new(None),
        });
        let app = Router::new().fallback(answer).with_state(Arc::clone(&inner));
        tokio::spawn(async move {
            let _ = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await;
        });
        Self { addr, stats, inner }
    }

    pub fn host(&self) -> String {
        format!("{}:{}", self.addr.ip(), self.addr.port())
    }

    pub fn paths(&self) -> Vec<String> {
        self.stats.paths.lock().expect("poisoned").clone()
    }

    /// Whether a stream is being sent now.
    pub fn streaming(&self) -> bool {
        self.inner.status.load(Ordering::SeqCst) == 2
    }
}

fn stop(inner: &Inner) {
    if let Some(h) = inner.sender.lock().expect("poisoned").take() {
        h.abort();
    }
}

async fn answer(
    State(inner): State<Arc<Inner>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    uri: Uri,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Response {
    let path = uri.path().to_string();
    inner.stats.paths.lock().expect("poisoned").push(path.clone());
    let port = q.get("port").and_then(|p| p.parse::<u16>().ok()).unwrap_or(8554);
    match path.as_str() {
        "/gopro/webcam/status" => axum::Json(json!({ "status": inner.status.load(Ordering::SeqCst), "error": 0 })).into_response(),
        "/gopro/version" => axum::Json(json!({ "version": "2.0" })).into_response(),
        "/gopro/camera/info" => match &inner.opts.model {
            Some(m) => axum::Json(json!({
                "model_number": 62,
                "model_name": m,
                "firmware_version": "H23.01.02.32.00",
                "serial_number": "C0000000000001",
                "ap_mac_addr": "000000000000",
                "ap_ssid": "GP00000001"
            }))
            .into_response(),
            None => StatusCode::NOT_FOUND.into_response(),
        },
        "/gopro/camera/keep_alive" => {
            inner.stats.keep_alives.fetch_add(1, Ordering::SeqCst);
            StatusCode::OK.into_response()
        }
        "/gopro/webcam/start" if !inner.opts.webcam => StatusCode::NOT_IMPLEMENTED.into_response(),
        "/gopro/webcam/start" | "/gopro/camera/stream/start" => {
            let preview = path.starts_with("/gopro/camera");
            let codec = if preview && inner.opts.hevc_preview {
                VideoCodec::H265
            } else {
                VideoCodec::H264
            };
            stop(&inner);
            let to = SocketAddr::new(peer.ip(), port);
            *inner.stats.sent_to.lock().expect("poisoned") = Some(to);
            inner.stats.starts.fetch_add(1, Ordering::SeqCst);
            inner.status.store(2, Ordering::SeqCst);
            let stats = Arc::clone(&inner.stats);
            *inner.sender.lock().expect("poisoned") = Some(tokio::spawn(send(to, codec, stats)));
            StatusCode::OK.into_response()
        }
        "/gopro/webcam/stop" | "/gopro/camera/stream/stop" | "/gopro/webcam/exit" => {
            if path.ends_with("stop") && !inner.opts.webcam && path.contains("webcam") {
                return StatusCode::NOT_IMPLEMENTED.into_response();
            }
            if inner.sender.lock().expect("poisoned").is_some() {
                inner.stats.stops.fetch_add(1, Ordering::SeqCst);
            }
            stop(&inner);
            inner.status.store(if path.ends_with("exit") { 0 } else { 1 }, Ordering::SeqCst);
            StatusCode::OK.into_response()
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

/// The pattern as MPEG-TS, seven packets a datagram, at its frame rate.
async fn send(to: SocketAddr, codec: VideoCodec, stats: Arc<Stats>) {
    let Ok(socket) = camstead_udp::bind(SocketAddr::new(to.ip(), 0)).await else {
        return;
    };
    let aus = camstead_cloudkeys::testing::pattern(codec);
    let fps = u64::from(camstead_cloudkeys::testing::FPS);
    let mut mux = Muxer::new(&[match codec {
        VideoCodec::H264 => stream_type::H264,
        VideoCodec::H265 => stream_type::H265,
    }]);
    let mut tick = tokio::time::interval(Duration::from_millis(1000 / fps));
    let mut frame = 0u64;
    loop {
        tick.tick().await;
        let au = &aus[(frame as usize) % aus.len()];
        let keyframe = camstead_cloudkeys::feed::is_keyframe(codec, au);
        let mut ts = Vec::new();
        if keyframe {
            ts.extend_from_slice(&mux.tables());
        }
        ts.extend_from_slice(&mux.pes(0, 900_000 + frame * 90_000 / fps, None, au, keyframe));
        for d in ts.chunks(7 * PACKET) {
            if socket.send_to(d, to).await.is_err() {
                return;
            }
            stats.datagrams.fetch_add(1, Ordering::Relaxed);
        }
        frame += 1;
    }
}
