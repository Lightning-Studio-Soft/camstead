//! Automations (ADR 0038, `contracts/fixtures/automations/`) and time lapse
//! (ADR 0039, `contracts/fixtures/timelapse/`): every fixture parses into
//! its type and serializes back to the same JSON. The app reads the same
//! files (`app/test/contracts/automation_fixtures_test.dart`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use camstead_core::api::Clip;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

fn fixtures(dir: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../contracts/fixtures")
        .join(dir)
}

fn round_trip<T: DeserializeOwned + Serialize>(file: &str, raw: &str) -> T {
    let original: Value = serde_json::from_str(raw).unwrap_or_else(|e| panic!("{file}: invalid JSON: {e}"));
    let typed: T = serde_json::from_str(raw).unwrap_or_else(|e| panic!("{file}: doesn't parse: {e}"));
    let back = serde_json::to_value(&typed).unwrap();
    assert_eq!(back, original, "{file}: round trip changed the JSON");
    typed
}

fn manifest(dir: &Path) -> BTreeMap<String, String> {
    let m: BTreeMap<String, String> = serde_json::from_str(&std::fs::read_to_string(dir.join("manifest.json")).unwrap()).unwrap();
    for entry in std::fs::read_dir(dir).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if name != "manifest.json" && name.ends_with(".json") {
            assert!(m.contains_key(&name), "{name} is not in manifest.json");
        }
    }
    m
}

#[test]
fn the_automation_fixtures_round_trip() {
    use camstead_core::automation::*;
    let dir = fixtures("automations");
    let manifest = manifest(&dir);
    let mut all = Vec::new();
    for (file, ty) in &manifest {
        let raw = std::fs::read_to_string(dir.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        match ty.as_str() {
            "Automation" => {
                round_trip::<Automation>(file, &raw);
            }
            "AutomationList" => {
                round_trip::<AutomationList>(file, &raw);
            }
            "AutomationRequest" => {
                let r = round_trip::<AutomationRequest>(file, &raw);
                r.validate().unwrap_or_else(|e| panic!("{file}: {e}"));
            }
            "AutomationPatch" => {
                round_trip::<AutomationPatch>(file, &raw);
            }
            "AutomationRun" => {
                round_trip::<AutomationRun>(file, &raw);
            }
            "Payload" => {
                round_trip::<Payload>(file, &raw);
            }
            other => panic!("{file}: manifest names unknown type {other}"),
        }
        all.push(serde_json::from_str::<Value>(&raw).unwrap().to_string());
    }
    let all = all.join("\n");
    // Shown rules carry no secret.
    let shown = std::fs::read_to_string(dir.join("automation.json")).unwrap();
    assert!(!shown.contains("\"secret\"") && shown.contains("\"hasSecret\": true"));
    // A request's defaults fill in.
    let request: AutomationRequest =
        serde_json::from_str(r#"{"name":"x","trigger":{"kind":"mode","mode":"away"},"actions":[{"action":"push"}]}"#).unwrap();
    assert!(request.enabled);
    assert_eq!(request.cooldown_seconds, DEFAULT_COOLDOWN_SECONDS);
    // Every action, cause and outcome appears somewhere.
    for action in [
        "push", "email", "record", "light", "preset", "privacy", "mode", "webhook", "mqtt", "siren",
    ] {
        assert!(all.contains(&format!("\"action\":\"{action}\"")), "{action}");
    }
    for kind in ["detection", "mode", "test"] {
        assert!(all.contains(&format!("\"kind\":\"{kind}\"")), "{kind}");
    }
    for outcome in ["ok", "failed", "skipped"] {
        assert!(all.contains(&format!("\"outcome\":\"{outcome}\"")), "{outcome}");
    }
    // v2 (ADR 0042): both ways of combining, every camera state.
    for m in ["any", "all"] {
        assert!(all.contains(&format!("\"match\":\"{m}\"")), "{m}");
    }
    for state in ["privacyOn", "privacyOff", "online", "offline", "seen", "notSeen"] {
        assert!(all.contains(&format!("\"state\":\"{state}\"")), "{state}");
    }
    let combined: AutomationRequest =
        serde_json::from_str(&std::fs::read_to_string(dir.join("automation_request_combined.json")).unwrap()).unwrap();
    assert_eq!(
        combined.trigger.window().map(|(n, w, o)| (n, w.num_seconds(), o)),
        Some((2, 30, true))
    );
    assert_eq!(combined.conditions.cameras.len(), 2);
}

#[test]
fn the_timelapse_fixtures_round_trip() {
    use camstead_core::timelapse::*;
    let dir = fixtures("timelapse");
    for (file, ty) in &manifest(&dir) {
        let raw = std::fs::read_to_string(dir.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        match ty.as_str() {
            "Timelapse" => {
                let t = round_trip::<Timelapse>(file, &raw);
                t.settings.validate().unwrap_or_else(|e| panic!("{file}: {e}"));
            }
            "TimelapseSettings" => {
                let s = round_trip::<TimelapseSettings>(file, &raw);
                s.validate().unwrap_or_else(|e| panic!("{file}: {e}"));
            }
            "Clip" => {
                round_trip::<Clip>(file, &raw);
            }
            other => panic!("{file}: manifest names unknown type {other}"),
        }
    }
    let clip: Clip = serde_json::from_str(&std::fs::read_to_string(dir.join("clip_timelapse.json")).unwrap()).unwrap();
    assert!(clip.timelapse && clip.kept && !clip.continuous);
    // Older clips read as no time lapse, and an ordinary clip never writes it.
    let plain: Clip = serde_json::from_str(&std::fs::read_to_string(fixtures("hub").join("clip.json")).unwrap()).unwrap();
    assert!(!plain.timelapse);
    assert!(!serde_json::to_string(&plain).unwrap().contains("timelapse"));
}
