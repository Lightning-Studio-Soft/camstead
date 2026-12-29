//! The hub console with demo cameras, for UI work and screenshots without a
//! real camera: `make demo`, then open http://127.0.0.1:8182 (another port as
//! the first argument). Pictures are the app's demo illustrations, copied
//! into `examples/demo/` by `make web-assets`; live video has nothing to
//! connect to. Data goes to a fresh temporary directory.
//!
//! With `CAMSTEAD_MQTT_URL` it also runs the MQTT bridge, and `remove <camera
//! name>` on stdin removes a camera (`docs/qa/2026-10-12-mqtt`).

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use camstead_core::api::{
    AddCameraRequest, Camera, Capabilities, Detection, Event, LightRequest, LightState, PtzCaps, PtzRequest, StreamId, StreamInfo,
};
use camstead_core::clock::SystemClock;
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource};
use camstead_hub::HubOptions;
use futures::StreamExt;
use futures::stream::BoxStream;

struct Demo {
    host: &'static str,
    name: &'static str,
    model: &'static str,
    firmware: &'static str,
    picture: &'static [u8],
    capabilities: fn() -> Capabilities,
    private_at_start: bool,
    offline: bool,
}

const DEMOS: &[Demo] = &[
    Demo {
        host: "192.0.2.157",
        name: "Living Room",
        model: "E1 Pro",
        firmware: "v3.1.0.4417",
        picture: include_bytes!("demo/living.png"),
        capabilities: || Capabilities {
            ptz: Some(PtzCaps {
                pan: true,
                tilt: true,
                zoom: false,
                presets: true,
                ..Default::default()
            }),
            siren: true,
            talk: true,
            audio: true,
            snapshot: true,
            privacy: true,
            detections: vec![Detection::Motion, Detection::Person, Detection::Pet],
            ..Capabilities::default()
        },
        private_at_start: false,
        offline: false,
    },
    Demo {
        host: "192.168.1.158",
        name: "Front Door",
        model: "Video Doorbell",
        firmware: "v3.0.0.3142",
        picture: include_bytes!("demo/door.png"),
        capabilities: || Capabilities {
            talk: true,
            audio: true,
            snapshot: true,
            detections: vec![Detection::Motion, Detection::Person, Detection::Visitor],
            ..Capabilities::default()
        },
        private_at_start: false,
        offline: false,
    },
    Demo {
        host: "192.168.1.159",
        name: "Backyard",
        model: "RLC-811A",
        firmware: "v3.1.0.2368",
        picture: include_bytes!("demo/yard.png"),
        capabilities: || Capabilities {
            siren: true,
            light: true,
            snapshot: true,
            privacy: true,
            detections: vec![Detection::Motion, Detection::Person, Detection::Vehicle, Detection::Pet],
            ..Capabilities::default()
        },
        private_at_start: true,
        offline: false,
    },
    Demo {
        host: "192.168.1.160",
        name: "Garage",
        model: "E1 Outdoor",
        firmware: "v3.1.0.2347",
        picture: include_bytes!("demo/garage.png"),
        capabilities: || Capabilities {
            snapshot: true,
            detections: vec![Detection::Motion, Detection::Person],
            ..Capabilities::default()
        },
        private_at_start: false,
        offline: true,
    },
];

struct DemoDriver {
    demo: &'static Demo,
    private: AtomicBool,
    light: Mutex<LightState>,
}

#[async_trait]
impl CameraDriver for DemoDriver {
    fn host(&self) -> &str {
        self.demo.host
    }
    fn stream_source(&self, stream: StreamId) -> StreamSource {
        // Nothing listens on port 9: the stream keeps retrying, as with a camera out of reach.
        StreamSource {
            url: format!("rtsp://127.0.0.1:9/{}", stream.as_str()),
            username: "demo".into(),
            password: "demo".into(),
        }
    }
    async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        if self.demo.offline {
            return Err(DriverError::Offline("demo camera is offline".into()));
        }
        Ok(bytes::Bytes::from_static(self.demo.picture))
    }
    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Ok(())
    }
    async fn siren(&self, _on: bool, _duration: Option<u32>) -> Result<(), DriverError> {
        Ok(())
    }
    async fn privacy(&self) -> Result<bool, DriverError> {
        Ok(self.private.load(Ordering::SeqCst))
    }
    async fn set_privacy(&self, on: bool) -> Result<bool, DriverError> {
        self.private.store(on, Ordering::SeqCst);
        Ok(on)
    }
    async fn light(&self) -> Result<LightState, DriverError> {
        Ok(*self.light.lock().expect("poisoned"))
    }
    async fn set_light(&self, req: &LightRequest) -> Result<LightState, DriverError> {
        let mut light = self.light.lock().expect("poisoned");
        *light = LightState {
            on: req.on,
            brightness: req.brightness.or(light.brightness),
        };
        Ok(*light)
    }
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        if self.demo.offline {
            return Err(DriverError::Offline("demo camera is offline".into()));
        }
        Ok(futures::stream::pending().boxed())
    }
    async fn close(&self) {}
}

struct DemoFactory;

impl DemoFactory {
    fn demo(host: &str) -> Result<&'static Demo, DriverError> {
        DEMOS
            .iter()
            .find(|d| d.host == host)
            .ok_or_else(|| DriverError::Unsupported("not a demo camera".into()))
    }
}

