//! The hub's node commissions the virtual camera with its manual code, as
//! a second admin, reads what it is, and leaves it again.

use std::time::Duration;

use camstead_matter::code::SetupCode;
use camstead_matter::fabric::Fabric;
use camstead_matter::fake::{FakeCamera, Options};
use camstead_matter::node::Node;
use camstead_matter::ops;

fn logs() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(std::env::var("RUST_LOG").unwrap_or_else(|_| "warn".into()))
        .with_test_writer()
        .try_init();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_hub_joins_a_camera_as_another_admin_and_leaves_it() {
    logs();
    let cam = FakeCamera::start(Options::default()).unwrap();
    let node = Node::start().unwrap();
    let code = SetupCode::parse(&cam.manual_code()).unwrap();
    let fabric = node
        .call(|ctx| Box::pin(async move { Fabric::create(ctx.crypto) }))
        .await
        .unwrap()
        .unwrap();
    let camera_node = 0x0000_1234_5678_9ABC;
    let addr = cam.addr();
    let f = fabric.clone();
    let index = node
        .call(move |ctx| Box::pin(async move { ops::commission(ctx, &f, addr, code.passcode, camera_node).await }))
        .await
        .unwrap()
        .unwrap();
    assert!(index >= 2, "the other app's fabric was first: {index}");
    tokio::time::sleep(Duration::from_millis(400)).await;
    let st = cam.state();
    assert_eq!(st.fabrics, vec!["Other app".to_string(), "Camstead".to_string()]);
    assert!(!st.window_open, "commissioning closes the window");

    let f = fabric.clone();
    let described = node
        .call(move |ctx| {
            Box::pin(async move {
                let i = ctx.install(&f)?;
                ops::describe(ctx, i, camera_node).await
            })
        })
        .await
        .unwrap()
        .unwrap();
    assert_eq!(described.vendor.as_deref(), Some("Camstead QA"));
    assert_eq!(described.product.as_deref(), Some("Virtual Camera"));
    assert_eq!(described.serial.as_deref(), Some("FAKE-MATTER-0001"));
    assert_eq!(described.camera, Some(1));
    assert_eq!(described.switches, vec![2]);
    assert!(described.zones);

    let f = fabric.clone();
    node.call(move |ctx| {
        Box::pin(async move {
            let i = ctx.install(&f)?;
            ops::remove_fabric(ctx, i, camera_node, index).await
        })
    })
    .await
    .unwrap()
    .unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(cam.state().fabrics, vec!["Other app".to_string()]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wrong_code_is_refused() {
    logs();
    let cam = FakeCamera::start(Options::default()).unwrap();
    let node = Node::start().unwrap();
    let fabric = node
        .call(|ctx| Box::pin(async move { Fabric::create(ctx.crypto) }))
        .await
        .unwrap()
        .unwrap();
    let addr = cam.addr();
    let r = node
        .call(move |ctx| Box::pin(async move { ops::commission(ctx, &fabric, addr, 20202022, 77).await }))
        .await
        .unwrap();
    assert!(matches!(r, Err(camstead_matter::node::NodeError::Refused(_))), "{r:?}");
    assert_eq!(cam.state().fabrics, vec!["Other app".to_string()]);
}
