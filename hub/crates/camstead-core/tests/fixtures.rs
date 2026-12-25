//! Every fixture in `contracts/fixtures/hub/manifest.json` must parse into its
//! type and serialize back to the same JSON. The Dart app runs the same check.

use std::collections::BTreeMap;
use std::path::PathBuf;

use camstead_core::api::*;
use camstead_core::settings::{CameraSettings, SettingPatch};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../contracts/fixtures/hub")
}

fn round_trip<T: DeserializeOwned + Serialize>(file: &str, raw: &str) {
    let original: Value = serde_json::from_str(raw).unwrap_or_else(|e| panic!("{file}: invalid JSON: {e}"));
    let typed: T = serde_json::from_str(raw).unwrap_or_else(|e| panic!("{file}: doesn't parse: {e}"));
    let back = serde_json::to_value(&typed).unwrap();
    assert_eq!(back, original, "{file}: round trip changed the JSON");
}

#[test]
fn every_hub_fixture_round_trips() {
    let dir = fixtures_dir();
    let manifest: BTreeMap<String, String> = serde_json::from_str(&std::fs::read_to_string(dir.join("manifest.json")).unwrap()).unwrap();
    assert!(!manifest.is_empty());

    for (file, ty) in &manifest {
        let raw = std::fs::read_to_string(dir.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        match ty.as_str() {
            "ManualRecording" => round_trip::<ManualRecording>(file, &raw),
            "ManualRecordRequest" => round_trip::<ManualRecordRequest>(file, &raw),
            "CameraSettings" => round_trip::<CameraSettings>(file, &raw),
            "SettingPatch" => round_trip::<SettingPatch>(file, &raw),
            "DetectionSettings" => round_trip::<camstead_core::detection::DetectionSettings>(file, &raw),
            "SoundDetection" => round_trip::<camstead_core::sound_detection::SoundDetection>(file, &raw),
            "SoundDetectionPatch" => round_trip::<camstead_core::sound_detection::SoundDetectionPatch>(file, &raw),
            "DetectionPatch" => round_trip::<camstead_core::detection::DetectionPatch>(file, &raw),
            "PrivacyMasks" => round_trip::<camstead_core::detection::PrivacyMasks>(file, &raw),
            "PrivacyMasksPatch" => round_trip::<camstead_core::detection::PrivacyMasksPatch>(file, &raw),
            "HubZones" => round_trip::<camstead_core::hub_zones::HubZones>(file, &raw),
            "HubZonesPatch" => round_trip::<camstead_core::hub_zones::HubZonesPatch>(file, &raw),
            "Positions" => round_trip::<Vec<camstead_core::hub_zones::Position>>(file, &raw),
            "EventSearch" => round_trip::<camstead_core::local_ai::EventSearch>(file, &raw),
            "AiStatus" => round_trip::<camstead_core::local_ai::AiStatus>(file, &raw),
            "AiPatch" => round_trip::<camstead_core::local_ai::AiPatch>(file, &raw),
            "CameraAi" => round_trip::<camstead_core::local_ai::CameraAi>(file, &raw),
            "EventCounts" => round_trip::<camstead_core::local_ai::EventCounts>(file, &raw),
            "CloudAiSwitch" => round_trip::<camstead_core::local_ai::CloudAiSwitch>(file, &raw),
            // Email alerts and FTP uploads.
            "CameraEmail" => round_trip::<camstead_core::delivery::CameraEmail>(file, &raw),
            "CameraEmailPatch" => round_trip::<camstead_core::delivery::CameraEmailPatch>(file, &raw),
            "CameraFtp" => round_trip::<camstead_core::delivery::CameraFtp>(file, &raw),
            "CameraFtpPatch" => round_trip::<camstead_core::delivery::CameraFtpPatch>(file, &raw),
            "HubEmail" => round_trip::<camstead_core::delivery::HubEmail>(file, &raw),
            "HubEmailRequest" => round_trip::<camstead_core::delivery::HubEmailRequest>(file, &raw),
            "TestOutcome" => round_trip::<camstead_core::delivery::TestOutcome>(file, &raw),
            // PTZ presets, guard, patrol; siren and light settings (2026-10-17).
            "PtzPresets" => round_trip::<camstead_core::ptz::PtzPresets>(file, &raw),
            "PresetRequest" => round_trip::<camstead_core::ptz::PresetRequest>(file, &raw),
            "PtzGuard" => round_trip::<camstead_core::ptz::PtzGuard>(file, &raw),
            "GuardPatch" => round_trip::<camstead_core::ptz::GuardPatch>(file, &raw),
            "PtzPatrol" => round_trip::<camstead_core::ptz::PtzPatrol>(file, &raw),
            "PatrolPatch" => round_trip::<camstead_core::ptz::PatrolPatch>(file, &raw),
            "SirenSettings" => round_trip::<camstead_core::siren::SirenSettings>(file, &raw),
            "SirenPatch" => round_trip::<camstead_core::siren::SirenPatch>(file, &raw),
            "LightSettings" => round_trip::<camstead_core::light::LightSettings>(file, &raw),
            "LightSettingsPatch" => round_trip::<camstead_core::light::LightSettingsPatch>(file, &raw),
            // Camera administration and advanced network (2026-10-17, ADR 0041).
            "CameraUsers" => round_trip::<camstead_core::admin::CameraUsers>(file, &raw),
            "NewCameraUser" => round_trip::<camstead_core::admin::NewCameraUser>(file, &raw),
            "PasswordRequest" => round_trip::<camstead_core::admin::PasswordRequest>(file, &raw),
            "CameraPasswordRequest" => round_trip::<camstead_core::api::CameraPasswordRequest>(file, &raw),
            "CameraTime" => round_trip::<camstead_core::admin::CameraTime>(file, &raw),
            "CameraTimePatch" => round_trip::<camstead_core::admin::CameraTimePatch>(file, &raw),
            "Firmware" => round_trip::<camstead_core::admin::Firmware>(file, &raw),
            "FirmwareCheck" => round_trip::<camstead_core::admin::FirmwareCheck>(file, &raw),
            "FactoryResetRequest" => round_trip::<camstead_core::admin::FactoryResetRequest>(file, &raw),
            "NetworkSettings" => round_trip::<camstead_core::network::NetworkSettings>(file, &raw),
            "NetworkPatch" => round_trip::<camstead_core::network::NetworkPatch>(file, &raw),
            "NetworkMove" => round_trip::<camstead_core::network::NetworkMove>(file, &raw),
            // The camera's Wi-Fi (2026-10-18, ADR 0045).
            "CameraWifi" => round_trip::<camstead_core::wifi::CameraWifi>(file, &raw),
            "WifiChange" => round_trip::<camstead_core::wifi::WifiChange>(file, &raw),
            "WifiNetworks" => round_trip::<camstead_core::wifi::WifiNetworks>(file, &raw),
            // The brand catalog (ADR 0052).
            "CatalogResponse" => round_trip::<camstead_core::catalog::CatalogResponse>(file, &raw),
            // Camera time from the hub (ADR 0043).
            "HubTime" => round_trip::<camstead_core::hub_time::HubTime>(file, &raw),
            "HubTimePatch" => round_trip::<camstead_core::hub_time::HubTimePatch>(file, &raw),
            // The camera's own rules (2026-10-17, ADR 0042).
            // The camera's video codec (2026-10-18, ADR 0051).
            "CameraCodec" => round_trip::<camstead_core::codec::CameraCodec>(file, &raw),
            "CodecRequest" => round_trip::<camstead_core::codec::CodecRequest>(file, &raw),
            "CameraRules" => round_trip::<camstead_core::camera_rules::CameraRules>(file, &raw),
            "CameraRulePatch" => round_trip::<camstead_core::camera_rules::CameraRulePatch>(file, &raw),
            "Hub" => round_trip::<Hub>(file, &raw),
            "IceConfig" => round_trip::<IceConfig>(file, &raw),
            "CloudSettings" => round_trip::<CloudSettings>(file, &raw),
            "CloudRequest" => round_trip::<CloudRequest>(file, &raw),
            "CloudAlerts" => round_trip::<CloudAlerts>(file, &raw),
            "CloudAlertsRequest" => round_trip::<CloudAlertsRequest>(file, &raw),
            "Camera" => round_trip::<Camera>(file, &raw),
            "CameraList" => round_trip::<CameraList>(file, &raw),
            // RTSPS (ADR 0055).
            "CertificateAccept" => round_trip::<CertificateAccept>(file, &raw),
            "PairRequest" => round_trip::<PairRequest>(file, &raw),
            "PairResponse" => round_trip::<PairResponse>(file, &raw),
            // Access requests (ADR 0107).
            "PairRequested" => round_trip::<PairRequested>(file, &raw),
            "PairRequestStatus" => round_trip::<PairRequestStatus>(file, &raw),
            "PairRequestList" => round_trip::<PairRequestList>(file, &raw),
            "AddCameraRequest" => round_trip::<AddCameraRequest>(file, &raw),
            "DiscoveryResponse" => round_trip::<DiscoveryResponse>(file, &raw),
            "PtzRequest" => round_trip::<PtzRequest>(file, &raw),
            "SirenRequest" => round_trip::<SirenRequest>(file, &raw),
            "PrivacyRequest" => round_trip::<PrivacyRequest>(file, &raw),
            "LightState" => round_trip::<LightState>(file, &raw),
            "LightRequest" => round_trip::<LightRequest>(file, &raw),
            "LiveOffer" => round_trip::<LiveOffer>(file, &raw),
            "LiveAnswer" => round_trip::<LiveAnswer>(file, &raw),
            "Event" => round_trip::<Event>(file, &raw),
            "EventPage" => round_trip::<EventPage>(file, &raw),
            "Mode" => round_trip::<Mode>(file, &raw),
            "ModeRequest" => round_trip::<ModeRequest>(file, &raw),
            "ModeAutomation" => round_trip::<ModeAutomation>(file, &raw),
            "PresenceRequest" => round_trip::<PresenceRequest>(file, &raw),
            "StorageTarget" => round_trip::<StorageTarget>(file, &raw),
            "AuditPage" => round_trip::<AuditPage>(file, &raw),
            "RecordingList" => round_trip::<RecordingList>(file, &raw),
            "RecordingDays" => round_trip::<RecordingDays>(file, &raw),
            "CloudRecording" => round_trip::<camstead_core::recording::CloudRecording>(file, &raw),
            "CloudClipList" => round_trip::<camstead_core::recording::CloudClipList>(file, &raw),
            "CloudRecordingKeys" => round_trip::<camstead_core::recording::CloudRecordingKeys>(file, &raw),
            "DeviceList" => round_trip::<DeviceList>(file, &raw),
            "PairingCode" => round_trip::<PairingCode>(file, &raw),
            "PushRegistration" => round_trip::<PushRegistration>(file, &raw),
            "NotificationSettings" => round_trip::<NotificationSettings>(file, &raw),
            "SnoozeRequest" => round_trip::<SnoozeRequest>(file, &raw),
            "WsMessage" => round_trip::<WsMessage>(file, &raw),
            "ErrorBody" => round_trip::<ErrorBody>(file, &raw),
            "CloudVideoRequest" => round_trip::<CloudVideoRequest>(file, &raw),
            "Clip" => round_trip::<Clip>(file, &raw),
            "ClipPage" => round_trip::<ClipPage>(file, &raw),
            "ClipPatch" => round_trip::<ClipPatch>(file, &raw),
            "TrimRequest" => round_trip::<TrimRequest>(file, &raw),
            "Storage" => round_trip::<Storage>(file, &raw),
            "DeviceAccessPatch" => round_trip::<DeviceAccessPatch>(file, &raw),
            "InviteRequest" => round_trip::<InviteRequest>(file, &raw),
            "Group" => round_trip::<Group>(file, &raw),
            "GroupList" => round_trip::<GroupList>(file, &raw),
            "GroupRequest" => round_trip::<GroupRequest>(file, &raw),
            "GroupOrder" => round_trip::<GroupOrder>(file, &raw),
            "Device" => round_trip::<Device>(file, &raw),
            "DeviceChannels" => round_trip::<DeviceChannels>(file, &raw),
            "RelayIceRequest" => round_trip::<RelayIceRequest>(file, &raw),
            "AccountLink" => round_trip::<AccountLink>(file, &raw),
            "LinkAccountRequest" => round_trip::<LinkAccountRequest>(file, &raw),
            "MyAccount" => round_trip::<MyAccount>(file, &raw),
            "RejoinRequest" => round_trip::<RejoinRequest>(file, &raw),
            "JoinApproval" => round_trip::<JoinApproval>(file, &raw),
            "BackupSettings" => round_trip::<BackupSettings>(file, &raw),
            "BackupRequest" => round_trip::<BackupRequest>(file, &raw),
            "RestoreRequest" => round_trip::<RestoreRequest>(file, &raw),
            "RestoreResponse" => round_trip::<RestoreResponse>(file, &raw),
            "HistoryAccess" => round_trip::<HistoryAccess>(file, &raw),
            other => panic!("{file}: manifest names unknown type {other}"),
        }
    }

    // Every file in the folder is listed in the manifest.
    for entry in std::fs::read_dir(&dir).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if name != "manifest.json" && name.ends_with(".json") {
            assert!(manifest.contains_key(&name), "{name} is not in manifest.json");
        }
    }
}

