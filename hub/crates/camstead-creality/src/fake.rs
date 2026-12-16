//! A fake Creality K2 camera service (feature `fake`) for tests, the
//! example and QA: its page at `/` (as the printer's, calling
//! `/call/webrtc_local`), and the call: the offer's base64 JSON read, the
//! `camstead_cloudkeys::webrtc::sender` test pattern answering it, the
//! answer sent back the same way with the K2's quirks (a first video codec
//! it doesn't send, an `x-google` second `fmtp`), which the client must
//! take out. Sessions end when the client goes.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use camstead_cloudkeys::webrtc::sender::{self, Counter, FromClient, Side, ToClient};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};

use crate::api;

/// The printer's own page, as go2rtc's issue 1600 shows it (shortened).
pub const PAGE: &str = "<!DOCTYPE html><html><head><title>Video On Demand</title></head><body><video id='remoteVideos'></video><script>function sendOfferToCall(sdp){var x=new XMLHttpRequest();x.open('POST','/call/webrtc_local');x.setRequestHeader('Content-Type','plain/text');x.send(btoa(JSON.stringify({'type':'offer','sdp':sdp})));}</script></body></html>";

#[derive(Debug, Default)]
pub struct Stats {
    pub calls: AtomicU32,
    pub live: AtomicU32,
    pub frames: AtomicU64,
    /// Offers that asked for sound (the printer has none).
    pub offers_with_audio: AtomicU32,
}

struct Count(Arc<Stats>);

impl Counter for Count {
    fn frames(&self, n: u64) {
        self.0.frames.fetch_add(n, Ordering::Relaxed);
    }
    fn sound(&self, _n: u64) {}
}

struct Inner {
    stats: Arc<Stats>,
    stops: Mutex<Vec<oneshot::Sender<()>>>,
}

pub struct FakeCreality {
    pub addr: SocketAddr,
    pub stats: Arc<Stats>,
    inner: Arc<Inner>,
}

impl FakeCreality {
    pub async fn start() -> Self {
        Self::start_on("127.0.0.1:0".parse().expect("an address")).await
    }

    pub async fn start_on(bind: SocketAddr) -> Self {
        let listener = TcpListener::bind(bind).await.expect("the fake's port");
        let addr = listener.local_addr().expect("bound");
        let stats = Arc::new(Stats::default());
        let inner = Arc::new(Inner {
            stats: Arc::clone(&stats),
            stops: Mutex::new(Vec::new()),
        });
        let app = Router::new()
            .route("/", get(|| async { Html(PAGE) }))
            .route(api::CALL, post(call))
            .with_state(Arc::clone(&inner));
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self { addr, stats, inner }
    }

    pub fn host(&self) -> String {
        format!("{}:{}", self.addr.ip(), self.addr.port())
    }

    /// Ends every session (the printer's service restarting).
    pub fn drop_sessions(&self) {
        for s in self.inner.stops.lock().expect("poisoned").drain(..) {
            let _ = s.send(());
        }
    }
}

/// The K2's quirks put into a good answer: a first codec it won't send,
/// and a second `fmtp` for H.264 with `x-google`.
pub fn quirky(answer: &str) -> String {
    let mut out = Vec::new();
    for line in answer.lines() {
        if let Some(rest) = line.strip_prefix("m=video ") {
            let mut f: Vec<String> = rest.split_whitespace().map(str::to_string).collect();
            // A payload type the answer doesn't use.
            let free = (96..=127u8)
                .rev()
                .map(|p| p.to_string())
                .find(|p| !f.iter().skip(2).any(|x| x == p))
                .unwrap_or_else(|| "126".into());
            if f.len() >= 3 {
                f.insert(2, free.clone());
            }
            out.push(format!("m=video {}", f.join(" ")));
            out.push(format!("a=rtpmap:{free} VP8/90000"));
            continue;
        }
        out.push(line.to_string());
        if let Some(rest) = line.strip_prefix("a=fmtp:")
            && let Some(pt) = rest.split_whitespace().next()
        {
            out.push(format!("a=fmtp:{pt} x-google-max-bitrate=2500;x-google-min-bitrate=500"));
        }
    }
    out.join("\r\n") + "\r\n"
}

async fn call(State(inner): State<Arc<Inner>>, body: String) -> Response {
    inner.stats.calls.fetch_add(1, Ordering::SeqCst);
    let Some(offer) = api::unwrap(&body) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if offer.contains("m=audio") {
        inner.stats.offers_with_audio.fetch_add(1, Ordering::SeqCst);
    }
    let (from_tx, from_rx) = mpsc::channel(16);
    let (to_tx, mut to_rx) = mpsc::channel(16);
    let (stop_tx, stop_rx) = oneshot::channel();
    inner.stops.lock().expect("poisoned").push(stop_tx);
    let stats = Arc::clone(&inner.stats);
    tokio::spawn(async move {
        stats.live.fetch_add(1, Ordering::SeqCst);
        let _ = sender::sender(
            Side::Answerer,
            from_rx,
            to_tx,
            stop_rx,
            Duration::from_secs(30 * 60),
            None,
            Arc::new(Count(Arc::clone(&stats))),
        )
        .await;
        stats.live.fetch_sub(1, Ordering::SeqCst);
    });
    if from_tx.send(FromClient::Offer(offer)).await.is_err() {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    // The sender keeps the channel while it runs.
    tokio::spawn(async move {
        let _keep = from_tx;
        tokio::time::sleep(Duration::from_secs(30 * 60)).await;
    });
    let answer = loop {
        match tokio::time::timeout(Duration::from_secs(5), to_rx.recv()).await {
            Ok(Some(ToClient::Answer(a))) => break a,
            Ok(Some(_)) => {}
            _ => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    };
    tokio::spawn(async move { while to_rx.recv().await.is_some() {} });
    api::wrap("answer", &quirky(&answer)).into_response()
}
