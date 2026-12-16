//! A source on an `rtsps://` stream (ADR 0055), against the fake RTSPS
//! camera: H.264 and H.265 frames with their codec, the certificate pinned
//! on first use and a changed one refused (the source says so, and goes on
//! once it's accepted), and a refused login held like any other.

use std::sync::Arc;
use std::time::Duration;

use camstead_media::{Source, SourceConfig, SourceState, VideoCodec};
use camstead_rtsps::Pin;
use camstead_rtsps::fake::{FakeCamera, Options};

fn source(cam: &FakeCamera, path: &str, o: &Options, password: &str) -> Source {
    Source::new(SourceConfig {
        label: format!("fake{path}"),
        url: cam.url(path),
        username: o.username.clone(),
        password: password.into(),
    })
}

/// The first `n` frames, with the codec of each.
async fn frames(s: &Source, n: usize) -> Vec<(bool, VideoCodec)> {
    let (_, mut rx) = s.subscribe();
    let mut out = Vec::new();
    while out.len() < n {
        let f = tokio::time::timeout(Duration::from_secs(10), rx.recv())
            .await
            .expect("frames in time")
            .expect("the source goes on");
        out.push((f.keyframe, f.codec));
    }
    out
}

async fn state_until(s: &Source, what: &str, want: impl Fn(&SourceState) -> bool) -> SourceState {
    let mut st = s.state();
    let found = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let now = st.borrow_and_update().clone();
            if want(&now) {
                return now;
            }
            st.changed().await.unwrap();
        }
    })
    .await;
    found.unwrap_or_else(|_| panic!("{what}: still {:?}", *st.borrow()))
}

#[tokio::test]
async fn h264_and_h265_come_over_tls_and_the_certificate_is_pinned() {
    let o = Options::default();
    let cam = FakeCamera::start(o.clone()).await;
    for (path, codec) in [("/stream0", VideoCodec::H264), ("/stream1", VideoCodec::H265)] {
        let s = source(&cam, path, &o, &o.password);
        s.start();
        let got = frames(&s, 12).await;
        assert!(got.iter().all(|(_, c)| *c == codec), "{path}: {got:?}");
        assert!(got.iter().filter(|(k, _)| *k).count() >= 1, "a keyframe every 10 frames");
        assert_eq!(s.codec(), Some(codec));
        let params = s.params().expect("the SPS was read");
        assert_eq!((params.width, params.height), (640, 360), "{path}");
        assert!(s.audio_config().is_some(), "the AAC track was set up through the bridge");
        assert_eq!(
            s.tls_pin().and_then(|p| p.pinned()),
            Some(cam.fingerprint()),
            "trusted on first use"
        );
        s.stop();
    }
}

#[tokio::test]
async fn a_changed_certificate_stops_the_stream_until_it_is_accepted() {
    let o = Options::default();
    let cam = FakeCamera::start(o.clone()).await;
    let pin = Arc::new(Pin::new(Some(&cam.fingerprint())));
    let s = source(&cam, "/stream0", &o, &o.password);
    s.set_tls_pin(Some(Arc::clone(&pin)));
    s.start();
    frames(&s, 3).await;

    let next = cam.change_certificate();
    let refused = state_until(
        &s,
        "refused",
        |st| matches!(st, SourceState::Retrying { error, .. } if error.contains("certificate changed")),
    )
    .await;
    assert!(matches!(refused, SourceState::Retrying { .. }));
    assert_eq!(pin.offered(), Some(next.clone()), "what the camera offers, for the owner");
    let describes = cam.seen().describes;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(cam.seen().describes, describes, "no login goes to a certificate that isn't pinned");

    assert!(pin.accept(&next));
    s.retry_now();
    frames(&s, 3).await;
    assert_eq!(pin.offered(), None);
    s.stop();
}

#[tokio::test]
async fn a_refused_login_over_tls_is_held() {
    let o = Options::default();
    let cam = FakeCamera::start(o.clone()).await;
    let s = source(&cam, "/stream0", &o, "not-the-password");
    s.start();
    let st = state_until(&s, "refused", |st| matches!(st, SourceState::Retrying { .. })).await;
    let SourceState::Retrying { error, .. } = st else { unreachable!() };
    assert!(error.contains("login refused"), "{error}");
    // The backoff would have tried again within 1–2 s; a refusal waits 30
    // minutes (and a network change can't cut the first minute short).
    s.retry_now();
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(cam.seen().refused, 1, "{:?}", cam.seen());
    s.stop();
}