// ---- share device v2 (2026-10-17, ADR 0042)

/// Limited devices name what they may do; full ones leave it out, so older
/// apps and hubs read and write the same JSON.
#[test]
fn share_device_fixtures_say_what_each_device_may_do() {
    fn read<T: DeserializeOwned>(file: &str) -> T {
        serde_json::from_str(&std::fs::read_to_string(fixtures_dir().join(file)).unwrap()).unwrap()
    }
    let limited: Device = read("device_limited.json");
    assert_eq!(
        limited.permissions,
        Permissions {
            live: true,
            history: false
        }
    );
    assert_eq!(limited.watching.len(), 1);
    let full: Device = read("device.json");
    assert!(full.permissions.is_full() && full.watching.is_empty());
    let invite: InviteRequest = read("invite_request_live_only.json");
    assert!(invite.permissions.live && !invite.permissions.history);
    let plain: InviteRequest = read("invite_request.json");
    assert!(plain.permissions.is_full(), "absent: both");
    let patch: DeviceAccessPatch = read("device_access_patch_permissions.json");
    assert_eq!(patch.permissions.map(|p| p.history), Some(false));
    assert!(patch.role.is_none() && patch.scope.is_none());
    assert!(
        Permissions {
            live: false,
            history: false
        }
        .validate()
        .is_err()
    );
    let off: ErrorBody = read("error_history_off.json");
    assert_eq!(off.error.code, "history_off");
    let rules: camstead_core::camera_rules::CameraRules = read("camera_rules.json");
    assert_eq!(rules.rules.iter().filter(|r| r.enabled).count(), 1);
    let camera: Camera = read("camera_with_rules.json");
    assert!(camera.capabilities.camera_rules);
    let plain: Camera = read("camera.json");
    assert!(!plain.capabilities.camera_rules);
}

// ---- per-camera permissions (2026-10-18, ADR 0046)

