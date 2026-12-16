//! A small framework-agnostic router. A service builds a `Router<S>` over its
//! own state; an `App` tries each mounted router in order. The Lambda
//! adapter and the local axum server both drive an `App`.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use async_trait::async_trait;
use http::{HeaderMap, Method, StatusCode};
use serde::de::DeserializeOwned;

use crate::body::{Request, Response};
use crate::error::{ApiError, ErrorCode};

/// Default request-body limit for JSON routes.
pub const DEFAULT_MAX_BODY: usize = 256 * 1024;

pub type HandlerFuture = Pin<Box<dyn Future<Output = Result<Response, ApiError>> + Send>>;
type HandlerFn<S> = Arc<dyn Fn(Ctx<S>) -> HandlerFuture + Send + Sync>;

/// What a handler receives: the request, path params and the service state.
pub struct Ctx<S> {
    pub req: Request,
    pub params: HashMap<String, String>,
    pub state: Arc<S>,
}

impl<S> Ctx<S> {
    pub fn headers(&self) -> &HeaderMap {
        self.req.headers()
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.req.headers().get(name).and_then(|v| v.to_str().ok())
    }

    /// A path parameter declared as `{name}` in the route.
    pub fn param(&self, name: &str) -> Result<&str, ApiError> {
        self.params
            .get(name)
            .map(String::as_str)
            .filter(|v| !v.is_empty())
            .ok_or_else(|| ApiError::bad_request(format!("Missing {name}")))
    }

    /// Parses the JSON body.
    pub fn json<T: DeserializeOwned>(&self) -> Result<T, ApiError> {
        parse_json(self.req.body())
    }

    /// Parses the query string (missing query = empty).
    pub fn query<T: DeserializeOwned>(&self) -> Result<T, ApiError> {
        let q = self.req.uri().query().unwrap_or("");
        serde_urlencoded::from_str(q)
            .map_err(|e| ApiError::bad_request(format!("Invalid query: {e}")))
    }

    /// The raw query string.
    pub fn raw_query(&self) -> &str {
        self.req.uri().query().unwrap_or("")
    }

    /// The caller's IP (set by the adapters), for rate limiting.
    pub fn source_ip(&self) -> &str {
        self.header(SOURCE_IP_HEADER).unwrap_or("unknown")
    }

    /// [`Self::source_ip`] as one subscriber: an IPv4 address, or an IPv6
    /// /64 (what a single line gets, so its addresses count as one).
    pub fn source_net(&self) -> String {
        source_net(self.source_ip())
    }

    /// The bearer token, if an `Authorization: Bearer …` header is present.
    pub fn bearer(&self) -> Option<&str> {
        bearer_token(self.req.headers())
    }

    /// The caller's language from `Accept-Language`, resolved to a supported
    /// locale (English when absent or unsupported).
    pub fn locale(&self) -> &'static str {
        crate::locale::negotiate(self.header("accept-language"))
    }
}

/// Header the adapters use to pass the client IP.
pub const SOURCE_IP_HEADER: &str = "x-camstead-source-ip";

/// An IPv6 address as its /64 (`2001:db8:1:2::/64`), an IPv4-mapped one as
/// IPv4; anything else as it is.
pub fn source_net(ip: &str) -> String {
    match ip.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V6(v6)) => match v6.to_ipv4_mapped() {
            Some(v4) => v4.to_string(),
            None => {
                let s = v6.segments();
                let net = std::net::Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0);
                format!("{net}/64")
            }
        },
        _ => ip.to_string(),
    }
}

pub fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(http::header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    if scheme.eq_ignore_ascii_case("bearer") && !token.trim().is_empty() {
        Some(token.trim())
    } else {
        None
    }
}

/// Parses JSON, mapping serde errors to `400 bad_request`.
pub fn parse_json<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, ApiError> {
    if bytes.is_empty() {
        return Err(ApiError::bad_request("Empty body"));
    }
    serde_json::from_slice(bytes).map_err(|e| ApiError::bad_request(format!("Invalid JSON: {e}")))
}

enum Segment {
    Literal(String),
    Param(String),
}

struct Route<S> {
    method: Method,
    pattern: String,
    segments: Vec<Segment>,
    max_body: usize,
    handler: HandlerFn<S>,
}

/// Routes for one service.
pub struct Router<S> {
    state: Arc<S>,
    routes: Vec<Route<S>>,
}

