//! Request/response types shared by every service. Handlers are plain
//! functions over these, so the same code runs in Lambda and in the local
//! axum server.

use bytes::Bytes;
use futures::stream::BoxStream;
use http::StatusCode;
use serde::Serialize;

use crate::error::ApiError;

/// Incoming request with a fully buffered body.
pub type Request = http::Request<Bytes>;

/// Outgoing response.
pub type Response = http::Response<Body>;

/// A response body: empty, fully buffered, or a byte stream (SSE).
pub enum Body {
    Empty,
    Full(Bytes),
    Stream(BoxStream<'static, Result<Bytes, std::io::Error>>),
}

impl Body {
    /// Buffered bytes, if this isn't a stream.
    pub fn as_bytes(&self) -> Option<&Bytes> {
        match self {
            Body::Full(b) => Some(b),
            _ => None,
        }
    }

    /// Collects any body into bytes (streams are drained).
    pub async fn collect(self) -> Result<Bytes, std::io::Error> {
        use futures::StreamExt;
        match self {
            Body::Empty => Ok(Bytes::new()),
            Body::Full(b) => Ok(b),
            Body::Stream(mut s) => {
                let mut out = Vec::new();
                while let Some(chunk) = s.next().await {
                    out.extend_from_slice(&chunk?);
                }
                Ok(out.into())
            }
        }
    }
}

impl std::fmt::Debug for Body {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Body::Empty => write!(f, "Body::Empty"),
            Body::Full(b) => write!(f, "Body::Full({} bytes)", b.len()),
            Body::Stream(_) => write!(f, "Body::Stream"),
        }
    }
}

/// `200` with a JSON body.
pub fn json<T: Serialize>(value: &T) -> Result<Response, ApiError> {
    json_status(StatusCode::OK, value)
}

/// JSON body with an explicit status.
pub fn json_status<T: Serialize>(status: StatusCode, value: &T) -> Result<Response, ApiError> {
    let bytes = serde_json::to_vec(value).map_err(ApiError::internal)?;
    http::Response::builder()
        .status(status)
        .header(http::header::CONTENT_TYPE, "application/json")
        .body(Body::Full(bytes.into()))
        .map_err(ApiError::internal)
}

/// An empty response with the given status (e.g. `204`).
pub fn empty(status: StatusCode) -> Result<Response, ApiError> {
    http::Response::builder()
        .status(status)
        .body(Body::Empty)
        .map_err(ApiError::internal)
}

/// A `text/event-stream` response from a stream of already-framed events.
pub fn sse(
    stream: BoxStream<'static, Result<Bytes, std::io::Error>>,
) -> Result<Response, ApiError> {
    http::Response::builder()
        .status(StatusCode::OK)
        .header(http::header::CONTENT_TYPE, "text/event-stream")
        .header(http::header::CACHE_CONTROL, "no-cache")
        .body(Body::Stream(stream))
        .map_err(ApiError::internal)
}

/// Frames one server-sent event.
pub fn sse_event<T: Serialize>(event: &str, data: &T) -> Bytes {
    let json = serde_json::to_string(data).unwrap_or_else(|_| "{}".to_string());
    Bytes::from(format!("event: {event}\ndata: {json}\n\n"))
}