/// "Live and history on the porch, history only on the garden": the
/// porch follows the default, the garden has its own entry; devices and
/// invites without one leave `cameraPermissions` out.
/// Access requests (ADR 0107): a new app asks with its own token's hash;
/// an older one's request has neither field, so it reads the same.
#[test]
fn access_request_fixtures() {
    fn read<T: DeserializeOwned>(file: &str) -> T {
        serde_json::from_str(&std::fs::read_to_string(fixtures_dir().join(file)).unwrap()).unwrap()
    }
    let asking: PairRequest = read("pair_request_asking.json");
    assert_eq!(asking.requests, Some(1));
    assert_eq!(asking.token_hash.as_deref().map(str::len), Some(64));
    let old: PairRequest = read("pair_request.json");
    assert_eq!((old.requests, old.token_hash), (None, None));
    let requested: PairRequested = read("pair_requested.json");
    assert_eq!(requested.expires_at - requested.hub.time, chrono::Duration::hours(24));
    let pending: PairRequestStatus = read("pair_request_status.json");
    assert_eq!(
        (pending.state, pending.role, pending.device_id),
        (PairRequestState::Pending, None, None)
    );
    let approved: PairRequestStatus = read("pair_request_status_approved.json");
    assert_eq!((approved.state, approved.role), (PairRequestState::Approved, Some(Role::Viewer)));
    let list: PairRequestList = read("pair_request_list.json");
    assert_eq!(list.requests.iter().map(|r| r.away).collect::<Vec<_>>(), [false, true]);
    match read::<WsMessage>("ws_pair_request.json") {
        WsMessage::PairRequest { request } => assert_eq!(request, list.requests[0]),
        other => panic!("{other:?}"),
    }
    match read::<WsMessage>("ws_pair_request_closed.json") {
        WsMessage::PairRequestClosed { request_id, state } => {
            assert_eq!(
                (request_id.as_str(), state),
                (list.requests[0].id.as_str(), PairRequestState::Approved)
            );
        }
        other => panic!("{other:?}"),
    }
    let err: ErrorBody = read("error_approval_needed.json");
    assert_eq!(err.error.code, "approval_needed");
}

/// Desktop alerts from the live updates (ADR 0109): `notify` on `event` and
/// `ring`; an older hub's message, without it, alerts nothing.
#[test]
fn live_update_notify_fixtures() {
    fn read(file: &str) -> WsMessage {
        serde_json::from_str(&std::fs::read_to_string(fixtures_dir().join(file)).unwrap()).unwrap()
    }
    assert!(matches!(read("ws_event_notify.json"), WsMessage::Event { notify: true, .. }));
    assert!(matches!(read("ws_event.json"), WsMessage::Event { notify: false, .. }));
    assert!(matches!(
        read("ws_ring.json"),
        WsMessage::Ring {
            notify: true,
            quiet: false,
            ..
        }
    ));
    let mut older: Value = serde_json::from_str(&std::fs::read_to_string(fixtures_dir().join("ws_event_notify.json")).unwrap()).unwrap();
    older.as_object_mut().unwrap().remove("notify");
    let older: WsMessage = serde_json::from_value(older).unwrap();
    assert!(matches!(older, WsMessage::Event { notify: false, .. }));
}

#[test]
fn camera_permission_fixtures_say_what_each_camera_allows() {
    fn read<T: DeserializeOwned>(file: &str) -> T {
        serde_json::from_str(&std::fs::read_to_string(fixtures_dir().join(file)).unwrap()).unwrap()
    }
    let (porch, garden) = ("0192a8f0-0000-7000-8000-0000000000c1", "0192a8f0-0000-7000-8000-0000000000c2");
    let history_only = Permissions {
        live: false,
        history: true,
    };
    let mum: Device = read("device_camera_permissions.json");
    assert!(mum.permissions.is_full());
    assert_eq!(mum.camera_permissions.on(porch, mum.permissions), Permissions::FULL);
    assert_eq!(mum.camera_permissions.on(garden, mum.permissions), history_only);
    assert_eq!(
        mum.camera_permissions.on("a camera added later", mum.permissions),
        Permissions::FULL,
        "cameras without an entry follow the default"
    );
    let invite: InviteRequest = read("invite_request_camera_permissions.json");
    assert_eq!(invite.camera_permissions, mum.camera_permissions);
    let patch: DeviceAccessPatch = read("device_access_patch_camera_permissions.json");
    assert_eq!(patch.permissions, Some(Permissions::FULL));
    assert_eq!(patch.camera_permissions.as_ref(), Some(&mum.camera_permissions));
    for file in ["device.json", "device_limited.json"] {
        let d: Device = read(file);
        assert!(d.camera_permissions.is_empty(), "{file}");
        assert!(serde_json::to_value(&d).unwrap().get("cameraPermissions").is_none());
    }
    let old: DeviceAccessPatch = read("device_access_patch_permissions.json");
    assert!(old.camera_permissions.is_none(), "an older app's patch");

    // Each entry allows something; one that says what the default says,
    // or names a camera the scope leaves out, goes.
    let none = CameraPermissions(
        [(
            garden.to_string(),
            Permissions {
                live: false,
                history: false,
            },
        )]
        .into(),
    );
    assert!(none.validate().is_err() && mum.camera_permissions.validate().is_ok());
    let mut both = mum.camera_permissions.clone();
    both.0.insert(porch.into(), Permissions::FULL);
    both.0.insert("elsewhere".into(), history_only);
    let kept = both.normalized(Permissions::FULL, |c| c != "elsewhere");
    assert_eq!(kept, mum.camera_permissions);
}

/// The email and FTP fixtures are what a hub would accept: each patch
/// passes the checks against the settings it was made from, the hub's
/// request validates, and no reply carries a password.
#[test]
fn delivery_fixtures_are_consistent() {
    use camstead_core::delivery::*;
    fn read<T: DeserializeOwned>(file: &str) -> T {
        serde_json::from_str(&std::fs::read_to_string(fixtures_dir().join(file)).unwrap()).unwrap()
    }
    let email: CameraEmail = read("camera_email.json");
    assert!(email.schedule.iter().all(AlarmWeek::valid));
    assert_eq!(email.check(&read("camera_email_patch.json")), Ok(()));
    let ftp: CameraFtp = read("camera_ftp.json");
    assert!(ftp.in_use());
    assert_eq!(ftp.check(&read("camera_ftp_patch.json")), Ok(()));
    let hub: HubEmailRequest = read("hub_email_request.json");
    assert_eq!(hub.validate(), Ok(()));
    for reply in [
        "camera_email.json",
        "camera_ftp.json",
        "camera_ftp_cloud_recording.json",
        "hub_email.json",
        "hub_email_phone_only.json",
    ] {
        let raw: Value = read(reply);
        assert!(raw.get("password").is_none(), "{reply} carries a password");
    }
}

/// The detection fixtures describe what a hub would accept: their zones fit
/// their grids, and each patch passes the checks against the settings it
/// was made from.
#[test]
fn detection_fixtures_are_consistent() {
    use camstead_core::detection::*;
    fn read<T: DeserializeOwned>(file: &str) -> T {
        serde_json::from_str(&std::fs::read_to_string(fixtures_dir().join(file)).unwrap()).unwrap()
    }
    let settings: DetectionSettings = read("detection_settings.json");
    for t in &settings.types {
        let zone = t.zone.as_ref().unwrap();
        assert!(zone.accepts(&zone.cells), "{:?}", t.kind);
        assert!(t.target_size.is_none_or(|s| s.valid()), "{:?}", t.kind);
    }
    let person = settings.get(Detection::Person).unwrap();
    assert_eq!(person.check(&read("detection_patch.json")), Ok(()));
    let motion = settings.get(Detection::Motion).unwrap();
    assert_eq!(motion.check(&read("detection_patch_periods.json")), Ok(()));
    let masks: PrivacyMasks = read("privacy_masks.json");
    assert!(masks.areas.iter().all(MaskArea::valid));
    assert_eq!(masks.check(&read("privacy_masks_patch.json")), Ok(()));
}

