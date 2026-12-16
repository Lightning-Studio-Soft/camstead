//! A camera's live view through Ivideon's cloud: the live stream's
//! WebSocket ([`crate::api::live_url`]) sends JSON messages and binary
//! fMP4 (go2rtc's `pkg/ivideon`, MIT, read for the format; no code
//! copied):
//!
//! - `stream-init`: a track's init segment, base64 in `data`, its codecs
//!   in `codec_string`; one per stream (a track each, or all in one);
//! - `metadata`: nothing the hub needs;
//! - `fragment`: the next binary message is a `moof` + `mdat` fragment.
//!
//! The tracks of every init are read together (`camstead_cloudkeys::fmp4`);
//! a track whose id another init already has is left out, so the video
//! always plays and the sound comes in a track of its own id. Units come
//! out paced in real time from their stamps (Ivideon sends a fragment at a
//! time). One session per camera, shared by its viewers and recordings
//! (`camstead_cloudkeys::session`), opened only once the owner said yes and
//! someone watches; closing the WebSocket is the stream's end. Its address
//! carries a key: it's never logged.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine as _;
use camstead_cloudkeys::FeedError;
use camstead_cloudkeys::feed::Unit;
use camstead_cloudkeys::fmp4::{Fmp4Units, Init, parse_init};
use camstead_cloudkeys::session::MakerStream;
use futures::StreamExt;
use serde_json::Value;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::Message;
use tracing::debug;

use crate::api;
use crate::auth::{Account, Error};

/// How long the WebSocket may take to open and send its first fragment.
const OPEN_WAIT: Duration = Duration::from_secs(12);
/// Silence on the stream this long ends it.
const QUIET: Duration = Duration::from_secs(15);
/// Far behind its stamps (a slow fragment): from here, as it comes.
const MAX_LAG: Duration = Duration::from_secs(2);

/// What a failed call means for the live view.
pub fn feed_error(e: Error) -> FeedError {
    match e {
        Error::Refused | Error::Revoked => FeedError::Refused,
        Error::Offline(m) => FeedError::CloudDown(m),
        Error::Status(s) => FeedError::CloudDown(format!("Ivideon answered {s}")),
        e @ (Error::NotIvideon | Error::SecondStep) => FeedError::Unsupported(e.to_string()),
        Error::Other(m) => FeedError::Camera(m),
    }
}

/// One message of the stream.
#[derive(Debug, PartialEq)]
pub enum Said {
    /// A `stream-init`'s init segment.
    Init(Vec<u8>),
    /// A fragment follows.
    Fragment,
    /// `metadata`, or anything else.
    Other,
}

/// A text message of the stream.
pub fn said(text: &str) -> Said {
    let Ok(v) = serde_json::from_str::<Value>(text) else {
        return Said::Other;
    };
    match v["type"].as_str() {
        Some("stream-init") => {
            let data = v["data"].as_str().unwrap_or_default();
            let b64 = base64::engine::general_purpose::STANDARD;
            match b64
                .decode(data)
                .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(data))
            {
                Ok(d) if !d.is_empty() => Said::Init(d),
                _ => Said::Other,
            }
        }
        Some("fragment") => Said::Fragment,
        _ => Said::Other,
    }
}

/// Every init's tracks together; a track id seen already is left out.
pub fn merge(inits: &[Init]) -> Init {
    let mut out = Init::default();
    for i in inits {
        for t in &i.tracks {
            if out.tracks.iter().any(|o| o.id == t.id) {
                debug!(track = t.id, "Ivideon: a second track with the same id, left out");
                continue;
            }
            out.tracks.push(t.clone());
        }
    }
    out
}

/// A playing live stream; dropping it closes the WebSocket.
pub struct WsStream {
    rx: mpsc::Receiver<Result<Unit, FeedError>>,
    task: JoinHandle<()>,
    anchor: Option<(Instant, u64)>,
    label: String,
}

impl Drop for WsStream {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[async_trait]
impl MakerStream for WsStream {
    async fn next(&mut self) -> Result<Unit, FeedError> {
        let unit = match self.rx.recv().await {
            Some(r) => r?,
            None => return Err(FeedError::Camera("Ivideon's live stream ended".into())),
        };
        let ts = match &unit {
            Unit::Video { ts_ms, .. } | Unit::Audio { ts_ms, .. } => *ts_ms,
        };
        let now = Instant::now();
        let (at, from) = *self.anchor.get_or_insert((now, ts));
        let due = at + Duration::from_millis(ts.saturating_sub(from));
        if due > now {
            tokio::time::sleep_until(due).await;
        } else if now - due > MAX_LAG {
            self.anchor = Some((now, ts));
        }
        Ok(unit)
    }

