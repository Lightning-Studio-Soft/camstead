//! The ONVIF driver against a fake camera (ADR 0051; `support/fake_onvif.rs`):
//! every call's login checked (WS-Security on the camera's own clock, an
//! hour ahead; HTTP Digest when asked). Presets, the home position, events
//! with SimpleItems, Media 2 and the H.265 to H.264 switch, and a refused
//! login that isn't tried again in a loop.

#[path = "support/fake_onvif.rs"]
mod fake;

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::time::Duration;

use camstead_core::api::{Detection, PtzRequest, StreamId};
use camstead_core::driver::{ConnectRequest, DriverError, DriverEvent, DriverFactory};
use camstead_core::ptz::GuardPatch;
use camstead_onvif::OnvifFactory;
use fake::{Kind, PASSWORD, USER, start, tapo_message};
use futures::StreamExt;

fn request(host: &str, password: &str) -> ConnectRequest {
    ConnectRequest {
        host: host.into(),
        username: USER.into(),
        password: password.into(),
        options: serde_json::Value::Null,
    }
}

#[tokio::test]
async fn a_camera_on_digest_with_a_clock_an_hour_ahead() {
    let (cam, host) = start(Kind {
        digest: true,
        ..Default::default()
    })
    .await;
    let factory = OnvifFactory::new();
    assert!(factory.probe(&host).await);
    let (driver, info) = factory.connect(&request(&host, PASSWORD)).await.unwrap();
    // Signed on the camera's clock and with Digest: everything read.
    assert_eq!(info.model.as_deref(), Some("Fakecam FC-1"));
    let ptz = info.capabilities.ptz.clone().unwrap();
    assert!(ptz.pan && ptz.presets && ptz.guard, "{ptz:?}");
    assert!(!info.capabilities.snapshot && !info.capabilities.talk && !info.capabilities.codec_switch);
    // Tried although it said no pull point; its topics give the kinds.
    assert_eq!(
        info.capabilities.detections.iter().copied().collect::<BTreeSet<_>>(),
        BTreeSet::from([Detection::Motion, Detection::Person, Detection::Vehicle, Detection::Pet])
    );
    assert_eq!(
        info.streams.iter().map(|s| (s.id, s.width, s.codec.as_str())).collect::<Vec<_>>(),
        [(StreamId::Main, 1920, "h264"), (StreamId::Sub, 640, "h264")]
    );
    // The stream address loses the credentials it came with.
    assert_eq!(driver.stream_source(StreamId::Main).url, "rtsp://127.0.0.1:1/main");
    assert_eq!(cam.refusals.load(Ordering::SeqCst), 0);
    assert_eq!(
        cam.bad_digests.load(Ordering::SeqCst),
        0,
        "every Digest answer right, the pull point's too"
    );
    assert!(cam.calls("PullMessages") >= 1);
    // A restart rebuilds it from what's kept, and it learns Digest again.
    let driver = factory.restore(&host, USER, PASSWORD, &info.extra).unwrap();
    assert_eq!(driver.stream_source(StreamId::Sub).url, "rtsp://127.0.0.1:1/sub");
    let presets = driver.ptz_presets().await.unwrap();
    assert_eq!(presets.max_presets, 8);
    assert_eq!(
        presets.presets.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
        ["Gate", "Drive"]
    );
    assert_eq!(presets.presets[0].id, 1, "a numeric token is its number");
    assert!(presets.presets[1].id >= 0x8000_0000);
}

#[tokio::test]
async fn presets_and_the_home_position() {
    let (cam, host) = start(Kind::default()).await;
    let factory = OnvifFactory::new();
    let (driver, _) = factory.connect(&request(&host, PASSWORD)).await.unwrap();
    // Save: the camera makes the token.
    let saved = driver.save_ptz_preset(" Porch ").await.unwrap();
    assert_eq!(saved.name, "Porch");
    assert!(cam.presets.lock().unwrap().iter().any(|(t, n)| t == "Preset_10" && n == "Porch"));
    // Rename: turned to first, then saved again under the new name.
    let drive = driver.ptz_presets().await.unwrap().presets[1].clone();
    let renamed = driver.rename_ptz_preset(drive.id, "Driveway").await.unwrap();
    assert_eq!((renamed.id, renamed.name.as_str()), (drive.id, "Driveway"));
    let sets = cam.sets.lock().unwrap().clone();
    assert!(
        sets.iter()
            .any(|b| b.contains("<GotoPreset") && b.contains("<PresetToken>Preset_A</PresetToken>"))
    );
    assert!(cam.calls("GetStatus") >= 2, "waited for the camera to stop");
    // Go to one by its number, then remove it.
    driver.ptz(&PtzRequest::Preset { preset: saved.id }).await.unwrap();
    assert!(
        cam.sets
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .contains("<PresetToken>Preset_10</PresetToken>")
    );
    driver.delete_ptz_preset(saved.id).await.unwrap();
    assert!(!cam.presets.lock().unwrap().iter().any(|(t, _)| t == "Preset_10"));
    // Names the hub can't keep are refused before the camera sees them.
    assert!(matches!(driver.save_ptz_preset("").await, Err(DriverError::InvalidSetting(_))));
    // The home position: set here, gone to; no return by itself.
    let guard = driver.ptz_guard().await.unwrap();
    assert!(guard.set && !guard.enabled);
    let patch = |enabled: Option<bool>, set_here: bool| GuardPatch {
        revision: guard.revision.clone(),
        enabled,
        return_after: None,
        set_here,
    };
    driver.set_ptz_guard(&patch(None, true)).await.unwrap();
    assert!(cam.sets.lock().unwrap().last().unwrap().contains("<SetHomePosition"));
    assert!(matches!(
        driver.set_ptz_guard(&patch(Some(true), false)).await,
        Err(DriverError::InvalidSetting(_))
    ));
    driver.ptz(&PtzRequest::Guard).await.unwrap();
    assert!(cam.sets.lock().unwrap().last().unwrap().contains("<GotoHomePosition"));
}