#[test]
fn secrets_are_redacted_in_debug_output() {
    let req = AddCameraRequest {
        host: "192.0.2.157".into(),
        username: "admin".into(),
        password: "hunter2".into(),
        name: None,
        brand: None,
        main_url: None,
        sub_url: None,
        channel: Some(2),
        take_over: false,
        preset: None,
        cloud_password: Some("tp-link-secret".into()),
        maker_cloud: false,
        maker_code: Some("918273".into()),
        country: None,
        matter_code: None,
        oauth: Some(camstead_core::api::OAuthSignIn {
            client_id: Some("1-a.apps.googleusercontent.com".into()),
            subscription: None,
            code: Some("4/0Agoogle-code".into()),
        }),
        maker_key: Some(camstead_core::api::MakerApiKey {
            key_id: "fake-key-id".into(),
            api_key: "wyze-api-key-secret".into(),
        }),
        moved: None,
    };
    let dbg = format!("{req:?}");
    assert!(!dbg.contains("hunter2"), "{dbg}");
    assert!(!dbg.contains("918273"), "{dbg}");
    assert!(!dbg.contains("tp-link-secret"), "{dbg}");
    assert!(!dbg.contains("google-code"), "{dbg}");
    assert!(!dbg.contains("wyze-api-key-secret"), "{dbg}");
    let pw = camstead_core::api::CameraPasswordRequest {
        password: "hunter2".into(),
        cloud_password: Some("tp-link-secret".into()),
        maker_code: Some("654321".into()),
        oauth: Some(camstead_core::api::OAuthSignIn {
            code: Some("4/0Agoogle-code".into()),
            ..Default::default()
        }),
        maker_key: Some(camstead_core::api::MakerApiKey {
            key_id: "fake-key-id".into(),
            api_key: "wyze-api-key-secret".into(),
        }),
    };
    let dbg = format!("{pw:?}");
    assert!(
        !dbg.contains("hunter2")
            && !dbg.contains("tp-link-secret")
            && !dbg.contains("654321")
            && !dbg.contains("google-code")
            && !dbg.contains("wyze-api-key-secret"),
        "{dbg}"
    );
    // The homes secrets too (tokens, keys, tickets).
    for (file, secret_field) in [
        ("rejoin_request.json", "token"),
        ("backup_request.json", "key"),
        ("restore_request.json", "key"),
        ("restore_response.json", "token"),
        ("history_access.json", "key"),
        ("link_account_request.json", "ticket"),
    ] {
        let raw = std::fs::read_to_string(fixtures_dir().join(file)).unwrap();
        let value: Value = serde_json::from_str(&raw).unwrap();
        let secret = value[secret_field].as_str().unwrap().to_string();
        let dbg = match file {
            "rejoin_request.json" => format!("{:?}", serde_json::from_str::<RejoinRequest>(&raw).unwrap()),
            "backup_request.json" => format!("{:?}", serde_json::from_str::<BackupRequest>(&raw).unwrap()),
            "restore_request.json" => format!("{:?}", serde_json::from_str::<RestoreRequest>(&raw).unwrap()),
            "restore_response.json" => format!("{:?}", serde_json::from_str::<RestoreResponse>(&raw).unwrap()),
            "history_access.json" => format!("{:?}", serde_json::from_str::<HistoryAccess>(&raw).unwrap()),
            _ => format!("{:?}", serde_json::from_str::<LinkAccountRequest>(&raw).unwrap()),
        };
        assert!(!dbg.contains(&secret), "{file}: {dbg}");
    }
}

/// `claimed` carries the ticket to ask the owner to join; a take-over says so.
#[test]
fn claimed_error_and_take_over() {
    let raw = std::fs::read_to_string(fixtures_dir().join("error_claimed.json")).unwrap();
    let body: ErrorBody = serde_json::from_str(&raw).unwrap();
    assert_eq!(body.error.code, "claimed");
    assert!(body.error.claim.expect("a claim").ask.starts_with("ey"));
    let raw = std::fs::read_to_string(fixtures_dir().join("add_camera_request_takeover.json")).unwrap();
    let req: AddCameraRequest = serde_json::from_str(&raw).unwrap();
    assert!(req.take_over);
    assert!(req.password.is_empty());
    // Without it, it's false and left out.
    let raw = std::fs::read_to_string(fixtures_dir().join("add_camera_request.json")).unwrap();
    let req: AddCameraRequest = serde_json::from_str(&raw).unwrap();
    assert!(!req.take_over);
    assert!(serde_json::to_value(&req).unwrap().get("takeOver").is_none());
    // A join approval defaults to a viewer.
    let approval: JoinApproval = serde_json::from_str("{}").unwrap();
    assert_eq!(approval.role, Role::Viewer);
}

/// ADR 0060: the opt-in and the maker's code ride on the add; the opt-in is
/// off when it's left out, and neither the password nor the code prints.
#[test]
fn maker_cloud_add_and_code_error() {
    let raw = std::fs::read_to_string(fixtures_dir().join("add_camera_request_maker_cloud.json")).unwrap();
    let req: AddCameraRequest = serde_json::from_str(&raw).unwrap();
    assert!(req.maker_cloud);
    assert_eq!(req.maker_code.as_deref(), Some("123456"));
    assert_eq!(req.preset.as_deref(), Some("eufy-p2p"));
    assert_eq!(req.country.as_deref(), Some("DE"));
    let dbg = format!("{req:?}");
    assert!(!dbg.contains("not-a-real-password") && !dbg.contains("123456"), "{dbg}");
    let raw = std::fs::read_to_string(fixtures_dir().join("add_camera_request.json")).unwrap();
    let plain: AddCameraRequest = serde_json::from_str(&raw).unwrap();
    assert!(!plain.maker_cloud);
    let v = serde_json::to_value(&plain).unwrap();
    assert!(v.get("makerCloud").is_none() && v.get("makerCode").is_none());
    let raw = std::fs::read_to_string(fixtures_dir().join("error_maker_code_needed.json")).unwrap();
    let body: ErrorBody = serde_json::from_str(&raw).unwrap();
    assert_eq!(body.error.code, "maker_code_needed");
    assert_eq!(body.error.details.unwrap()["sentTo"], "s***@example.com");
    let raw = std::fs::read_to_string(fixtures_dir().join("catalog.json")).unwrap();
    let catalog: camstead_core::catalog::CatalogResponse = serde_json::from_str(&raw).unwrap();
    let xiaomi = catalog.brands.iter().flat_map(|b| &b.presets).find(|p| p.id == "xiaomi").unwrap();
    assert_eq!(xiaomi.maker_cloud.as_deref(), Some("Xiaomi"));
    // ADR 0075: Home Assistant's key is a server's access token.
    let ha = catalog
        .brands
        .iter()
        .flat_map(|b| &b.presets)
        .find(|p| p.id == "home-assistant")
        .unwrap();
    assert!(ha.api_key && ha.token && ha.driver.as_deref() == Some("homeassistant"));
    assert!(serde_json::to_value(xiaomi).unwrap().get("token").is_none());
}