    async fn end(self: Box<Self>) {
        self.task.abort();
        debug!(camera = %self.label, "Ivideon's live stream closed");
    }
}

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Reads messages until the first fragment: the parser, that fragment,
/// and the init segments as they came.
async fn first(ws: &mut Ws) -> Result<(Fmp4Units, Vec<u8>, Vec<Vec<u8>>), FeedError> {
    let mut inits = Vec::new();
    let mut raw = Vec::new();
    let mut fragment_next = false;
    loop {
        let m = match ws.next().await {
            Some(Ok(m)) => m,
            Some(Err(e)) => {
                return Err(FeedError::CloudDown(format!(
                    "Ivideon's live stream: {}",
                    camstead_cloudkeys_ws(&e)
                )));
            }
            None => return Err(FeedError::Camera("Ivideon's live stream closed before a picture".into())),
        };
        match m {
            Message::Text(t) => match said(t.as_str()) {
                Said::Init(d) => {
                    inits.push(parse_init(&d)?);
                    raw.push(d);
                }
                Said::Fragment => fragment_next = true,
                Said::Other => {}
            },
            Message::Binary(b) if fragment_next || !inits.is_empty() => {
                let init = merge(&inits);
                if init.video().is_none() {
                    return Err(FeedError::Unsupported("Ivideon sent no H.264 picture".into()));
                }
                return Ok((Fmp4Units::new(init), b.to_vec(), raw));
            }
            Message::Close(_) => return Err(FeedError::Camera("Ivideon closed the live stream".into())),
            _ => {}
        }
    }
}

/// A WebSocket's error in words that never show its address.
fn camstead_cloudkeys_ws(e: &tokio_tungstenite::tungstenite::Error) -> String {
    use tokio_tungstenite::tungstenite::Error as E;
    match e {
        E::Http(r) => format!("refused ({})", r.status()),
        E::Io(e) => e.kind().to_string(),
        E::ConnectionClosed | E::AlreadyClosed => "closed".into(),
        _ => "failed".into(),
    }
}

/// Starts `camera`'s live stream.
pub async fn start(account: Arc<Account>, camera: &str, label: String) -> Result<WsStream, FeedError> {
    let url = api::live_url(&account, camera).await.map_err(feed_error)?;
    let open = async {
        let (mut ws, _) = tokio_tungstenite::connect_async_tls_with_config(
            url.as_str(),
            None,
            false,
            camstead_core::tls::client_config().ok().map(tokio_tungstenite::Connector::Rustls),
        )
        .await
        .map_err(|e| FeedError::CloudDown(format!("Ivideon's live stream: {}", camstead_cloudkeys_ws(&e))))?;
        let (units, fragment, raw) = first(&mut ws).await?;
        Ok::<_, FeedError>((ws, units, fragment, raw))
    };
    let (ws, mut units, fragment, seen) = tokio::time::timeout(OPEN_WAIT, open)
        .await
        .map_err(|_| FeedError::Camera("Ivideon's live stream sent no picture in time".into()))??;
    let sound = units.init().audio().is_some();
    debug!(camera = %label, sound, "Ivideon's live stream opened");
    let (tx, rx) = mpsc::channel(512);
    let task = tokio::spawn(async move {
        let mut ws = ws;
        units.push(&fragment);
        loop {
            while let Some(u) = units.pop() {
                if tx.send(Ok(u)).await.is_err() {
                    let _ = ws.close(None).await;
                    return;
                }
            }
            let m = match tokio::time::timeout(QUIET, ws.next()).await {
                Err(_) => {
                    let _ = tx.send(Err(FeedError::Camera("Ivideon's live stream went quiet".into()))).await;
                    return;
                }
                Ok(Some(Ok(m))) => m,
                Ok(Some(Err(e))) => {
                    let _ = tx
                        .send(Err(FeedError::CloudDown(format!(
                            "Ivideon's live stream: {}",
                            camstead_cloudkeys_ws(&e)
                        ))))
                        .await;
                    return;
                }
                Ok(None) => {
                    let _ = tx.send(Err(FeedError::Camera("Ivideon closed the live stream".into()))).await;
                    return;
                }
            };
            match m {
                Message::Text(t) => match said(t.as_str()) {
                    // The same init again changes nothing; another one (the
                    // codec changed) ends the stream, and the session opens
                    // the next from its start.
                    Said::Init(d) if seen.contains(&d) => {}
                    Said::Init(_) => {
                        let _ = tx.send(Err(FeedError::Camera("Ivideon's stream changed".into()))).await;
                        return;
                    }
                    Said::Fragment | Said::Other => {}
                },
                Message::Binary(b) => units.push(&b),
                Message::Close(_) => {
                    let _ = tx.send(Err(FeedError::Camera("Ivideon closed the live stream".into()))).await;
                    return;
                }
                _ => {}
            }
        }
    });
    Ok(WsStream {
        rx,
        task,
        anchor: None,
        label,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_streams_messages() {
        assert_eq!(said(r#"{"type":"metadata","data":{}}"#), Said::Other);
        assert_eq!(said(r#"{"type":"fragment","track_id":1}"#), Said::Fragment);
        assert_eq!(
            said(r#"{"type":"stream-init","codec_string":"avc1.64001f","data":"AAAA"}"#),
            Said::Init(vec![0, 0, 0])
        );
        assert_eq!(said(r#"{"type":"stream-init","data":""}"#), Said::Other);
        assert_eq!(said("not json"), Said::Other);
    }
}