#[tokio::test]
async fn events_named_in_their_items_come_and_go() {
    let (cam, host) = start(Kind {
        hold_pulls: true,
        ..Default::default()
    })
    .await;
    let factory = OnvifFactory::new();
    let (driver, _) = factory.connect(&request(&host, PASSWORD)).await.unwrap();
    for (item, value) in [
        ("IsVehicle", "true"),
        ("IsPackageDeliver", "true"),
        ("IsPet", "true"),
        ("IsVehicle", "false"),
        ("IsPet", "false"),
    ] {
        cam.push(tapo_message(item, value));
    }
    cam.push(fake::line_crossed());
    let mut events = driver.events().await.unwrap();
    let mut next = async || match tokio::time::timeout(Duration::from_secs(10), events.next()).await {
        Ok(Some(DriverEvent::Detections(d))) => d,
        other => panic!("no detections: {other:?}"),
    };
    assert_eq!(next().await, BTreeSet::from([Detection::Vehicle]));
    // A parcel isn't one of the hub's kinds: nothing until the pet.
    assert_eq!(next().await, BTreeSet::from([Detection::Vehicle, Detection::Pet]));
    assert_eq!(next().await, BTreeSet::from([Detection::Pet]));
    assert_eq!(next().await, BTreeSet::new());
    // A line crossed: motion for a moment, then nothing, by itself.
    assert_eq!(next().await, BTreeSet::from([Detection::Motion]));
    let started = std::time::Instant::now();
    assert_eq!(next().await, BTreeSet::new());
    let took = started.elapsed();
    assert!(took >= Duration::from_secs(3) && took < Duration::from_secs(8), "{took:?}");
}