#[async_trait]
impl DriverFactory for DemoFactory {
    fn brand(&self) -> &'static str {
        "demo"
    }
    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let demo = Self::demo(&req.host)?;
        let stream = |id, width, height, fps| StreamInfo {
            id,
            codec: "h264".into(),
            width,
            height,
            fps,
            bitrate_kbps: 1024,
        };
        let info = DriverInfo {
            name: demo.name.into(),
            model: Some(demo.model.into()),
            firmware: Some(demo.firmware.into()),
            serial: None,
            capabilities: (demo.capabilities)(),
            streams: vec![stream(StreamId::Main, 2880, 1616, 20), stream(StreamId::Sub, 896, 512, 10)],
            channel: None,
            extra: serde_json::json!({}),
            factory_login: false,
        };
        Ok((self.restore(&req.host, "", "", &info.extra)?, info))
    }
    fn restore(&self, host: &str, _u: &str, _p: &str, _x: &serde_json::Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let demo = Self::demo(host)?;
        Ok(Arc::new(DemoDriver {
            demo,
            private: AtomicBool::new(demo.private_at_start),
            light: Mutex::new(LightState {
                on: false,
                brightness: Some(80),
            }),
        }))
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    if std::env::var_os("CAMSTEAD_MQTT_URL").is_some() {
        // The bridge's log for MQTT QA; the demo streams' retries stay quiet.
        tracing_subscriber::fmt()
            .with_env_filter(
                tracing_subscriber::EnvFilter::try_from_default_env()
                    .unwrap_or_else(|_| "info,camstead_media=warn,str0m=warn,retina=warn".into()),
            )
            .compact()
            .init();
    }
    let port: u16 = std::env::args().nth(1).and_then(|p| p.parse().ok()).unwrap_or(8182);
    let data_dir = std::env::temp_dir().join("camstead-dev-demo");
    let _ = std::fs::remove_dir_all(&data_dir);
    let state = camstead_hub::start(HubOptions {
        data_dir,
        interfaces: camstead_hub::net::Interfaces {
            lan: vec![IpAddr::V4(Ipv4Addr::LOCALHOST)],
            ..Default::default()
        },
        watch_network: false,
        watch_disk: false,
        advertise: Vec::new(),
        api_port: 8443,
        udp_port: 0,
        clock: Arc::new(SystemClock),
        factories: vec![Arc::new(DemoFactory)],
        notifier: Arc::new(|_: &Camera, _: &Event| {}),
        cloud_url: None,
        no_cloud: false,
        this_phone: false,
        hosted_cloud_url: camstead_hub::cloud::CAMSTEAD_CLOUD_URL.into(),
        stun_servers: Vec::new(),
        turn: None,
        relay_status_ttl: camstead_hub::relay::DEFAULT_STATUS_TTL,
        home_networks: Vec::new(),
        can_restart: false,
        random: Arc::new(camstead_hub::admin::SystemRandom),
        secrets_key: None,
    })
    .await?;
    for demo in DEMOS {
        state
            .cameras
            .add(AddCameraRequest {
                host: demo.host.into(),
                username: "demo".into(),
                password: "demo".into(),
                name: None,
                brand: Some("demo".into()),
                main_url: None,
                sub_url: None,
                channel: None,
                take_over: false,
                preset: None,
                cloud_password: None,
                maker_cloud: false,
                maker_code: None,
                country: None,
                matter_code: None,
                oauth: None,
                maker_key: None,
                moved: None,
            })
            .await
            .map_err(|e| anyhow::anyhow!("{e:?}"))?;
    }
    // Something to see: a person in the living room (not for MQTT QA, which
    // starts its own detections).
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let living = state.cameras.list().into_iter().find(|c| c.name == "Living Room");
    if let Some(cam) = living
        && std::env::var_os("CAMSTEAD_MQTT_URL").is_none()
    {
        let _ = state.cameras.simulate(&cam.id, Detection::Person, 24 * 3600, None);
    }

    // MQTT QA (docs/qa/2026-10-12-mqtt): the bridge with these cameras, and
    // `remove <camera name>` on stdin removes one as the app would.
    let _mqtt = match std::env::var("CAMSTEAD_MQTT_URL") {
        Ok(url) => {
            let config = camstead_mqtt::Config::parse(&url, None, None).map_err(|e| anyhow::anyhow!("{e}"))?;
            let bridge = camstead_hub::mqtt::spawn(&state, config)?;
            let s = state.clone();
            tokio::spawn(async move {
                use tokio::io::AsyncBufReadExt;
                let mut lines = tokio::io::BufReader::new(tokio::io::stdin()).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let Some(name) = line.trim().strip_prefix("remove ") else {
                        continue;
                    };
                    let Some(cam) = s.cameras.list().into_iter().find(|c| c.name == name.trim()) else {
                        continue;
                    };
                    if s.cameras.remove(&cam.id).await.is_ok() {
                        s.access_changed();
                        println!("removed {}", cam.name);
                    }
                }
            });
            Some(bridge)
        }
        Err(_) => None,
    };

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    println!("hub console with demo cameras: http://{addr}");
    axum::serve(listener, camstead_hub::dev::router(state)).await?;
    Ok(())
}