impl<S: Send + Sync + 'static> Router<S> {
    pub fn new(state: Arc<S>) -> Self {
        Self {
            state,
            routes: Vec::new(),
        }
    }

    pub fn state(&self) -> &Arc<S> {
        &self.state
    }

    /// Adds a route. `path` uses `{param}` segments, e.g. `/v1/devices/{deviceId}`.
    pub fn route<F, Fut>(mut self, method: Method, path: &str, handler: F) -> Self
    where
        F: Fn(Ctx<S>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Response, ApiError>> + Send + 'static,
    {
        let segments = split(path)
            .map(|s| {
                if s.starts_with('{') && s.ends_with('}') {
                    Segment::Param(s[1..s.len() - 1].to_string())
                } else {
                    Segment::Literal(s.to_string())
                }
            })
            .collect();
        let handler: HandlerFn<S> = Arc::new(move |ctx| Box::pin(handler(ctx)));
        self.routes.push(Route {
            method,
            pattern: path.to_string(),
            segments,
            max_body: DEFAULT_MAX_BODY,
            handler,
        });
        self
    }

    /// Overrides the body limit of the most recently added route.
    pub fn limit(mut self, max_body: usize) -> Self {
        if let Some(last) = self.routes.last_mut() {
            last.max_body = max_body;
        }
        self
    }

    pub fn get<F, Fut>(self, path: &str, handler: F) -> Self
    where
        F: Fn(Ctx<S>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Response, ApiError>> + Send + 'static,
    {
        self.route(Method::GET, path, handler)
    }

    pub fn post<F, Fut>(self, path: &str, handler: F) -> Self
    where
        F: Fn(Ctx<S>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Response, ApiError>> + Send + 'static,
    {
        self.route(Method::POST, path, handler)
    }

    pub fn put<F, Fut>(self, path: &str, handler: F) -> Self
    where
        F: Fn(Ctx<S>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Response, ApiError>> + Send + 'static,
    {
        self.route(Method::PUT, path, handler)
    }

    pub fn patch<F, Fut>(self, path: &str, handler: F) -> Self
    where
        F: Fn(Ctx<S>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Response, ApiError>> + Send + 'static,
    {
        self.route(Method::PATCH, path, handler)
    }

    pub fn delete<F, Fut>(self, path: &str, handler: F) -> Self
    where
        F: Fn(Ctx<S>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Response, ApiError>> + Send + 'static,
    {
        self.route(Method::DELETE, path, handler)
    }

    /// Wraps the router as a type-erased service for an `App`.
    pub fn into_service(self) -> Arc<dyn Dispatch> {
        Arc::new(self)
    }
}

fn split(path: &str) -> impl Iterator<Item = &str> {
    path.trim_matches('/').split('/').filter(|s| !s.is_empty())
}

fn match_route<S>(route: &Route<S>, parts: &[&str]) -> Option<HashMap<String, String>> {
    if route.segments.len() != parts.len() {
        return None;
    }
    let mut params = HashMap::new();
    for (seg, part) in route.segments.iter().zip(parts) {
        match seg {
            Segment::Literal(lit) if lit == part => {}
            Segment::Literal(_) => return None,
            Segment::Param(name) => {
                let decoded = percent_encoding::percent_decode_str(part)
                    .decode_utf8_lossy()
                    .to_string();
                params.insert(name.clone(), decoded);
            }
        }
    }
    Some(params)
}

/// Outcome of offering a request to one service.
pub enum Dispatched {
    /// A route matched and produced a response.
    Handled(Response),
    /// The path matched but not the method.
    WrongMethod(Request),
    /// No route matched; the request is handed back.
    NotMine(Request),
}

/// A mounted service (a `Router<S>` with its state erased).
#[async_trait]
pub trait Dispatch: Send + Sync {
    async fn dispatch(&self, req: Request) -> Dispatched;
}

#[async_trait]
impl<S: Send + Sync + 'static> Dispatch for Router<S> {
    async fn dispatch(&self, req: Request) -> Dispatched {
        let path = req.uri().path().to_string();
        let parts: Vec<&str> = split(&path).collect();
        let mut path_matched = false;
        for route in &self.routes {
            let Some(params) = match_route(route, &parts) else {
                continue;
            };
            // HEAD is served by GET routes.
            if route.method != req.method()
                && !(route.method == Method::GET && req.method() == Method::HEAD)
            {
                path_matched = true;
                continue;
            }
            if req.body().len() > route.max_body {
                return Dispatched::Handled(
                    ApiError::new(ErrorCode::PayloadTooLarge).into_response(),
                );
            }
            let method = req.method().clone();
            let ctx = Ctx {
                req,
                params,
                state: self.state.clone(),
            };
            let response = match (route.handler)(ctx).await {
                Ok(resp) => resp,
                Err(err) => {
                    if err.status().is_server_error() {
                        tracing::error!(%method, path = %route.pattern, code = err.code.as_str(), "request failed");
                    } else {
                        tracing::info!(%method, path = %route.pattern, code = err.code.as_str(), status = err.status().as_u16(), "request refused");
                    }
                    err.into_response()
                }
            };
            return Dispatched::Handled(response);
        }
        if path_matched {
            Dispatched::WrongMethod(req)
        } else {
            Dispatched::NotMine(req)
        }
    }
}

/// A set of mounted services. `handle` never fails: unknown paths are 404.
#[derive(Clone, Default)]
pub struct App {
    services: Vec<Arc<dyn Dispatch>>,
}

impl App {
    pub fn new() -> Self {
        Self::default()
    }

    /// Mounts a service. Order matters only for overlapping paths.
    pub fn mount(mut self, service: Arc<dyn Dispatch>) -> Self {
        self.services.push(service);
        self
    }

    pub async fn handle(&self, mut req: Request) -> Response {
        let req_path = req.uri().path().to_string();
        let mut wrong_method = false;
        let mut resp = None;
        for service in &self.services {
            match service.dispatch(req).await {
                Dispatched::Handled(r) => {
                    resp = Some(r);
                    break;
                }
                Dispatched::WrongMethod(r) => {
                    wrong_method = true;
                    req = r;
                }
                Dispatched::NotMine(r) => req = r,
            }
        }
        let mut resp = resp.unwrap_or_else(|| {
            if wrong_method {
                ApiError::new(ErrorCode::MethodNotAllowed).into_response()
            } else {
                ApiError::not_found().into_response()
            }
        });
        let headers = resp.headers_mut();
        headers
            .entry(http::header::X_CONTENT_TYPE_OPTIONS)
            .or_insert_with(|| http::HeaderValue::from_static("nosniff"));
        headers
            .entry(http::header::STRICT_TRANSPORT_SECURITY)
            .or_insert_with(|| {
                http::HeaderValue::from_static("max-age=63072000; includeSubDomains")
            });
        if req_path.starts_with("/v1/auth/") || req_path == "/v1/me/export" {
            headers
                .entry(http::header::CACHE_CONTROL)
                .or_insert_with(|| http::HeaderValue::from_static("no-store"));
        }
        resp
    }
}

/// Convenience: `204 No Content`.
pub fn no_content() -> Result<Response, ApiError> {
    crate::body::empty(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::{Body, json};
    use bytes::Bytes;

    struct State;

    fn app() -> App {
        let router = Router::new(Arc::new(State))
            .get("/v1/items/{id}", |ctx: Ctx<State>| async move {
                let id = ctx.param("id")?.to_string();
                json(&serde_json::json!({ "id": id }))
            })
            .post("/v1/items", |_ctx: Ctx<State>| async move {
                json(&serde_json::json!({}))
            })
            .limit(4);
        App::new().mount(router.into_service())
    }

    fn req(method: Method, path: &str, body: &'static [u8]) -> Request {
        http::Request::builder()
            .method(method)
            .uri(path)
            .body(Bytes::from_static(body))
            .unwrap()
    }

    async fn body_json(resp: Response) -> serde_json::Value {
        let bytes = resp.into_body().collect().await.unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    #[tokio::test]
    async fn matches_params_and_decodes_them() {
        let resp = app()
            .handle(req(Method::GET, "/v1/items/a%20b?x=1", b""))
            .await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(body_json(resp).await["id"], "a b");
    }

    #[tokio::test]
    async fn unknown_path_is_404_and_wrong_method_is_405() {
        let resp = app().handle(req(Method::GET, "/v1/nope", b"")).await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
        assert_eq!(body_json(resp).await["error"]["code"], "not_found");
        let resp = app().handle(req(Method::DELETE, "/v1/items/1", b"")).await;
        assert_eq!(resp.status(), StatusCode::METHOD_NOT_ALLOWED);
    }

    #[tokio::test]
    async fn body_limit_is_enforced_per_route() {
        let resp = app().handle(req(Method::POST, "/v1/items", b"12345")).await;
        assert_eq!(resp.status(), StatusCode::PAYLOAD_TOO_LARGE);
        let resp = app().handle(req(Method::POST, "/v1/items", b"{}")).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(matches!(resp.body(), Body::Full(_)));
    }

    #[test]
    fn bearer_parsing() {
        let mut h = HeaderMap::new();
        h.insert(http::header::AUTHORIZATION, "Bearer abc".parse().unwrap());
        assert_eq!(bearer_token(&h), Some("abc"));
        h.insert(http::header::AUTHORIZATION, "Basic abc".parse().unwrap());
        assert_eq!(bearer_token(&h), None);
    }

    #[tokio::test]
    async fn sets_security_headers_and_no_store_on_auth_and_export() {
        let router = Router::new(Arc::new(State))
            .get("/v1/auth/sessions", |_ctx: Ctx<State>| async move {
                json(&serde_json::json!({}))
            })
            .get("/v1/items/{id}", |_ctx: Ctx<State>| async move {
                json(&serde_json::json!({}))
            });
        let app = App::new().mount(router.into_service());
        let auth_resp = app.handle(req(Method::GET, "/v1/auth/sessions", b"")).await;
        assert_eq!(auth_resp.headers()["x-content-type-options"], "nosniff");
        assert!(
            auth_resp
                .headers()
                .contains_key("strict-transport-security")
        );
        assert_eq!(auth_resp.headers()["cache-control"], "no-store");

        let item_resp = app.handle(req(Method::GET, "/v1/items/1", b"")).await;
        assert_eq!(item_resp.headers()["x-content-type-options"], "nosniff");
        assert!(!item_resp.headers().contains_key("cache-control"));
    }
}
