//! `contracts/fixtures/links/splits.json`: the app splits pasted links the
//! same way (`app/test/features/cameras/stream_link_test.dart`).

use camstead_rtsp::link::split_login;

#[test]
fn every_recorded_link_splits_as_the_contract_says() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../contracts/fixtures/links/splits.json");
    let fixture: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(cases.len() >= 10);
    for c in cases {
        let raw = c["raw"].as_str().unwrap();
        let s = split_login(raw);
        assert_eq!(s.url, c["url"].as_str().unwrap(), "{raw}");
        assert_eq!(s.username.as_deref(), c["username"].as_str(), "{raw}");
        assert_eq!(s.password.as_deref(), c["password"].as_str(), "{raw}");
    }
}
