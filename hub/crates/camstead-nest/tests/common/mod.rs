//! What the Nest driver's test binaries share: the factory pointed at the
//! fake Google, the add form's request, and waits.
#![allow(dead_code)]

use std::time::Duration;

use camstead_core::api::StreamId;
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, MakerCloudError};
use camstead_media::{Source, SourceConfig};
use camstead_nest::NestFactory;
use camstead_nest::driver::Options;
use camstead_nest::fake::{FakeNest, Stats};
use serde_json::json;

pub fn factory(fake: &FakeNest) -> NestFactory {
    let mut opts = Options::at(&fake.url());
    opts.add_root(fake.ca_der());
    opts.linger = Duration::from_millis(300);
    opts.pull_wait = Duration::from_secs(1);
    NestFactory::new(opts)
}

/// The add form's request: the project id, the client's secret, its id and
/// the subscription; `code`: what the browser ended on.
pub fn req(fake: &FakeNest, code: Option<&str>, channel: Option<u8>) -> ConnectRequest {
    let o = fake.options();
    ConnectRequest {
        host: String::new(),
        username: o.project.clone(),
        password: o.client_secret.clone(),
        options: json!({
            "channel": channel,
            "oauth": { "clientId": o.client_id, "subscription": o.subscription, "code": code },
        }),
    }
}

/// The consent page a refusal names.
pub fn consent_url(e: DriverError) -> String {
    match e {
        DriverError::MakerCloud {
            maker,
            error: MakerCloudError::ConsentNeeded(url),
        } if maker == "Google Nest" => url,
        e => panic!("not a consent: {e:?}"),
    }
}

pub async fn until(what: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..400 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}");
}

pub async fn until_fake(fake: &FakeNest, what: &str, ok: impl Fn(&Stats) -> bool) {
    for _ in 0..400 {
        if ok(&fake.stats()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}: {:?}", fake.stats());
}

/// The camera's `stream` as the hub sets it up: its `nest://` link and its
/// own frame source (ADR 0059).
pub fn source_of(cam: &dyn CameraDriver, stream: StreamId) -> Source {
    let src = cam.stream_source(stream);
    assert_eq!(src.url, format!("nest://{}/{}", cam.host(), stream.as_str()));
    assert!(src.username.is_empty() && src.password.is_empty(), "no login in the link");
    let source = Source::new(SourceConfig {
        label: format!("nest/{}", stream.as_str()),
        url: src.url,
        username: src.username,
        password: src.password,
    });
    source.set_frame_source(stream, cam.frame_source());
    source
}

/// The stream, started as a viewer starts it.
pub fn open(cam: &dyn CameraDriver, stream: StreamId) -> Source {
    let s = source_of(cam, stream);
    s.acquire();
    s.start();
    s
}

/// How many times the hub sent `name` (`GenerateWebRtcStream`…).
pub fn commands(fake: &FakeNest, name: &str) -> u32 {
    fake.stats().commands.get(name).copied().unwrap_or(0)
}
