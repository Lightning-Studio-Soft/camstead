//! Live video from the virtual camera over the WebRTC Transport Provider
//! cluster, through the camera's frame source as the media engine opens it.

use std::time::Duration;

use camstead_core::api::StreamId;
use camstead_core::frames::{FrameCodec, FrameSource, MediaUnit, SoundCodec};
use camstead_matter::code::SetupCode;
use camstead_matter::fabric::Fabric;
use camstead_matter::fake::{FakeCamera, Options};
use camstead_matter::live::{Live, MatterFrames};
use camstead_matter::node::Node;
use camstead_matter::ops;
use camstead_matter::peer::{self, Callee};
use futures::StreamExt;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_virtual_cameras_video_and_sound_come_through_its_frame_source() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(std::env::var("RUST_LOG").unwrap_or_else(|_| "warn".into()))
        .with_test_writer()
        .try_init();
    let cam = FakeCamera::start(Options::default()).unwrap();
    let node = Node::start().unwrap();
    let code = SetupCode::parse(&cam.manual_code()).unwrap();
    let fabric = node
        .call(|ctx| Box::pin(async move { Fabric::create(ctx.crypto) }))
        .await
        .unwrap()
        .unwrap();
    let camera = 0x0000_0000_00C0_FFEE;
    let addr = cam.addr();
    let f = fabric.clone();
    node.call(move |ctx| Box::pin(async move { ops::commission(ctx, &f, addr, code.passcode, camera).await }))
        .await
        .unwrap()
        .unwrap();

    let callee = Callee {
        node: node.clone(),
        fabric,
        camera,
        endpoint: 1,
        addr,
        first_frame: Duration::from_secs(10),
    };
    let live = Live::new("test", Duration::from_millis(300), Duration::from_secs(10), move || {
        let callee = callee.clone();
        Box::pin(async move { peer::start(&callee).await })
    });
    let frames = MatterFrames::new(live.clone());
    let link = MatterFrames::link("127.0.0.1", StreamId::Sub);
    let mut stream = frames.open(StreamId::Sub, &link).await.unwrap();
    let (mut pictures, mut sound, mut last) = (0, 0, 0u64);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    while (pictures < 25 || sound < 20) && tokio::time::Instant::now() < deadline {
        match tokio::time::timeout(Duration::from_secs(3), stream.next()).await {
            Ok(Some(Ok(MediaUnit::Video { codec, ts90k, data }))) => {
                assert_eq!(codec, FrameCodec::H264);
                assert!(pictures == 0 || ts90k > last, "pictures go forward");
                if pictures == 0 {
                    assert!(camstead_cloudkeys::feed::is_keyframe(camstead_cloudkeys::VideoCodec::H264, &data));
                }
                last = ts90k;
                pictures += 1;
            }
            Ok(Some(Ok(MediaUnit::Audio { format, .. }))) => {
                assert_eq!(format.codec, SoundCodec::Pcma);
                sound += 1;
            }
            other => panic!("{other:?}"),
        }
    }
    assert!(pictures >= 25, "pictures: {pictures}");
    assert!(sound >= 20, "sound: {sound}");
    assert_eq!(cam.state().sessions_now, 1);
    assert_eq!(live.users(), 1);
    // A second viewer joins the same session.
    let mut second = frames.open(StreamId::Main, &link).await.unwrap();
    assert!(matches!(second.next().await, Some(Ok(MediaUnit::Video { .. }))));
    assert_eq!(live.sessions_started(), 1);
    drop(second);
    drop(stream);
    // Nobody watches: the session ends (EndSession) after the linger.
    for _ in 0..40 {
        if cam.state().sessions_now == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let st = cam.state();
    assert_eq!((st.sessions_now, st.sessions_ended, st.offers), (0, 1, 1), "{st:?}");
}
