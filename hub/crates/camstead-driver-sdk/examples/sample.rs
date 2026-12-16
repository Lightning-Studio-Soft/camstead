//! A sample external driver: a "test pattern camera". Its video is any RTSP
//! stream (ffmpeg's `testsrc2` through mediamtx in QA), its snapshot a fixed
//! small JPEG, and after `subscribe` it reports motion every few seconds.
//! PTZ, the siren and privacy mode are pretend: they only log to stderr.
//!
//! ```text
//! cargo build -p camstead-driver-sdk --example sample
//! camstead-hub --driver target/debug/examples/sample run
//! camstead-driver-kit --host 127.0.0.1 --username admin --password test-pattern \
//!   --options '{"mainUrl":"rtsp://127.0.0.1:8554/qa"}' -- target/debug/examples/sample
//! ```
//!
//! Environment:
//! - `SAMPLE_CAMERAS`: hosts it finds and recognises, comma separated
//!   (default `127.0.0.1`);
//! - `SAMPLE_PASSWORD`: the password its cameras take (default `test-pattern`);
//! - `SAMPLE_FACTORY`: `1` = its cameras were "reset": they also take an
//!   empty password, and say it was their factory login (take-over QA);
//! - serials are `SAMPLE-<HOST>` unless the user gives `options.serial`;
//! - `SAMPLE_RTSP_URL`: the stream when the user gives no `mainUrl`;
//! - `SAMPLE_EVENT_SECONDS`: how often motion starts (default 5).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine;
use camstead_driver_sdk::*;
use serde_json::{Value, json};

/// A 32×18 frame of ffmpeg's test pattern (synthetic, no real home).
const JPEG_B64: &str = "/9j/4AAQSkZJRgABAgAAAQABAAD//gAPTGF2YzYzLjEuMTAxAP/bAEMACBgYHBgcISEhISEhJyQnKCgoJycnJygoKCsrKzMzMysrKygoKyswMDMzNzk3NDQzNDk5PDw8SEhFRVRUV2dnfP/EAHkAAAMBAAAAAAAAAAAAAAAAAAQGBQcBAQEBAQAAAAAAAAAAAAAAAAYEBQIQAAECBQMDBAMBAAAAAAAAAAECEQASA0ExEyEEYVFx8IEzMiMUwSIRAAECBQMCBwEAAAAAAAAAAAERAiEAMQMEcSJBEoGxURNhNDPBMv/AABEIABIAIAMBIgACEQADEQD/2gAMAwEAAhEDEQA/AMuOqqoUosHswAG5JOwHmHCnyeahRSFMSArFNm7uzN1eJNMgmuhpirTITgqCd1AdW94YAU6OlL/r7ab7yzzSv3ltnpGLl5ByHbmghYB25A5CseBSgpWdy5ZHqxMWdaHunSIFCU4K+05p+WisPsWcYIIIyCHBHiGahyOS5CFWc7IwLkkMIHqGX9ZAampJWqUl9OdTpmJ6ZffuINoF9dJZalFJYH7yqJVKR/PaEb8m65ikk9zTrRaoiRrMhtg232ydpiW8EoCieawpK5U+U+rQSi8DVPlPq0EovB4/yNBPOV8l2rvEyuJzFdF4kJzFdF4XOmB31O1/RP8A/9k=";

fn env(name: &str, default: &str) -> String {
    std::env::var(name)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| default.into())
}

fn hosts() -> Vec<String> {
    env("SAMPLE_CAMERAS", "127.0.0.1")
        .split(',')
        .map(|h| h.trim().to_string())
        .collect()
}

struct Sample;

#[async_trait]
impl Driver for Sample {
    fn about(&self) -> About {
        About {
            version: Some(env!("CARGO_PKG_VERSION").into()),
            ..About::new("sample", "Sample cameras (Rust)")
        }
    }

    async fn discover(&self) -> Result<Vec<Discovered>, DriverError> {
        Ok(hosts()
            .into_iter()
            .map(|host| Discovered {
                host,
                name: Some("Test pattern".into()),
                model: Some("Sample 1".into()),
                id: None,
                paired: None,
            })
            .collect())
    }

    async fn probe(&self, host: &str) -> bool {
        hosts().iter().any(|h| h == host)
    }

