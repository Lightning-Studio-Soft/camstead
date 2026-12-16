//! Rule 3 and ADR 0060 §3: the account's email and password, and the
//! tokens eufy hands out, appear in no log line (every level) and no
//! `Debug` output, across a refused login, an add, live video and an
//! outage. Its own test binary: the subscriber is the process's.

mod common;

use std::io::Write;
use std::sync::{Arc, Mutex};

use camstead_cloudkeys::{LoginHold, VideoCodec};
use camstead_core::driver::DriverFactory;
use camstead_eufy::session::Timing;
use camstead_eufy::{Endpoints, EufyFactory};
use common::*;

/// Tracing output, in a buffer.
#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn secrets_stay_out_of_logs_and_debug_output() {
    let captured = Captured::default();
    let sink = captured.clone();
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || sink.clone())
        .init();
    let w = world(8, false, one_camera(VideoCodec::H264), None).await;
    let _ = w.factory.connect(&req(&w.host, "a wrong password", opted_in())).await;
    let factory = EufyFactory::with(
        Endpoints::local(&w.cloud.url(), w.station.lookup.port()),
        LoginHold::new(),
        Timing::default(),
    );
    let request = req(&w.host, PASSWORD, opted_in());
    let (driver, _) = factory.connect(&request).await.unwrap();
    let (frames, ..) = play(&driver).await;
    assert!(frames > 0);
    w.cloud.set_outage(true);
    let _ = factory.connect(&req(&w.host, "another wrong one", opted_in())).await;
    let logs = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    assert!(logs.contains("eufy"), "the run logged: {} bytes", logs.len());
    let tokens = w.cloud.tokens();
    assert!(!tokens.is_empty());
    let mut secrets = vec![
        PASSWORD.to_string(),
        EMAIL.to_string(),
        "a wrong password".into(),
        "another wrong one".into(),
    ];
    secrets.extend(tokens);
    for s in &secrets {
        assert!(!logs.contains(s.as_str()), "a secret in the logs: {s}");
    }
    // The hub's request shows its user name (an email here), never its password.
    assert!(!format!("{request:?}").contains(PASSWORD));
    let ours = format!("{:?}", Endpoints::local(&w.cloud.url(), 1));
    assert!(!ours.contains(PASSWORD) && !ours.contains(EMAIL), "{ours}");
}
