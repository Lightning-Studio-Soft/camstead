//! Nothing secret in the log of a Wyze camera at home (ADR 0082, rule 3):
//! its UID, ENR, the auth key and the DTLS key made from them, with the
//! TUTK and Wyze drivers' debug lines on, through an add, a stream, talk
//! and the camera going away. A test binary of its own (a process-wide
//! subscriber, `hub/agent-notes/rust.md` "Traps: tests").

use std::io::Write;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use camstead_core::api::StreamId;
use camstead_core::driver::{ConnectRequest, DriverError, DriverFactory};
use camstead_media::{Source, SourceConfig};
use camstead_tutk::{codec, iotc};
use camstead_wyze::WyzeFactory;
use camstead_wyze::fake::camera::{FakeCamera, HOMES};
use camstead_wyze::fake::{self, FakeTutk, FakeWyze, Options as FakeOptions};
use serde_json::json;

#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl Write for Logs {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn logs() -> &'static Logs {
    static LOGS: OnceLock<Logs> = OnceLock::new();
    LOGS.get_or_init(|| {
        let logs = Logs::default();
        let sink = logs.clone();
        tracing::subscriber::set_global_default(
            tracing_subscriber::fmt()
                .with_max_level(tracing::Level::DEBUG)
                .with_writer(move || sink.clone())
                .with_ansi(false)
                .finish(),
        )
        .expect("one subscriber");
        logs
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_of_the_cameras_keys_is_logged() {
    let logs = logs();
    let home = &HOMES[1];
    let cam = FakeCamera::start(
        "127.0.0.1:0".parse::<SocketAddr>().unwrap(),
        home.uid,
        home.enr,
        home.mac,
        true,
        false,
        (codec::PCMU, 8000),
        6,
    )
    .await
    .unwrap();
    let mut o = FakeOptions {
        mfa: fake::Mfa::None,
        ..FakeOptions::default()
    };
    for d in &mut o.devices {
        if d.mac == home.mac {
            d.tutk = Some(FakeTutk {
                uid: home.uid.into(),
                enr: home.enr.into(),
                ip: "127.0.0.1".into(),
                dtls: true,
            });
        }
    }
    let cloud = FakeWyze::start(o).await;
    let mut opts = cloud.driver_options();
    opts.tutk_port = cam.camera.addr().port();
    opts.list_fresh = Duration::from_millis(100);
    let f = WyzeFactory::new(opts);
    let req = |channel: Option<u8>| ConnectRequest {
        host: String::new(),
        username: fake::EMAIL.into(),
        password: fake::PASSWORD.into(),
        options: json!({ "channel": channel, "makerKey": { "keyId": fake::KEY_ID, "apiKey": fake::API_KEY } }),
    };
    let listing = match f.connect(&req(None)).await.err().unwrap() {
        DriverError::ChooseChannel(d) => *d,
        other => panic!("{other:?}"),
    };
    let ch = listing.channels.iter().find(|c| c.name == "Front Door").unwrap().channel;
    let (driver, _) = f.connect(&req(Some(ch))).await.unwrap();
    let src = driver.stream_source(StreamId::Main);
    let source = Source::new(SourceConfig {
        label: "logs".into(),
        url: src.url,
        username: src.username,
        password: src.password,
    });
    source.set_frame_source(StreamId::Main, driver.frame_source());
    source.acquire();
    source.start();
    for _ in 0..400 {
        if source.frames_total() >= 10 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(source.frames_total() >= 10);
    let mut talk = driver.open_talk().await.unwrap();
    talk.send_pcm(&[0i16; 800]).await.unwrap();
    talk.close().await;
    cam.camera.power.set_off(true);
    cam.camera.drop_sessions();
    tokio::time::sleep(Duration::from_secs(12)).await;
    source.release();
    source.stop();
    driver.close().await;

    let text = String::from_utf8_lossy(&logs.0.lock().unwrap()).to_string();
    assert!(
        text.contains("Wyze camera at home") && text.contains("tutk: DTLS up"),
        "the log was captured"
    );
    let psk = hex::encode(iotc::psk(home.enr));
    for secret in [
        home.uid,
        home.enr,
        &iotc::auth_key(home.enr, home.mac),
        &psk[..16],
        fake::PASSWORD,
        fake::API_KEY,
    ] {
        assert!(!text.contains(secret), "a {}-character secret in the logs", secret.len());
    }
}
