import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/admin_dto.dart';
import 'package:camstead/core/api/dto/camera_rules_dto.dart';
import 'package:camstead/core/api/dto/camera_settings_dto.dart';
import 'package:camstead/core/api/dto/catalog_dto.dart';
import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/codec_dto.dart';
import 'package:camstead/core/api/dto/delivery_dto.dart';
import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/event_counts_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/hub_homes_dto.dart';
import 'package:camstead/core/api/dto/hub_zones_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/api/dto/local_ai_dto.dart';
import 'package:camstead/core/api/dto/manual_recording_dto.dart';
import 'package:camstead/core/api/dto/ptz_settings_dto.dart';
import 'package:camstead/core/api/dto/sound_dto.dart';
import 'package:camstead/core/api/dto/wifi_dto.dart';
import 'package:flutter_test/flutter_test.dart';

/// contracts/fixtures/hub/manifest.json maps each fixture to its wire type.
/// Every type the app sends or receives must decode, and re-encoding must
/// give exactly the same JSON (explicit nulls included; numbers compared
/// numerically). The hub asserts the same files from Rust.
final Map<String, Json Function(Json)> roundTrips = {
  'ManualRecording': (j) => ManualRecording.fromJson(j).toJson(),
  'ManualRecordRequest': (j) => ManualRecordRequest.fromJson(j).toJson(),
  'CameraSettings': (j) => CameraSettings.fromJson(j).toJson(),
  'SettingPatch': (j) => SettingPatch.fromJson(j).toJson(),
  'DetectionSettings': (j) => DetectionSettings.fromJson(j).toJson(),
  'DetectionPatch': (j) => DetectionPatch.fromJson(j).toJson(),
  'SoundDetection': (j) => SoundDetection.fromJson(j).toJson(),
  'SoundDetectionPatch': (j) => SoundDetectionPatch.fromJson(j).toJson(),
  'PrivacyMasks': (j) => PrivacyMasks.fromJson(j).toJson(),
  'PrivacyMasksPatch': (j) => PrivacyMasksPatch.fromJson(j).toJson(),
  // Email alerts and FTP uploads.
  'CameraEmail': (j) => CameraEmail.fromJson(j).toJson(),
  'CameraEmailPatch': (j) => CameraEmailPatch.fromJson(j).toJson(),
  'CameraFtp': (j) => CameraFtp.fromJson(j).toJson(),
  'CameraFtpPatch': (j) => CameraFtpPatch.fromJson(j).toJson(),
  'HubEmail': (j) => HubEmail.fromJson(j).toJson(),
  'HubEmailRequest': (j) => HubEmailRequest.fromJson(j).toJson(),
  'TestOutcome': (j) => TestOutcome.fromJson(j).toJson(),
  // PTZ presets, guard, patrol; siren and light settings (2026-10-17).
  'PtzPresets': (j) => PtzPresets.fromJson(j).toJson(),
  'PresetRequest': (j) => PresetRequest.fromJson(j).toJson(),
  'PtzGuard': (j) => PtzGuard.fromJson(j).toJson(),
  'GuardPatch': (j) => GuardPatch.fromJson(j).toJson(),
  'PtzPatrol': (j) => PtzPatrol.fromJson(j).toJson(),
  'PatrolPatch': (j) => PatrolPatch.fromJson(j).toJson(),
  'SirenSettings': (j) => SirenSettings.fromJson(j).toJson(),
  'SirenPatch': (j) => SirenPatch.fromJson(j).toJson(),
  'LightSettings': (j) => LightSettings.fromJson(j).toJson(),
  'LightSettingsPatch': (j) => LightSettingsPatch.fromJson(j).toJson(),
  // Camera administration and advanced network (2026-10-17, ADR 0041).
  'CameraUsers': (j) => CameraUsers.fromJson(j).toJson(),
  'NewCameraUser': (j) => NewCameraUser.fromJson(j).toJson(),
  'PasswordRequest': (j) => PasswordRequest.fromJson(j).toJson(),
  'CameraPasswordRequest': (j) => CameraPasswordRequest.fromJson(j).toJson(),
  'CameraTime': (j) => CameraTime.fromJson(j).toJson(),
  'CameraTimePatch': (j) => CameraTimePatch.fromJson(j).toJson(),
  'Firmware': (j) => Firmware.fromJson(j).toJson(),
  'FirmwareCheck': (j) => FirmwareCheck.fromJson(j).toJson(),
  'FactoryResetRequest': (j) => FactoryResetRequest.fromJson(j).toJson(),
  'NetworkSettings': (j) => NetworkSettings.fromJson(j).toJson(),
  'NetworkPatch': (j) => NetworkPatch.fromJson(j).toJson(),
  // Camera time from the hub (2026-10-17, ADR 0043).
  'HubTime': (j) => HubTime.fromJson(j).toJson(),
  'HubTimePatch': (j) => HubTimePatch.fromJson(j).toJson(),
  'NetworkMove': (j) => NetworkMove.fromJson(j).toJson(),
  // The camera's Wi-Fi (2026-10-18, ADR 0045).
  'CameraWifi': (j) => CameraWifi.fromJson(j).toJson(),
  'WifiChange': (j) => WifiChange.fromJson(j).toJson(),
  'WifiNetworks': (j) => WifiNetworks.fromJson(j).toJson(),
  // The brand catalog (ADR 0052).
  'CatalogResponse': (j) => CatalogResponse.fromJson(j).toJson(),
  // The camera's video codec (2026-10-18, ADR 0051).
  'CameraCodec': (j) => CameraCodec.fromJson(j).toJson(),
  'CodecRequest': (j) => CodecRequest.fromJson(j).toJson(),
  // The camera's own rules (2026-10-17, ADR 0042).
  'CameraRules': (j) => CameraRules.fromJson(j).toJson(),
  'CameraRulePatch': (j) => CameraRulePatch.fromJson(j).toJson(),
  'Hub': (j) => HubInfo.fromJson(j).toJson(),
  'IceConfig': (j) => IceConfig.fromJson(j).toJson(),
  'RelayIceRequest': (j) => RelayIceRequest.fromJson(j).toJson(),
  'CloudSettings': (j) => CloudSettings.fromJson(j).toJson(),
  'CloudRequest': (j) => CloudRequest.fromJson(j).toJson(),
  'CloudAlerts': (j) => CloudAlerts.fromJson(j).toJson(),
  'CloudAlertsRequest': (j) => CloudAlertsRequest.fromJson(j).toJson(),
  'Camera': (j) => Camera.fromJson(j).toJson(),
  'HubZones': (j) => HubZones.fromJson(j).toJson(),
  'HubZonesPatch': (j) => HubZonesPatch.fromJson(j).toJson(),
  'CameraList': (j) => CameraList.fromJson(j).toJson(),
  // RTSPS (ADR 0055).
  'CertificateAccept': (j) => CertificateAccept.fromJson(j).toJson(),
  // Video through the maker's cloud (2026-10-21, ADR 0061).
  'CloudVideoRequest': (j) => CloudVideoRequest.fromJson(j).toJson(),
  'PairRequest': (j) => PairRequest.fromJson(j).toJson(),
  'PairResponse': (j) => PairResponse.fromJson(j).toJson(),
  // Access requests (ADR 0107).
  'PairRequested': (j) => PairRequested.fromJson(j).toJson(),
  'PairRequestStatus': (j) => PairRequestStatus.fromJson(j).toJson(),
  'PairRequestList': (j) => PairRequestList.fromJson(j).toJson(),
  'AddCameraRequest': (j) => AddCameraRequest.fromJson(j).toJson(),
  'DiscoveryResponse': (j) => DiscoveryResponse.fromJson(j).toJson(),
  'PtzRequest': (j) => PtzRequest.fromJson(j).toJson(),
  'SirenRequest': (j) => SirenRequest.fromJson(j).toJson(),
  'PrivacyRequest': (j) => PrivacyRequest.fromJson(j).toJson(),
  'LightState': (j) => LightState.fromJson(j).toJson(),
  'LightRequest': (j) => LightRequest.fromJson(j).toJson(),
  'LiveOffer': (j) => LiveOffer.fromJson(j).toJson(),
  'LiveAnswer': (j) => LiveAnswer.fromJson(j).toJson(),
  'Event': (j) => HubEvent.fromJson(j).toJson(),
  'EventPage': (j) => EventPage.fromJson(j).toJson(),
  'Mode': (j) => ModeState.fromJson(j).toJson(),
  'ModeRequest': (j) => ModeRequest.fromJson(j).toJson(),
  'DeviceList': (j) => DeviceList.fromJson(j).toJson(),
  'Device': (j) => Device.fromJson(j).toJson(),
  'DeviceAccessPatch': (j) => DeviceAccessPatch.fromJson(j).toJson(),
  'InviteRequest': (j) => InviteRequest.fromJson(j).toJson(),
  'Group': (j) => Group.fromJson(j).toJson(),
  'GroupList': (j) => GroupList.fromJson(j).toJson(),
  'GroupRequest': (j) => GroupRequest.fromJson(j).toJson(),
  'GroupOrder': (j) => GroupOrder.fromJson(j).toJson(),
  'ModeAutomation': (j) => ModeAutomation.fromJson(j).toJson(),
  'PresenceRequest': (j) => PresenceRequest.fromJson(j).toJson(),
  'PairingCode': (j) => PairingCode.fromJson(j).toJson(),
  'WsMessage': (j) => WsMessage.fromJson(j).toJson(),
  'PushRegistration': (j) => PushRegistration.fromJson(j).toJson(),
  'NotificationSettings': (j) => NotificationSettings.fromJson(j).toJson(),
  'SnoozeRequest': (j) => SnoozeRequest.fromJson(j).toJson(),
  'Clip': (j) => HubClip.fromJson(j).toJson(),
  'ClipPage': (j) => ClipPage.fromJson(j).toJson(),
  'ClipPatch': (j) => ClipPatch.fromJson(j).toJson(),
  'TrimRequest': (j) => TrimRequest.fromJson(j).toJson(),
  'Storage': (j) => Storage.fromJson(j).toJson(),
  'StorageTarget': (j) => StorageTarget.fromJson(j).toJson(),
  'AuditPage': (j) => AuditPage.fromJson(j).toJson(),
  'RecordingList': (j) => RecordingList.fromJson(j).toJson(),
  'RecordingDays': (j) => RecordingDays.fromJson(j).toJson(),
  'CloudRecording': (j) => CloudRecording.fromJson(j).toJson(),
  'CloudClipList': (j) => CloudClipList.fromJson(j).toJson(),
  'CloudRecordingKeys': (j) => CloudRecordingKeys.fromJson(j).toJson(),
  'ErrorBody': (j) => ErrorBody.fromJson(j).toJson(),
  'DeviceChannels': (j) => DeviceChannels.fromJson(j).toJson(),
  // contracts/homes.md §7.
  'AccountLink': (j) => AccountLink.fromJson(j).toJson(),
  'LinkAccountRequest': (j) => LinkAccountRequest.fromJson(j).toJson(),
  'MyAccount': (j) => MyAccount.fromJson(j).toJson(),
  'RejoinRequest': (j) => RejoinRequest.fromJson(j).toJson(),
  'JoinApproval': (j) => JoinApproval.fromJson(j).toJson(),
  'BackupSettings': (j) => BackupSettings.fromJson(j).toJson(),
  'BackupRequest': (j) => BackupRequest.fromJson(j).toJson(),
  'RestoreRequest': (j) => RestoreRequest.fromJson(j).toJson(),
  'RestoreResponse': (j) => RestoreResponse.fromJson(j).toJson(),
  'HistoryAccess': (j) => HistoryAccess.fromJson(j).toJson(),
  // The local AI (ADR 0113).
  'EventSearch': (j) => EventSearch.fromJson(j).toJson(),
  'AiStatus': (j) => AiStatus.fromJson(j).toJson(),
  'AiPatch': (j) => AiPatch.fromJson(j).toJson(),
  'CameraAi': (j) => CameraAi.fromJson(j).toJson(),
  'EventCounts': (j) => EventCounts.fromJson(j).toJson(),
  'CloudAiSwitch': (j) => CloudAiSwitch.fromJson(j).toJson(),
};

