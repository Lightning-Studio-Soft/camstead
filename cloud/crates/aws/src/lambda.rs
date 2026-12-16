//! Runs an [`App`] behind API Gateway HTTP API (payload v2) on Lambda.

use std::sync::Arc;

use bytes::Bytes;
use lambda_http::RequestExt as _;
use lambda_http::request::RequestContext;

use camstead_platform::body::{Body, Request};
use camstead_platform::router::{App, SOURCE_IP_HEADER};

/// Serves `app` until the Lambda runtime shuts down.
pub async fn run(app: App) -> Result<(), lambda_http::Error> {
    let app = Arc::new(app);
    lambda_http::run(lambda_http::service_fn(move |req: lambda_http::Request| {
        let app = app.clone();
        async move { Ok::<_, lambda_http::Error>(handle(&app, req).await) }
    }))
    .await
}

fn source_ip(req: &lambda_http::Request) -> Option<String> {
    match req.request_context_ref()? {
        RequestContext::ApiGatewayV2(ctx) => ctx.http.source_ip.clone(),
        #[allow(unreachable_patterns)]
        _ => None,
    }
}

/// Converts one Lambda HTTP event and runs it through `app`.
pub async fn handle(
    app: &App,
    req: lambda_http::Request,
) -> lambda_http::Response<lambda_http::Body> {
    let ip = source_ip(&req);
    let (mut parts, body) = req.into_parts();
    let bytes = match body {
        lambda_http::Body::Empty => Bytes::new(),
        lambda_http::Body::Text(s) => Bytes::from(s),
        lambda_http::Body::Binary(b) => Bytes::from(b),
        #[allow(unreachable_patterns)]
        _ => Bytes::new(),
    };
    parts.headers.remove(SOURCE_IP_HEADER);
    if let Some(ip) = ip.and_then(|ip| http::HeaderValue::from_str(&ip).ok()) {
        parts.headers.insert(SOURCE_IP_HEADER, ip);
    }
    let response = app.handle(Request::from_parts(parts, bytes)).await;
    into_lambda_response(response).await
}

async fn into_lambda_response(
    resp: camstead_platform::body::Response,
) -> lambda_http::Response<lambda_http::Body> {
    let (parts, body) = resp.into_parts();
    let textual = parts
        .headers
        .get(http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.starts_with("application/json") || ct.starts_with("text/"));
    let body = match body {
        Body::Empty => lambda_http::Body::Empty,
        other => match other.collect().await {
            Ok(bytes) if textual => match String::from_utf8(bytes.to_vec()) {
                Ok(s) => lambda_http::Body::Text(s),
                Err(e) => lambda_http::Body::Binary(e.into_bytes()),
            },
            Ok(bytes) => lambda_http::Body::Binary(bytes.to_vec()),
            Err(e) => {
                tracing::error!(error = %e, "stream failed");
                lambda_http::Body::Empty
            }
        },
    };
    lambda_http::Response::from_parts(parts, body)
}
