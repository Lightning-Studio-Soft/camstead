//! The hub console on loopback HTTP (`--dev-http 127.0.0.1:8181`): cameras,
//! live video with time to first frame, snapshots, simulated detections and
//! privacy mode, themed with the app's themes. No auth, so it refuses to bind
//! anywhere but loopback. The page lives in `web/` (`make web-assets` copies
//! the app's themes and fonts there).

use axum::extract::{Path, Query, State};
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use camstead_core::api::{Camera, CameraList, Hub, LiveOffer, PrivacyRequest, StreamId};
use serde::Deserialize;

use crate::api::open_live_for;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// The device id dev-page live sessions are recorded under.
pub const DEV_DEVICE: &str = "dev-page";

macro_rules! web {
    ($path:literal) => {
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/web/", $path)).as_slice()
    };
}

const INDEX: &[u8] = web!("index.html");
const CSS: &[u8] = web!("console.css");
const JS: &[u8] = web!("console.js");

/// The app's theme files (`app/assets/themes`), served as they are.
const THEMES: &[(&str, &[u8])] = &[
    ("index.json", web!("themes/index.json")),
    ("arctic.json", web!("themes/arctic.json")),
    ("ember.json", web!("themes/ember.json")),
    ("forest.json", web!("themes/forest.json")),
    ("graphite.json", web!("themes/graphite.json")),
    ("high_contrast.json", web!("themes/high_contrast.json")),
    ("high_contrast_dark.json", web!("themes/high_contrast_dark.json")),
    ("lagoon.json", web!("themes/lagoon.json")),
    ("lagoon_night.json", web!("themes/lagoon_night.json")),
    ("midnight.json", web!("themes/midnight.json")),
    ("mono.json", web!("themes/mono.json")),
    ("neon.json", web!("themes/neon.json")),
    ("ocean.json", web!("themes/ocean.json")),
    ("paper.json", web!("themes/paper.json")),
    ("rose.json", web!("themes/rose.json")),
    ("sand.json", web!("themes/sand.json")),
    ("sunrise.json", web!("themes/sunrise.json")),
];

/// The app's fonts (`app/assets/fonts`, SIL OFL; licences beside them in `web/fonts`).
const FONTS: &[(&str, &[u8])] = &[
    ("Inter-VariableFont_opsz,wght.ttf", web!("fonts/Inter-VariableFont_opsz,wght.ttf")),
    ("Manrope-VariableFont_wght.ttf", web!("fonts/Manrope-VariableFont_wght.ttf")),
    (
        "PlusJakartaSans-VariableFont_wght.ttf",
        web!("fonts/PlusJakartaSans-VariableFont_wght.ttf"),
    ),
    (
        "SpaceGrotesk-VariableFont_wght.ttf",
        web!("fonts/SpaceGrotesk-VariableFont_wght.ttf"),
    ),
];

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(|| async { asset(INDEX, "text/html; charset=utf-8", false) }))
        .route("/console.css", get(|| async { asset(CSS, "text/css; charset=utf-8", false) }))
        .route("/console.js", get(|| async { asset(JS, "text/javascript; charset=utf-8", false) }))
        .route("/dev/themes/{file}", get(theme))
        .route("/dev/fonts/{file}", get(font))
        .route("/dev/hub", get(hub))
        .route("/dev/cameras", get(cameras))
        .route("/dev/cameras/{id}/snapshot", get(snapshot))
        .route("/dev/cameras/{id}/privacy", post(privacy))
        .route("/dev/cameras/{id}/ptz", get(ptz_position))
        .route("/dev/cameras/{id}/wifi", get(wifi_signal))
        .route("/dev/cameras/{id}/settings/{section}", get(settings))
        .route("/dev/cameras/{id}/simulate/{kind}", post(simulate))
        .route("/dev/live/{id}/{stream}", post(live))
        .route("/dev/live/{session}", delete(close_live))
        .route("/dev/report", post(report))
        .layer(axum::middleware::from_fn(loopback_only))
        .with_state(state)
}

