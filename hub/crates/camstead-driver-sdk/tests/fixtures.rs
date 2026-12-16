//! Every message in `contracts/fixtures/driver/manifest.json` parses as a
//! JSON-RPC 2.0 message, its params / result / error parse into the named
//! type, and serialize back to the same JSON. The Python sample's tests read
//! the same files (`hub/drivers/sample-python/test_driver.py`).

use std::collections::BTreeMap;
use std::path::PathBuf;

use camstead_driver_sdk::LightState;
use camstead_driver_sdk::protocol::*;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../contracts/fixtures/driver")
}

fn round_trip<T: DeserializeOwned + Serialize>(file: &str, part: &Value) {
    let typed: T = serde_json::from_value(part.clone()).unwrap_or_else(|e| panic!("{file}: doesn't parse: {e}"));
    let back = serde_json::to_value(&typed).unwrap();
    assert_eq!(&back, part, "{file}: round trip changed the JSON");
}

#[test]
fn every_driver_fixture_round_trips() {
    let manifest: BTreeMap<String, String> = serde_json::from_str(&std::fs::read_to_string(dir().join("manifest.json")).unwrap()).unwrap();
    let on_disk = std::fs::read_dir(dir()).unwrap().count() - 1;
    assert_eq!(manifest.len(), on_disk, "every fixture is in the manifest");

    for (file, ty) in &manifest {
        let raw = std::fs::read_to_string(dir().join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        let line: Value = serde_json::from_str(&raw).unwrap();
        let (msg, versioned) = Message::parse(&line.to_string()).unwrap_or_else(|e| panic!("{file}: {e}"));
        assert!(versioned, "{file}: jsonrpc 2.0");
        // The message itself survives a trip through one line.
        let again: Value = serde_json::from_str(&msg.to_line()).unwrap();
        assert_eq!(again, line, "{file}: as a line");

        let part = match &msg {
            Message::Request { params, .. } | Message::Notification { params, .. } => params.clone(),
            Message::Response { outcome: Ok(r), .. } => r.clone(),
            Message::Response { outcome: Err(e), .. } => serde_json::to_value(e).unwrap(),
        };
        match ty.as_str() {
            "Empty" => assert_eq!(part, empty(), "{file}"),
            "InitializeParams" => round_trip::<InitializeParams>(file, &part),
            "InitializeResult" => round_trip::<InitializeResult>(file, &part),
            "DiscoverResult" => round_trip::<DiscoverResult>(file, &part),
            "ProbeParams" => round_trip::<ProbeParams>(file, &part),
            "ProbeResult" => round_trip::<ProbeResult>(file, &part),
            "ConnectParams" => round_trip::<ConnectParams>(file, &part),
            "CameraInfo" => round_trip::<CameraInfo>(file, &part),
            "RestoreParams" => round_trip::<RestoreParams>(file, &part),
            "StreamParams" => round_trip::<StreamParams>(file, &part),
            "StreamSourceResult" => round_trip::<StreamSourceResult>(file, &part),
            "SnapshotResult" => round_trip::<SnapshotResult>(file, &part),
            "PtzParams" => round_trip::<PtzParams>(file, &part),
            "SirenParams" => round_trip::<SirenParams>(file, &part),
            "CameraParams" => round_trip::<CameraParams>(file, &part),
            "PrivacyParams" => round_trip::<PrivacyParams>(file, &part),
            "OnResult" => round_trip::<OnResult>(file, &part),
            "SetLightParams" => round_trip::<SetLightParams>(file, &part),
            "LightState" => round_trip::<LightState>(file, &part),
            "EventParams" => round_trip::<EventParams>(file, &part),
            "EventsEndedParams" => round_trip::<EventsEndedParams>(file, &part),
            "RpcError" => round_trip::<RpcError>(file, &part),
            other => panic!("{file}: no check for {other}"),
        }
    }
}

#[test]
fn error_fixtures_map_to_the_hub_errors() {
    let read = |f: &str| -> RpcError {
        let v: Value = serde_json::from_str(&std::fs::read_to_string(dir().join(f)).unwrap()).unwrap();
        serde_json::from_value(v["error"].clone()).unwrap()
    };
    use camstead_driver_sdk::DriverError;
    assert_eq!(read("connect_auth_failed.json").to_driver_error(), DriverError::AuthFailed);
    assert_eq!(read("unknown_camera_error.json").kind(), Some(ErrorKind::UnknownCamera));
    assert!(matches!(
        read("method_not_found.json").to_driver_error(),
        DriverError::Unsupported(_)
    ));
}