/// "Get it ready" and Popular (2026-12-05): a brand's `popular` rank and its
/// `ready` steps, maker's page and match. A low match carries no page, a
/// brand without `popular` or `ready` (a hub that predates them) has none.
#[test]
fn catalog_brands_carry_popular_and_ready() {
    use camstead_core::catalog::{CatalogResponse, Confidence};
    let raw = std::fs::read_to_string(fixtures_dir().join("catalog.json")).unwrap();
    let catalog: CatalogResponse = serde_json::from_str(&raw).unwrap();
    let brand = |name: &str| catalog.brands.iter().find(|b| b.name == name).unwrap();
    let tapo = brand("TP-Link Tapo");
    assert_eq!(tapo.popular, Some(2));
    let ready = tapo.ready.as_ref().unwrap();
    assert_eq!(ready.confidence, Confidence::High);
    assert!(ready.url.as_deref().is_some_and(|u| u.starts_with("https://")));
    let steps = ready.steps.join("\n");
    assert!(steps.contains("Third-Party Services") && steps.contains("Tapo Lab"), "{steps}");
    let ha = brand("Home Assistant");
    assert_eq!((ha.popular, ha.ready.as_ref().unwrap().confidence), (None, Confidence::Medium));
    let acti = brand("ACTi");
    let low = acti.ready.as_ref().unwrap();
    assert_eq!((low.confidence, low.url.as_deref()), (Confidence::Low, None));
    // A brand from a hub that predates them parses with neither.
    let old: camstead_core::catalog::CatalogBrand = serde_json::from_str(r#"{"name":"X","presets":[]}"#).unwrap();
    assert!(old.popular.is_none() && old.ready.is_none());
    let v = serde_json::to_value(&old).unwrap();
    assert!(v.get("popular").is_none() && v.get("ready").is_none());
}

/// ADR 0063: a Matter camera's setup code rides on the add as
/// `matterCode`, with no login, and never prints; the catalog's entry
/// says the form asks for it.
#[test]
fn matter_add_and_catalog_entry() {
    let raw = std::fs::read_to_string(fixtures_dir().join("add_camera_request_matter.json")).unwrap();
    let req: AddCameraRequest = serde_json::from_str(&raw).unwrap();
    assert_eq!(req.matter_code.as_deref(), Some("34970112332"));
    assert_eq!(
        (req.preset.as_deref(), req.username.as_str(), req.host.as_str()),
        (Some("matter"), "", "")
    );
    assert!(!format!("{req:?}").contains("34970112332"));
    let raw = std::fs::read_to_string(fixtures_dir().join("add_camera_request.json")).unwrap();
    let plain: AddCameraRequest = serde_json::from_str(&raw).unwrap();
    assert!(serde_json::to_value(&plain).unwrap().get("matterCode").is_none());
    let raw = std::fs::read_to_string(fixtures_dir().join("catalog_matter.json")).unwrap();
    let catalog: camstead_core::catalog::CatalogResponse = serde_json::from_str(&raw).unwrap();
    let matter = &catalog.brands[0].presets[0];
    assert!(matter.setup_code && !matter.sign_in && !matter.api_key);
    assert_eq!(matter.driver.as_deref(), Some("matter"));
}

/// ADR 0068: SimpliSafe's add is the account's email, no password, and
/// after `maker_consent_needed` (SimpliSafe's own sign-in page) what that
/// page ended on, as `oauth.code`; the code never prints. Its catalog entry
/// asks for the email alone (`consent`); its camera's video is SimpliSafe's.
#[test]
fn simplisafe_add_consent_and_catalog_entry() {
    let read = |f: &str| std::fs::read_to_string(fixtures_dir().join(f)).unwrap();
    let req: AddCameraRequest = serde_json::from_str(&read("add_camera_request_simplisafe.json")).unwrap();
    assert_eq!(
        (req.preset.as_deref(), req.username.as_str(), req.password.as_str()),
        (Some("simplisafe"), "owner@example.com", "")
    );
    let oauth = req.oauth.clone().unwrap();
    assert!(oauth.code.unwrap().starts_with("com.simplisafe.mobile://") && oauth.client_id.is_none());
    assert!(!format!("{req:?}").contains("not-a-real-code"));
    let body: ErrorBody = serde_json::from_str(&read("error_maker_consent_needed_simplisafe.json")).unwrap();
    assert_eq!(body.error.code, "maker_consent_needed");
    assert!(
        body.error.details.unwrap()["url"]
            .as_str()
            .unwrap()
            .starts_with("https://auth.simplisafe.com/authorize?")
    );
    let catalog: camstead_core::catalog::CatalogResponse = serde_json::from_str(&read("catalog_simplisafe.json")).unwrap();
    let ss = &catalog.brands[0].presets[0];
    assert!(ss.consent && !ss.oauth && !ss.sign_in);
    assert_eq!(ss.driver.as_deref(), Some("simplisafe"));
    let camera: Camera = serde_json::from_str(&read("camera_simplisafe.json")).unwrap();
    assert_eq!(camera.capabilities.cloud_video.as_deref(), Some("simplisafe"));
    assert!(camera.capabilities.battery && !camera.capabilities.talk);
    assert_eq!(
        serde_json::to_value(&camera).unwrap(),
        serde_json::from_str::<Value>(&read("camera_simplisafe.json")).unwrap()
    );
}

/// ADR 0070: Wyze's add is the account's email and password with the
/// developer API key and its id from Wyze's console (`makerKey`), and the
/// code Wyze sent after `maker_code_needed`; neither the password, the key
/// nor the code prints. The sign-in again carries the key too. Its catalog
/// entry asks for the key beside the sign-in; its camera's video is Wyze's.
#[test]
fn wyze_add_with_the_developer_key_and_catalog_entry() {
    let read = |f: &str| std::fs::read_to_string(fixtures_dir().join(f)).unwrap();
    let req: AddCameraRequest = serde_json::from_str(&read("add_camera_request_wyze.json")).unwrap();
    assert_eq!(
        (req.preset.as_deref(), req.username.as_str(), req.maker_code.as_deref()),
        (Some("wyze-cloud"), "owner@example.com", Some("135790"))
    );
    let key = req.maker_key.clone().unwrap();
    assert_eq!(key.key_id, "fake-key-id-0001");
    let dbg = format!("{req:?}");
    assert!(
        !dbg.contains(&key.api_key) && !dbg.contains("Fake-wyze-pass-1") && !dbg.contains("135790"),
        "{dbg}"
    );
    assert_eq!(
        serde_json::to_value(&req).unwrap(),
        serde_json::from_str::<Value>(&read("add_camera_request_wyze.json")).unwrap()
    );
    let again: CameraPasswordRequest = serde_json::from_str(&read("password_request_wyze.json")).unwrap();
    assert_eq!(again.maker_key.as_ref().map(|k| k.key_id.as_str()), Some("fake-key-id-0001"));
    let body: ErrorBody = serde_json::from_str(&read("error_maker_code_needed_wyze.json")).unwrap();
    assert_eq!(body.error.code, "maker_code_needed");
    assert_eq!(body.error.details.unwrap()["sentTo"], "***89");
    let catalog: camstead_core::catalog::CatalogResponse = serde_json::from_str(&read("catalog_wyze.json")).unwrap();
    let w = &catalog.brands[0].presets[0];
    assert!(w.sign_in && w.maker_key && !w.oauth && !w.consent);
    assert_eq!(w.driver.as_deref(), Some("wyze"));
    assert!(catalog.brands[0].presets[1].driver.is_none(), "the RTSP firmware's preset");
    let camera: Camera = serde_json::from_str(&read("camera_wyze.json")).unwrap();
    assert_eq!(camera.capabilities.cloud_video.as_deref(), Some("wyze"));
    assert!(camera.capabilities.battery && !camera.capabilities.talk);
    assert!(!camera.capabilities.local_video, "a cloud-only camera says nothing of home");
    assert_eq!(
        serde_json::to_value(&camera).unwrap(),
        serde_json::from_str::<Value>(&read("camera_wyze.json")).unwrap()
    );
    // ADR 0082: at home over TUTK first; the cloud's way stays, off.
    let home: Camera = serde_json::from_str(&read("camera_wyze_home.json")).unwrap();
    assert!(home.capabilities.local_video && home.capabilities.talk);
    assert_eq!(home.capabilities.cloud_video.as_deref(), Some("wyze"));
    assert_eq!(home.cloud_video, Some(CloudVideo::Ask));
    assert_eq!(
        serde_json::to_value(&home).unwrap(),
        serde_json::from_str::<Value>(&read("camera_wyze_home.json")).unwrap()
    );
}

/// ADR 0064: Google Nest's add carries the owner's own OAuth client and,
/// after `maker_consent_needed` (Google's page in `details.url`), what the
/// browser ended on; the code never prints. Its catalog entry asks for it.
#[test]
fn nest_add_consent_and_catalog_entry() {
    let raw = std::fs::read_to_string(fixtures_dir().join("add_camera_request_nest.json")).unwrap();
    let req: AddCameraRequest = serde_json::from_str(&raw).unwrap();
    let oauth = req.oauth.clone().unwrap();
    assert!(oauth.client_id.unwrap().ends_with(".apps.googleusercontent.com"));
    assert!(oauth.subscription.unwrap().starts_with("projects/"));
    assert!(oauth.code.unwrap().contains("code="));
    let printed = format!("{req:?}");
    assert!(!printed.contains("4/0A") && !printed.contains("not-a-real-secret"), "{printed}");
    let raw = std::fs::read_to_string(fixtures_dir().join("password_request_oauth.json")).unwrap();
    let pw: CameraPasswordRequest = serde_json::from_str(&raw).unwrap();
    assert!(pw.password.is_empty() && pw.oauth.unwrap().code.is_some());
    let raw = std::fs::read_to_string(fixtures_dir().join("error_maker_consent_needed.json")).unwrap();
    let body: ErrorBody = serde_json::from_str(&raw).unwrap();
    assert_eq!(body.error.code, "maker_consent_needed");
    assert!(
        body.error.details.unwrap()["url"]
            .as_str()
            .unwrap()
            .starts_with("https://nestservices.google.com/partnerconnections/")
    );
    let raw = std::fs::read_to_string(fixtures_dir().join("catalog_nest.json")).unwrap();
    let catalog: camstead_core::catalog::CatalogResponse = serde_json::from_str(&raw).unwrap();
    let nest = &catalog.brands[0].presets[0];
    assert!(nest.oauth && !nest.sign_in && !nest.setup_code);
    assert_eq!(nest.driver.as_deref(), Some("nest"));
}

/// ADR 0067: Tuya's add is the owner's cloud project (the Access ID as the
/// user name, its secret as the password, never printed) through the
/// `tuya-cloud` sign-in preset; no linked camera is `not_in_account`; the
/// project's cameras come back with video through Tuya off until asked.
#[test]
fn tuya_project_add_and_catalog_entry() {
    let raw = std::fs::read_to_string(fixtures_dir().join("add_camera_request_tuya.json")).unwrap();
    let req: AddCameraRequest = serde_json::from_str(&raw).unwrap();
    assert_eq!((req.preset.as_deref(), req.host.as_str()), (Some("tuya-cloud"), ""));
    assert!(!format!("{req:?}").contains("not-a-real-tuya-secret"));
    let raw = std::fs::read_to_string(fixtures_dir().join("password_request_tuya.json")).unwrap();
    let pw: CameraPasswordRequest = serde_json::from_str(&raw).unwrap();
    assert!(pw.maker_code.is_none() && pw.oauth.is_none() && !pw.password.is_empty());
    let raw = std::fs::read_to_string(fixtures_dir().join("error_not_in_account.json")).unwrap();
    let body: ErrorBody = serde_json::from_str(&raw).unwrap();
    assert_eq!(body.error.code, "not_in_account");
    let raw = std::fs::read_to_string(fixtures_dir().join("catalog_tuya.json")).unwrap();
    let catalog: camstead_core::catalog::CatalogResponse = serde_json::from_str(&raw).unwrap();
    let cloud = catalog.brands[0].presets.iter().find(|p| p.id == "tuya-cloud").unwrap();
    assert!(cloud.sign_in && !cloud.oauth && !cloud.api_key);
    assert_eq!(cloud.driver.as_deref(), Some("tuya"));
    assert!(
        catalog.brands[0].presets.iter().any(|p| p.id == "tuya" && p.driver.is_none()),
        "the local one stays"
    );
    let raw = std::fs::read_to_string(fixtures_dir().join("camera_tuya.json")).unwrap();
    let cam: Camera = serde_json::from_str(&raw).unwrap();
    assert_eq!(cam.capabilities.cloud_video.as_deref(), Some("tuya"));
    assert!(!cam.capabilities.snapshot && cam.capabilities.battery);
    let raw = std::fs::read_to_string(fixtures_dir().join("device_channels_tuya.json")).unwrap();
    let device: DeviceChannels = serde_json::from_str(&raw).unwrap();
    assert_eq!((device.kind, device.channels.len()), (DeviceKind::Account, 2));
}

/// ADR 0072: Vivint's add is the account's email and password with the
/// owner's opt-in (`makerCloud`), then Vivint's code; the account's cameras
/// come back as channels, their video on the LAN (no cloud video).
#[test]
fn vivint_sign_in_with_the_opt_in_and_catalog_entry() {
    for (file, code) in [
        ("add_camera_request_vivint.json", None),
        ("add_camera_request_vivint_code.json", Some("246810")),
    ] {
        let raw = std::fs::read_to_string(fixtures_dir().join(file)).unwrap();
        let req: AddCameraRequest = serde_json::from_str(&raw).unwrap();
        assert_eq!(
            (req.preset.as_deref(), req.host.as_str(), req.maker_cloud),
            (Some("vivint"), "", true)
        );
        assert_eq!(req.maker_code.as_deref(), code);
        let shown = format!("{req:?}");
        assert!(!shown.contains("Fake-vivint-pass-1") && !shown.contains("246810"), "{shown}");
    }
    let raw = std::fs::read_to_string(fixtures_dir().join("catalog_vivint.json")).unwrap();
    let catalog: camstead_core::catalog::CatalogResponse = serde_json::from_str(&raw).unwrap();
    let p = &catalog.brands[0].presets[0];
    assert!(p.sign_in && !p.oauth && !p.api_key && !p.consent);
    assert_eq!((p.driver.as_deref(), p.maker_cloud.as_deref()), (Some("vivint"), Some("Vivint")));
    let raw = std::fs::read_to_string(fixtures_dir().join("camera_vivint.json")).unwrap();
    let cam: Camera = serde_json::from_str(&raw).unwrap();
    assert!(
        cam.capabilities.cloud_video.is_none() && cam.cloud_video.is_none(),
        "video on the LAN"
    );
    assert!(cam.capabilities.detections.contains(&Detection::Visitor));
    let raw = std::fs::read_to_string(fixtures_dir().join("device_channels_vivint.json")).unwrap();
    let device: DeviceChannels = serde_json::from_str(&raw).unwrap();
    assert_eq!((device.kind, device.channels.len()), (DeviceKind::Account, 3));
}

/// ADR 0073: Verkada's add is the organization's id and an API key (no
/// code, no opt-in); its cameras come back as channels, their video
/// through Verkada's cloud, asked at the first view.
#[test]
fn verkada_sign_in_with_the_organizations_key() {
    let raw = std::fs::read_to_string(fixtures_dir().join("add_camera_request_verkada.json")).unwrap();
    let req: AddCameraRequest = serde_json::from_str(&raw).unwrap();
    assert_eq!(
        (req.preset.as_deref(), req.host.as_str(), req.maker_cloud, req.maker_code.as_deref()),
        (Some("verkada"), "", false, None)
    );
    let shown = format!("{req:?}");
    assert!(!shown.contains("vkd-fake-api-key"), "{shown}");
    let raw = std::fs::read_to_string(fixtures_dir().join("catalog_verkada.json")).unwrap();
    let catalog: camstead_core::catalog::CatalogResponse = serde_json::from_str(&raw).unwrap();
    let p = &catalog.brands[0].presets[0];
    assert!(p.sign_in && !p.oauth && !p.api_key && !p.consent && p.maker_cloud.is_none());
    assert_eq!(p.driver.as_deref(), Some("verkada"));
    let raw = std::fs::read_to_string(fixtures_dir().join("camera_verkada.json")).unwrap();
    let cam: Camera = serde_json::from_str(&raw).unwrap();
    assert_eq!(cam.capabilities.cloud_video.as_deref(), Some("verkada"));
    assert_eq!(cam.cloud_video, Some(CloudVideo::Ask));
    assert!(cam.capabilities.detections.contains(&Detection::Vehicle));
    let raw = std::fs::read_to_string(fixtures_dir().join("device_channels_verkada.json")).unwrap();
    let device: DeviceChannels = serde_json::from_str(&raw).unwrap();
    assert_eq!((device.kind, device.channels.len()), (DeviceKind::Account, 3));
    assert!(!device.channels[2].online);
}

/// The NVR listing travels inside the error body (`choose_channel`).
#[test]
fn choose_channel_error_carries_the_channels() {
    let raw = std::fs::read_to_string(fixtures_dir().join("error_choose_channel.json")).unwrap();
    let body: ErrorBody = serde_json::from_str(&raw).unwrap();
    assert_eq!(body.error.code, "choose_channel");
    let device = body.error.device.expect("a device listing");
    assert_eq!(device.kind, DeviceKind::Hub);
    assert_eq!(device.channels.len(), 4);
    assert!(device.channels.iter().any(|c| c.capabilities.battery));
    assert!(device.channels.iter().any(|c| !c.online));
    // Errors without a listing keep the plain shape.
    let plain: ErrorBody = serde_json::from_str(&std::fs::read_to_string(fixtures_dir().join("error.json")).unwrap()).unwrap();
    assert!(plain.error.device.is_none());
}

/// The cloud recording shapes the hub reads and sends
/// (`contracts/fixtures/recording/`; the cloud checks the account's).
#[test]
fn the_hubs_recording_fixtures_round_trip() {
    use camstead_core::recording::{CameraUsage, HubRecording, HubRecordingRequest, StreamPlan};
    let dir = fixtures_dir().join("../recording");
    let manifest: BTreeMap<String, String> = serde_json::from_str(&std::fs::read_to_string(dir.join("manifest.json")).unwrap()).unwrap();
    let mut seen = 0;
    for (file, ty) in &manifest {
        let raw = std::fs::read_to_string(dir.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        seen += 1;
        match ty.as_str() {
            "StreamPlan" => round_trip::<StreamPlan>(file, &raw),
            "CameraUsage" => round_trip::<CameraUsage>(file, &raw),
            "HubRecordingRequest" => round_trip::<HubRecordingRequest>(file, &raw),
            "HubRecording" => round_trip::<HubRecording>(file, &raw),
            _ => seen -= 1,
        }
    }
    assert!(seen >= 7, "{seen}");
    let plans: Vec<StreamPlan> = [
        "stream_plan_events.json",
        "stream_plan_schedule_hours.json",
        "stream_plan_schedule_mode.json",
    ]
    .iter()
    .map(|f| serde_json::from_str(&std::fs::read_to_string(dir.join(f)).unwrap()).unwrap())
    .collect();
    for p in &plans {
        p.validate().unwrap();
    }
}

/// Recording to the hub and the timeline (ADR 0036,
/// `contracts/fixtures/timeline/`; the app reads the same files).
#[test]
fn the_timeline_fixtures_round_trip() {
    use camstead_core::timeline::{LocalRecord, LocalRecording, LocalRecordingPlan, SegmentPage, Timeline, TimelineItem};
    let dir = fixtures_dir().join("../timeline");
    let manifest: BTreeMap<String, String> = serde_json::from_str(&std::fs::read_to_string(dir.join("manifest.json")).unwrap()).unwrap();
    for (file, ty) in &manifest {
        let raw = std::fs::read_to_string(dir.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        match ty.as_str() {
            "LocalRecording" => round_trip::<LocalRecording>(file, &raw),
            "LocalRecordingPlan" => {
                round_trip::<LocalRecordingPlan>(file, &raw);
                let plan: LocalRecordingPlan = serde_json::from_str(&raw).unwrap();
                plan.validate().unwrap_or_else(|e| panic!("{file}: {e}"));
            }
            "Timeline" => round_trip::<Timeline>(file, &raw),
            "SegmentPage" => round_trip::<SegmentPage>(file, &raw),
            "Clip" => round_trip::<Clip>(file, &raw),
            "Storage" => round_trip::<Storage>(file, &raw),
            other => panic!("{file}: manifest names unknown type {other}"),
        }
    }
    for entry in std::fs::read_dir(&dir).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if name != "manifest.json" && name.ends_with(".json") {
            assert!(manifest.contains_key(&name), "{name} is not in manifest.json");
        }
    }
    // Every kind of item, in timeline order.
    let t: Timeline = serde_json::from_str(&std::fs::read_to_string(dir.join("timeline.json")).unwrap()).unwrap();
    let mut sorted = t.items.clone();
    camstead_core::timeline::sort_items(&mut sorted);
    assert_eq!(sorted, t.items);
    for kind in ["continuous", "clip", "event", "sd", "cloud", "gap"] {
        assert!(t.items.iter().any(|i| serde_json::to_value(i).unwrap()["source"] == kind), "{kind}");
    }
    assert!(matches!(t.items.last(), Some(TimelineItem::Gap { ongoing: true, .. })));
    // A clip without `continuous` reads as an event clip (older hubs), and
    // an event clip never writes the field.
    let clip: Clip = serde_json::from_str(&std::fs::read_to_string(fixtures_dir().join("clip.json")).unwrap()).unwrap();
    assert!(!clip.continuous);
    let off: LocalRecordingPlan =
        serde_json::from_str(&std::fs::read_to_string(dir.join("local_recording_plan_off.json")).unwrap()).unwrap();
    assert_eq!(off.record, LocalRecord::Off);
    assert!(!off.event_clips());
}

// ---- clip audio, longer manual recordings, exports, the card's week (2026-10-17)

/// `contracts/fixtures/clips/` (its own manifest; the app reads the same
/// files): each round-trips, the export request and the card's patch are
/// ones a hub accepts, and a plan saved before `audio` reads as on.
#[test]
fn the_clips_fixtures_round_trip() {
    use camstead_core::recordings::{SdSchedule, SdSchedulePatch};
    use camstead_core::timeline::{Export, ExportRequest, ExportState, LocalRecording, LocalRecordingPlan};
    let dir = fixtures_dir().join("../clips");
    let manifest: BTreeMap<String, String> = serde_json::from_str(&std::fs::read_to_string(dir.join("manifest.json")).unwrap()).unwrap();
    for (file, ty) in &manifest {
        let raw = std::fs::read_to_string(dir.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        match ty.as_str() {
            "ManualRecording" => round_trip::<ManualRecording>(file, &raw),
            "WsMessage" => round_trip::<WsMessage>(file, &raw),
            "ExportRequest" => {
                round_trip::<ExportRequest>(file, &raw);
                let req: ExportRequest = serde_json::from_str(&raw).unwrap();
                req.validate().unwrap_or_else(|e| panic!("{file}: {e}"));
            }
            "Export" => round_trip::<Export>(file, &raw),
            "SdSchedule" => round_trip::<SdSchedule>(file, &raw),
            "SdSchedulePatch" => round_trip::<SdSchedulePatch>(file, &raw),
            "LocalRecording" => round_trip::<LocalRecording>(file, &raw),
            other => panic!("{file}: manifest names unknown type {other}"),
        }
    }
    for entry in std::fs::read_dir(&dir).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if name != "manifest.json" && name.ends_with(".json") {
            assert!(manifest.contains_key(&name), "{name} is not in manifest.json");
        }
    }
    let read = |f: &str| std::fs::read_to_string(dir.join(f)).unwrap();
    // The card's week: the patch fits what was read (its revision made from it).
    let schedule: SdSchedule = serde_json::from_str(&read("sd_schedule.json")).unwrap();
    assert!(schedule.schedule.iter().all(camstead_core::delivery::AlarmWeek::valid));
    let patch: SdSchedulePatch = serde_json::from_str(&read("sd_schedule_patch.json")).unwrap();
    assert_eq!(schedule.check(&patch), Ok(()));
    assert_eq!(
        schedule.clone().sealed().check(&patch),
        Err(camstead_core::driver::DriverError::SettingChanged),
        "a stale revision"
    );
    // Exports in each state.
    let ready: Export = serde_json::from_str(&read("export.json")).unwrap();
    assert_eq!(ready.state, ExportState::Ready);
    assert!(ready.audio && ready.started_at.is_some() && ready.expires_at.is_some());
    let failed: Export = serde_json::from_str(&read("export_failed.json")).unwrap();
    assert_eq!((failed.state, failed.error.as_deref()), (ExportState::Failed, Some("disk_full")));
    // An hour and a second is too long.
    let mut long: ExportRequest = serde_json::from_str(&read("export_request_any_stream.json")).unwrap();
    long.to += chrono::Duration::seconds(1);
    assert!(long.validate().is_err());
    // Plans from before sound read as on; this one is off.
    let old: LocalRecordingPlan = serde_json::from_str(r#"{"record":"events","stream":"sub","retentionDays":7,"schedule":null}"#).unwrap();
    assert!(old.audio);
    let off: LocalRecording = serde_json::from_str(&read("local_recording_audio_off.json")).unwrap();
    assert!(!off.plan.audio && off.audio.is_some_and(|a| a.available && !a.follows_camera));
    // An older hub's idle recording (no limitBytes) still reads.
    let idle: ManualRecording = serde_json::from_str(r#"{"clip":null,"canStop":false,"limitSeconds":120}"#).unwrap();
    assert_eq!(idle.limit_bytes, None);
}

// ---- the camera's card, sounds and picture (2026-10-17: Storage, Sounds, Display)

/// `contracts/fixtures/media/` (its own manifest; the app reads the same
/// files): each round-trips, the revisions are their own, and each request
/// passes the checks against the reply it was made from.
#[test]
fn the_media_fixtures_round_trip() {
    use camstead_core::card::{CameraCard, CardPatch, FormatRequest};
    use camstead_core::sounds::{CameraSounds, SoundsPatch};
    let dir = fixtures_dir().join("../media");
    let manifest: BTreeMap<String, String> = serde_json::from_str(&std::fs::read_to_string(dir.join("manifest.json")).unwrap()).unwrap();
    for (file, ty) in &manifest {
        let raw = std::fs::read_to_string(dir.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        match ty.as_str() {
            "Camera" => round_trip::<Camera>(file, &raw),
            "CameraSettings" => round_trip::<CameraSettings>(file, &raw),
            "SettingPatch" => round_trip::<SettingPatch>(file, &raw),
            "WsMessage" => round_trip::<WsMessage>(file, &raw),
            "CameraCard" => {
                round_trip::<CameraCard>(file, &raw);
                let card: CameraCard = serde_json::from_str(&raw).unwrap();
                assert_eq!(card.clone().sealed().revision, card.revision, "{file}'s revision");
            }
            "CardPatch" => round_trip::<CardPatch>(file, &raw),
            "FormatRequest" => round_trip::<FormatRequest>(file, &raw),
            "CameraSounds" => {
                round_trip::<CameraSounds>(file, &raw);
                let sounds: CameraSounds = serde_json::from_str(&raw).unwrap();
                assert_eq!(sounds.clone().sealed().revision, sounds.revision, "{file}'s revision");
            }
            "SoundsPatch" => round_trip::<SoundsPatch>(file, &raw),
            other => panic!("{file}: manifest names unknown type {other}"),
        }
    }
    for entry in std::fs::read_dir(&dir).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if name != "manifest.json" && name.ends_with(".json") {
            assert!(manifest.contains_key(&name), "{name} is not in manifest.json");
        }
    }
    fn read<T: DeserializeOwned>(dir: &std::path::Path, file: &str) -> T {
        serde_json::from_str(&std::fs::read_to_string(dir.join(file)).unwrap()).unwrap()
    }
    let card: CameraCard = read(&dir, "camera_card.json");
    assert_eq!(card.check(&read(&dir, "card_patch.json")), Ok(()));
    assert_eq!(card.check_format(&read(&dir, "format_request.json")), Ok(()));
    let none: CameraCard = read(&dir, "camera_card_none.json");
    assert!(
        none.check_format(&FormatRequest {
            revision: none.revision.clone()
        })
        .is_err()
    );
    let sounds: CameraSounds = read(&dir, "camera_sounds.json");
    assert_eq!(sounds.check(&read(&dir, "sounds_patch.json")), Ok(()));
    let camera: Camera = read(&dir, "camera_media.json");
    assert!(camera.capabilities.card && camera.capabilities.sounds);
}

/// ADR 0090 to 0096: go2rtc's other sources in the catalog. A GoPro takes
/// no login (`noLogin`): the form asks for its address alone.
#[test]
fn more_sources_catalog_entries() {
    let raw = std::fs::read_to_string(fixtures_dir().join("catalog_more_sources.json")).unwrap();
    let catalog: camstead_core::catalog::CatalogResponse = serde_json::from_str(&raw).unwrap();
    let preset = |brand: &str, id: &str| {
        catalog
            .brands
            .iter()
            .find(|b| b.name == brand)
            .and_then(|b| b.presets.iter().find(|p| p.id == id))
            .unwrap_or_else(|| panic!("{brand} {id}"))
            .clone()
    };
    let gopro = preset("GoPro", "gopro");
    assert!(gopro.no_login && !gopro.sign_in && !gopro.api_key);
    assert_eq!(gopro.driver.as_deref(), Some("gopro"));
    // A Creality K2's camera (ADR 0093): no login either.
    let creality = preset("Creality", "creality");
    assert!(creality.no_login && creality.driver.as_deref() == Some("creality"));
    // Roborock (ADR 0094): the account's sign-in with ADR 0060's opt-in.
    let roborock = preset("Roborock", "roborock");
    assert!(roborock.sign_in && !roborock.no_login);
    assert_eq!(roborock.maker_cloud.as_deref(), Some("Roborock"));
    // Flussonic (ADR 0092): a server's login, a bridge's form.
    let flussonic = preset("Flussonic", "flussonic");
    assert!(!flussonic.no_login && !flussonic.sign_in && !flussonic.api_key);
    assert_eq!(flussonic.driver.as_deref(), Some("flussonic"));
    assert_eq!(
        serde_json::to_value(&catalog).unwrap(),
        serde_json::from_str::<Value>(&raw).unwrap()
    );
}

/// ADR 0098: Milestone XProtect in the catalog, a bridge's form (a server
/// address, a basic or Windows user and a password).
#[test]
fn xprotect_catalog_entry() {
    let raw = std::fs::read_to_string(fixtures_dir().join("catalog_xprotect.json")).unwrap();
    let catalog: camstead_core::catalog::CatalogResponse = serde_json::from_str(&raw).unwrap();
    let brand = catalog.brands.iter().find(|b| b.name == "Milestone").expect("Milestone");
    assert!(brand.aliases.iter().any(|a| a == "XProtect"));
    let p = brand.presets.iter().find(|p| p.id == "xprotect").expect("its preset");
    assert_eq!(p.driver.as_deref(), Some("xprotect"));
    assert!(!p.no_login && !p.sign_in && !p.api_key && !p.token && p.maker_cloud.is_none());
    assert_eq!(p.setup.len(), 1);
    assert_eq!(
        serde_json::to_value(&catalog).unwrap(),
        serde_json::from_str::<Value>(&raw).unwrap()
    );
}

/// ADR 0101: Ivideon's is a sign-in preset; its cameras' video is
/// Ivideon's.
#[test]
fn ivideon_sign_in() {
    let read = |f: &str| std::fs::read_to_string(fixtures_dir().join(f)).unwrap();
    let raw = read("catalog_ivideon.json");
    let catalog: camstead_core::catalog::CatalogResponse = serde_json::from_str(&raw).unwrap();
    let names: Vec<&str> = catalog.brands.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["Ivideon"]);
    let iv = &catalog.brands[0].presets[0];
    assert!(iv.sign_in && !iv.consent && !iv.oauth && iv.maker_cloud.is_none());
    assert_eq!(iv.driver.as_deref(), Some("ivideon"));
    assert_eq!(
        serde_json::to_value(&catalog).unwrap(),
        serde_json::from_str::<Value>(&raw).unwrap()
    );
    let camera: Camera = serde_json::from_str(&read("camera_ivideon.json")).unwrap();
    assert_eq!(camera.capabilities.cloud_video.as_deref(), Some("ivideon"));
    assert!(camera.host.starts_with("ivideon-"));
    assert_eq!(
        serde_json::to_value(&camera).unwrap(),
        serde_json::from_str::<Value>(&read("camera_ivideon.json")).unwrap()
    );
}

/// The hub zones fixtures (ADR 0112) are what a hub would accept: the
/// zone's grid and the areas pass the checks, and each patch applies.
#[test]
fn hub_zones_fixtures_are_consistent() {
    use camstead_core::hub_zones::*;
    fn read<T: DeserializeOwned>(file: &str) -> T {
        serde_json::from_str(&std::fs::read_to_string(fixtures_dir().join(file)).unwrap()).unwrap()
    }
    let zones: HubZones = read("hub_zones.json");
    let config = ZonesConfig {
        motion: zones.motion.clone(),
        privacy: zones.privacy.clone(),
    };
    for file in ["hub_zones_patch.json", "hub_zones_patch_privacy.json"] {
        let mut patch: HubZonesPatch = read(file);
        patch.revision = config.revision();
        assert!(config.apply(&patch).is_ok(), "{file}");
    }
    let positions: Vec<Position> = read("positions.json");
    assert!(positions.iter().all(Position::valid));
    // The person stands in the zone's left half; the car is on the right.
    assert!(zones.motion.counts(&positions[0], zones.privacy.active()));
    assert!(!zones.motion.counts(&positions[1], zones.privacy.active()));
}