#[tokio::test]
async fn an_h265_camera_switches_to_h264() {
    let (cam, host) = start(Kind {
        h265: true,
        ..Default::default()
    })
    .await;
    let factory = OnvifFactory::new();
    let (driver, info) = factory.connect(&request(&host, PASSWORD)).await.unwrap();
    // Streamed from Media 2, which shows the H.265 encoders (Media 1 lists
    // only the small one, as H.264); the switch is offered.
    assert!(info.capabilities.codec_switch);
    assert_eq!(
        info.streams.iter().map(|s| (s.id, s.width, s.codec.as_str())).collect::<Vec<_>>(),
        [(StreamId::Main, 2560, "h265"), (StreamId::Sub, 640, "h265")]
    );
    assert!(cam.calls("GetStreamUri") >= 2);
    let codec = driver.video_codec().await.unwrap();
    assert!(codec.can_switch && codec.sends_h265(), "{codec:?}");
    assert_eq!(
        codec.encoders.iter().map(|e| (e.codec.as_str(), e.width)).collect::<Vec<_>>(),
        [("h265", 2560), ("h265", 640)]
    );
    assert_eq!(codec.encoders[0].codecs, ["h264", "h265"]);
    // Nothing to read again before a switch.
    assert!(driver.refresh_info().await.unwrap().is_none());
    let after = driver.set_video_codec("h264").await.unwrap();
    assert!(!after.sends_h265() && !after.can_switch, "{after:?}");
    let sets = cam.sets.lock().unwrap().clone();
    assert_eq!(sets.len(), 2, "both encoders, once each");
    assert!(sets[0].contains("http://www.onvif.org/ver20/media/wsdl") && sets[0].contains("<tt:Encoding>H264</tt:Encoding>"));
    assert!(
        sets[0].contains(r#"<Configuration token="enc_main" GovLength="40" Profile="High""#),
        "{}",
        sets[0]
    );
    assert!(sets[0].contains("<tt:Width>2560</tt:Width>"));
    // The hub reads it again: main is the big encoder now, through Media 2.
    let info = driver.refresh_info().await.unwrap().unwrap();
    assert_eq!(
        info.streams.iter().map(|s| (s.id, s.width, s.codec.as_str())).collect::<Vec<_>>(),
        [(StreamId::Main, 2560, "h264"), (StreamId::Sub, 640, "h264")]
    );
    assert!(!info.capabilities.codec_switch);
    assert_eq!(driver.stream_source(StreamId::Main).url, "rtsp://127.0.0.1:1/main");
    assert!(driver.refresh_info().await.unwrap().is_none(), "once");
    // A camera with nothing to switch says so.
    assert!(matches!(driver.set_video_codec("h264").await, Err(DriverError::Unsupported(_))));
    assert!(matches!(driver.set_video_codec("h265").await, Err(DriverError::InvalidSetting(_))));
}

#[tokio::test]
async fn a_refused_login_is_not_tried_again_in_a_loop() {
    let (cam, host) = start(Kind::default()).await;
    let factory = OnvifFactory::new();
    // The wrong password: refused once (the camera's clock didn't move,
    // so no second try).
    let err = factory.connect(&request(&host, "wrong")).await.err().unwrap();
    assert_eq!(err, DriverError::AuthFailed);
    assert_eq!(cam.refusals.load(Ordering::SeqCst), 1);
    // A camera added before whose password changed since: the first call is
    // refused, the next ones aren't sent.
    let (good, info) = factory.connect(&request(&host, PASSWORD)).await.unwrap();
    drop(good);
    let refused_before = cam.refusals.load(Ordering::SeqCst);
    let stale = factory.restore(&host, USER, "changed-since", &info.extra).unwrap();
    for _ in 0..5 {
        assert!(matches!(stale.events().await, Err(DriverError::AuthFailed)));
        assert!(matches!(stale.ptz_presets().await, Err(DriverError::AuthFailed)));
    }
    assert_eq!(
        cam.refusals.load(Ordering::SeqCst),
        refused_before + 1,
        "one refusal, then none sent"
    );
    // Refused everything (the camera's ONVIF user missing): the same.
    let (strict, strict_host) = start(Kind {
        refuse: true,
        ..Default::default()
    })
    .await;
    assert_eq!(
        factory.connect(&request(&strict_host, PASSWORD)).await.err(),
        Some(DriverError::AuthFailed)
    );
    assert_eq!(strict.refusals.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn without_get_snapshot_uri_falls_back_to_preset_picture_address() {
    let (cam, host) = start(Kind {
        h265: true,
        preset_picture: true,
        ..Default::default()
    })
    .await;
    let factory = OnvifFactory::new();
    let mut req = request(&host, PASSWORD);
    let tpl = format!("http://{host}/cgi-bin/snapshot.cgi?usr={{user}}&pwd={{pass}}");
    req.options = serde_json::json!({ camstead_rtsp::SNAPSHOT_URL: tpl });
    let (driver, info) = factory.connect(&req).await.unwrap();
    assert!(info.capabilities.snapshot, "preset picture address answered");
    // Placeholders stay in `extra`, never the camera's password (rule 3).
    let extra_str = info.extra.to_string();
    assert!(extra_str.contains("usr={user}&pwd={pass}"), "{extra_str}");
    assert!(!extra_str.contains(PASSWORD), "{extra_str}");
    let jpeg = driver.snapshot(StreamId::Sub).await.unwrap();
    assert_eq!(jpeg.as_ref(), fake::PRESET_JPEG);
    assert_eq!(cam.picture_refusals.load(Ordering::SeqCst), 0);

    // Switching H.265 -> H.264 re-reads the camera and keeps the preset snapshot.
    driver.set_video_codec("h264").await.unwrap();
    let refreshed = driver.refresh_info().await.unwrap().unwrap();
    assert!(refreshed.capabilities.snapshot);
    assert_eq!(driver.snapshot(StreamId::Sub).await.unwrap().as_ref(), fake::PRESET_JPEG);

    // Restoring from `extra` still fills `{user}`/`{pass}` on the request.
    let restored = factory.restore("127.0.0.1", USER, PASSWORD, &refreshed.extra).unwrap();
    assert_eq!(restored.snapshot(StreamId::Main).await.unwrap().as_ref(), fake::PRESET_JPEG);

    // A refused preset picture login is tried once and leaves the camera connected without snapshots.
    let (refusing, ref_host) = start(Kind {
        refuse_picture: true,
        ..Default::default()
    })
    .await;
    let mut req2 = request(&ref_host, PASSWORD);
    req2.options = serde_json::json!({ camstead_rtsp::SNAPSHOT_URL: format!("http://{ref_host}/cgi-bin/snapshot.cgi") });
    let (_, info2) = factory.connect(&req2).await.unwrap();
    assert!(!info2.capabilities.snapshot);
    assert_eq!(refusing.picture_refusals.load(Ordering::SeqCst), 1, "tried once, not in a loop");
}
