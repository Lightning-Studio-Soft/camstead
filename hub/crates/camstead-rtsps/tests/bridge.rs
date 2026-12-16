//! retina through the bridge to a fake RTSPS camera (ADR 0055): both
//! codecs with sound set up (so `RTP-Info` must name both tracks in
//! retina's words), Digest checked against the camera's own URIs, the
//! certificate pinned and a changed one refused, keepalives and the
//! `TEARDOWN` after the session, and nothing but the hub's client let in.

use std::sync::Arc;
use std::time::Duration;

use camstead_rtsps::fake::{Codec, FakeCamera, Options};
use camstead_rtsps::{Error, Pin};
use futures::StreamExt;
use retina::client::{
    Credentials, PacketItem, PlayOptions, Session, SessionGroup, SessionOptions, SetupOptions, TcpTransportOptions, Transport,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn options() -> Options {
    Options::default()
}

fn creds(o: &Options) -> SessionOptions {
    SessionOptions::default()
        .creds(Some(Credentials {
            username: o.username.clone(),
            password: o.password.clone(),
        }))
        .user_agent("camstead-test".into())
        .session_group(Arc::new(SessionGroup::default()))
}

/// DESCRIBE, SETUP every track over TCP, PLAY; then the first `packets`
/// video packets. The session is dropped at the end (its TEARDOWN goes on).
async fn play(url: &url::Url, opts: SessionOptions, packets: usize) -> Result<(String, usize), retina::Error> {
    let mut session = Session::describe(url.clone(), opts).await?;
    let video = session.streams().iter().position(|s| s.media() == "video").unwrap();
    let codec = session.streams()[video].encoding_name().to_string();
    for i in 0..session.streams().len() {
        session
            .setup(i, SetupOptions::default().transport(Transport::Tcp(TcpTransportOptions::default())))
            .await?;
    }
    let mut playing = session.play(PlayOptions::default()).await?;
    let mut got = 0;
    while got < packets {
        let item = tokio::time::timeout(Duration::from_secs(5), playing.next())
            .await
            .expect("packets in time")
            .expect("the session goes on")?;
        if let PacketItem::Rtp(p) = item
            && p.stream_id() == video
        {
            got += 1;
        }
    }
    Ok((codec, got))
}

async fn eventually(what: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..100 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{what}");
}

#[tokio::test]
async fn h264_and_h265_play_over_tls_in_the_cameras_own_words() {
    let o = options();
    let cam = FakeCamera::start(o.clone()).await;
    let pin = Arc::new(Pin::new(None));
    for (path, codec) in [("/stream0", "h264"), ("/stream1", "h265")] {
        let target = url::Url::parse(&cam.url(path)).unwrap();
        let bridge = camstead_rtsps::open(&target, &o.username, &o.password, &pin).await.unwrap();
        assert_eq!(bridge.url().scheme(), "rtsp");
        assert_eq!(bridge.url().host_str(), Some("127.0.0.1"));
        assert!(bridge.url().path().ends_with(path), "{}", bridge.url());
        assert_eq!(bridge.fingerprint(), Some(cam.fingerprint().as_str()));
        let (got_codec, packets) = play(bridge.url(), creds(&o), 30).await.unwrap();
        assert_eq!((got_codec.as_str(), packets), (codec, 30));
    }
    assert_eq!(pin.pinned(), Some(cam.fingerprint()), "trusted on first use");
    let seen = cam.seen();
    assert_eq!((seen.describes, seen.plays, seen.refused), (2, 2, 0), "{seen:?}");
    let ours = format!("rtsps://127.0.0.1:{}/", cam.port());
    for line in &seen.requests {
        assert!(
            line.split(' ').nth(1).unwrap().starts_with(&ours),
            "the camera saw its own URI: {line}"
        );
    }
    // Each dropped session's TEARDOWN went through its bridge.
    eventually("both TEARDOWNs", || cam.seen().teardowns == 2).await;
}

#[tokio::test]
async fn a_changed_certificate_is_refused_until_the_owner_accepts_it() {
    let o = options();
    let cam = FakeCamera::start(o.clone()).await;
    let first = cam.fingerprint();
    let pin = Arc::new(Pin::new(Some(&first)));
    let target = url::Url::parse(&cam.url("/stream0")).unwrap();
    camstead_rtsps::open(&target, &o.username, &o.password, &pin).await.unwrap();
    // The camera's side of that handshake ends a moment after ours.
    eventually("the first handshake", || cam.seen().handshakes == 1).await;
    let handshakes = cam.seen().handshakes;

    let next = cam.change_certificate();
    match camstead_rtsps::open(&target, &o.username, &o.password, &pin).await {
        Err(Error::CertificateChanged { pinned, offered }) => assert_eq!((pinned, offered), (first.clone(), next.clone())),
        other => panic!("{other:?}"),
    }
    assert_eq!(pin.offered(), Some(next.clone()));
    assert_eq!(pin.pinned(), Some(first));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(cam.seen().handshakes, handshakes, "no handshake finished with the new certificate");
    assert_eq!(cam.seen().describes, 0, "and no request (the login) went to it");

    assert!(pin.accept(&next));
    let bridge = camstead_rtsps::open(&target, &o.username, &o.password, &pin).await.unwrap();
    play(bridge.url(), creds(&o), 5).await.unwrap();
    assert_eq!(pin.pinned(), Some(next));
}

#[tokio::test]
async fn a_wrong_password_is_one_refusal_with_its_401() {
    let o = options();
    let cam = FakeCamera::start(o.clone()).await;
    let pin = Arc::new(Pin::new(None));
    let target = url::Url::parse(&cam.url("/stream0")).unwrap();
    let bridge = camstead_rtsps::open(&target, &o.username, "wrong", &pin).await.unwrap();
    let wrong = SessionOptions::default()
        .creds(Some(Credentials {
            username: o.username.clone(),
            password: "wrong".into(),
        }))
        .session_group(Arc::new(SessionGroup::default()));
    let err = Session::describe(bridge.url().clone(), wrong).await.err().expect("refused");
    assert_eq!(err.status_code(), Some(401), "{err}");
    assert_eq!(cam.seen().refused, 1, "retina answers the challenge once");
}

#[tokio::test]
async fn keepalives_pass_and_the_stream_goes_on() {
    let o = Options {
        // retina sends a keepalive at half the session's timeout.
        session_timeout: 4,
        streams: vec![("/live".into(), Codec::H264)],
        audio: false,
        ..options()
    };
    let cam = FakeCamera::start(o.clone()).await;
    let pin = Arc::new(Pin::new(None));
    let target = url::Url::parse(&cam.url("/live")).unwrap();
    let bridge = camstead_rtsps::open(&target, &o.username, &o.password, &pin).await.unwrap();
    // 10 fps: 55 packets is past 5 s, two keepalives.
    let (_, packets) = play(bridge.url(), creds(&o), 55).await.unwrap();
    assert_eq!(packets, 55);
    assert!(cam.seen().keepalives >= 1, "{:?}", cam.seen());
}

#[tokio::test]
async fn only_the_hubs_client_gets_through() {
    let o = options();
    let cam = FakeCamera::start(o.clone()).await;
    let pin = Arc::new(Pin::new(None));
    let target = url::Url::parse(&cam.url("/stream0")).unwrap();
    let bridge = camstead_rtsps::open(&target, &o.username, &o.password, &pin).await.unwrap();
    // Something else on this machine connects first, without the token.
    let port = bridge.url().port().unwrap();
    let mut other = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    other
        .write_all(format!("DESCRIBE rtsp://127.0.0.1:{port}/stream0 RTSP/1.0\r\nCSeq: 1\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut buf = [0u8; 64];
    let n = tokio::time::timeout(Duration::from_secs(3), other.read(&mut buf))
        .await
        .unwrap()
        .unwrap_or(0);
    assert_eq!(n, 0, "closed without an answer");
    assert!(cam.seen().requests.is_empty(), "nothing reached the camera");
    // And the bridge is spent: one connection only.
    assert!(play(bridge.url(), creds(&o), 1).await.is_err());
}

#[tokio::test]
async fn plain_rtsp_links_are_not_bridged() {
    let pin = Arc::new(Pin::new(None));
    let plain = url::Url::parse("rtsp://127.0.0.1:554/x").unwrap();
    assert!(matches!(camstead_rtsps::open(&plain, "u", "p", &pin).await, Err(Error::BadUrl(_))));
}