Object? normalize(Object? v) => switch (v) {
  final Map<dynamic, dynamic> m => {
    for (final e in m.entries) e.key as String: normalize(e.value),
  },
  final List<dynamic> l => l.map(normalize).toList(),
  final num n => n.toDouble(),
  _ => v,
};

void main() {
  final dir = Directory('../contracts/fixtures/hub');
  final manifestFile = File('${dir.path}/manifest.json');
  if (!manifestFile.existsSync()) {
    test(
      'hub fixtures',
      () => fail('contracts/fixtures/hub/manifest.json is missing'),
    );
    return;
  }
  final manifest = (jsonDecode(
    manifestFile.readAsStringSync(),
  ) as Map).cast<String, dynamic>()..remove('_comment');

  test('every fixture file is listed in the manifest', () {
    final files = dir
        .listSync()
        .whereType<File>()
        .map((f) => f.uri.pathSegments.last)
        .where((n) => n.endsWith('.json') && n != 'manifest.json');
    expect(files.where((f) => !manifest.containsKey(f)), isEmpty);
  });

  for (final MapEntry(key: file, value: type as String) in manifest.entries) {
    test('$file ($type) round-trips', () {
      // A list at the top (boxes, ADR 0112).
      if (type == 'Positions') {
        final list =
            jsonDecode(File('${dir.path}/$file').readAsStringSync()) as List;
        final back = [
          for (final p in list) ZonePosition.fromJson(asJson(p)).toJson(),
        ];
        expect(normalize(back), normalize(list));
        return;
      }
      final json = asJson(
        jsonDecode(File('${dir.path}/$file').readAsStringSync()),
      );
      final rt = roundTrips[type];
      expect(
        rt,
        isNotNull,
        reason: 'No Dart model for wire type "$type" ($file)',
      );
      expect(
        normalize(rt!(json)),
        normalize(json),
        reason: '$file must round-trip unchanged',
      );
    });
  }

  test('a WebSocket message of an unknown type is kept, not fatal', () {
    expect(
      WsMessage.fromJson(const {'type': 'future'}),
      const WsUnknown('future'),
    );
  });

  // ---- access requests (ADR 0107)
  test('a new app asks; the hub answers 202 or pairs at once', () {
    Json read(String f) =>
        asJson(jsonDecode(File('${dir.path}/$f').readAsStringSync()));
    final asking = PairRequest.fromJson(read('pair_request_asking.json'));
    expect(asking.requests, 1);
    expect(asking.tokenHash, hasLength(64));
    final old = PairRequest.fromJson(read('pair_request.json'));
    expect(old.toJson().containsKey('requests'), isFalse);
    expect(
      PairOutcome.fromJson(read('pair_requested.json')),
      isA<PairRequested>(),
    );
    expect(
      PairOutcome.fromJson(read('pair_response.json')),
      isA<PairResponse>(),
    );
    final approved = PairRequestStatus.fromJson(
      read('pair_request_status_approved.json'),
    );
    expect(approved.state, PairRequestState.approved);
    expect(approved.role, HubRole.viewer);
    final list = PairRequestList.fromJson(read('pair_request_list.json'));
    expect(list.requests.map((r) => r.away), [false, true]);
    expect(
      WsMessage.fromJson(read('ws_pair_request.json')),
      WsPairRequest(list.requests.first),
    );
    expect(
      WsMessage.fromJson(read('ws_pair_request_closed.json')),
      WsPairRequestClosed(list.requests.first.id, PairRequestState.approved),
    );
    expect(
      ErrorBody.fromJson(read('error_approval_needed.json')).code,
      'approval_needed',
    );
    expect(PairRequestState.fromWire('later'), PairRequestState.expired);
  });

  // ---- share device v2 (2026-10-17, ADR 0042)
  test('limited devices say what they may do; full ones leave it out', () {
    Json read(String f) =>
        asJson(jsonDecode(File('${dir.path}/$f').readAsStringSync()));
    final limited = Device.fromJson(read('device_limited.json'));
    expect(limited.permissions, const DevicePermissions(history: false));
    expect(limited.watching, hasLength(1));
    final full = Device.fromJson(read('device.json'));
    expect(full.permissions.isFull, isTrue);
    expect(full.toJson().containsKey('permissions'), isFalse);
    expect(full.toJson().containsKey('watching'), isFalse);
    final invite = InviteRequest.fromJson(
      read('invite_request_live_only.json'),
    );
    expect(invite.permissions.history, isFalse);
    expect(
      InviteRequest.fromJson(read('invite_request.json')).permissions.isFull,
      isTrue,
    );
    final patch = DeviceAccessPatch.fromJson(
      read('device_access_patch_permissions.json'),
    );
    expect(patch.permissions?.history, isFalse);
    expect(patch.role, isNull);
    expect(ErrorBody.fromJson(read('error_live_off.json')).code, 'live_off');
    final rules = CameraRules.fromJson(read('camera_rules.json'));
    expect(rules.rules.where((r) => r.enabled), hasLength(1));
    expect(
      Camera.fromJson(read('camera_with_rules.json')).capabilities.cameraRules,
      isTrue,
    );
  });

  // ---- per-camera permissions (2026-10-18, ADR 0046)
  test('each camera may have its own live view and history', () {
    Json read(String f) =>
        asJson(jsonDecode(File('${dir.path}/$f').readAsStringSync()));
    const porch = '0192a8f0-0000-7000-8000-0000000000c1';
    const garden = '0192a8f0-0000-7000-8000-0000000000c2';
    const historyOnly = DevicePermissions(live: false);
    final mum = Device.fromJson(read('device_camera_permissions.json'));
    expect(mum.permissions.isFull, isTrue);
    expect(mum.cameraPermissions, {garden: historyOnly});
    expect(mum.permissionsOn(porch), DevicePermissions.full);
    expect(mum.permissionsOn(garden), historyOnly);
    expect(
      mum.permissionsOn('a camera added later'),
      DevicePermissions.full,
      reason: 'cameras without their own follow the default',
    );
    expect(
      mum.copyWith(role: HubRole.admin).permissionsOn(garden),
      DevicePermissions.full,
      reason: 'admins have no limits',
    );
    final invite = InviteRequest.fromJson(
      read('invite_request_camera_permissions.json'),
    );
    expect(invite.cameraPermissions, mum.cameraPermissions);
    final patch = DeviceAccessPatch.fromJson(
      read('device_access_patch_camera_permissions.json'),
    );
    expect(patch.permissions, DevicePermissions.full);
    expect(patch.cameraPermissions, mum.cameraPermissions);
    // Without any, the JSON is what older apps and hubs read.
    for (final f in ['device.json', 'device_limited.json']) {
      final d = Device.fromJson(read(f));
      expect(d.cameraPermissions, isEmpty, reason: f);
      expect(d.toJson().containsKey('cameraPermissions'), isFalse);
    }
    expect(
      DeviceAccessPatch.fromJson(read('device_access_patch_permissions.json'))
          .cameraPermissions,
      isNull,
      reason: "an older app's patch",
    );
    expect(
      const InviteRequest(role: HubRole.viewer)
          .toJson()
          .containsKey('cameraPermissions'),
      isFalse,
    );
  });

  test('PushRegistration with no provider unregisters', () {
    expect(const PushRegistration().toJson(), {'provider': null});
  });

  test('a choose_channel error carries the device and its channels', () {
    final body = ErrorBody.fromJson(
      asJson(
        jsonDecode(
          File('${dir.path}/error_choose_channel.json').readAsStringSync(),
        ),
      ),
    );
    expect(body.code, 'choose_channel');
    final device = body.device!;
    expect(device.kind, DeviceKind.hub);
    expect(device.channels.map((c) => c.addable), [true, true, false, false]);
    expect(device.channels[1].capabilities.battery, isTrue);
  });

  test('a claimed error carries the ask ticket as the failure detail', () {
    final body = ErrorBody.fromJson(
      asJson(
        jsonDecode(File('${dir.path}/error_claimed.json').readAsStringSync()),
      ),
    );
    expect(body.code, 'claimed');
    expect(body.detail, isA<ClaimDetail>());
    expect(body.claim!.ask, startsWith('eyJ'));
    expect(body.claim.toString(), isNot(contains('eyJ')));
  });

  test('a takeover request is the same camera with takeOver', () {
    const r = AddCameraRequest(
      host: '10.0.0.9',
      username: 'admin',
      password: 'old',
      name: 'Porch',
      brand: 'reolink',
    );
    final t = r.asTakeOver(username: 'admin', password: '');
    expect(t.toJson(), {
      'host': '10.0.0.9',
      'username': 'admin',
      'password': '',
      'name': 'Porch',
      'brand': 'reolink',
      'takeOver': true,
    });
    expect(r.toJson().containsKey('takeOver'), isFalse);
  });

  test('homes requests never print their secrets', () {
    const restore = RestoreRequest(hubId: 'h', sealed: 'sealed', key: 'k3y');
    const backup = BackupRequest(enabled: true, key: 'k3y');
    const rejoin = RejoinRequest(
      token: 'tok3n',
      deviceName: 'Pixel',
      platform: 'android',
      publicKey: 'pk',
    );
    for (final s in [restore, backup, rejoin]) {
      expect(s.toString(), isNot(contains('k3y')));
      expect(s.toString(), isNot(contains('tok3n')));
    }
  });

  test('AddCameraRequest never prints its password', () {
    const r = AddCameraRequest(
      host: 'h',
      username: 'admin',
      password: 'secret',
    );
    expect(r.toString(), isNot(contains('secret')));
  });

  // ---- brand presets (ADR 0052)
  test('the catalog lists brands, their names and lines', () {
    Json read(String f) =>
        asJson(jsonDecode(File('${dir.path}/$f').readAsStringSync()));
    final c = CatalogResponse.fromJson(read('catalog.json'));
    final hik = c.brands.first;
    expect(hik.name, 'Hikvision');
    expect(hik.presets.map((p) => p.kind), [
      PresetKind.camera,
      PresetKind.recorder,
    ]);
    expect(hik.presets.last.channels, const ChannelRange(first: 1, max: 64));
    expect(hik.presets.first.lockout, const Lockout(tries: 5, minutes: 30));
    // Popular and "Get it ready" (2026-12-05).
    final tapoBrand = c.brands.firstWhere((b) => b.name == 'TP-Link Tapo');
    expect(tapoBrand.popular, 2);
    expect(tapoBrand.ready!.confidence, GuideConfidence.high);
    expect(tapoBrand.ready!.guide.toString(), startsWith('https://'));
    expect(
      tapoBrand.ready!.steps.join('\n'),
      allOf(contains('Third-Party Services'), contains('Tapo Lab')),
    );
    final haBrand = c.brands.firstWhere((b) => b.name == 'Home Assistant');
    expect(
      (haBrand.popular, haBrand.ready!.confidence),
      (null, GuideConfidence.medium),
    );
    final acti = c.brands.firstWhere((b) => b.name == 'ACTi');
    expect(acti.ready!.confidence, GuideConfidence.low);
    expect((acti.ready!.url, acti.ready!.guide), (null, null));
    // A hub that predates them sends neither.
    final oldBrand = CatalogBrand.fromJson(const {
      'name': 'X',
      'presets': <Object?>[],
    });
    expect((oldBrand.popular, oldBrand.ready), (null, null));
    expect(oldBrand.toJson().containsKey('ready'), isFalse);
    // An OEM's name opens its maker's lines.
    final hiwatch = c.names.firstWhere((n) => n.name == 'HiWatch');
    expect((hiwatch.isAlias, hiwatch.brand.name), (true, 'Hikvision'));
    expect(c.names.where((n) => n.matches('tap')).map((n) => n.name), [
      'Tapo',
      'TP-Link Tapo',
    ]);
    // UniFi Protect: the hub's driver with the console's API key (ADR
    // 0056), or one camera by its link.
    final unifi = c.preset('unifi-protect')!;
    expect((unifi.driver, unifi.apiKey, unifi.link), ('unifi', true, false));
    expect(unifi.toJson()['apiKey'], isTrue);
    final link = c.preset('unifi-protect-link')!;
    expect((link.link, link.apiKey), (true, false));
    expect(link.linkHint, startsWith('rtsps://'));
    expect(link.toJson().containsKey('apiKey'), isFalse);
    // Home Assistant (ADR 0075): an API key preset whose key is a server's
    // access token.
    final ha = c.preset('home-assistant')!;
    expect((ha.driver, ha.apiKey, ha.token), ('homeassistant', true, true));
    expect(ha.toJson()['token'], isTrue);
    expect((unifi.token, unifi.toJson().containsKey('token')), (false, false));
    expect(c.brandOf('tapo')!.name, 'TP-Link Tapo');
    // Tapo (ADR 0059): the TP-Link password beside the Camera Account, or
    // alone for battery cameras and hubs (the driver's own preset).
    expect(c.preset('tapo')!.cloudPassword, CloudPassword.optional);
    final battery = c.preset('tapo-battery')!;
    expect(
      (battery.driver, battery.cloudPassword),
      ('tapo', CloudPassword.only),
    );
    expect(battery.toJson()['cloudPassword'], 'only');
    expect(unifi.toJson().containsKey('cloudPassword'), isFalse);
    final tapo = AddCameraRequest.fromJson(
      read('add_camera_request_preset_tapo.json'),
    );
    expect((tapo.preset, tapo.cloudPassword), ('tapo', 'tp-link-account-pw'));
    expect(tapo.toString(), isNot(contains('tp-link-account-pw')));
    expect(tapo.forChannel(0, brand: 'tapo').cloudPassword, isNotNull);
    final again = CameraPasswordRequest.fromJson(
      read('camera_password_request.json'),
    );
    expect(
      (again.password, again.cloudPassword),
      ('', 'new-tp-link-account-pw'),
    );
    final all = CatalogResponse.fromJson(read('catalog_all.json'));
    expect(
      all.preset('meraki')!.unlisted,
      "needs a toggle in Meraki's cloud dashboard",
    );
    // A preset request, a recorder's channel from 1.
    final req = AddCameraRequest.fromJson(
      read('add_camera_request_preset.json'),
    );
    expect((req.preset, req.channel, req.brand), ('dahua-nvr', 3, null));
    expect(req.toString(), isNot(contains('not-a-real-password')));
    final found = DiscoveryResponse.fromJson(read('discovery_presets.json'));
    expect(found.devices.map((d) => d.preset), ['tapo', 'hikvision', null]);
    expect(found.devices.first.brandName, 'TP-Link Tapo');
    expect(ErrorBody.fromJson(read('error_no_stream.json')).code, 'no_stream');
    // ADR 0060: the maker whose cloud gives the keys, the opt-in and the
    // maker's code on the add, and where the code went.
    expect(c.preset('xiaomi')!.makerCloud, 'Xiaomi');
    expect(c.preset('xiaomi')!.driver, 'xiaomi');
    expect(c.preset('tapo')!.makerCloud, isNull);
    final maker = AddCameraRequest.fromJson(
      read('add_camera_request_maker_cloud.json'),
    );
    expect(
      (maker.preset, maker.makerCloud, maker.makerCode, maker.country),
      ('eufy-p2p', true, '123456', 'DE'),
    );
    expect(maker.toString(), isNot(contains('not-a-real-password')));
    expect(maker.toString(), isNot(contains('123456')));
    expect(req.makerCloud, isFalse);
    expect(req.toJson().containsKey('makerCloud'), isFalse);
    final code = ErrorBody.fromJson(read('error_maker_code_needed.json'));
    expect(code.code, MakerCodeNeeded.code);
    expect(code.detail, const MakerCodeNeeded(sentTo: 's***@example.com'));
  });

  // ---- video through the maker's cloud (2026-10-21, ADR 0061)
  test('Ring: sign-in, its code, its account and video off until let', () {
    Json read(String f) =>
        asJson(jsonDecode(File('${dir.path}/$f').readAsStringSync()));
    final ring = CatalogResponse.fromJson(read('catalog_ring.json'));
    final preset = ring.preset('ring')!;
    expect(
      (preset.driver, preset.signIn, preset.apiKey),
      ('ring', true, false),
    );
    final asked = Camera.fromJson(read('camera_ring.json'));
    expect(asked.cloudVideo, CloudVideo.ask);
    expect(asked.cloudMaker, 'ring');
    expect(asked.cloudVideoOff, isTrue);
    final on = Camera.fromJson(read('camera_ring_on.json'));
    expect((on.cloudVideo, on.cloudVideoOff), (CloudVideo.on, false));
    // Talk goes back through Ring's session (the speaker, once it's on).
    expect((asked.capabilities.talk, on.capabilities.talk), (true, true));
    // A local camera has none.
    final local = Camera.fromJson(read('camera.json'));
    expect(
      (local.cloudVideo, local.cloudMaker, local.cloudVideoOff),
      (null, null, false),
    );
    // Ring's code and a refused one: ADR 0060's errors.
    expect(
      ErrorBody.fromJson(read('error_maker_code_wrong.json')).code,
      'maker_code_wrong',
    );
    expect(
      ErrorBody.fromJson(read('error_cloud_video_off.json')).code,
      'cloud_video_off',
    );
    final signIn = AddCameraRequest.fromJson(
      read('add_camera_request_ring.json'),
    );
    expect((signIn.preset, signIn.makerCode), ('ring', '123456'));
    expect(signIn.toString(), isNot(contains('123456')));
    expect(signIn.toString(), isNot(contains('not-a-real-password')));
    // Each chosen camera: brand ring, its channel, and no code.
    const login = AddCameraRequest.preset(
      preset: 'ring',
      host: '',
      username: 'owner@example.com',
      password: 'not-a-real-password',
    );
    expect(
      login.withMakerCode('123456').forChannel(1, brand: 'ring').toJson(),
      read('add_camera_request_ring_channel.json'),
    );
    final account = DeviceChannels.fromJson(read('device_channels_ring.json'));
    expect(account.kind, DeviceKind.account);
    expect(account.channels.first.capabilities.cloudVideo, 'ring');
    final again = CameraPasswordRequest.fromJson(
      read('password_request_code.json'),
    );
    expect(again.makerCode, '654321');
    expect(again.toString(), isNot(contains('654321')));
  });

  // ---- Google Nest (2026-10-22, ADR 0064)
  test("Nest: the owner's client, Google's consent page, the code", () {
    Json read(String f) =>
        asJson(jsonDecode(File('${dir.path}/$f').readAsStringSync()));
    final preset = CatalogResponse.fromJson(read('catalog_nest.json'))
        .preset('nest')!;
    expect((preset.driver, preset.oauth, preset.signIn), ('nest', true, false));
    final consent = ErrorBody.fromJson(read('error_maker_consent_needed.json'));
    expect(consent.code, MakerConsentNeeded.code);
    expect(
      (consent.detail! as MakerConsentNeeded).url,
      startsWith('https://nestservices.google.com/partnerconnections/'),
    );
    final add = AddCameraRequest.fromJson(read('add_camera_request_nest.json'));
    expect(add.oauth!.code, contains('code='));
    expect(add.toString(), isNot(contains('4/0A')));
    expect(add.toString(), isNot(contains('not-a-real-secret')));
    // Each chosen device: brand nest, its channel, the client, no code.
    final channel = add.forChannel(1, brand: 'nest');
    expect(channel.oauth!.code, isNull);
    expect(channel.oauth!.clientId, add.oauth!.clientId);
    expect(channel.toJson()['brand'], 'nest');
    // The form's request, then the same with what the browser ended on.
    const form = AddCameraRequest.preset(
      preset: 'nest',
      host: '',
      username: '0f1e2d3c-fake-4000-8000-00000000c0de',
      password: 'not-a-real-secret',
      oauth: OAuthSignIn(
        clientId: '100000000001-fakeclient0000000000000000000.apps.googleusercontent.com',
        subscription: 'projects/fake-cloud-1/subscriptions/camstead-nest',
      ),
    );
    expect(
      form.withOAuthCode(add.oauth!.code!).toJson(),
      read('add_camera_request_nest.json'),
    );
    final camera = Camera.fromJson(read('camera_nest.json'));
    expect((camera.cloudMaker, camera.cloudVideo), ('nest', CloudVideo.ask));
    expect(
      camera.capabilities.talk,
      isFalse,
      reason: 'no talk-back in the API',
    );
    final account = DeviceChannels.fromJson(read('device_channels_nest.json'));
    expect(account.kind, DeviceKind.account);
    final again = CameraPasswordRequest.fromJson(
      read('password_request_oauth.json'),
    );
    expect(again.password, isEmpty);
    expect(again.oauth!.code, contains('code='));
    expect(again.toString(), isNot(contains('4/0A')));
  });

  // ---- Tuya through its cloud (2026-10-22, ADR 0067)
  test("Tuya: the project's keys, its linked cameras, a new secret", () {
    Json read(String f) =>
        asJson(jsonDecode(File('${dir.path}/$f').readAsStringSync()));
    final catalog = CatalogResponse.fromJson(read('catalog_tuya.json'));
    final preset = catalog.preset('tuya-cloud')!;
    expect(
      (preset.driver, preset.signIn, preset.oauth, preset.makerCloud),
      ('tuya', true, false, null),
    );
    // The local line (ONVIF) stays the brand's other way in.
    expect(catalog.preset('tuya')!.driver, isNull);
    final add = AddCameraRequest.fromJson(read('add_camera_request_tuya.json'));
    expect((add.preset, add.host), ('tuya-cloud', ''));
    expect(add.toString(), isNot(contains('not-a-real-tuya-secret')));
    // The form's request, as the app sends it.
    const form = AddCameraRequest.preset(
      preset: 'tuya-cloud',
      host: '',
      username: 'fakeaccessid00000001',
      password: 'not-a-real-tuya-secret-000000001',
    );
    expect(form.toJson(), read('add_camera_request_tuya.json'));
    // Each chosen camera: brand tuya, its channel, the same keys, no code.
    final channel = add.forChannel(1, brand: 'tuya');
    expect(channel.toJson(), {
      'host': '',
      'username': 'fakeaccessid00000001',
      'password': 'not-a-real-tuya-secret-000000001',
      'brand': 'tuya',
      'channel': 1,
    });
    final account = DeviceChannels.fromJson(read('device_channels_tuya.json'));
    expect((account.kind, account.name), (DeviceKind.account, 'Tuya'));
    expect(account.channels.map((c) => c.capabilities.cloudVideo).toSet(), {
      'tuya',
    });
    expect(account.channels.last.capabilities.battery, isTrue);
    expect(account.channels.last.capabilities.detections, contains('visitor'));
    final camera = Camera.fromJson(read('camera_tuya.json'));
    expect((camera.cloudMaker, camera.cloudVideo), ('tuya', CloudVideo.ask));
    expect(
      (camera.capabilities.snapshot, camera.capabilities.talk),
      (false, false),
      reason: 'no picture or talk through Tuya cloud',
    );
    expect(
      ErrorBody.fromJson(read('error_not_in_account.json')).code,
      'not_in_account',
    );
    final again = CameraPasswordRequest.fromJson(
      read('password_request_tuya.json'),
    );
    expect((again.makerCode, again.oauth), (null, null));
    expect(again.toString(), isNot(contains('not-a-real-tuya-secret')));
  });

  // ---- Wyze (2026-10-23, ADR 0070)
  test("Wyze: the sign-in with the developer key, Wyze's code, again", () {
    Json read(String f) =>
        asJson(jsonDecode(File('${dir.path}/$f').readAsStringSync()));
    final catalog = CatalogResponse.fromJson(read('catalog_wyze.json'));
    final preset = catalog.preset('wyze-cloud')!;
    expect(
      (preset.driver, preset.signIn, preset.makerKey, preset.consent),
      ('wyze', true, true, false),
    );
    expect(catalog.preset('wyze')!.driver, isNull, reason: 'RTSP firmware');
    final code = ErrorBody.fromJson(read('error_maker_code_needed_wyze.json'));
    expect(code.code, MakerCodeNeeded.code);
    expect(code.detail, const MakerCodeNeeded(sentTo: '***89'));
    // The form's request, then the same with the code Wyze sent.
    const form = AddCameraRequest.preset(
      preset: 'wyze-cloud',
      host: '',
      username: 'owner@example.com',
      password: 'Fake-wyze-pass-1',
      makerKey: MakerApiKey(
        keyId: 'fake-key-id-0001',
        apiKey: 'not-a-real-wyze-api-key-0000000001',
      ),
    );
    final add = AddCameraRequest.fromJson(read('add_camera_request_wyze.json'));
    expect(form.withMakerCode('135790').toJson(), add.toJson());
    expect(add.toJson(), read('add_camera_request_wyze.json'));
    expect(add.toString(), isNot(contains('not-a-real-wyze-api-key')));
    expect(add.makerKey.toString(), isNot(contains('not-a-real-wyze-api-key')));
    // Each chosen camera: brand wyze, its channel, the key, no code.
    final channel = add.forChannel(2, brand: 'wyze');
    expect(channel.makerCode, isNull);
    expect(channel.makerKey, add.makerKey);
    // The sign-in again: the password, the key, then the code.
    final again = CameraPasswordRequest(
      'Fake-wyze-pass-1',
      makerCode: '135790',
      makerKey: add.makerKey,
    );
    expect(again.toJson(), read('password_request_wyze.json'));
    expect(again.toString(), isNot(contains('Fake-wyze-pass-1')));
    final camera = Camera.fromJson(read('camera_wyze.json'));
    expect(
      (camera.cloudMaker, camera.cloudVideo, camera.capabilities.battery),
      ('wyze', CloudVideo.ask, true),
    );
    expect(camera.capabilities.localVideo, isFalse);
    expect(camera.cloudVideoOff, isTrue);
    expect(camera.toJson(), read('camera_wyze.json'));
    // ADR 0082: at home over TUTK first; the cloud's way stays, off, and
    // live view doesn't wait for it.
    final home = Camera.fromJson(read('camera_wyze_home.json'));
    expect(
      (
        home.cloudMaker,
        home.cloudVideo,
        home.capabilities.localVideo,
        home.capabilities.talk,
        home.cloudVideoOff,
      ),
      ('wyze', CloudVideo.ask, true, true, false),
    );
    expect(home.toJson(), read('camera_wyze_home.json'));
  });

  // ---- SimpliSafe (2026-10-22, ADR 0068)
  test("SimpliSafe: the email, SimpliSafe's own page, the address back", () {
    Json read(String f) =>
        asJson(jsonDecode(File('${dir.path}/$f').readAsStringSync()));
    final preset = CatalogResponse.fromJson(read('catalog_simplisafe.json'))
        .preset('simplisafe')!;
    expect(
      (preset.driver, preset.consent, preset.oauth, preset.signIn),
      ('simplisafe', true, false, false),
    );
    final page = ErrorBody.fromJson(
      read('error_maker_consent_needed_simplisafe.json'),
    );
    expect(page.code, MakerConsentNeeded.code);
    expect(
      (page.detail! as MakerConsentNeeded).url,
      startsWith('https://auth.simplisafe.com/authorize?'),
    );
    final add = AddCameraRequest.fromJson(
      read('add_camera_request_simplisafe.json'),
    );
    expect(add.toString(), isNot(contains('not-a-real-code')));
    // The form's request, then the same with what the page ended on.
    const form = AddCameraRequest.preset(
      preset: 'simplisafe',
      host: '',
      username: 'owner@example.com',
      password: '',
    );
    expect(
      form.withOAuthCode(add.oauth!.code!).toJson(),
      read('add_camera_request_simplisafe.json'),
    );
    // Each chosen camera: brand simplisafe, its channel, no code.
    final channel = add.forChannel(2, brand: 'simplisafe');
    expect(channel.oauth?.code, isNull);
    expect(channel.toJson()['brand'], 'simplisafe');
    final camera = Camera.fromJson(read('camera_simplisafe.json'));
    expect(
      (camera.cloudMaker, camera.cloudVideo, camera.capabilities.battery),
      ('simplisafe', CloudVideo.ask, true),
    );
    expect(camera.toJson(), read('camera_simplisafe.json'));
  });

  // ---- Vivint, video on the LAN (2026-10-23, ADR 0072)
  test("Vivint: the opt-in with the sign-in, Vivint's code, the account's "
      'cameras', () {
    Json read(String f) =>
        asJson(jsonDecode(File('${dir.path}/$f').readAsStringSync()));
    final catalog = CatalogResponse.fromJson(read('catalog_vivint.json'));
    final preset = catalog.preset('vivint')!;
    expect(
      (preset.driver, preset.signIn, preset.makerCloud),
      ('vivint', true, 'Vivint'),
    );
    // The form's request, as the app sends it with the opt-in on.
    const form = AddCameraRequest.preset(
      preset: 'vivint',
      host: '',
      username: 'owner@example.com',
      password: 'Fake-vivint-pass-1',
      makerCloud: true,
    );
    expect(form.toJson(), read('add_camera_request_vivint.json'));
    expect(
      form.withMakerCode('246810').toJson(),
      read('add_camera_request_vivint_code.json'),
    );
    expect(form.toString(), isNot(contains('Fake-vivint-pass-1')));
    // Each chosen camera: brand vivint, its channel, the opt-in, no code.
    expect(form.forChannel(1, brand: 'vivint').toJson(), {
      'host': '',
      'username': 'owner@example.com',
      'password': 'Fake-vivint-pass-1',
      'brand': 'vivint',
      'channel': 1,
      'makerCloud': true,
    });
    final account = DeviceChannels.fromJson(
      read('device_channels_vivint.json'),
    );
    expect((account.kind, account.name), (DeviceKind.account, 'Vivint'));
    expect(account.channels.first.capabilities.detections, contains('visitor'));
    final camera = Camera.fromJson(read('camera_vivint.json'));
    expect((camera.cloudMaker, camera.cloudVideo), (null, null));
    expect(camera.signInMaker, 'vivint');
  });

  // ---- Verkada, video through its cloud (2026-10-23, ADR 0073)
  test("Verkada: the organization's id and API key, its cameras, asked at "
      'the first view', () {
    Json read(String f) =>
        asJson(jsonDecode(File('${dir.path}/$f').readAsStringSync()));
    final catalog = CatalogResponse.fromJson(read('catalog_verkada.json'));
    final preset = catalog.preset('verkada')!;
    expect(
      (preset.driver, preset.signIn, preset.makerCloud, preset.apiKey),
      ('verkada', true, null, false),
    );
    // The form's request, as the app sends it.
    const form = AddCameraRequest.preset(
      preset: 'verkada',
      host: '',
      username: '1f2e3d4c-0000-4000-8000-00000000fa4e',
      password: 'vkd-fake-api-key-1-0123456789abcdef',
    );
    expect(form.toJson(), read('add_camera_request_verkada.json'));
    expect(form.toString(), isNot(contains('vkd-fake-api-key')));
    // Each chosen camera: brand verkada, its channel, no code.
    expect(form.forChannel(2, brand: 'verkada').toJson(), {
      'host': '',
      'username': '1f2e3d4c-0000-4000-8000-00000000fa4e',
      'password': 'vkd-fake-api-key-1-0123456789abcdef',
      'brand': 'verkada',
      'channel': 2,
    });
    final account = DeviceChannels.fromJson(
      read('device_channels_verkada.json'),
    );
    expect((account.kind, account.name), (DeviceKind.account, 'Verkada'));
    expect(account.channels.map((c) => c.online), [true, true, false]);
    expect(account.channels.first.capabilities.cloudVideo, 'verkada');
    final camera = Camera.fromJson(read('camera_verkada.json'));
    expect((camera.cloudMaker, camera.cloudVideo), ('verkada', CloudVideo.ask));
    expect(camera.signInMaker, 'verkada');
  });

  // ---- HomeKit cameras (2026-10-22, ADR 0062)
  test('HomeKit: found with its id, added with its setup code', () {
    Json read(String f) =>
        asJson(jsonDecode(File('${dir.path}/$f').readAsStringSync()));
    final found = DiscoveryResponse.fromJson(read('discovery_homekit.json'));
    expect(found.devices.map((d) => (d.homekit, d.deviceId, d.paired)), [
      (true, '0E:12:A7:C3:55:F0', false),
      (true, '7A:21:04:DD:90:1C', true),
    ]);
    final preset = CatalogResponse.fromJson(read('catalog_homekit.json'))
        .preset('homekit')!;
    expect(
      (preset.driver, preset.setupCode, preset.signIn),
      ('homekit', true, false),
    );
    final add = AddCameraRequest.fromJson(
      read('add_camera_request_homekit.json'),
    );
    expect((add.brand, add.username), ('homekit', '0E:12:A7:C3:55:F0'));
    expect(add.toString(), isNot(contains('031-45-154')));
    expect(
      ErrorBody.fromJson(read('error_already_paired.json')).code,
      'already_paired',
    );
    final bridge = DeviceChannels.fromJson(
      read('device_channels_homekit.json'),
    );
    expect(bridge.kind, DeviceKind.hub);
    expect(bridge.channels.last.capabilities.detections, ['motion', 'visitor']);
  });
  // ---- Matter cameras (2026-10-22, ADR 0063)
  test(
    'Matter: the setup code on the add, the catalog entry asking for it',
    () {
      Json read(String f) =>
          asJson(jsonDecode(File('${dir.path}/$f').readAsStringSync()));
      final catalog = CatalogResponse.fromJson(read('catalog_matter.json'));
      final preset = catalog.preset('matter')!;
      expect(
        (preset.driver, preset.setupCode, preset.signIn),
        ('matter', true, false),
      );
      final brands = read('catalog_matter.json')['brands']! as List<Object?>;
      final presets = asJson(brands.first)['presets']! as List<Object?>;
      expect(preset.toJson(), asJson(presets.first));
      final req = AddCameraRequest.fromJson(
        read('add_camera_request_matter.json'),
      );
      expect((req.preset, req.matterCode), ('matter', '34970112332'));
      expect(req.toJson(), read('add_camera_request_matter.json'));
      expect(req.toString(), isNot(contains('34970112332')));
    },
  );

  // ---- go2rtc's sources (2026-10-23, ADR 0091 to 0094)
  test("go2rtc's sources: no login for a GoPro or a printer, a server's "
      "login for Flussonic, Roborock's sign-in with its opt-in", () {
    final catalog = CatalogResponse.fromJson(
      asJson(
        jsonDecode(
          File('${dir.path}/catalog_more_sources.json').readAsStringSync(),
        ),
      ),
    );
    for (final id in ['gopro', 'creality']) {
      final p = catalog.preset(id)!;
      expect((p.driver, p.noLogin, p.signIn), (id, true, false), reason: id);
    }
    final f = catalog.preset('flussonic')!;
    expect((f.driver, f.noLogin, f.apiKey), ('flussonic', false, false));
    final r = catalog.preset('roborock')!;
    expect((r.signIn, r.makerCloud, r.noLogin), (true, 'Roborock', false));
  });

  // ---- Milestone XProtect (2026-10-23, ADR 0098)
  test("XProtect: a server's form with a basic or Windows user", () {
    final catalog = CatalogResponse.fromJson(
      asJson(
        jsonDecode(
          File('${dir.path}/catalog_xprotect.json').readAsStringSync(),
        ),
      ),
    );
    final p = catalog.preset('xprotect')!;
    expect(
      (p.driver, p.noLogin, p.signIn, p.apiKey, p.makerCloud),
      ('xprotect', false, false, false, null),
    );
    expect(p.setup, ['An XProtect basic or Windows user']);
  });

  // ---- Ivideon (2026-10-23, ADR 0101)
  test("Ivideon: a sign-in; its cameras' video through Ivideon", () {
    Json read(String f) =>
        asJson(jsonDecode(File('${dir.path}/$f').readAsStringSync()));
    final catalog = CatalogResponse.fromJson(read('catalog_ivideon.json'));
    final iv = catalog.preset('ivideon')!;
    expect(
      (iv.driver, iv.signIn, iv.consent, iv.makerCloud),
      ('ivideon', true, false, null),
    );
    expect(catalog.toJson(), read('catalog_ivideon.json'));
    final camera = Camera.fromJson(read('camera_ivideon.json'));
    expect(
      (camera.cloudMaker, camera.cloudVideo, camera.signInMaker),
      ('ivideon', CloudVideo.ask, 'ivideon'),
    );
    expect(camera.cloudVideoOff, isTrue);
    expect(camera.toJson(), read('camera_ivideon.json'));
  });
}
