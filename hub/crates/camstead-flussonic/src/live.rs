//! One MSE-LD session (go2rtc's `flussonic` source, MIT, rewritten; the
//! messages as flussonic-mse-player reads them, MIT): a WebSocket to
//! `/<stream>/mse_ld?tracks=v1a1`, a first JSON message naming the tracks,
//! each with its init segment (`payload`, base64), then `resume`, then
//! binary messages, each an fMP4 fragment (`moof` + `mdat`) of one track,
//! and JSON events (`stream_unavailable`, a new init segment when the
//! stream starts again).
//!
//! The tracks' ids are the message's, which its fragments' `tfhd` carry.
//! Video H.264 or H.265, sound AAC (other sound is left out).

use std::time::Duration;

use async_trait::async_trait;
use base64::Engine as _;
use camstead_cloudkeys::fmp4::{Fmp4Units, Init, TrackKind, parse_init};
use camstead_cloudkeys::{AudioCodec, FeedError, Unit, UnitSource};
use futures::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{self, Message};
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream};
use tracing::debug;

use crate::api::{Server, path_of};

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// How long the server may send nothing.
pub const QUIET: Duration = Duration::from_secs(10);

/// The tracks a first message names, merged into one init.
pub fn tracks(init: &Value) -> Result<Init, FeedError> {
    let mut out = Init::default();
    for t in init["tracks"].as_array().into_iter().flatten() {
        let (Some(id), Some(content), Some(payload)) = (
            t["id"].as_u64().and_then(|i| u32::try_from(i).ok()),
            t["content"].as_str(),
            t["payload"].as_str(),
        ) else {
            continue;
        };
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(payload) else {
            continue;
        };
        let Ok(parsed) = parse_init(&bytes) else { continue };
        let want_video = content == "video";
        let found = parsed.tracks.into_iter().find(|tr| match &tr.kind {
            TrackKind::Video { .. } => want_video,
            TrackKind::Audio(f) => !want_video && f.codec == AudioCodec::Aac,
        });
        if let Some(mut tr) = found {
            // The fragments name the message's id.
            tr.id = id;
            if !out.tracks.iter().any(|o| o.id == id) {
                out.tracks.push(tr);
            }
        }
    }
    if out.video().is_none() {
        return Err(FeedError::Unsupported(
            "this Flussonic stream has no H.264 or H.265 video over MSE-LD".into(),
        ));
    }
    Ok(out)
}

/// A stream, playing.
pub struct Live {
    ws: Ws,
    units: Fmp4Units,
}

impl std::fmt::Debug for Live {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Live").finish_non_exhaustive()
    }
}

fn ws_error(e: &tungstenite::Error) -> String {
    e.to_string().lines().next().unwrap_or_default().to_string()
}

/// Opens `name`'s MSE-LD with the server's login (sent as Basic: playback
/// without an authorization backend takes no login; one that has it sees
/// the same header).
pub async fn open(server: &Server, name: &str) -> Result<Live, FeedError> {
    let url = format!("{}/{}/mse_ld?tracks=v1a1", server.endpoint().ws_base(), path_of(name));
    let mut req = url
        .as_str()
        .into_client_request()
        .map_err(|e| FeedError::Camera(format!("the stream's address: {e}")))?;
    let auth = tungstenite::http::HeaderValue::from_str(server.authorization()).map_err(|_| FeedError::Camera("the login".into()))?;
    req.headers_mut().insert("authorization", auth);
    let connector = url.starts_with("wss://").then(|| Connector::Rustls(server.tls()));
    let open = tokio_tungstenite::connect_async_tls_with_config(req, None, false, connector);
    let mut ws = match tokio::time::timeout(server.timing().request, open).await {
        Err(_) => return Err(FeedError::Camera("Flussonic didn't open the stream in time".into())),
        Ok(Ok((ws, _))) => ws,
        Ok(Err(tungstenite::Error::Http(resp))) => {
            return Err(match resp.status().as_u16() {
                401 | 403 => FeedError::Camera("Flussonic wants a playback token for this stream".into()),
                404 => FeedError::Camera("Flussonic has no such stream (or MSE-LD is off for it)".into()),
                s => FeedError::Camera(format!("Flussonic answered {s}")),
            });
        }
        Ok(Err(e)) => return Err(FeedError::Camera(format!("the stream's WebSocket: {}", ws_error(&e)))),
    };
    // The first message names the tracks.
    let init = loop {
        let m = tokio::time::timeout(QUIET, ws.next())
            .await
            .map_err(|_| FeedError::Camera("Flussonic sent no tracks".into()))?;
        match m {
            Some(Ok(Message::Text(t))) => {
                let v: Value = serde_json::from_str(&t).map_err(|_| FeedError::Camera("Flussonic's first message isn't JSON".into()))?;
                if v["tracks"].is_array() {
                    break tracks(&v)?;
                }
                if v["event"] == "stream_unavailable" {
                    return Err(FeedError::Camera("Flussonic says the stream is unavailable".into()));
                }
            }
            Some(Ok(_)) => {}
            Some(Err(e)) => return Err(FeedError::Camera(format!("the stream's WebSocket: {}", ws_error(&e)))),
            None => return Err(FeedError::Camera("Flussonic closed the stream".into())),
        }
    };
    ws.send(Message::text("resume"))
        .await
        .map_err(|e| FeedError::Camera(format!("the stream's WebSocket: {}", ws_error(&e))))?;
    debug!(stream = %name, tracks = init.tracks.len(), "Flussonic MSE-LD open");
    Ok(Live {
        ws,
        units: Fmp4Units::new(init),
    })
}

impl Live {
    pub fn init(&self) -> &Init {
        self.units.init()
    }

    pub async fn next_unit(&mut self) -> Result<Unit, FeedError> {
        loop {
            if let Some(u) = self.units.pop() {
                return Ok(u);
            }
            let m = tokio::time::timeout(QUIET, self.ws.next())
                .await
                .map_err(|_| FeedError::Camera(format!("Flussonic sent nothing for {} s", QUIET.as_secs())))?;
            match m {
                Some(Ok(Message::Binary(b))) => self.units.push(&b),
                Some(Ok(Message::Text(t))) => {
                    let v: Value = serde_json::from_str(&t).unwrap_or(Value::Null);
                    // The stream started again with new tracks: the hub
                    // connects again and reads them.
                    if v["tracks"].is_array() {
                        return Err(FeedError::Camera("the stream started again".into()));
                    }
                    if v["event"] == "stream_unavailable" {
                        return Err(FeedError::Camera("Flussonic says the stream is unavailable".into()));
                    }
                }
                Some(Ok(Message::Close(_))) | None => return Err(FeedError::Camera("Flussonic closed the stream".into())),
                Some(Ok(_)) => {}
                Some(Err(e)) => return Err(FeedError::Camera(format!("the stream's WebSocket: {}", ws_error(&e)))),
            }
        }
    }
}

#[async_trait]
impl UnitSource for Live {
    async fn next(&mut self) -> Result<Unit, FeedError> {
        self.next_unit().await
    }
}