    async fn connect(&self, req: Connect) -> Result<(Arc<dyn Camera>, CameraInfo), DriverError> {
        // A "reset" test pattern (`SAMPLE_FACTORY=1`) also takes its factory
        // login: any user with an empty password.
        let factory_login = req.password.is_empty() && env("SAMPLE_FACTORY", "0") == "1";
        if req.username.trim().is_empty() || (req.password != env("SAMPLE_PASSWORD", "test-pattern") && !factory_login) {
            return Err(DriverError::AuthFailed);
        }
        let url = |key: &str| req.options[key].as_str().filter(|u| !u.trim().is_empty()).map(str::to_string);
        let main = url("mainUrl")
            .or_else(|| std::env::var("SAMPLE_RTSP_URL").ok())
            .ok_or_else(|| DriverError::InvalidSetting("give the test pattern's RTSP address (mainUrl)".into()))?;
        let extra = json!({ "mainUrl": main, "subUrl": url("subUrl") });
        let camera = SampleCamera::new(&extra)?;
        let stream = |id| StreamInfo {
            id,
            codec: "h264".into(),
            width: 896,
            height: 512,
            fps: 10,
            bitrate_kbps: 0,
        };
        let streams = match camera.sub {
            Some(_) => vec![stream(StreamId::Main), stream(StreamId::Sub)],
            None => vec![stream(StreamId::Sub)],
        };
        // Its serial: `options.serial`, else one per host, so the same
        // address added on two hubs is the same camera (claims, QA).
        let serial = req.options["serial"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("SAMPLE-{}", req.host.to_uppercase()));
        let info = CameraInfo {
            name: "Test pattern".into(),
            model: Some("Sample 1".into()),
            firmware: Some(env!("CARGO_PKG_VERSION").into()),
            serial: Some(serial),
            factory_login,
            capabilities: Capabilities {
                ptz: Some(PtzCaps {
                    pan: true,
                    tilt: true,
                    zoom: false,
                    presets: false,
                    ..Default::default()
                }),
                siren: true,
                snapshot: true,
                privacy: true,
                detections: vec![Detection::Motion],
                ..Capabilities::default()
            },
            streams,
            extra,
        };
        eprintln!("sample: connected to {} as {}", req.host, req.username);
        Ok((Arc::new(camera), info))
    }

    async fn restore(&self, req: Restore) -> Result<Arc<dyn Camera>, DriverError> {
        Ok(Arc::new(SampleCamera::new(&req.extra)?))
    }
}

struct SampleCamera {
    main: String,
    sub: Option<String>,
    private: Arc<AtomicBool>,
    events: Mutex<Option<Events>>,
}

impl SampleCamera {
    fn new(extra: &Value) -> Result<Self, DriverError> {
        let main = extra["mainUrl"]
            .as_str()
            .filter(|u| u.starts_with("rtsp://") || u.starts_with("rtsps://"))
            .ok_or_else(|| DriverError::InvalidSetting("mainUrl must be an rtsp:// address".into()))?;
        Ok(Self {
            main: main.into(),
            sub: extra["subUrl"].as_str().map(str::to_string),
            private: Arc::new(AtomicBool::new(false)),
            events: Mutex::new(None),
        })
    }
}

#[async_trait]
impl Camera for SampleCamera {
    async fn stream_source(&self, stream: StreamId) -> Result<StreamSource, DriverError> {
        let url = match (stream, &self.sub) {
            (StreamId::Sub, Some(sub)) => sub.clone(),
            _ => self.main.clone(),
        };
        // Empty credentials: the hub uses the camera's own.
        Ok(StreamSource {
            url,
            username: String::new(),
            password: String::new(),
        })
    }

    async fn snapshot(&self, _stream: StreamId) -> Result<Vec<u8>, DriverError> {
        if self.private.load(Ordering::SeqCst) {
            return Err(DriverError::Offline("the camera is asleep (privacy mode)".into()));
        }
        Ok(base64::engine::general_purpose::STANDARD.decode(JPEG_B64).expect("valid base64"))
    }

    async fn ptz(&self, req: &PtzRequest) -> Result<(), DriverError> {
        eprintln!("sample: ptz {req:?}");
        Ok(())
    }

    async fn siren(&self, on: bool, duration_seconds: Option<u32>) -> Result<(), DriverError> {
        let how_long = duration_seconds.map(|s| format!(" for {s} s")).unwrap_or_default();
        eprintln!(
            "sample: siren {}{how_long} (pretend: a test pattern has no speaker)",
            if on { "on" } else { "off" }
        );
        Ok(())
    }

    async fn privacy(&self) -> Result<bool, DriverError> {
        Ok(self.private.load(Ordering::SeqCst))
    }

    async fn set_privacy(&self, on: bool) -> Result<bool, DriverError> {
        self.private.store(on, Ordering::SeqCst);
        if let Some(ev) = self.events.lock().expect("poisoned").as_ref() {
            ev.privacy(on);
        }
        Ok(on)
    }

    async fn subscribe(&self, events: Events) -> Result<(), DriverError> {
        *self.events.lock().expect("poisoned") = Some(events.clone());
        let every = env("SAMPLE_EVENT_SECONDS", "5").parse::<f64>().unwrap_or(5.0).max(0.1);
        let every = Duration::from_secs_f64(every);
        let private = Arc::clone(&self.private);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = events.ended() => return,
                    _ = tokio::time::sleep(every) => {}
                }
                // A camera in privacy mode sees nothing.
                if !private.load(Ordering::SeqCst) {
                    events.detections([Detection::Motion]);
                }
                tokio::select! {
                    _ = events.ended() => return,
                    _ = tokio::time::sleep((every / 2).min(Duration::from_secs(2))) => {}
                }
                events.detections([]);
            }
        });
        Ok(())
    }

    async fn close(&self) {
        self.events.lock().expect("poisoned").take();
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::io::Result<()> {
    run(Sample).await
}