/// Refuses DNS-rebinding (`Host: evil.example:8181`) and cross-site browser
/// requests (`Origin` or `Sec-Fetch-Site`) while allowing the console itself,
/// `curl` and in-process `oneshot` tests.
async fn loopback_only(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    if !allowed_headers(req.headers()) {
        return StatusCode::FORBIDDEN.into_response();
    }
    next.run(req).await
}

fn allowed_headers(headers: &axum::http::HeaderMap) -> bool {
    if let Some(raw) = headers.get(header::HOST) {
        let Ok(host) = raw.to_str() else { return false };
        if !is_loopback_authority(host) {
            return false;
        }
    }
    if let Some(raw) = headers.get("sec-fetch-site") {
        let Ok(site) = raw.to_str() else { return false };
        if !matches!(site, "same-origin" | "none") {
            return false;
        }
    }
    if let Some(raw) = headers.get(header::ORIGIN) {
        let Ok(origin) = raw.to_str() else { return false };
        let Ok(url) = url::Url::parse(origin) else { return false };
        if url.scheme() != "http" {
            return false;
        }
        let Some(host) = url.host_str() else { return false };
        if !is_loopback_host(host) {
            return false;
        }
    }
    true
}

fn is_loopback_authority(authority: &str) -> bool {
    let host = match authority.strip_prefix('[') {
        Some(v6) => {
            let Some((h, rest)) = v6.split_once(']') else { return false };
            if !rest.is_empty()
                && !rest
                    .strip_prefix(':')
                    .is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
            {
                return false;
            }
            h
        }
        None => match authority.rsplit_once(':') {
            Some((h, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => h,
            Some(_) => return false,
            None => authority,
        },
    };
    is_loopback_host(host)
}

fn is_loopback_host(host: &str) -> bool {
    let h = host.trim_start_matches('[').trim_end_matches(']').trim_end_matches('.');
    h.eq_ignore_ascii_case("localhost") || h == "127.0.0.1" || h == "::1"
}

fn asset(body: &'static [u8], content_type: &'static str, immutable: bool) -> Response {
    let cache = if immutable {
        "public, max-age=604800, immutable"
    } else {
        "no-cache"
    };
    (
        [
            (header::CONTENT_TYPE, HeaderValue::from_static(content_type)),
            (header::CACHE_CONTROL, HeaderValue::from_static(cache)),
        ],
        body,
    )
        .into_response()
}

fn lookup(files: &'static [(&str, &[u8])], name: &str) -> Option<&'static [u8]> {
    files.iter().find(|(n, _)| *n == name).map(|(_, body)| *body)
}

async fn theme(Path(file): Path<String>) -> Response {
    match lookup(THEMES, &file) {
        Some(body) => asset(body, "application/json", false),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn font(Path(file): Path<String>) -> Response {
    match lookup(FONTS, &file) {
        Some(body) => asset(body, "font/ttf", true),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn hub(State(s): State<AppState>) -> Json<Hub> {
    Json(s.hub())
}

async fn cameras(State(s): State<AppState>) -> Json<CameraList> {
    Json(CameraList { cameras: s.cameras.list() })
}

#[derive(Deserialize)]
struct SnapshotQuery {
    stream: Option<String>,
}

/// `?stream=sub` is a small one for cards; the default is the full frame.
async fn snapshot(State(s): State<AppState>, Path(id): Path<String>, Query(q): Query<SnapshotQuery>) -> ApiResult<Response> {
    let stream = if q.stream.as_deref() == Some("sub") {
        StreamId::Sub
    } else {
        StreamId::Main
    };
    let jpeg = s.cameras.snapshot(&id, stream).await?;
    let mut resp = jpeg.into_response();
    resp.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg"));
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(resp)
}

async fn privacy(State(s): State<AppState>, Path(id): Path<String>, Json(req): Json<PrivacyRequest>) -> ApiResult<Json<Camera>> {
    tracing::info!(on = req.on, "privacy mode from the dev page");
    Ok(Json(s.cameras.set_privacy(&id, req.on).await?))
}

/// `GET /dev/cameras/{id}/wifi`: the camera's Wi-Fi signal (video QA).
async fn wifi_signal(State(s): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<serde_json::Value>> {
    Ok(Json(serde_json::json!({ "signal": s.cameras.wifi_signal(&id).await? })))
}

/// `GET /dev/cameras/{id}/settings/{section}`: what the owner's settings screen
/// shows (QA without an owner device).
async fn settings(
    State(s): State<AppState>,
    Path((id, section)): Path<(String, String)>,
) -> ApiResult<Json<camstead_core::settings::CameraSettings>> {
    Ok(Json(s.cameras.settings(&id, &section).await?))
}

/// `GET /dev/cameras/{id}/ptz`: the pan and tilt motor positions (PTZ QA).
async fn ptz_position(State(s): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<serde_json::Value>> {
    let position = s.cameras.ptz_position(&id).await?;
    Ok(Json(
        serde_json::json!({ "pan": position.map(|p| p.0), "tilt": position.map(|p| p.1) }),
    ))
}

#[derive(Deserialize)]
struct SimulateQuery {
    /// How long the detection lasts (default 6 s); a doorbell press is short
    /// (`/simulate/visitor?seconds=1`).
    seconds: Option<u64>,
}

/// `POST /dev/cameras/{id}/simulate/person` — a fake 6 s detection through the real event path.
/// A JPEG body stands in for the camera's snapshot (QA frames with no real home).
async fn simulate(
    State(s): State<AppState>,
    Path((id, kind)): Path<(String, String)>,
    Query(q): Query<SimulateQuery>,
    body: axum::body::Bytes,
) -> ApiResult<StatusCode> {
    let kind = camstead_core::api::Detection::parse(&kind).ok_or_else(|| ApiError::bad_request("unknown kind"))?;
    let picture = match body.len() {
        0 => None,
        _ if body.starts_with(&[0xff, 0xd8]) => Some(body),
        _ => return Err(ApiError::bad_request("the picture is a JPEG")),
    };
    let seconds = q.seconds.unwrap_or(6);
    if !(1..=60).contains(&seconds) {
        return Err(ApiError::bad_request("seconds: 1 to 60"));
    }
    s.cameras.simulate(&id, kind, seconds, picture)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn report(body: String) -> StatusCode {
    tracing::info!(report = %body.chars().take(500).collect::<String>(), "dev report");
    StatusCode::NO_CONTENT
}

/// The SDP answer; the session id comes back in `x-camstead-session` so the
/// page can close it.
async fn live(State(s): State<AppState>, Path((id, stream)): Path<(String, String)>, sdp: String) -> ApiResult<Response> {
    let stream = if stream == "main" { StreamId::Main } else { StreamId::Sub };
    let answer = open_live_for(&s, DEV_DEVICE, &id, LiveOffer { stream, sdp }).await?;
    let mut resp = answer.sdp.into_response();
    if let Ok(session) = HeaderValue::from_str(&answer.session_id) {
        resp.headers_mut().insert(HeaderName::from_static("x-camstead-session"), session);
    }
    Ok(resp)
}

async fn close_live(State(s): State<AppState>, Path(session): Path<String>) -> ApiResult<StatusCode> {
    let ours = s
        .live
        .lock()
        .expect("poisoned")
        .get(&session)
        .is_some_and(|l| l.device_id == DEV_DEVICE);
    if !ours {
        return Err(ApiError::not_found("live session"));
    }
    s.live.lock().expect("poisoned").remove(&session);
    s.talk.stop(&session).await;
    s.engine.close_viewer(&session).await;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    use super::*;

    /// The app's assets: `CAMSTEAD_APP_ASSETS`, or `app/assets` next to the
    /// hub (the monorepo). `None` where there is no app (the public repo, or
    /// a hub-only checkout): the copies here are then the reference.
    fn app_assets(dir: &str) -> Option<PathBuf> {
        let root = std::env::var_os("CAMSTEAD_APP_ASSETS")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../app/assets"));
        let path = root.join(dir);
        if path.is_dir() {
            Some(path)
        } else {
            eprintln!("no app assets at {}: skipped", path.display());
            None
        }
    }

    /// The console's themes and fonts are the app's, byte for byte: after
    /// `make themes` in app/, run `make web-assets` in hub/.
    #[test]
    fn themes_and_fonts_match_the_app() {
        for (dir, embedded, ext) in [("themes", THEMES, "json"), ("fonts", FONTS, "ttf")] {
            let Some(app_dir) = app_assets(dir) else { continue };
            let app: BTreeSet<String> = std::fs::read_dir(&app_dir)
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .filter(|n| n.ends_with(ext))
                .collect();
            let ours: BTreeSet<String> = embedded.iter().map(|(n, _)| n.to_string()).collect();
            assert_eq!(ours, app, "{dir}: run `make web-assets` and list new files in dev.rs");
            for (name, body) in embedded {
                let original = std::fs::read(app_dir.join(name)).unwrap();
                assert!(original == *body, "{dir}/{name} differs from the app's: run `make web-assets`");
            }
        }
    }

    /// `make demo`'s pictures (examples/demo) are the app's demo
    /// illustrations, byte for byte.
    #[test]
    fn demo_pictures_match_the_app() {
        let ours = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/demo");
        let Some(app_dir) = app_assets("demo") else { return };
        for entry in std::fs::read_dir(&ours).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap();
            let original = std::fs::read(app_dir.join(name)).unwrap_or_default();
            assert!(
                original == std::fs::read(&path).unwrap(),
                "{name:?} differs from the app's: run `make web-assets`"
            );
        }
    }

    #[test]
    fn every_listed_theme_is_embedded() {
        let index: serde_json::Value = serde_json::from_slice(lookup(THEMES, "index.json").unwrap()).unwrap();
        for theme in index["themes"].as_array().unwrap() {
            let file = format!("{}.json", theme["id"].as_str().unwrap());
            let spec: serde_json::Value = serde_json::from_slice(lookup(THEMES, &file).expect(&file)).unwrap();
            assert!(spec["colors"]["primary"].is_string(), "{file}");
        }
    }

    #[test]
    fn the_page_references_only_embedded_fonts() {
        let css = std::str::from_utf8(CSS).unwrap();
        for (name, _) in FONTS {
            assert!(css.contains(&name.replace(',', "%2C")), "console.css lacks {name}");
        }
    }

    #[test]
    fn refuses_dns_rebinding_and_cross_site_requests() {
        let map = |pairs: &[(&str, &str)]| {
            let mut h = axum::http::HeaderMap::new();
            for (k, v) in pairs {
                h.insert(HeaderName::from_bytes(k.as_bytes()).unwrap(), HeaderValue::from_str(v).unwrap());
            }
            h
        };
        assert!(allowed_headers(&map(&[])));
        assert!(allowed_headers(&map(&[("host", "127.0.0.1:8181")])));
        assert!(allowed_headers(&map(&[
            ("host", "localhost:8181"),
            ("origin", "http://localhost:8181"),
            ("sec-fetch-site", "same-origin"),
        ])));
        assert!(allowed_headers(&map(&[
            ("host", "[::1]:8181"),
            ("origin", "http://[::1]:8181"),
            ("sec-fetch-site", "none"),
        ])));
        for bad in [
            vec![("host", "evil.example:8181")],
            vec![("host", "192.168.1.50:8181")],
            vec![("host", "127.0.0.1:8181"), ("origin", "https://evil.example")],
            vec![("host", "127.0.0.1:8181"), ("origin", "null")],
            vec![("host", "127.0.0.1:8181"), ("sec-fetch-site", "cross-site")],
            vec![("host", "127.0.0.1:8181"), ("sec-fetch-site", "same-site")],
        ] {
            assert!(!allowed_headers(&map(&bad)), "{bad:?}");
        }
    }
}
