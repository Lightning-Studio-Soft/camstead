import 'dart:async';
import 'dart:convert';
import 'dart:math' as math;

import 'package:camstead/core/alerts/camera_alerts.dart';
import 'package:camstead/core/api/dto/admin_dto.dart';
import 'package:camstead/core/api/dto/automation_dto.dart';
import 'package:camstead/core/api/dto/camera_rules_dto.dart';
import 'package:camstead/core/api/dto/camera_settings_dto.dart';
import 'package:camstead/core/api/dto/catalog_dto.dart';
import 'package:camstead/core/api/dto/clip_export_dto.dart';
import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/codec_dto.dart';
import 'package:camstead/core/api/dto/delivery_dto.dart';
import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/event_counts_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/hub_homes_dto.dart';
import 'package:camstead/core/api/dto/hub_zones_dto.dart';
import 'package:camstead/core/api/dto/local_ai_dto.dart';
import 'package:camstead/core/api/dto/manual_recording_dto.dart';
import 'package:camstead/core/api/dto/media_dto.dart';
import 'package:camstead/core/api/dto/ptz_settings_dto.dart';
import 'package:camstead/core/api/dto/sound_dto.dart';
import 'package:camstead/core/api/dto/timelapse_dto.dart';
import 'package:camstead/core/api/dto/timeline_dto.dart';
import 'package:camstead/core/api/dto/wifi_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_admin.dart';
import 'package:camstead/core/hub/demo_automations.dart';
import 'package:camstead/core/hub/demo_bridges.dart';
import 'package:camstead/core/hub/demo_camera_settings.dart';
import 'package:camstead/core/hub/demo_catalog.dart';
import 'package:camstead/core/hub/demo_counts.dart';
import 'package:camstead/core/hub/demo_delivery.dart';
import 'package:camstead/core/hub/demo_detection.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/demo_ivideon.dart';
import 'package:camstead/core/hub/demo_media.dart';
import 'package:camstead/core/hub/demo_more_sources.dart';
import 'package:camstead/core/hub/demo_nest.dart';
import 'package:camstead/core/hub/demo_ptz.dart';
import 'package:camstead/core/hub/demo_simplisafe.dart';
import 'package:camstead/core/hub/demo_timeline.dart';
import 'package:camstead/core/hub/demo_tuya.dart';
import 'package:camstead/core/hub/demo_verkada.dart';
import 'package:camstead/core/hub/demo_vivint.dart';
import 'package:camstead/core/hub/demo_wifi.dart';
import 'package:camstead/core/hub/demo_xprotect.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:clock/clock.dart';
import 'package:flutter/services.dart';

/// An in-memory hub with bundled pictures: demo mode ("Try demo") and tests.
///
/// [latency] makes calls take a moment so loading states and animations
/// show (zero in tests: no timers). With [liveEvents] it invents a new event
/// every [eventEvery], like a real hub's WebSocket.
class FakeHubRepository implements HubRepository {
  static const _privacy = AppFailure(
    FailureKind.unknown,
    code: 'privacy',
    status: 409,
  );

  FakeHubRepository({
    required Clock clock,
    AssetBundle? bundle,
    this.latency = Duration.zero,
    this.liveEvents = false,
    this.eventEvery = const Duration(seconds: 25),
    this.role = HubRole.owner,
    this.scope = Scope.everything,
    this.permissions = DevicePermissions.full,
    this.cameraPermissions = const {},
    this.relay,
    List<Camera>? cameras,
    List<HubEvent>? events,
    List<PairRequestInfo> pairRequests = const [],
  }) : _clock = clock,
       _bundle = bundle ?? rootBundle,
       _pairRequests = pairRequests {
    final now = clock.now();
    _cameras = cameras ?? DemoHub.cameras(now);
    _events = events ?? DemoHub.events(now);
    _devices = [
      for (final d in DemoHub.devices(now))
        if (d.current)
          d.copyWith(
            role: role,
            scope: scope,
            permissions: permissions,
            cameraPermissions: cameraPermissions,
          )
        else
          d,
    ];
    _mode = ModeState(
      mode: HubMode.home,
      since: now.subtract(const Duration(hours: 5)),
      changedBy: 'Pixel 9',
    );
  }

  final Clock _clock;
  final AssetBundle _bundle;
  final Duration latency;
  final bool liveEvents;
  final Duration eventEvery;

  @override
  final HubRole role;

  /// Which cameras this phone sees (ignored for owners and admins).
  final Scope scope;

  /// Live view and history for this phone (ADR 0042; both for owners and
  /// admins). The demo answers `live_off` / `history_off` like the hub.
  @override
  final DevicePermissions permissions;

  /// Each camera's own (ADR 0046): the demo refuses camera by camera.
  @override
  final Map<String, DevicePermissions> cameraPermissions;

  /// The access edits and invites sent (tests assert on them).
  final devicePatches = <(String, DeviceAccessPatch)>[];
  final inviteRequests = <InviteRequest>[];

  /// Phones asking to join (ADR 0107): none in the demo unless given, or
  /// until [askToJoin].
  List<PairRequestInfo> _pairRequests;

  /// The answers sent: an approval's access, or null for a denial.
  final pairAnswers = <(String, InviteRequest?)>[];

  // The camera's own rules (ADR 0042): the demo cameras', and the switches
  // that reached them.
  final _cameraRules = <String, CameraRules>{};
  final cameraRuleWrites = <(String, int, bool)>[];

  @override
  Future<RelayStatus?> refreshRelay() async => relay;

  /// Demo and tests: the home's relay allowance, if any.
  @override
  final RelayStatus? relay;
  List<Group> _groups = DemoHub.groups();

  late List<Camera> _cameras;
  late List<HubEvent> _events;
  late List<Device> _devices;
  late ModeState _mode;
  ModeAutomation _automation = DemoHub.automation;
  late List<AuditEntry> _audit = DemoHub.audit(_clock.now());
  late StorageTarget _storageTarget = DemoHub.storageTarget(_clock.now());
  HubMode? _household;
  final _clips = <String, HubClip>{};
  String _name = 'Home';
  final _updates = StreamController<HubUpdate>.broadcast();
  final _bytes = <String, Uint8List>{};
  final _rng = math.Random(7);
  Timer? _ticker;
  final _timers = <Timer>[];
  var _connected = false;
  var _seq = 0;
  var _sessions = 0;

  /// Cameras added from the demo NVR, and their channel.
  final _nvrChannels = <String, int>{};

  /// Cameras added from a UniFi console (ADR 0056), and their channel.
  final _unifiChannels = <String, int>{};

  /// The demo Tapo hub's cameras added (ADR 0059), by camera id.
  final _tapoChannels = <String, int>{};

  /// Cameras added from a Ring account (ADR 0061), and their channel.
  final _ringChannels = <String, int>{};

  /// The demo's Google Nest account (ADR 0064).
  final nest = DemoNest();

  /// The demo's Tuya cloud project (ADR 0067).
  final tuya = DemoTuya();

  /// The demo's Vivint account (ADR 0072).
  final vivint = DemoVivint();

  /// The demo's Verkada organization (ADR 0073).
  final verkada = DemoVerkada();

  /// The demo's bridges and LAN protocols (ADR 0074 to 0081).
  final bridges = DemoBridges();

  /// The demo's GoPro, Creality printer, Flussonic server and Roborock
  /// account (ADR 0091 to 0094).
  final moreSources = DemoMoreSources();
  final xprotect = DemoXprotect();

  /// The demo's SimpliSafe account (ADR 0068).
  final simplisafe = DemoSimplisafe();

  /// The demo's Ivideon account (ADR 0101).
  final ivideon = DemoIvideon();

  /// The demo Ring account's sign-in, kept 15 minutes as the hub does:
  /// each chosen camera comes without a code.
  String? _ringSignedIn;

  /// Requests to `…/cloud-video` (tests assert on them): camera and on.
  final List<(String, bool)> cloudVideoRequests = [];

  /// Ring's code the demo account sends: any six digits but `000000`.
  static bool _ringCodeOk(String code) =>
      RegExp(r'^\d{6}$').hasMatch(code) && code != '000000';

  /// PTZ and siren requests received (tests assert on them).
  final List<(String, Object)> commands = [];
  final _settings = <String, CameraSettings>{};
  final _detection = <String, DetectionSettings>{};
  final _masks = <String, PrivacyMasks>{};
  var _revisions = 0;

  /// Detection and mask writes that reached the demo camera.
  final detectionWrites = <(String, DetectionPatch)>[];
  final maskWrites = <(String, PrivacyMasksPatch)>[];

  // Email alerts and FTP uploads: the demo cameras' own, the hub's mail.
  final _email = <String, CameraEmail>{};
  final _ftp = <String, CameraFtp>{};
  HubEmail? _hubEmail;

  /// Writes and tests that reached the demo hub (tests assert on them).
  final emailWrites = <(String, CameraEmailPatch)>[];
  final ftpWrites = <(String, CameraFtpPatch)>[];
  final hubEmailWrites = <HubEmailRequest>[];
  final deliveryTests = <String>[];

  /// What a test answers (a test can make it fail).
  TestOutcome testOutcome = const TestOutcome(ok: true);
  final _recordings = <String, String>{};

  /// How long a manual recording waits for the camera's next keyframe
  /// before it captures (like the hub: up to one keyframe interval).
  /// [Duration.zero] captures at once.
  Duration captureAfter = const Duration(milliseconds: 700);

  /// A manual recording's limits, like a hub that keeps sound: 30 minutes,
  /// 2 GiB.
  static const manualLimitSeconds = 1800;
  static const manualLimitBytes = 2147483648;

  /// How long a demo recording runs before it stops on its own (the time
  /// limit; tests shorten it).
  Duration manualLimit = const Duration(seconds: manualLimitSeconds);

  @override
  Future<Result<ManualRecording>> recording(String cameraId) async {
    final clip = _clips[_recordings[cameraId]];
    return Ok(
      ManualRecording(
        clip: clip,
        canStop: clip != null,
        limitSeconds: manualLimitSeconds,
        limitBytes: manualLimitBytes,
      ),
    );
  }

  @override
  Future<Result<ManualRecording>> startRecording(
    String cameraId,
    String stream,
  ) async {
    if (_controllersOnly<ManualRecording>() case final err?) return err;
    if (_recordings.containsKey(cameraId)) return await recording(cameraId);
    if (_find(cameraId)?.isOnline != true) {
      return const Err(AppFailure(FailureKind.cameraOffline));
    }
    final clip = HubClip(
      id: '0192a8f0-0000-7000-8000-${(0xcd000 + ++_seq).toRadixString(16).padLeft(12, '0')}',
      cameraId: cameraId,
      startedAt: _clock.now(),
      durationMs: 0,
      sizeBytes: 0,
      kept: true,
      recording: true,
      capturing: captureAfter == Duration.zero,
      manual: true,
      hasThumbnail: true,
    );
    _clips[clip.id] = clip;
    _recordings[cameraId] = clip.id;
    push(ClipChanged(clip));
    if (!clip.capturing) {
      _timers.add(Timer(captureAfter, () => capture(clip.id)));
    }
    _timers.add(
      Timer(manualLimit, () {
        if (_recordings[cameraId] != clip.id) return;
        push(
          RecordingStopped(
            cameraId: cameraId,
            clipId: clip.id,
            reason: RecordingStopReason.timeLimit,
          ),
        );
        unawaited(stopRecording(cameraId, clip.id));
      }),
    );
    return Ok(
      ManualRecording(
        clip: clip,
        canStop: true,
        limitSeconds: manualLimitSeconds,
        limitBytes: manualLimitBytes,
      ),
    );
  }

  /// The camera's keyframe arrived: a manual recording starts capturing,
  /// from now (tests call it to skip [captureAfter]).
  void capture(String clipId) {
    final clip = _clips[clipId];
    if (clip == null || !clip.recording || clip.capturing) return;
    final now = clip.copyWith(capturing: true, startedAt: _clock.now());
    _clips[clipId] = now;
    push(ClipChanged(now));
  }

  @override
  Future<Result<ManualRecording>> stopRecording(
    String cameraId,
    String clipId,
  ) async {
    if (_recordings[cameraId] != clipId) return const Ok(ManualRecording());
    _recordings.remove(cameraId);
    final clip = _clips[clipId]!;
    if (!clip.capturing) {
      // Like the hub: stopped before anything was captured, nothing stays.
      _clips.remove(clipId);
      push(ClipRemoved(clipId));
      return const Err(
        AppFailure(FailureKind.unknown, code: 'no_video', status: 409),
      );
    }
    final duration = _clock
        .now()
        .difference(clip.startedAt)
        .inMilliseconds
        .clamp(1000, manualLimitSeconds * 1000);
    final done = clip.copyWith(
      recording: false,
      durationMs: duration,
      sizeBytes: duration * 20,
    );
    _clips[clipId] = done;
    push(ClipChanged(done));
    return Ok(ManualRecording(clip: done));
  }

  @override
  Future<Result<CameraSettings>> cameraSettings(
    String id,
    String section,
  ) async {
    if (latency > Duration.zero) await Future<void>.delayed(latency);
    if (!role.manages) {
      return const Err(AppFailure(FailureKind.forbidden));
    }
    return Ok(
      _settings.putIfAbsent('$id/$section', () => demoCameraSettings(section)),
    );
  }

  @override
  Future<Result<CameraSettings>> setCameraSetting(
    String id,
    String section,
    SettingPatch patch,
  ) async {
    final result = await cameraSettings(id, section);
    if (result case Err(:final failure)) return Err(failure);
    final current = result.valueOrNull!;
    final found = current.fields.where((f) => f.id == patch.field).firstOrNull;
    if (found == null || !found.accepts(patch.value)) {
      return const Err(AppFailure(FailureKind.invalidRequest));
    }
    if (found.value != patch.expected) {
      return const Err(
        AppFailure(FailureKind.invalidRequest, code: 'setting_changed'),
      );
    }
    final updated = CameraSettings(
      section: section,
      fields: [
        for (final f in current.fields)
          if (f.id == patch.field) f.withValue(patch.value) else f,
      ],
    );
    _settings['$id/$section'] = updated;
    commands.add((id, patch));
    return Ok(updated);
  }

  // ------------------------------------- detection settings, privacy masks

  static AppFailure _refused(String code) => AppFailure(
    switch (code) {
      'unsupported' => FailureKind.unsupported,
      'invalid_request' => FailureKind.invalidRequest,
      _ => FailureKind.unknown,
    },
    code: code,
    status: code == 'invalid_request' ? 400 : 409,
  );

  Result<Camera> _detectionCamera(String id, {required bool masks}) {
    final c = _find(id);
    if (c == null || !_sees(id)) return _missing();
    final supported = masks
        ? c.capabilities.privacyMasks
        : c.capabilities.detectionSettings;
    return supported ? Ok(c) : Err(_refused('unsupported'));
  }

  @override
  Future<Result<DetectionSettings>> detection(String cameraId) async {
    await _wait(0.8);
    if (_managersOnly<DetectionSettings>() case final err?) return err;
    if (_detectionCamera(cameraId, masks: false) case Err(:final failure)) {
      return Err(failure);
    }
    return Ok(_detection.putIfAbsent(cameraId, () => demoDetection(cameraId)));
  }

  @override
  Future<Result<DetectionSettings>> setDetection(
    String cameraId,
    DetectionPatch patch,
  ) async {
    final read = await detection(cameraId);
    if (read case Err(:final failure)) return Err(failure);
    if (_ownerOnly<DetectionSettings>() case final err?) return err;
    final current = read.valueOrNull!.type(patch.kind);
    if (current == null) return Err(_refused('unsupported'));
    if (current.refuses(patch) case final code?) return Err(_refused(code));
    final next = read.valueOrNull!.replacing(
      current.applied(patch, 'demo-${patch.kind}-${++_revisions}'),
    );
    _detection[cameraId] = next;
    detectionWrites.add((cameraId, patch));
    return Ok(next);
  }

  @override
  Future<Result<PrivacyMasks>> privacyMasks(String cameraId) async {
    await _wait(0.8);
    if (_managersOnly<PrivacyMasks>() case final err?) return err;
    if (_detectionCamera(cameraId, masks: true) case Err(:final failure)) {
      return Err(failure);
    }
    return Ok(_masks.putIfAbsent(cameraId, () => demoMasks(cameraId)));
  }

  @override
  Future<Result<PrivacyMasks>> setPrivacyMasks(
    String cameraId,
    PrivacyMasksPatch patch,
  ) async {
    final read = await privacyMasks(cameraId);
    if (read case Err(:final failure)) return Err(failure);
    if (_ownerOnly<PrivacyMasks>() case final err?) return err;
    final current = read.valueOrNull!;
    if (patch.revision != current.revision) {
      return Err(_refused('setting_changed'));
    }
    if (patch.areas.length > current.maxAreas ||
        !patch.areas.every((a) => a.valid)) {
      return Err(_refused('invalid_request'));
    }
    final next = PrivacyMasks(
      revision: 'demo-masks-${++_revisions}',
      enabled: patch.enabled,
      maxAreas: current.maxAreas,
      areas: patch.areas,
    );
    _masks[cameraId] = next;
    maskWrites.add((cameraId, patch));
    return Ok(next);
  }

  // The hub's own zones (ADR 0112): on any camera.
  final _hubZones = <String, HubZones>{};

  /// Hub zones writes that reached the demo hub.
  final hubZonesWrites = <(String, HubZonesPatch)>[];

  /// False: an older hub without hub-zones (404).
  bool hubZonesRoute = true;

  /// Tests: how the demo hub watches a camera.
  HubZonesStatus hubZonesStatus = const HubZonesStatus(
    motion: HubMotionBy.pixels,
    cpuPercent: 3.5,
  );

  HubZones _zonesWithStatus(HubZones z) => z.copyWith(
    status: z.motion.enabled
        ? hubZonesStatus
        : const HubZonesStatus(motion: HubMotionBy.off),
  );

  @override
  Future<Result<HubZones>> hubZones(String cameraId) async {
    await _wait(0.4);
    if (_managersOnly<HubZones>() case final err?) return err;
    if (!hubZonesRoute) return _missing();
    if (_find(cameraId) == null || !_sees(cameraId)) return _missing();
    final z = _hubZones.putIfAbsent(
      cameraId,
      () => HubZones.initial('demo-zones-0'),
    );
    return Ok(_zonesWithStatus(z));
  }

  @override
  Future<Result<HubZones>> setHubZones(
    String cameraId,
    HubZonesPatch patch,
  ) async {
    final read = await hubZones(cameraId);
    if (read case Err(:final failure)) return Err(failure);
    if (_ownerOnly<HubZones>() case final err?) return err;
    final current = read.valueOrNull!;
    if (patch.revision != current.revision) {
      return Err(_refused('setting_changed'));
    }
    final areas = patch.privacy?.areas ?? const <MaskArea>[];
    if (areas.length > current.maxPrivacyZones ||
        !areas.every((a) => a.valid)) {
      return Err(_refused('invalid_request'));
    }
    final next = current.copyWith(
      revision: 'demo-zones-${++_revisions}',
      motion: patch.motion,
      privacy: patch.privacy,
    );
    _hubZones[cameraId] = next;
    hubZonesWrites.add((cameraId, patch));
    // The camera carries its privacy zones for the player.
    final c = _find(cameraId);
    if (patch.privacy != null && c != null) {
      final changed = c.copyWith(
        privacyZones: next.privacy.enabled
            ? next.privacy.areas
            : const <MaskArea>[],
      );
      _cameras = [
        for (final x in _cameras)
          if (x.id == cameraId) changed else x,
      ];
      push(CameraUpdated(changed));
    }
    return Ok(_zonesWithStatus(next));
  }

  // ------------------------------------------ email alerts and FTP uploads

  Result<Camera> _deliveryCamera(String id, {required bool ftp}) {
    final c = _find(id);
    if (c == null || !_sees(id)) return _missing();
    final supported = ftp
        ? c.capabilities.cameraFtp
        : c.capabilities.cameraEmail;
    return supported ? Ok(c) : Err(_refused('unsupported'));
  }

  @override
  Future<Result<CameraEmail>> cameraEmail(String cameraId) async {
    await _wait(0.8);
    if (_managersOnly<CameraEmail>() case final err?) return err;
    if (_deliveryCamera(cameraId, ftp: false) case Err(:final failure)) {
      return Err(failure);
    }
    return Ok(_email.putIfAbsent(cameraId, () => demoCameraEmail(cameraId)));
  }

  @override
  Future<Result<CameraEmail>> setCameraEmail(
    String cameraId,
    CameraEmailPatch patch,
  ) async {
    final read = await cameraEmail(cameraId);
    if (read case Err(:final failure)) return Err(failure);
    if (_ownerOnly<CameraEmail>() case final err?) return err;
    final current = read.valueOrNull!;
    if (patch.revision != current.revision) {
      return Err(_refused('setting_changed'));
    }
    final next = current.applied(patch, 'demo-email-${++_revisions}');
    _email[cameraId] = next;
    emailWrites.add((cameraId, patch));
    return Ok(next);
  }

  @override
  Future<Result<TestOutcome>> testCameraEmail(String cameraId) async {
    final read = await cameraEmail(cameraId);
    if (read case Err(:final failure)) return Err(failure);
    if (_ownerOnly<TestOutcome>() case final err?) return err;
    await _wait(2);
    deliveryTests.add('email:$cameraId');
    return Ok(testOutcome);
  }

  @override
  Future<Result<CameraFtp>> cameraFtp(String cameraId) async {
    await _wait(0.8);
    if (_managersOnly<CameraFtp>() case final err?) return err;
    if (_deliveryCamera(cameraId, ftp: true) case Err(:final failure)) {
      return Err(failure);
    }
    return Ok(_ftp.putIfAbsent(cameraId, () => demoCameraFtp(cameraId)));
  }

  @override
  Future<Result<CameraFtp>> setCameraFtp(
    String cameraId,
    CameraFtpPatch patch,
  ) async {
    final read = await cameraFtp(cameraId);
    if (read case Err(:final failure)) return Err(failure);
    if (_ownerOnly<CameraFtp>() case final err?) return err;
    final current = read.valueOrNull!;
    if (current.cloudRecording) return Err(_refused('ftp_in_use'));
    if (patch.revision != current.revision) {
      return Err(_refused('setting_changed'));
    }
    final next = current.applied(patch, 'demo-ftp-${++_revisions}');
    _ftp[cameraId] = next;
    ftpWrites.add((cameraId, patch));
    return Ok(next);
  }

  @override
  Future<Result<TestOutcome>> testCameraFtp(String cameraId) async {
    final read = await cameraFtp(cameraId);
    if (read case Err(:final failure)) return Err(failure);
    if (_ownerOnly<TestOutcome>() case final err?) return err;
    if (read.valueOrNull!.cloudRecording) return Err(_refused('ftp_in_use'));
    await _wait(2);
    deliveryTests.add('ftp:$cameraId');
    return Ok(testOutcome);
  }

  /// Demo: sets the camera's FTP as cloud recording's (tests).
  void useFtpForCloudRecording(String cameraId, {required bool on}) {
    final f = _ftp.putIfAbsent(cameraId, () => demoCameraFtp(cameraId));
    _ftp[cameraId] = demoCameraFtp(cameraId, cloudRecording: on, from: f);
  }

  @override
  Future<Result<HubEmail>> hubEmail() async {
    await _wait(0.5);
    if (_ownerOnly<HubEmail>() case final err?) return err;
    return Ok(_hubEmail ??= demoHubEmail());
  }

  @override
  Future<Result<HubEmail>> setHubEmail(HubEmailRequest request) async {
    await _wait(0.8);
    if (_ownerOnly<HubEmail>() case final err?) return err;
    final current = _hubEmail ?? demoHubEmail();
    if (!current.available) return Err(_refused('unsupported'));
    if (request.enabled &&
        (request.server.isEmpty ||
            request.from.isEmpty ||
            request.recipients.isEmpty)) {
      return Err(_refused('invalid_request'));
    }
    final next = demoHubEmailFrom(request, current);
    _hubEmail = next;
    hubEmailWrites.add(request);
    return Ok(next);
  }

  @override
  Future<Result<TestOutcome>> testHubEmail() async {
    final read = await hubEmail();
    if (read case Err(:final failure)) return Err(failure);
    final s = read.valueOrNull!;
    if (!s.available) return Err(_refused('unsupported'));
    if (s.server.isEmpty || s.recipients.isEmpty) {
      return Err(_refused('invalid_request'));
    }
    await _wait(2);
    deliveryTests.add('hub');
    return Ok(testOutcome);
  }

  // ---- PTZ presets, guard, patrol, calibration; siren and light settings
  // (2026-10-17), as the hub answers: members read the presets, owners and
  // admins change everything, a camera without one says `unsupported`.

  final _presets = <String, PtzPresets>{};
  final _guards = <String, PtzGuard>{};
  final _patrols = <String, PtzPatrol>{};
  final _sirens = <String, SirenSettings>{};
  final _lightSettings = <String, LightSettings>{};

  /// PTZ, siren and light settings writes that reached the demo camera.
  final controlWrites = <(String, Object)>[];

  Result<Camera> _withCap(String id, bool Function(CameraCapabilities c) has) {
    final c = _find(id);
    if (c == null || !_sees(id)) return _missing();
    return has(c.capabilities) ? Ok(c) : Err(_refused('unsupported'));
  }

  String _revision(String what) => 'demo-$what-${++_revisions}';

  @override
  Future<Result<PtzPresets>> ptzPresets(String cameraId) async {
    await _wait(0.5);
    if (_controllersOnly<PtzPresets>() case final err?) return err;
    if (_withCap(cameraId, (c) => c.ptz?.presets ?? false) case Err(
      :final failure,
    )) {
      return Err(failure);
    }
    return Ok(_presets.putIfAbsent(cameraId, () => demoPresets(cameraId)));
  }

  /// The name as the hub keeps it, or why not.
  Result<String> _presetName(PtzPresets p, String name) {
    final trimmed = name.trim();
    if (trimmed.isEmpty ||
        utf8.encode(trimmed).length > p.maxNameLength ||
        trimmed.contains('\n')) {
      return Err(_refused('invalid_request'));
    }
    return Ok(trimmed);
  }

  @override
  Future<Result<PtzPreset>> savePtzPreset(String cameraId, String name) async {
    final read = await ptzPresets(cameraId);
    if (read case Err(:final failure)) return Err(failure);
    if (_managersOnly<PtzPreset>() case final err?) return err;
    final p = read.valueOrNull!;
    if (p.full) return Err(_refused('invalid_request'));
    final named = _presetName(p, name);
    if (named case Err(:final failure)) return Err(failure);
    var id = 0;
    while (p.presets.any((x) => x.id == id)) {
      id++;
    }
    final preset = PtzPreset(id: id, name: named.valueOrNull!);
    _presets[cameraId] = PtzPresets(
      presets: [...p.presets, preset]..sort((a, b) => a.id.compareTo(b.id)),
      maxPresets: p.maxPresets,
      maxNameLength: p.maxNameLength,
    );
    controlWrites.add((cameraId, PresetRequest(preset.name)));
    return Ok(preset);
  }

  @override
  Future<Result<PtzPreset>> renamePtzPreset(
    String cameraId,
    int presetId,
    String name,
  ) async {
    final read = await ptzPresets(cameraId);
    if (read case Err(:final failure)) return Err(failure);
    if (_managersOnly<PtzPreset>() case final err?) return err;
    final p = read.valueOrNull!;
    if (!p.presets.any((x) => x.id == presetId)) {
      return Err(_refused('invalid_request'));
    }
    final named = _presetName(p, name);
    if (named case Err(:final failure)) return Err(failure);
    final preset = PtzPreset(id: presetId, name: named.valueOrNull!);
    _presets[cameraId] = PtzPresets(
      presets: [
        for (final x in p.presets)
          if (x.id == presetId) preset else x,
      ],
      maxPresets: p.maxPresets,
      maxNameLength: p.maxNameLength,
    );
    // Like the hub: the camera turned to the preset first.
    commands.add((cameraId, PtzRequest.preset(presetId)));
    controlWrites.add((cameraId, PresetRequest(preset.name)));
    return Ok(preset);
  }

  @override
  Future<Result<void>> deletePtzPreset(String cameraId, int presetId) async {
    final read = await ptzPresets(cameraId);
    if (read case Err(:final failure)) return Err(failure);
    if (_managersOnly<void>() case final err?) return err;
    final p = read.valueOrNull!;
    if (!p.presets.any((x) => x.id == presetId)) {
      return Err(_refused('invalid_request'));
    }
    _presets[cameraId] = PtzPresets(
      presets: [...p.presets.where((x) => x.id != presetId)],
      maxPresets: p.maxPresets,
      maxNameLength: p.maxNameLength,
    );
    controlWrites.add((cameraId, presetId));
    return const Ok(null);
  }

  @override
  Future<Result<PtzGuard>> ptzGuard(String cameraId) async {
    await _wait(0.5);
    if (_managersOnly<PtzGuard>() case final err?) return err;
    if (_withCap(cameraId, (c) => c.ptz?.guard ?? false) case Err(
      :final failure,
    )) {
      return Err(failure);
    }
    return Ok(_guards.putIfAbsent(cameraId, () => demoGuard(cameraId)));
  }

  @override
  Future<Result<PtzGuard>> setPtzGuard(
    String cameraId,
    GuardPatch patch,
  ) async {
    final read = await ptzGuard(cameraId);
    if (read case Err(:final failure)) return Err(failure);
    final g = read.valueOrNull!;
    if (patch.revision != g.revision) return Err(_refused('setting_changed'));
    final secs = patch.returnAfter;
    if ((secs != null && !g.returnAfter.accepts(secs)) ||
        (patch.enabled == true && !g.set && !patch.setHere)) {
      return Err(_refused('invalid_request'));
    }
    final next = g.applied(patch);
    controlWrites.add((cameraId, patch));
    return Ok(
      _guards[cameraId] = PtzGuard(
        revision: _revision('guard'),
        enabled: next.enabled,
        set: next.set,
        returnAfter: next.returnAfter,
      ),
    );
  }

  @override
  Future<Result<PtzPatrol>> ptzPatrol(String cameraId) async {
    await _wait(0.5);
    if (_managersOnly<PtzPatrol>() case final err?) return err;
    if (_withCap(cameraId, (c) => c.ptz?.patrol ?? false) case Err(
      :final failure,
    )) {
      return Err(failure);
    }
    return Ok(_patrols.putIfAbsent(cameraId, () => demoPatrol(cameraId)));
  }

  @override
  Future<Result<PtzPatrol>> setPtzPatrol(
    String cameraId,
    PatrolPatch patch,
  ) async {
    final read = await ptzPatrol(cameraId);
    if (read case Err(:final failure)) return Err(failure);
    final p = read.valueOrNull!;
    if (patch.revision != p.revision) return Err(_refused('setting_changed'));
    final next = p.applied(patch);
    if (next.running && next.stops.length < 2) {
      return Err(_refused('invalid_request'));
    }
    controlWrites.add((cameraId, patch));
    return Ok(
      _patrols[cameraId] = PtzPatrol(
        revision: _revision('patrol'),
        running: next.running,
        stops: next.stops,
        dwell: p.dwell,
        speed: p.speed,
      ),
    );
  }

  @override
  Future<Result<void>> calibratePtz(String cameraId) async {
    if (_managersOnly<void>() case final err?) return err;
    if (_withCap(cameraId, (c) => c.ptz?.calibrate ?? false) case Err(
      :final failure,
    )) {
      return Err(failure);
    }
    await _wait(0.5);
    commands.add((cameraId, 'calibrate'));
    return const Ok(null);
  }

  @override
  Future<Result<SirenSettings>> sirenSettings(String cameraId) async {
    await _wait(0.6);
    if (_managersOnly<SirenSettings>() case final err?) return err;
    if (_withCap(cameraId, (c) => c.siren) case Err(:final failure)) {
      return Err(failure);
    }
    final onCamera = _find(cameraId)!.capabilities.sirenSettings;
    return Ok(
      _sirens.putIfAbsent(
        cameraId,
        () => onCamera
            ? demoSiren(cameraId)
            : const SirenSettings(
                revision: 'demo-plays',
                plays: DetectionLevel(value: 2, min: 1, max: 10),
              ),
      ),
    );
  }

  @override
  Future<Result<SirenSettings>> setSirenSettings(
    String cameraId,
    SirenPatch patch,
  ) async {
    final read = await sirenSettings(cameraId);
    if (read case Err(:final failure)) return Err(failure);
    final s = read.valueOrNull!;
    if (patch.revision != s.revision) return Err(_refused('setting_changed'));
    final volume = patch.volume;
    final plays = patch.plays;
    if ((volume != null && !(s.volume?.accepts(volume) ?? false)) ||
        (plays != null && !s.plays.accepts(plays)) ||
        (patch.schedule ?? const []).any((x) => x.hours.length != weekHours)) {
      return Err(_refused('invalid_request'));
    }
    final next = s.applied(patch);
    controlWrites.add((cameraId, patch));
    return Ok(
      _sirens[cameraId] = SirenSettings(
        revision: _revision('siren'),
        enabled: next.enabled,
        volume: next.volume,
        schedule: next.schedule,
        plays: next.plays,
      ),
    );
  }

  /// Sound alerts per camera (ADR 0117): off until chosen.
  final sounds = <String, SoundDetection>{};

  @override
  Future<Result<SoundDetection>> soundDetection(String cameraId) async {
    await _wait(0.4);
    if (_managersOnly<SoundDetection>() case final err?) return err;
    final cam = _find(cameraId);
    if (cam == null) return Err(_refused('not_found'));
    return Ok(
      sounds.putIfAbsent(
        cameraId,
        () => SoundDetection(
          loud: false,
          cry: false,
          sensitivity: 50,
          unavailable: cam.capabilities.battery ? 'on_demand' : null,
        ),
      ),
    );
  }

  @override
  Future<Result<SoundDetection>> setSoundDetection(
    String cameraId,
    SoundDetectionPatch patch,
  ) async {
    final read = await soundDetection(cameraId);
    if (read case Err(:final failure)) return Err(failure);
    final s = patch.sensitivity;
    if (s != null &&
        (s < SoundDetection.minSensitivity ||
            s > SoundDetection.maxSensitivity)) {
      return Err(_refused('invalid_request'));
    }
    return Ok(sounds[cameraId] = read.valueOrNull!.applied(patch));
  }

  /// The hub's AI per camera (ADR 0113): on until turned off.
  final cameraAis = <String, bool>{};

  /// What Cloud AI describes per camera (ADR 0123). Tests: false is a hub
  /// from before the choice.
  final cameraDescribes = <String, AiDescribe>{};
  bool describeChoice = true;

  @override
  Future<Result<CameraAi>> cameraAi(String cameraId) async {
    await _wait(0.3);
    if (_managersOnly<CameraAi>() case final err?) return err;
    if (_find(cameraId) == null) return Err(_refused('not_found'));
    return Ok(
      CameraAi(
        on: cameraAis[cameraId] ?? true,
        describe: describeChoice
            ? cameraDescribes[cameraId] ?? AiDescribe.everything
            : null,
      ),
    );
  }

  @override
  Future<Result<CameraAi>> setCameraAi(
    String cameraId, {
    required bool on,
    AiDescribe? describe,
  }) async {
    final read = await cameraAi(cameraId);
    if (read case Err(:final failure)) return Err(failure);
    final had = read.valueOrNull!.describe;
    if (describeChoice && describe != null && describe != had) {
      if (_ownerOnly<CameraAi>() case final err?) return err;
      cameraDescribes[cameraId] = describe;
    }
    cameraAis[cameraId] = on;
    return Ok(
      CameraAi(on: on, describe: describeChoice ? describe ?? had : null),
    );
  }

  @override
  Future<Result<LightSettings>> lightSettings(String cameraId) async {
    await _wait(0.6);
    if (_managersOnly<LightSettings>() case final err?) return err;
    if (_withCap(cameraId, (c) => c.lightSettings) case Err(:final failure)) {
      return Err(failure);
    }
    return Ok(_lightSettings.putIfAbsent(cameraId, () => demoLight(cameraId)));
  }

  @override
  Future<Result<LightSettings>> setLightSettings(
    String cameraId,
    LightSettingsPatch patch,
  ) async {
    final read = await lightSettings(cameraId);
    if (read case Err(:final failure)) return Err(failure);
    final l = read.valueOrNull!;
    if (patch.revision != l.revision) return Err(_refused('setting_changed'));
    final mode = patch.mode;
    if (mode != null && (mode == LightMode.other || !l.modes.contains(mode))) {
      return Err(_refused('unsupported'));
    }
    final next = l.applied(patch);
    controlWrites.add((cameraId, patch));
    return Ok(
      _lightSettings[cameraId] = LightSettings(
        revision: _revision('light'),
        brightness: next.brightness,
        mode: next.mode,
        modes: next.modes,
        schedule: next.schedule,
        triggers: next.triggers,
        duration: next.duration,
      ),
    );
  }

  // ---- media and storage (2026-10-17): the card and sounds, as the hub
  // answers: owners and admins read and change, only the owner formats; a
  // stale revision is `setting_changed`. Nothing plays a sound.

  final _cards = <String, CameraCard>{};
  final _sounds = <String, CameraSounds>{};

  /// Card and sounds writes that reached the demo camera (formats too).
  final mediaWrites = <(String, Object)>[];

  /// Tests: the card a camera has (a new one, none).
  void putCard(String cameraId, CameraCard card) => _cards[cameraId] = card;

  /// Tests: a camera's sounds (a doorbell behind a Home Hub).
  void putSounds(String cameraId, CameraSounds sounds) =>
      _sounds[cameraId] = sounds;

  @override
  Future<Result<CameraCard>> cameraCard(String cameraId) async {
    await _wait(0.6);
    if (_managersOnly<CameraCard>() case final err?) return err;
    if (_withCap(cameraId, (c) => c.card) case Err(:final failure)) {
      return Err(failure);
    }
    return Ok(_cards.putIfAbsent(cameraId, () => demoCard(cameraId)));
  }

  @override
  Future<Result<CameraCard>> setCameraCard(
    String cameraId,
    CardPatch patch,
  ) async {
    final read = await cameraCard(cameraId);
    if (read case Err(:final failure)) return Err(failure);
    final card = read.valueOrNull!;
    if (patch.revision != card.revision) {
      return Err(_refused('setting_changed'));
    }
    if (patch.overwrite != null && card.overwrite == null) {
      return Err(_refused('unsupported'));
    }
    mediaWrites.add((cameraId, patch));
    final next = card.applied(patch);
    return Ok(
      _cards[cameraId] = CameraCard(
        revision: _revision('card'),
        state: next.state,
        capacityMib: next.capacityMib,
        freeMib: next.freeMib,
        overwrite: next.overwrite,
        streams: next.streams,
      ),
    );
  }

  @override
  Future<Result<CameraCard>> formatCameraCard(
    String cameraId,
    FormatRequest request,
  ) async {
    if (_ownerOnly<CameraCard>() case final err?) return err;
    final read = await cameraCard(cameraId);
    if (read case Err(:final failure)) return Err(failure);
    final card = read.valueOrNull!;
    if (card.state == CardState.none) return Err(_refused('unsupported'));
    if (request.revision != card.revision) {
      return Err(_refused('setting_changed'));
    }
    await _wait(4);
    mediaWrites.add((cameraId, request));
    _log(
      'Pixel 9',
      AuditAction.cardFormatted,
      subject: _find(cameraId)?.name,
      device: true,
    );
    return Ok(
      _cards[cameraId] = CameraCard(
        revision: _revision('card'),
        state: CardState.ready,
        capacityMib: card.capacityMib,
        freeMib: card.capacityMib,
        overwrite: card.overwrite,
        streams: card.streams,
      ),
    );
  }

  @override
  Future<Result<CameraSounds>> cameraSounds(String cameraId) async {
    await _wait(0.6);
    if (_managersOnly<CameraSounds>() case final err?) return err;
    if (_withCap(cameraId, (c) => c.sounds) case Err(:final failure)) {
      return Err(failure);
    }
    return Ok(_sounds.putIfAbsent(cameraId, () => demoSounds(cameraId)));
  }

  @override
  Future<Result<CameraSounds>> setCameraSounds(
    String cameraId,
    SoundsPatch patch,
  ) async {
    final read = await cameraSounds(cameraId);
    if (read case Err(:final failure)) return Err(failure);
    final s = read.valueOrNull!;
    if (patch.revision != s.revision) return Err(_refused('setting_changed'));
    for (final MapEntry(key: kind, value: v)
        in (patch.volumes ?? const <String, int>{}).entries) {
      final level = s.volumeOf(kind)?.level;
      if (level == null) return Err(_refused('unsupported'));
      if (!level.accepts(v)) return Err(_refused('invalid_request'));
    }
    if (patch.doorbellButton != null && s.doorbellButton == null) {
      return Err(_refused('unsupported'));
    }
    for (final t in patch.tunes ?? const <EventTune>[]) {
      if (!s.tunes.any((x) => x.event == t.event)) {
        return Err(_refused('unsupported'));
      }
      if (!Tunes.forEvents.contains(t.tune)) {
        return Err(_refused('invalid_request'));
      }
    }
    for (final c in patch.chimes ?? const <ChimePatch>[]) {
      final chime = s.chime(c.id);
      if (chime == null || !chime.online) {
        return Err(_refused('invalid_request'));
      }
      final v = c.volume;
      if (v != null && !(chime.volume?.accepts(v) ?? false)) {
        return Err(_refused('invalid_request'));
      }
      if ((c.tunes ?? const <ChimeTune>[]).any(
        (t) => t.tune != null && !Tunes.melodies.contains(t.tune),
      )) {
        return Err(_refused('invalid_request'));
      }
    }
    mediaWrites.add((cameraId, patch));
    final next = s.applied(patch);
    return Ok(
      _sounds[cameraId] = CameraSounds(
        revision: _revision('sounds'),
        volumes: next.volumes,
        doorbellButton: next.doorbellButton,
        tunes: next.tunes,
        chimes: next.chimes,
      ),
    );
  }

  // ---- the camera's video codec (2026-10-18, ADR 0051), as the hub
  // answers: a camera with `codecSwitch` sends H.265 on every stream until
  // the owner switches it; then the camera comes again, H.264, no switch.

  /// The switches that reached the demo camera (tests).
  final codecWrites = <(String, String)>[];

  /// Tests: the next switch fails with this.
  AppFailure? codecFailure;

  CameraCodec _codecOf(Camera c) {
    final h265 = c.capabilities.codecSwitch;
    return CameraCodec(
      encoders: [
        for (final s in c.streams)
          VideoEncoder(
            codec: h265 ? VideoCodecs.h265 : s.codec,
            width: s.width,
            height: s.height,
            fps: s.fps,
            codecs: const [VideoCodecs.h264, VideoCodecs.h265],
            stream: StreamKind.fromWire(s.id),
          ),
      ],
      canSwitch: h265,
    );
  }

  @override
  Future<Result<CameraCodec>> videoCodec(String cameraId) async {
    await _wait(0.6);
    if (_managersOnly<CameraCodec>() case final err?) return err;
    return switch (_withCap(cameraId, (c) => c.codecSwitch)) {
      Ok(value: final c) => Ok(_codecOf(c)),
      Err(:final failure) => Err(failure),
    };
  }

  @override
  Future<Result<CameraCodec>> setVideoCodec(
    String cameraId, {
    String codec = VideoCodecs.h264,
  }) async {
    await _wait(2);
    if (_ownerOnly<CameraCodec>() case final err?) return err;
    final found = _withCap(cameraId, (c) => c.codecSwitch);
    if (found case Err(:final failure)) return Err(failure);
    final camera = found.valueOrNull!;
    if (codec != VideoCodecs.h264) return Err(_refused('invalid_request'));
    if (codecFailure case final failure?) {
      codecFailure = null;
      return Err(failure);
    }
    codecWrites.add((cameraId, codec));
    final switched = camera.copyWith(
      capabilities: CameraCapabilities.fromJson({
        ...camera.capabilities.toJson(),
        'codecSwitch': false,
      }),
      streams: [
        for (final s in camera.streams)
          StreamInfo(
            id: s.id,
            codec: VideoCodecs.h264,
            width: s.width,
            height: s.height,
            fps: s.fps,
            bitrateKbps: s.bitrateKbps,
          ),
      ],
    );
    // The hub reads the camera again and sends it (a moment later there).
    push(CameraUpdated(switched));
    _log(
      'Pixel 9',
      AuditAction.cameraSettings,
      detail: 'codec',
      subject: camera.name,
      device: true,
    );
    return Ok(_codecOf(switched));
  }

  // ---- Camera administration and advanced network (2026-10-17, ADR
  // 0041), as the hub answers: owners and admins read, only the owner
  // writes; the hub's login and the last admin stay; nothing reads a
  // password back.

  final _users = <String, CameraUsers>{};
  final _times = <String, CameraTime>{};
  final _firmware = <String, Firmware>{};
  final _networks = <String, NetworkSettings>{};

  /// Cameras added with their factory login (no password).
  final _factory = <String>{};

  /// Administration writes that reached the demo cameras (passwords left out).
  final adminWrites = <(String, String)>[];

  CameraUsers _usersOf(String id) => _users.putIfAbsent(
    id,
    () => _factory.contains(id)
        ? const CameraUsers(
            users: [
              CameraUser(name: 'admin', level: UserLevel.admin, hub: true),
            ],
            levels: [UserLevel.admin, UserLevel.guest],
            nameLength: Bounds(min: 1, max: 31),
            passwordLength: Bounds(min: 6, max: 31),
            factoryPassword: true,
          )
        : demoUsers(id),
  );

  Future<Result<T>?> _adminRead<T>(
    String id,
    bool Function(AdminCapabilities a) has,
  ) async {
    await _wait(0.6);
    if (_managersOnly<T>() case final err?) return err;
    if (_withCap(id, (c) => has(c.admin)) case Err(:final failure)) {
      return Err(failure);
    }
    return null;
  }

  Future<Result<T>?> _adminWrite<T>(
    String id,
    bool Function(AdminCapabilities a) has,
  ) async {
    await _wait();
    if (_ownerOnly<T>() case final err?) return err;
    if (_withCap(id, (c) => has(c.admin)) case Err(:final failure)) {
      return Err(failure);
    }
    return null;
  }

  @override
  Future<Result<CameraUsers>> cameraUsers(String cameraId) async =>
      await _adminRead<CameraUsers>(cameraId, (a) => a.users) ??
      Ok(_usersOf(cameraId));

  @override
  Future<Result<CameraUsers>> addCameraUser(
    String cameraId,
    NewCameraUser user,
  ) async {
    if (await _adminWrite<CameraUsers>(cameraId, (a) => a.users)
        case final err?) {
      return err;
    }
    final u = _usersOf(cameraId);
    if (u.nameProblem(user.name) != null ||
        u.passwordProblem(user.password) != null ||
        !u.levels.contains(user.level)) {
      return Err(_refused('invalid_request'));
    }
    adminWrites.add((cameraId, 'userAdded'));
    return Ok(
      _users[cameraId] = CameraUsers(
        users: [
          ...u.users,
          CameraUser(name: user.name.trim(), level: user.level),
        ],
        levels: u.levels,
        nameLength: u.nameLength,
        passwordLength: u.passwordLength,
        factoryPassword: u.factoryPassword,
      ),
    );
  }

  @override
  Future<Result<void>> setCameraUserPassword(
    String cameraId,
    String name,
    String password,
  ) async {
    if (await _adminWrite<void>(cameraId, (a) => a.users) case final err?) {
      return err;
    }
    final u = _usersOf(cameraId);
    final user = u.user(name);
    if (user == null) return _missing();
    if (user.hub) return Err(_refused('hub_login'));
    if (u.passwordProblem(password) != null) {
      return Err(_refused('invalid_request'));
    }
    adminWrites.add((cameraId, 'userPassword'));
    return const Ok(null);
  }

  @override
  Future<Result<CameraUsers>> deleteCameraUser(
    String cameraId,
    String name,
  ) async {
    if (await _adminWrite<CameraUsers>(cameraId, (a) => a.users)
        case final err?) {
      return err;
    }
    final u = _usersOf(cameraId);
    final user = u.user(name);
    if (user == null) return _missing();
    if (user.hub) return Err(_refused('hub_login'));
    if (u.keeps(user)) return Err(_refused('last_admin'));
    adminWrites.add((cameraId, 'userDeleted'));
    return Ok(
      _users[cameraId] = CameraUsers(
        users: [
          for (final x in u.users)
            if (x.name != name) x,
        ],
        levels: u.levels,
        nameLength: u.nameLength,
        passwordLength: u.passwordLength,
        factoryPassword: u.factoryPassword,
      ),
    );
  }

  @override
  Future<Result<CameraUsers>> secureCamera(String cameraId) async {
    if (await _adminWrite<CameraUsers>(cameraId, (a) => a.users)
        case final err?) {
      return err;
    }
    await _wait(4);
    final u = _usersOf(cameraId);
    adminWrites.add((cameraId, 'secured'));
    _factory.remove(cameraId);
    return Ok(
      _users[cameraId] = CameraUsers(
        users: u.users,
        levels: u.levels,
        nameLength: u.nameLength,
        passwordLength: u.passwordLength,
      ),
    );
  }

  CameraTime _timeOf(String id) {
    final t = _times.putIfAbsent(id, () => demoTime(id, _clock.now()));
    // Camera time from the hub (ADR 0043): like the hub, the demo has
    // already put a following camera's zone and clock right.
    final follows = _followOf(id);
    if (follows == null) return t;
    final rules = demoZones[follows.timeZone];
    if (rules == null) return t.following(follows);
    final dst = rules.$2 ?? t.dst?.copyWith(enabled: false);
    if (t.utcOffsetMinutes != rules.$1 ||
        t.dst != dst ||
        (t.driftSeconds ?? 0).abs() > 30) {
      _times[id] = _timeWith(t, offset: rules.$1, dst: dst);
    }
    return _times[id]!.following(follows);
  }

  @override
  Future<Result<CameraTime>> cameraTime(String cameraId) async =>
      await _adminRead<CameraTime>(cameraId, (a) => a.time) ??
      Ok(_timeOf(cameraId));

  CameraTime _timeWith(
    CameraTime t, {
    int? offset,
    Dst? dst,
    CameraHourFormat? hours,
    CameraDateFormat? date,
  }) {
    final o = offset ?? t.utcOffsetMinutes;
    final d = dst ?? t.dst;
    final summer = (d?.enabled ?? false) && (t.dstNow ?? false);
    final shown = o + (summer ? d!.offsetMinutes : 0);
    final now = _clock.now().toUtc().add(Duration(minutes: shown));
    String two(int n) => n.toString().padLeft(2, '0');
    return CameraTime(
      revision: _revision('time'),
      utcOffsetMinutes: o,
      offsets: t.offsets,
      dst: d,
      dstOffsets: t.dstOffsets,
      hourFormat: hours ?? t.hourFormat,
      dateFormat: date ?? t.dateFormat,
      dateFormats: t.dateFormats,
      localTime:
          '${now.year}-${two(now.month)}-${two(now.day)}T'
          '${two(now.hour)}:${two(now.minute)}:${two(now.second)}',
      dstNow: summer,
      driftSeconds: 0,
      ntp: t.ntp,
    );
  }

  @override
  Future<Result<CameraTime>> setCameraTime(
    String cameraId,
    CameraTimePatch patch,
  ) async {
    if (await _adminWrite<CameraTime>(cameraId, (a) => a.time)
        case final err?) {
      return err;
    }
    final t = _timeOf(cameraId);
    if (patch.revision != t.revision) return Err(_refused('setting_changed'));
    // It follows the hub's zone (ADR 0043): only the formats change here.
    if (t.follows != null &&
        (patch.zone != null ||
            patch.utcOffsetMinutes != null ||
            patch.dst != null)) {
      return Err(_refused('follows_hub'));
    }
    var offset = patch.utcOffsetMinutes;
    var dst = patch.dst;
    if (patch.zone case final zone?) {
      final rules = demoZones[zone];
      if (rules == null || offset != null || dst != null) {
        return Err(_refused('invalid_request'));
      }
      offset = rules.$1;
      dst = rules.$2 ?? t.dst?.copyWith(enabled: false);
    }
    if (offset != null &&
        (offset < t.offsets.min ||
            offset > t.offsets.max ||
            offset % 15 != 0)) {
      return Err(_refused('invalid_request'));
    }
    adminWrites.add((cameraId, 'time'));
    _times[cameraId] = _timeWith(
      t,
      offset: offset,
      dst: dst,
      hours: patch.hourFormat,
      date: patch.dateFormat,
    );
    return Ok(_timeOf(cameraId));
  }

  @override
  Future<Result<CameraTime>> syncCameraTime(String cameraId) async {
    if (await _adminWrite<CameraTime>(cameraId, (a) => a.time)
        case final err?) {
      return err;
    }
    adminWrites.add((cameraId, 'timeSync'));
    _times[cameraId] = _timeWith(_timeOf(cameraId));
    return Ok(_timeOf(cameraId));
  }

  // ---- Camera time from the hub (2026-10-17, ADR 0043): the demo hub's
  // zone is Home & Away's; it follows it, on by default.

  var _syncCameras = true;

  /// Hub time requests that reached the demo hub (tests assert on them).
  final hubTimeWrites = <HubTimePatch>[];

  ZoneFollow? _followOf(String id) {
    final c = _find(id);
    if (!_syncCameras || c == null || !c.capabilities.admin.time) return null;
    final zone = _automation.timeZone;
    return ZoneFollow(
      timeZone: zone,
      state: demoZones.containsKey(zone)
          ? TimeSyncState.inStep
          : TimeSyncState.pending,
    );
  }

  HubTime _hubTimeNow() {
    final now = _clock.now();
    return HubTime(
      timeZone: _automation.timeZone,
      syncCameras: _syncCameras,
      cameras: !_syncCameras
          ? const []
          : [
              for (final c in _cameras)
                if (_sees(c.id))
                  if (_followOf(c.id) case final f?)
                    CameraTimeSync(
                      cameraId: c.id,
                      state: f.state,
                      checkedAt: f.state == TimeSyncState.pending
                          ? null
                          : now.subtract(const Duration(hours: 2)),
                      changedAt: f.state == TimeSyncState.pending
                          ? null
                          : now.subtract(const Duration(days: 3)),
                      nextCheckAt: now.add(const Duration(hours: 22)),
                    )
                  else
                    CameraTimeSync(
                      cameraId: c.id,
                      state: TimeSyncState.unsupported,
                    ),
            ],
    );
  }

  @override
  Future<Result<HubTime>> hubTime() async {
    await _wait(0.5);
    if (_managersOnly<HubTime>() case final err?) return err;
    return Ok(_hubTimeNow());
  }

  @override
  Future<Result<HubTime>> setHubTime(HubTimePatch patch) async {
    await _wait();
    if (_ownerOnly<HubTime>() case final err?) return err;
    final zone = patch.timeZone;
    if (zone != null && !zone.contains('/') && zone != 'UTC') {
      return Err(_refused('invalid_request'));
    }
    hubTimeWrites.add(patch);
    if (zone != null && zone != _automation.timeZone) {
      _automation = _automation.copyWith(timeZone: zone);
      _log('Pixel 9', AuditAction.hubTimeChanged, detail: zone, device: true);
    }
    if (patch.syncCameras case final on? when on != _syncCameras) {
      _syncCameras = on;
      _log(
        'Pixel 9',
        AuditAction.hubTimeChanged,
        detail: on ? 'on' : 'off',
        device: true,
      );
    }
    return Ok(_hubTimeNow());
  }

  Firmware _firmwareOf(String id) =>
      _firmware.putIfAbsent(id, () => demoFirmware(id, _find(id)?.firmware));

  @override
  Future<Result<Firmware>> firmware(String cameraId) async =>
      await _adminRead<Firmware>(cameraId, (a) => a.firmware) ??
      Ok(_firmwareOf(cameraId));

  Firmware _firmwareWith(
    Firmware f, {
    FirmwareCheck? check,
    FirmwareInstall? install,
  }) => Firmware(
    version: f.version,
    buildDate: f.buildDate,
    hardware: f.hardware,
    model: f.model,
    onlineCheck: f.onlineCheck,
    upload: f.upload,
    fileTypes: f.fileTypes,
    lastCheck: check ?? f.lastCheck,
    installing: install ?? f.installing,
  );

  @override
  Future<Result<FirmwareCheck>> checkFirmware(String cameraId) async {
    if (await _adminWrite<FirmwareCheck>(cameraId, (a) => a.firmware)
        case final err?) {
      return err;
    }
    await _wait(3);
    final check = FirmwareCheck(checkedAt: _clock.now(), available: false);
    adminWrites.add((cameraId, 'firmwareCheck'));
    _firmware[cameraId] = _firmwareWith(_firmwareOf(cameraId), check: check);
    return Ok(check);
  }

  @override
  Future<Result<Firmware>> installFirmware(
    String cameraId,
    String name,
    Uint8List file,
  ) async {
    if (await _adminWrite<Firmware>(cameraId, (a) => a.firmware)
        case final err?) {
      return err;
    }
    final f = _firmwareOf(cameraId);
    final ext = name.contains('.') ? name.split('.').last.toLowerCase() : '';
    if (!f.upload ||
        !f.fileTypes.contains(ext) ||
        name.contains('&') ||
        name.contains('/') ||
        file.length < 64 * 1024) {
      return Err(_refused('invalid_request'));
    }
    if (f.busy) return Err(_refused('busy'));
    adminWrites.add((cameraId, 'firmware'));
    return Ok(
      _firmware[cameraId] = _firmwareWith(
        f,
        install: FirmwareInstall(
          file: name,
          state: InstallState.installing,
          since: _clock.now(),
        ),
      ),
    );
  }

  @override
  Future<Result<void>> restartCamera(String cameraId) async {
    if (await _adminWrite<void>(cameraId, (a) => a.restart) case final err?) {
      return err;
    }
    adminWrites.add((cameraId, 'restart'));
    return const Ok(null);
  }

  @override
  Future<Result<void>> factoryResetCamera(String cameraId) async {
    if (await _adminWrite<void>(cameraId, (a) => a.factoryReset)
        case final err?) {
      return err;
    }
    adminWrites.add((cameraId, 'factoryReset'));
    _cameras = _cameras.where((c) => c.id != cameraId).toList();
    return const Ok(null);
  }

  NetworkSettings _networkOf(String id) =>
      _networks.putIfAbsent(id, () => demoNetwork(id, _find(id)?.host ?? ''));

  @override
  Future<Result<NetworkSettings>> cameraNetwork(String cameraId) async =>
      await _adminRead<NetworkSettings>(cameraId, (a) => a.network) ??
      Ok(_networkOf(cameraId));

  @override
  Future<Result<NetworkSettings>> setCameraNetwork(
    String cameraId,
    NetworkPatch patch,
  ) async {
    if (await _adminWrite<NetworkSettings>(cameraId, (a) => a.network)
        case final err?) {
      return err;
    }
    final n = _networkOf(cameraId);
    if (patch.revision != n.revision) return Err(_refused('setting_changed'));
    if (patch.upnp ?? false) return Err(_refused('invalid_request'));
    // Reolink's cloud connection, either way (ADR 0043).
    if (patch.p2p != null && n.p2p == null) return Err(_refused('unsupported'));
    final services = [...n.services];
    for (final p in patch.services ?? const <ServicePatch>[]) {
      final i = services.indexWhere((s) => s.kind == p.kind);
      if (i < 0) return Err(_refused('unsupported'));
      final s = services[i];
      if (!s.editable && (p.enabled == false || (p.port ?? s.port) != s.port)) {
        return Err(_refused('invalid_request'));
      }
      services[i] = s.copyWith(enabled: p.enabled, port: p.port);
    }
    final mode = patch.mode ?? n.mode;
    final address = patch.address ?? n.address;
    final mask = patch.mask ?? n.mask;
    final gateway = patch.gateway ?? n.gateway;
    if (mode == AddressMode.static &&
        Ipv4.hostProblem(address, mask, gateway) != null) {
      return Err(_refused('invalid_request'));
    }
    final moves = address != n.address;
    adminWrites.add((cameraId, 'network'));
    final next = NetworkSettings(
      revision: _revision('network'),
      mode: mode,
      address: address,
      mask: mask,
      gateway: gateway,
      dnsAuto: patch.dnsAuto ?? n.dnsAuto,
      dnsPrimary: patch.dnsPrimary ?? n.dnsPrimary,
      dnsSecondary: patch.dnsSecondary ?? n.dnsSecondary,
      mac: n.mac,
      link: n.link,
      services: services,
      upnp: patch.upnp ?? n.upnp,
      p2p: patch.p2p ?? n.p2p,
      moving: moves
          ? NetworkMove(
              state: MoveState.moved,
              from: n.address,
              to: address,
              since: _clock.now(),
            )
          : null,
    );
    if (moves) {
      final c = _find(cameraId);
      if (c != null) push(CameraUpdated(c.copyWith(host: address)));
    }
    return Ok(_networks[cameraId] = next);
  }

  // ------------------------------------- the camera's own rules (ADR 0042)

  CameraRules _rulesOf(String id) => _cameraRules.putIfAbsent(
    id,
    () => id == DemoHub.yardId ? DemoHub.cameraRules : const CameraRules(),
  );

  @override
  Future<Result<CameraRules>> cameraRules(String cameraId) async {
    await _wait(0.6);
    if (_managersOnly<CameraRules>() case final err?) return err;
    if (_withCap(cameraId, (c) => c.cameraRules) case Err(:final failure)) {
      return Err(failure);
    }
    return Ok(_rulesOf(cameraId));
  }

  @override
  Future<Result<CameraRules>> setCameraRule(
    String cameraId,
    int ruleId, {
    required bool enabled,
  }) async {
    await _wait();
    if (_ownerOnly<CameraRules>() case final err?) return err;
    if (_withCap(cameraId, (c) => c.cameraRules) case Err(:final failure)) {
      return Err(failure);
    }
    final rules = _rulesOf(cameraId);
    if (!rules.rules.any((r) => r.id == ruleId)) return _missing();
    cameraRuleWrites.add((cameraId, ruleId, enabled));
    final next = CameraRules(
      rules: [
        for (final r in rules.rules)
          if (r.id == ruleId) r.copyWith(enabled: enabled) else r,
      ],
    );
    _cameraRules[cameraId] = next;
    final c = _find(cameraId);
    _log(
      'Pixel 9',
      AuditAction.cameraSettings,
      subject: c?.name,
      detail: 'cameraRules',
      device: true,
    );
    return Ok(next);
  }

  @override
  Future<Result<NetworkMove>> locateCamera(String cameraId) async {
    final read = await _adminRead<NetworkMove>(cameraId, (a) => a.network);
    if (read != null) return read;
    final n = _networkOf(cameraId);
    return Ok(
      NetworkMove(
        state: MoveState.moved,
        from: n.address,
        to: n.address,
        since: _clock.now(),
      ),
    );
  }

  // ---- The camera's Wi-Fi (2026-10-18, ADR 0045), as the hub answers:
  // owners and admins read, the owner switches; a switch is answered as
  // going, and the next read finds the camera on its new network.

  final _wifi = <String, CameraWifi>{};

  /// Wi-Fi switches that reached the demo cameras: (camera, network). Never
  /// the password.
  final wifiWrites = <(String, String)>[];

  CameraWifi _wifiOf(String id) => _wifi.putIfAbsent(id, demoWifi);

  @override
  Future<Result<CameraWifi>> cameraWifi(String cameraId) async {
    if (await _adminRead<CameraWifi>(cameraId, (a) => a.wifi) case final err?) {
      return err;
    }
    final w = _wifiOf(cameraId);
    final change = w.change;
    if (change == null || !change.state.going) return Ok(w);
    // Found on the network it was asked for, at the address it had.
    final joined = demoWifi(ssid: change.ssid).copyWith(
      change: WifiChangeStatus(
        state: WifiChangeState.joined,
        ssid: change.ssid,
        since: _clock.now(),
        address: _find(cameraId)?.host,
      ),
    );
    return Ok(_wifi[cameraId] = joined);
  }

  @override
  Future<Result<WifiNetworks>> cameraWifiNetworks(String cameraId) async =>
      await _adminRead<WifiNetworks>(cameraId, (a) => a.wifi) ??
      const Ok(demoWifiNetworks);

  @override
  Future<Result<CameraWifi>> changeCameraWifi(
    String cameraId,
    WifiChange change,
  ) async {
    if (await _adminWrite<CameraWifi>(cameraId, (a) => a.wifi)
        case final err?) {
      return err;
    }
    final w = _wifiOf(cameraId);
    if (w.change?.state.going ?? false) return Err(_refused('busy'));
    if (change.revision != w.revision) return Err(_refused('setting_changed'));
    if (WifiChange.problem(change.ssid, change.password) != null) {
      return Err(_refused('invalid_request'));
    }
    wifiWrites.add((cameraId, change.ssid));
    adminWrites.add((cameraId, 'wifi'));
    final going = w.copyWith(
      clearSignal: true,
      change: WifiChangeStatus(
        state: WifiChangeState.switching,
        ssid: change.ssid,
        since: _clock.now(),
      ),
    );
    return Ok(_wifi[cameraId] = going);
  }

  @override
  String get hubId => DemoHub.hubId;

  @override
  bool get isDemo => true;

  @override
  Future<Result<void>> startTalk(String sessionId) async => const Ok(null);
  @override
  Future<Result<void>> keepTalkAlive(String sessionId) async => const Ok(null);
  @override
  Future<Result<void>> stopTalk(String sessionId) async => const Ok(null);

  @override
  Future<Result<void>> registerPush(PushRegistration registration) async =>
      const Ok(null);

  var _notifications = const NotificationSettings(cameras: {});

  /// A hub from before alerts per camera and mode: only the lists, and no
  /// snooze (tests).
  set legacyAlerts(NotificationSettings lists) => _notifications = lists;

  /// Every camera this device sees, defaults resolved, as a hub answers.
  NotificationSettings get _alerts => _notifications.cameras == null
      ? _notifications
      : _notifications.copyWith(
          cameras: {for (final c in _cameras) c.id: _alertsOf(c)},
        );

  CameraAlerts _alertsOf(Camera c) {
    final own = _notifications.cameras?[c.id];
    final base = AlertKinds.defaults(c.capabilities.detections);
    if (own == null) return base;
    return CameraAlerts(
      home: {
        for (final e in base.home.entries) e.key: own.home[e.key] ?? e.value,
      },
      away: {
        for (final e in base.away.entries) e.key: own.away[e.key] ?? e.value,
      },
      snoozedUntil: own.snoozedAt(_clock.now()) ? own.snoozedUntil : null,
    );
  }

  @override
  Future<Result<NotificationSettings>> notificationSettings() async =>
      Ok(_alerts);

  @override
  Future<Result<NotificationSettings>> setNotificationSettings(
    NotificationSettings settings,
  ) async {
    final before = _notifications.cameras;
    _notifications = before == null
        ? settings
        : settings.copyWith(cameras: {...before, ...?settings.cameras});
    push(AlertsChanged(_alerts));
    return Ok(_alerts);
  }

  @override
  Future<Result<NotificationSettings>> snoozeAlerts(
    String cameraId, {
    required int minutes,
  }) async {
    final before = _notifications.cameras;
    final camera = _cameras.where((c) => c.id == cameraId).firstOrNull;
    if (before == null || camera == null) {
      return const Err(AppFailure(FailureKind.notFound, code: 'not_found'));
    }
    final until = minutes == 0
        ? null
        : _clock.now().toUtc().add(Duration(minutes: minutes));
    _notifications = _notifications.copyWith(
      cameras: {...before, cameraId: _alertsOf(camera).withSnooze(until)},
    );
    push(AlertsChanged(_alerts));
    return Ok(_alerts);
  }

  // ---- Recording to the hub and the timeline (ADR 0036) -------------------

  final Map<String, LocalRecordingPlan> _localPlans = DemoTimeline.plans();

  LocalRecordingPlan _localPlan(String cameraId) =>
      _localPlans[cameraId] ?? const LocalRecordingPlan();

  @override
  Future<Result<LocalRecording>> localRecording(String cameraId) async {
    if (_managersOnly<LocalRecording>() case final err?) return err;
    await _wait(0.5);
    final camera = _cameras.where((c) => c.id == cameraId).firstOrNull;
    if (camera == null) return _missing();
    final plan = _localPlan(cameraId);
    return Ok(
      LocalRecording(
        plan: plan,
        singleStream: DemoTimeline.singleStream(cameraId),
        continuous: !camera.capabilities.battery,
        streams: [for (final s in camera.streams) StreamKind.fromWire(s.id)],
        // Reolink cameras have their own Record audio.
        audio: LocalAudio(
          available: camera.capabilities.audio,
          followsCamera: camera.brand == 'reolink',
        ),
        status: DemoTimeline.status(
          plan,
          _clock.now(),
          online: camera.status == CameraStatus.online,
        ),
      ),
    );
  }

  @override
  Future<Result<LocalRecording>> setLocalRecording(
    String cameraId,
    LocalRecordingPlan plan,
  ) async {
    if (_managersOnly<LocalRecording>() case final err?) return err;
    await _wait(0.5);
    final schedule = plan.schedule;
    if (plan.record == LocalRecord.schedule &&
        (schedule == null ||
            (schedule is HoursSchedule && schedule.rules.isEmpty))) {
      return const Err(
        AppFailure(FailureKind.invalidRequest, code: 'invalid_request'),
      );
    }
    _localPlans[cameraId] = plan;
    _log(
      'Pixel 9',
      AuditAction.cameraSettings,
      detail: 'hub_recording:${plan.record.name}',
      subject: _cameras.where((c) => c.id == cameraId).firstOrNull?.name,
      device: true,
    );
    return await localRecording(cameraId);
  }

  @override
  Future<Result<Timeline>> timeline(
    String cameraId,
    DateTime day, {
    Set<TimelineSource> sources = const {
      TimelineSource.hub,
      TimelineSource.cloud,
      TimelineSource.sd,
    },
  }) async {
    await _wait(sources.contains(TimelineSource.sd) ? 2 : 0.6);
    final camera = _cameras.where((c) => c.id == cameraId).firstOrNull;
    if (camera == null) return _missing();
    final now = _clock.now();
    final local = day.toLocal();
    final midnight = DateTime(local.year, local.month, local.day);
    final from = midnight.toUtc();
    final to = DateTime(local.year, local.month, local.day + 1).toUtc();
    bool inDay(DateTime t) => !t.isBefore(from) && t.isBefore(to);
    final items = <TimelineItem>[];
    if (sources.contains(TimelineSource.hub)) {
      items.addAll(
        DemoTimeline.continuous(_localPlan(cameraId), midnight, now),
      );
      for (final c in _allClips()) {
        if (c.cameraId != cameraId || !inDay(c.startedAt)) continue;
        items.add(
          TimelineClip(
            start: c.startedAt,
            end: c.startedAt.add(Duration(milliseconds: c.durationMs)),
            clipId: c.id,
            kinds: c.kinds,
            manual: c.manual,
            kept: c.kept,
            recording: c.recording,
          ),
        );
      }
      for (final e in _events) {
        if (e.cameraId != cameraId || e.hasClip || !inDay(e.startedAt)) {
          continue;
        }
        items.add(
          TimelineEvent(
            start: e.startedAt,
            endOrNull: e.endedAt,
            eventId: e.id,
            kind: e.kind,
          ),
        );
      }
    }
    final card = camera.capabilities.sdCard;
    if (sources.contains(TimelineSource.sd) && card) {
      for (final r in DemoHub.recordings(cameraId, midnight, now)) {
        items.add(
          TimelineSd(
            start: r.start,
            end: r.end,
            recordingId: r.id,
            stream: StreamKind.fromWire(r.stream),
          ),
        );
      }
    }
    final cloud = DemoHub.cloudClips(cameraId, midnight, now);
    if (sources.contains(TimelineSource.cloud)) {
      for (final c in cloud) {
        items.add(
          TimelineCloud(
            start: c.startedAt,
            end: c.startedAt.add(c.duration),
            cloudClipId: c.id,
            stream: c.stream,
            kind: c.kind,
          ),
        );
      }
    }
    items.sort((a, b) => a.start.compareTo(b.start));
    SourceStatus status(TimelineSource s, {required bool there}) =>
        !sources.contains(s)
        ? SourceStatus.skipped
        : (there ? SourceStatus.ok : SourceStatus.off);
    final y = midnight.year.toString().padLeft(4, '0');
    final m = midnight.month.toString().padLeft(2, '0');
    final d = midnight.day.toString().padLeft(2, '0');
    return Ok(
      Timeline(
        cameraId: cameraId,
        date: '$y-$m-$d',
        timeZone: _automation.timeZone,
        from: from,
        to: to,
        items: items,
        sources: TimelineSources(
          hub: status(TimelineSource.hub, there: true),
          sd: status(TimelineSource.sd, there: card),
          cloud: status(
            TimelineSource.cloud,
            there: cameraId == DemoHub.livingId || cameraId == DemoHub.doorId,
          ),
        ),
      ),
    );
  }

  @override
  Future<Result<List<HubClip>>> segments(
    String cameraId,
    DateTime at, {
    int limit = 5,
  }) async {
    await _wait(0.4);
    return Ok(
      DemoTimeline.segments(
        cameraId,
        _localPlan(cameraId),
        at,
        _clock.now(),
        limit,
      ),
    );
  }

  @override
  List<Map<String, dynamic>> get iceServers => const [];

  @override
  Future<List<Map<String, dynamic>>> liveIceServers() async => iceServers;

  @override
  HubLink get link => _connected ? HubLink.online : HubLink.connecting;

  /// Tests set it to show "last seen".
  @override
  DateTime? lastSeen;

  @override
  bool get onDevice => false;

  /// The demo keeps nothing (ADR 0120); tests set it to show the offline
  /// line.
  @override
  DateTime? get staleSince => _staleSince;
  DateTime? _staleSince;
  set staleSince(DateTime? at) {
    if (at == _staleSince) return;
    _staleSince = at;
    push(StaleChanged(at));
  }

  @override
  HubRoute get route => HubRoute.lan;

  @override
  bool get isRemote => false;

  @override
  Stream<HubUpdate> get updates => _updates.stream;

  /// Pushes an update as if it came over the WebSocket (tests).
  void push(HubUpdate update) {
    switch (update) {
      case CameraUpdated(:final camera):
        _cameras = [
          for (final c in _cameras)
            if (c.id == camera.id) camera else c,
        ];
      case EventArrived(:final event):
        final known = _events.any((e) => e.id == event.id);
        _events = known
            ? [
                for (final e in _events)
                  if (e.id == event.id) event else e,
              ]
            : [event, ..._events];
      case ModeChanged(:final mode):
        _mode = mode;
      case ClipChanged(:final clip):
        _clips[clip.id] = clip;
      case ClipRemoved(:final clipId):
        _clips.remove(clipId);
        _events = [
          for (final e in _events)
            if (e.clipId == clipId) e.withoutClip() else e,
        ];
      case GroupsChanged(:final groups) when role.manages:
        _groups = groups;
      case PairRequestArrived(:final request):
        _pairRequests = [
          for (final r in _pairRequests)
            if (r.id != request.id) r,
          request,
        ];
      case PairRequestClosed(:final requestId):
        _pairRequests = [
          for (final r in _pairRequests)
            if (r.id != requestId) r,
        ];
      case CameraRemoved(:final cameraId):
        _cameras = [
          for (final c in _cameras)
            if (c.id != cameraId) c,
        ];
      case Resynced() ||
          ReadsRefreshed() ||
          StaleChanged() ||
          LinkChanged() ||
          GroupsChanged() ||
          AccessChanged() ||
          AlertsChanged() ||
          RingArrived() ||
          RecordingStopped():
        break;
    }
    if (!_updates.isClosed) _updates.add(update);
  }

  /// Someone presses the doorbell on [cameraId] (the demo's Front Door by
  /// default): a visitor event and its ring, as a real hub sends them
  /// (ADR 0023). [quiet] as in this phone's quiet hours.
  void ring({String cameraId = DemoHub.doorId, bool quiet = false}) =>
      inventEvent(
        cameraId: cameraId,
        kind: Detection.visitor,
        ring: true,
        quiet: quiet,
      );

  @override
  void connect() {
    if (_connected) return;
    _connected = true;
    if (!_updates.isClosed) _updates.add(const LinkChanged(HubLink.online));
    if (liveEvents) {
      _ticker = Timer.periodic(eventEvery, (_) => inventEvent());
    }
  }

  @override
  void nudge() {}

  /// The head starts asked for, for tests.
  final hurried = <Duration>[];

  @override
  void hurry({Duration helperAfter = Duration.zero}) =>
      hurried.add(helperAfter);

  /// Counted, for tests (the demo hub has no link to check).
  int networkChanges = 0;

  @override
  void networkChanged() => networkChanges++;

  /// Something happens now, like a real hub's detection: an event, its
  /// clip recording for 8 s, the camera's activity badge. On a random camera
  /// unless [cameraId] (and [kind]) say which. With [ring], a visitor rings
  /// as on a real hub ([quiet] as in this phone's quiet hours); the demo's
  /// own random visitors don't, so a ring never covers a demo journey.
  void inventEvent({
    String? cameraId,
    String? kind,
    bool ring = false,
    bool quiet = false,
  }) {
    final online = _cameras
        .where(
          (c) =>
              c.isOnline &&
              c.capabilities.detections.isNotEmpty &&
              (cameraId == null || c.id == cameraId),
        )
        .toList();
    if (online.isEmpty) return;
    final camera = online[_rng.nextInt(online.length)];
    final kinds = camera.capabilities.detections;
    final pick = kind != null && kinds.contains(kind)
        ? kind
        : kinds[_rng.nextInt(kinds.length)];
    final now = _clock.now();
    _seq++;
    final id =
        '0192a8f0-0000-7000-8000-${(0xf0000 + _seq).toRadixString(16).padLeft(12, '0')}';
    final withClip = DemoHub.clipAsset(camera.id, pick) != null;
    final event = HubEvent(
      id: id,
      cameraId: camera.id,
      kind: pick,
      startedAt: now,
      hasSnapshot: true,
      hasClip: withClip,
      clipId: withClip ? DemoHub.clipIdFor(id) : null,
    );
    // As a hub decides its `notify` (ADR 0109): what this device picked for
    // the camera and mode, and a press leaves it to its ring.
    final visitor = pick == Detection.visitor;
    final alerts = _alerts.alertsFor(camera);
    final wanted = alerts.alerts(pick, _mode.mode);
    push(
      EventArrived(event, notify: !visitor && wanted && !alerts.snoozedAt(now)),
    );
    if (ring && visitor) {
      push(
        RingArrived(
          event,
          cameraName: camera.name,
          quiet: quiet,
          notify: wanted,
        ),
      );
    }
    final clip = _clipOf(event);
    if (clip != null) push(ClipChanged(clip.copyWith(durationMs: 3000)));
    push(
      CameraUpdated(
        camera.copyWith(
          activity: {...camera.activity, pick: true},
          lastEventAt: now,
        ),
      ),
    );
    _timers.add(
      Timer(const Duration(seconds: 8), () {
        final current = _cameras.where((c) => c.id == camera.id).firstOrNull;
        if (current == null || _updates.isClosed) return;
        push(
          EventArrived(
            HubEvent(
              id: event.id,
              cameraId: event.cameraId,
              kind: event.kind,
              startedAt: event.startedAt,
              endedAt: _clock.now(),
              hasSnapshot: event.hasSnapshot,
              hasClip: event.hasClip,
              clipId: event.clipId,
              ai: event.ai,
            ),
          ),
        );
        final recorded = _clips[event.clipId];
        if (recorded != null) {
          push(
            ClipChanged(
              recorded.copyWith(recording: false, durationMs: demoClipMs),
            ),
          );
        }
        push(
          CameraUpdated(
            current.copyWith(activity: {...current.activity, pick: false}),
          ),
        );
      }),
    );
  }

  Future<void> _wait([double factor = 1]) async {
    if (latency > Duration.zero) {
      await Future<void>.delayed(latency * factor);
    }
  }

  Future<Result<Uint8List>> _asset(String path) async {
    final cached = _bytes[path];
    if (cached != null) return Ok(cached);
    try {
      final data = await _bundle.load(path);
      final bytes = data.buffer.asUint8List(
        data.offsetInBytes,
        data.lengthInBytes,
      );
      _bytes[path] = bytes;
      return Ok(bytes);
    } on Object catch (e) {
      return Err(AppFailure(FailureKind.notFound, message: '$e'));
    }
  }

  Camera? _find(String id) => _cameras.where((c) => c.id == id).firstOrNull;

  Result<T> _missing<T>() =>
      const Err(AppFailure(FailureKind.notFound, code: 'not_found'));

  /// Owners and admins (cameras, groups, storage, people, the log).
  Result<T>? _managersOnly<T>() => role.manages
      ? null
      : const Err(AppFailure(FailureKind.forbidden, code: 'forbidden'));

  /// Owners, admins and members (camera controls, Home/Away, clip edits).
  Result<T>? _controllersOnly<T>() => role.controls
      ? null
      : const Err(AppFailure(FailureKind.forbidden, code: 'forbidden'));

  Result<T>? _ownerOnly<T>() => role == HubRole.owner
      ? null
      : const Err(AppFailure(FailureKind.forbidden, code: 'forbidden'));

  /// Live view off on [cameraId] for this phone (ADR 0042, 0046), like
  /// the hub's `403 live_off`.
  Result<T>? _liveOff<T>(String cameraId) =>
      role.manages || permissionsOn(cameraId).live
      ? null
      : const Err(
          AppFailure(FailureKind.forbidden, code: 'live_off', status: 403),
        );

  /// History off for this phone, like the hub's `403 history_off`: on
  /// every camera, or on [cameraId] when a list names one.
  Result<T>? _historyOff<T>([String? cameraId]) {
    if (role.manages) return null;
    final off = cameraId != null
        ? _sees(cameraId) && !permissionsOn(cameraId).history
        // None of its cameras allows it (a scope left with none lists
        // nothing, as on the hub).
        : !_cameras.any((c) => _looksBack(c.id)) &&
              (_cameras.any((c) => _sees(c.id)) || !permissions.history);
    return off
        ? const Err(
            AppFailure(FailureKind.forbidden, code: 'history_off', status: 403),
          )
        : null;
  }

  /// May look back at [cameraId] (a list leaves the others out).
  bool _looksBack(String cameraId) =>
      _sees(cameraId) && (role.manages || permissionsOn(cameraId).history);

  @override
  Future<Result<HubInfo>> hub() async {
    await _wait();
    return Ok(
      DemoHub.hub(
        _clock.now(),
        cameraCount: _cameras.length,
        mode: _mode.mode,
      ).copyWith(name: _name),
    );
  }

  @override
  Future<Result<HubInfo>> renameHub(String name) async {
    await _wait();
    if (_ownerOnly<HubInfo>() case final err?) return err;
    _name = name.trim();
    return await hub();
  }

  @override
  Future<Result<List<Camera>>> cameras() async {
    await _wait();
    return Ok(List.unmodifiable(_cameras.where((c) => _sees(c.id))));
  }

  @override
  Future<Result<Camera>> camera(String id) async {
    await _wait(0.5);
    final c = _find(id);
    return c == null || !_sees(id) ? _missing() : Ok(c);
  }

  /// Cameras whose admin password was changed: their factory login fails.
  final securedHosts = <String>{};

  @override
  Future<Result<Camera>> addCamera(AddCameraRequest request) async {
    await _wait(6);
    if (_managersOnly<Camera>() case final err?) return err;
    // A Matter camera by its setup code (ADR 0063).
    if (request.preset == 'matter' || request.brand == 'matter') {
      return _addMatterCamera(request);
    }
    // A Verkada organization's cameras, by its id and API key (ADR 0073).
    if (request.brand == 'verkada' || request.preset == 'verkada') {
      final r = verkada.add(request);
      if (r case Ok(:final value)) {
        _cameras = [..._cameras, value];
        push(CameraUpdated(value));
      }
      return r;
    }
    // A Vivint account's cameras, with Vivint's opt-in and code (ADR 0072).
    if (request.brand == 'vivint' || request.preset == 'vivint') {
      final r = vivint.add(request);
      if (r case Ok(:final value)) {
        _cameras = [..._cameras, value];
        push(CameraUpdated(value));
      }
      return r;
    }
    // A GoPro, a Creality printer (no login), a Flussonic server's
    // streams, a Roborock account's vacuums (ADR 0091 to 0094).
    if (moreSources.add(request) case final r?) {
      if (r case Ok(:final value)) {
        _cameras = [..._cameras, value];
        push(CameraUpdated(value));
      }
      return r;
    }
    // A Milestone XProtect system's cameras, a basic or Windows user
    // (ADR 0098).
    if (xprotect.add(request) case final r?) {
      if (r case Ok(:final value)) {
        _cameras = [..._cameras, value];
        push(CameraUpdated(value));
      }
      return r;
    }
    // SimpliSafe's, by its own sign-in page: no password (ADR 0068).
    if (request.brand == 'simplisafe' || request.preset == 'simplisafe') {
      final r = simplisafe.add(request);
      if (r case Ok(:final value)) {
        _cameras = [..._cameras, value];
        push(CameraUpdated(value));
      }
      return r;
    }
    // Ivideon's, by the account's email and password (ADR 0101).
    if (request.brand == 'ivideon' || request.preset == 'ivideon') {
      final r = ivideon.add(request);
      if (r case Ok(:final value)) {
        _cameras = [..._cameras, value];
        push(CameraUpdated(value));
      }
      return r;
    }
    // A reset Reolink signs in as admin with no password (its factory
    // login, 2026-10-17); anything else needs one.
    final factory =
        request.password.isEmpty &&
        request.username == 'admin' &&
        request.brand != 'rtsp' &&
        !securedHosts.contains(request.host);
    if ((request.password.isEmpty && !factory) ||
        request.password == 'wrong' ||
        request.cloudPassword == 'wrong') {
      return const Err(
        AppFailure(FailureKind.cameraAuthFailed, code: 'camera_auth_failed'),
      );
    }
    // A Tapo hub's cameras, by the TP-Link password (ADR 0059).
    if (request.brand == 'tapo' || request.preset == 'tapo-battery') {
      return _addTapoCamera(request);
    }
    // A server's cameras (bridges, ADR 0074), a Kasa camera, a DoorBird,
    // an ESeeCloud recorder (ADR 0079 to 0081).
    if (bridges.add(request) case final r?) {
      if (r case Ok(:final value)) {
        _cameras = [..._cameras, value];
        push(CameraUpdated(value));
      }
      return r;
    }
    // A brand preset (ADR 0052); one that names a driver of the hub's own
    // (Reolink) is added as that brand, below.
    if (request.preset case final id?) {
      final preset = demoCatalog().preset(id);
      if (preset == null) {
        return const Err(
          AppFailure(FailureKind.invalidRequest, code: 'invalid_request'),
        );
      }
      if (preset.driver == null) return _addPresetCamera(request, preset);
      // A camera whose keys come from its maker's cloud (ADR 0060).
      if (preset.makerCloud != null) {
        return _addMakerCloudCamera(request, preset);
      }
    }
    // A Ring account's cameras, by signing in (ADR 0061).
    if (request.brand == 'ring' || request.preset == 'ring') {
      return _addRingCamera(request);
    }
    // Google Nest's, by Google's consent (ADR 0064).
    if (request.brand == 'nest' || request.preset == 'nest') {
      final r = nest.add(request);
      if (r case Ok(:final value)) {
        _cameras = [..._cameras, value];
        push(CameraUpdated(value));
      }
      return r;
    }
    // A Tuya cloud project's cameras, by its Access ID and Secret (ADR 0067).
    if (request.brand == 'tuya' || request.preset == 'tuya-cloud') {
      final r = tuya.add(request);
      if (r case Ok(:final value)) {
        _cameras = [..._cameras, value];
        push(CameraUpdated(value));
      }
      return r;
    }
    // An Arlo, Blink or Wyze account's cameras, by signing in (ADR 0065,
    // 0066, 0070); Wyze's preset is `wyze-cloud`.
    final cloudMaker = switch (request.brand ?? request.preset) {
      'wyze-cloud' => 'wyze',
      final m => m,
    };
    if (cloudMaker != null && DemoHub.cloudAccount(cloudMaker) != null) {
      // Wyze's sign-in takes the owner's developer key (ADR 0070).
      if (cloudMaker == 'wyze' &&
          (request.makerKey == null || request.makerKey!.apiKey.isEmpty)) {
        return const Err(
          AppFailure(FailureKind.invalidRequest, code: 'invalid_request'),
        );
      }
      return _addCloudAccountCamera(request, cloudMaker);
    }
    // A UniFi Protect console's cameras, by its API key (ADR 0056).
    if (request.brand == 'unifi' || request.preset == 'unifi-protect') {
      return _addUnifiCamera(request);
    }
    // A HomeKit camera, by its setup code (ADR 0062).
    if (request.brand == 'homekit') return _addHomekitCamera(request);
    if (request.brand == 'rtsp') {
      _seq++;
      final url = Uri.parse(request.mainUrl ?? '');
      final camera = Camera(
        id: '0192a8f0-0000-7000-8000-${(0xdc200 + _seq).toRadixString(16).padLeft(12, '0')}',
        name: request.name ?? 'Camera ${_cameras.length + 1}',
        brand: 'rtsp',
        host: url.host,
        status: CameraStatus.online,
        capabilities: const CameraCapabilities(),
        streams: const [
          StreamInfo(
            id: 'sub',
            codec: 'h264',
            width: 0,
            height: 0,
            fps: 0,
            bitrateKbps: 0,
          ),
        ],
      );
      _cameras = [..._cameras, camera];
      push(CameraUpdated(camera));
      return Ok(camera);
    }
    if (request.host == DemoHub.nvrHost) return _addNvrChannel(request);
    final found = DemoHub.discovered()
        .where((d) => d.host == request.host)
        .firstOrNull;
    if (_cameras.any((c) => c.host == request.host)) {
      return const Err(
        AppFailure(FailureKind.invalidRequest, code: 'invalid_request'),
      );
    }
    _seq++;
    final camera = Camera(
      id: '0192a8f0-0000-7000-8000-${(0xdc100 + _seq).toRadixString(16).padLeft(12, '0')}',
      name: request.name?.trim().isNotEmpty ?? false
          ? request.name!.trim()
          : found?.name ?? 'Camera ${_cameras.length + 1}',
      brand: 'reolink',
      model: found?.model ?? 'E1 Pro',
      host: request.host,
      status: CameraStatus.online,
      capabilities: const CameraCapabilities(
        snapshot: true,
        detections: [Detection.motion, Detection.person],
        admin: AdminCapabilities(
          users: true,
          time: true,
          firmware: true,
          restart: true,
          factoryReset: true,
          network: true,
          wifi: true,
        ),
      ),
      streams: const [
        StreamInfo(
          id: 'sub',
          codec: 'h264',
          width: 896,
          height: 512,
          fps: 10,
          bitrateKbps: 1024,
        ),
      ],
      activity: const {'motion': false, 'person': false},
    );
    if (factory) _factory.add(camera.id);
    _cameras = [..._cameras, camera];
    push(CameraUpdated(camera));
    return Ok(camera);
  }

  @override
  Future<Result<Camera>> renameCamera(String id, String name) async {
    await _wait();
    if (_managersOnly<Camera>() case final err?) return err;
    final c = _find(id);
    if (c == null) return _missing();
    final renamed = c.copyWith(name: name.trim());
    push(CameraUpdated(renamed));
    return Ok(renamed);
  }

  /// Demo and tests: the hub lost these cameras' passwords (Phone only,
  /// after the phone's key was lost; ADR 0044).
  void losePasswords(Iterable<String> ids) {
    for (final id in ids) {
      final c = _find(id);
      if (c == null) continue;
      final lost = c.copyWith(
        status: CameraStatus.authFailed,
        needsPassword: true,
      );
      _cameras = [
        for (final x in _cameras)
          if (x.id == id) lost else x,
      ];
      push(CameraUpdated(lost));
    }
  }

  /// Demo and tests: an RTSPS camera shows another certificate (ADR 0055),
  /// [offered] (a reset camera).
  void changeCertificate(String id, {String? offered}) {
    final c = _find(id);
    if (c == null) return;
    final changed = c.copyWith(
      status: CameraStatus.offline,
      certificateChanged: CertificateChange(
        pinned: c.certificateChanged?.pinned ?? 'ab' * 32,
        offered: offered ?? 'cd' * 32,
      ),
    );
    _cameras = [
      for (final x in _cameras)
        if (x.id == id) changed else x,
    ];
    push(CameraUpdated(changed));
  }

  @override
  Future<Result<Camera>> acceptCertificate(
    String id,
    String fingerprint,
  ) async {
    await _wait(2);
    if (_ownerOnly<Camera>() case final err?) return err;
    final c = _find(id);
    if (c == null) return _missing();
    if (c.certificateChanged?.offered != fingerprint) {
      return const Err(
        AppFailure(FailureKind.unknown, code: 'certificate_changed'),
      );
    }
    final back = c.copyWith(
      status: CameraStatus.online,
      certificateAccepted: true,
    );
    _cameras = [
      for (final x in _cameras)
        if (x.id == id) back else x,
    ];
    push(CameraUpdated(back));
    return Ok(back);
  }

  @override
  Future<Result<Camera>> setCameraPassword(
    String id,
    String password, {
    String? cloudPassword,
    String? makerCode,
    OAuthSignIn? oauth,
    MakerApiKey? makerKey,
  }) async {
    await _wait(4);
    if (_managersOnly<Camera>() case final err?) return err;
    final c = _find(id);
    if (c == null) return _missing();
    // A Nest camera allowed again on Google's consent page (ADR 0064), a
    // SimpliSafe one signed in again on its page (ADR 0068): every camera
    // of the account comes back.
    final pageMaker = c.cloudMaker;
    if ((pageMaker == 'nest' || pageMaker == 'simplisafe') &&
        oauth != null &&
        password.isEmpty) {
      final refused = pageMaker == 'nest'
          ? nest.signInAgain(oauth)
          : simplisafe.signInAgain(oauth);
      if (refused != null) return Err(refused);
      Camera? back;
      for (final x in [..._cameras]) {
        if (x.brand != pageMaker || x.host != c.host) continue;
        final fixed = x.copyWith(status: CameraStatus.online);
        _cameras = [
          for (final y in _cameras)
            if (y.id == x.id) fixed else y,
        ];
        push(CameraUpdated(fixed));
        if (x.id == id) back = fixed;
      }
      return Ok(back!);
    }
    // An Ivideon camera's password again (ADR 0101). Every camera of the
    // account comes back.
    if (c.brand == 'ivideon') {
      final refused = ivideon.signInAgain(password);
      if (refused != null) return Err(refused);
      Camera? back;
      for (final x in [..._cameras]) {
        if (x.brand != c.brand || x.host != c.host) continue;
        final fixed = x.copyWith(status: CameraStatus.online);
        _cameras = [
          for (final y in _cameras)
            if (y.id == x.id) fixed else y,
        ];
        push(CameraUpdated(fixed));
        if (x.id == id) back = fixed;
      }
      return Ok(back!);
    }
    // A Tuya camera takes its project's new Access Secret (ADR 0067): no
    // code, and every camera of the project comes back.
    if (c.cloudMaker == 'tuya') {
      if (tuya.signInAgain(password) case final refused?) return Err(refused);
      Camera? back;
      for (final x in [..._cameras]) {
        if (x.brand != 'tuya' || x.host != c.host) continue;
        final fixed = x.copyWith(status: CameraStatus.online);
        _cameras = [
          for (final y in _cameras)
            if (y.id == x.id) fixed else y,
        ];
        push(CameraUpdated(fixed));
        if (x.id == id) back = fixed;
      }
      return Ok(back!);
    }
    // A Verkada camera takes its organization's new API key (ADR 0073):
    // no code, and every camera of the organization comes back.
    if (c.brand == 'verkada') {
      if (verkada.signInAgain(password) case final refused?) {
        return Err(refused);
      }
      Camera? back;
      for (final x in [..._cameras]) {
        if (x.brand != 'verkada' || x.host != c.host) continue;
        final fixed = x.copyWith(status: CameraStatus.online);
        _cameras = [
          for (final y in _cameras)
            if (y.id == x.id) fixed else y,
        ];
        push(CameraUpdated(fixed));
        if (x.id == id) back = fixed;
      }
      return Ok(back!);
    }
    // A Vivint camera signs in again (ADR 0072): the password, then
    // Vivint's code; every camera of the account comes back.
    if (c.brand == 'vivint') {
      final refused = vivint.signInAgain(password, makerCode);
      if (refused != null) return Err(refused);
      Camera? back;
      for (final x in [..._cameras]) {
        if (x.brand != 'vivint' || x.host != c.host) continue;
        final fixed = x.copyWith(status: CameraStatus.online);
        _cameras = [
          for (final y in _cameras)
            if (y.id == x.id) fixed else y,
        ];
        push(CameraUpdated(fixed));
        if (x.id == id) back = fixed;
      }
      return Ok(back!);
    }
    // A Roborock camera signs in again (ADR 0094): the camera's pattern
    // (none is fine), then Roborock's code; each vacuum's camera keeps a
    // login of its own, so only this one comes back.
    if (c.brand == 'roborock') {
      final refused = moreSources.roborockSignInAgain(password, makerCode);
      if (refused != null) return Err(refused);
      final back = c.copyWith(status: CameraStatus.online);
      _cameras = [
        for (final y in _cameras)
          if (y.id == id) back else y,
      ];
      push(CameraUpdated(back));
      return Ok(back);
    }
    // A Tapo camera's TP-Link password stands for its login (ADR 0059).
    final given = cloudPassword ?? password;
    if (given.isEmpty || given == 'wrong') {
      return const Err(
        AppFailure(FailureKind.cameraAuthFailed, code: 'camera_auth_failed'),
      );
    }
    // A Ring camera signs in to its account again (ADR 0061): Ring sends a
    // code first, and every camera of the account takes the new sign-in.
    final ring = c.cloudMaker != null;
    if (ring && makerCode == null) return const Err(_ringCodeNeeded);
    if (ring && !_ringCodeOk(makerCode!)) return const Err(_ringCodeWrong);
    Camera fixed(Camera x) =>
        x.copyWith(status: CameraStatus.online, needsPassword: false);
    final back = fixed(c);
    _cameras = [
      for (final x in _cameras)
        if (x.id == id)
          back
        else if (ring && x.host == c.host && x.brand == c.brand)
          fixed(x)
        else
          x,
    ];
    for (final x in _cameras) {
      if (x.id != id && ring && x.host == c.host && x.brand == c.brand) {
        push(CameraUpdated(x));
      }
    }
    push(CameraUpdated(back));
    return Ok(back);
  }

  /// Demo and tests: Ivideon signed the hub out (ADR 0101): the
  /// account's cameras wait for a sign-in again.
  void revokeCloudAccount(String brand) {
    if (brand == 'ivideon') ivideon.signedIn = false;
    for (final c in [..._cameras]) {
      if (c.brand != brand) continue;
      final revoked = c.copyWith(status: CameraStatus.authFailed);
      _cameras = [
        for (final x in _cameras)
          if (x.id == c.id) revoked else x,
      ];
      push(CameraUpdated(revoked));
    }
  }

  /// Demo and tests: SimpliSafe signed the hub out (ADR 0068): the
  /// account's cameras wait for its sign-in page again.
  void revokeSimplisafe() {
    simplisafe.signedIn = false;
    for (final c in [..._cameras]) {
      if (c.cloudMaker != 'simplisafe') continue;
      final revoked = c.copyWith(status: CameraStatus.authFailed);
      _cameras = [
        for (final x in _cameras)
          if (x.id == c.id) revoked else x,
      ];
      push(CameraUpdated(revoked));
    }
  }

  /// Demo and tests: access removed in Google's Partner Connections
  /// Manager (ADR 0064): the account's cameras wait for the consent again.
  void revokeNest() {
    nest.signedIn = false;
    for (final c in [..._cameras]) {
      if (c.cloudMaker != 'nest') continue;
      final revoked = c.copyWith(status: CameraStatus.authFailed);
      _cameras = [
        for (final x in _cameras)
          if (x.id == c.id) revoked else x,
      ];
      push(CameraUpdated(revoked));
    }
  }

  /// Demo and tests: the Verkada organization's API key was deleted (ADR
  /// 0073): its cameras wait for a new one.
  void revokeVerkada() {
    for (final c in [..._cameras]) {
      if (c.brand != 'verkada') continue;
      final revoked = c.copyWith(status: CameraStatus.authFailed);
      _cameras = [
        for (final x in _cameras)
          if (x.id == c.id) revoked else x,
      ];
      push(CameraUpdated(revoked));
    }
  }

  /// Demo and tests: Roborock revoked the account's sign-in (ADR 0094):
  /// its vacuums' cameras wait for the code again.
  void revokeRoborock() {
    moreSources.revokeRoborock();
    for (final c in [..._cameras]) {
      if (c.brand != 'roborock') continue;
      final revoked = c.copyWith(status: CameraStatus.authFailed);
      _cameras = [
        for (final x in _cameras)
          if (x.id == c.id) revoked else x,
      ];
      push(CameraUpdated(revoked));
    }
  }

  /// Demo and tests: Vivint revoked the account's sign-in (ADR 0072): its
  /// cameras wait for the password and the code again.
  void revokeVivint() {
    vivint.revoke();
    for (final c in [..._cameras]) {
      if (c.brand != 'vivint') continue;
      final revoked = c.copyWith(status: CameraStatus.authFailed);
      _cameras = [
        for (final x in _cameras)
          if (x.id == c.id) revoked else x,
      ];
      push(CameraUpdated(revoked));
    }
  }

  /// Demo and tests: the Tuya project's Access Secret was reset (ADR
  /// 0067): its cameras wait for the new one.
  void revokeTuya() {
    for (final c in [..._cameras]) {
      if (c.cloudMaker != 'tuya') continue;
      final revoked = c.copyWith(status: CameraStatus.authFailed);
      _cameras = [
        for (final x in _cameras)
          if (x.id == c.id) revoked else x,
      ];
      push(CameraUpdated(revoked));
    }
  }

  /// Demo and tests: Ring revoked the account's sign-in (ADR 0061): its
  /// cameras can't be reached until the owner signs in again.
  void revokeRing() {
    _ringSignedIn = null;
    for (final c in [..._cameras]) {
      if (c.cloudMaker != 'ring') continue;
      final revoked = c.copyWith(status: CameraStatus.authFailed);
      _cameras = [
        for (final x in _cameras)
          if (x.id == c.id) revoked else x,
      ];
      push(CameraUpdated(revoked));
    }
  }

  @override
  Future<Result<Camera>> setCloudVideo(String id, {required bool on}) async {
    await _wait();
    if (_managersOnly<Camera>() case final err?) return err;
    final c = _find(id);
    if (c == null) return _missing();
    if (c.cloudVideo == null) {
      return const Err(
        AppFailure(FailureKind.unsupported, code: 'unsupported'),
      );
    }
    cloudVideoRequests.add((id, on));
    final changed = c.copyWith(cloudVideo: on ? CloudVideo.on : CloudVideo.off);
    _cameras = [
      for (final x in _cameras)
        if (x.id == id) changed else x,
    ];
    push(CameraUpdated(changed));
    return Ok(changed);
  }

  /// Tests: a Wyze camera at home (ADR 0082): it plays without the yes,
  /// the switch is only Wyze's cloud when it can't be reached at home.
  void addWyzeHomeCamera({CloudVideo cloudVideo = CloudVideo.ask}) {
    final c = Camera(
      id: DemoHub.wyzeHomeId,
      name: 'Front Porch',
      brand: 'wyze',
      model: 'Cam v3',
      host: 'wyze-c8cd3c642730',
      status: CameraStatus.online,
      capabilities: DemoHub.wyzeHome,
      streams: const [
        StreamInfo(
          id: 'main',
          codec: 'h264',
          width: 1920,
          height: 1080,
          fps: 20,
          bitrateKbps: 0,
        ),
        StreamInfo(
          id: 'sub',
          codec: 'h264',
          width: 640,
          height: 360,
          fps: 20,
          bitrateKbps: 0,
        ),
      ],
      activity: const {'motion': false, 'person': false},
      cloudVideo: cloudVideo,
    );
    _cameras = [..._cameras.where((x) => x.id != c.id), c];
    push(CameraUpdated(c));
  }

  /// Tests: a Ring camera, as it is right after it was added (ADR 0061).
  void addRingCamera({CloudVideo cloudVideo = CloudVideo.ask}) {
    final c = Camera(
      id: DemoHub.ringDoorId,
      name: 'Front Porch',
      brand: 'ring',
      model: 'Battery Doorbell Plus',
      host: 'ring-5f1c0b6a9d3e',
      status: CameraStatus.online,
      capabilities: DemoHub.ringDoorbell,
      streams: const [
        StreamInfo(
          id: 'main',
          codec: 'h264',
          width: 1920,
          height: 1080,
          fps: 0,
          bitrateKbps: 0,
        ),
        StreamInfo(
          id: 'sub',
          codec: 'h264',
          width: 1920,
          height: 1080,
          fps: 0,
          bitrateKbps: 0,
        ),
      ],
      activity: const {'motion': false, 'person': false, 'visitor': false},
      cloudVideo: cloudVideo,
    );
    _ringChannels[c.id] = 0;
    _cameras = [..._cameras.where((x) => x.id != c.id), c];
    push(CameraUpdated(c));
  }

  @override
  Future<Result<void>> removeCamera(String id) async {
    await _wait();
    if (_managersOnly<void>() case final err?) return err;
    if (_find(id) == null) return _missing();
    _cameras = _cameras.where((c) => c.id != id).toList();
    _nvrChannels.remove(id);
    _unifiChannels.remove(id);
    _tapoChannels.remove(id);
    _ringChannels.remove(id);
    tuya.remove(id);
    vivint.remove(id);
    verkada.remove(id);
    bridges.remove(id);
    moreSources.remove(id);
    xprotect.remove(id);
    for (final m in _cloudChannels.values) {
      m.remove(id);
    }
    _presetCameras.remove(id);
    if (!_updates.isClosed) _updates.add(CameraRemoved(id));
    return const Ok(null);
  }

  /// Cameras added with a preset: the preset, address and channel each
  /// came from ("already added" is per recorder channel).
  final _presetCameras = <String, (String, String, int?)>{};

  /// A camera added with a brand preset, as a hub would answer
  /// (ADR 0052): at an address ending in `.199` there's no stream at the
  /// preset's paths, at `.198` nothing answers.
  Result<Camera> _addPresetCamera(
    AddCameraRequest request,
    CatalogPreset preset,
  ) {
    final link = preset.link ? Uri.tryParse(request.mainUrl ?? '') : null;
    if (preset.link && (link == null || link.host.isEmpty)) {
      return const Err(
        AppFailure(FailureKind.invalidRequest, code: 'invalid_request'),
      );
    }
    final host = link?.host ?? request.host.split(':').first;
    if (host.endsWith('.199')) {
      return const Err(
        AppFailure(FailureKind.unknown, code: 'no_stream', status: 409),
      );
    }
    if (host.endsWith('.198')) {
      return const Err(
        AppFailure(FailureKind.cameraOffline, code: 'camera_offline'),
      );
    }
    final channel = preset.channels == null
        ? null
        : request.channel ?? preset.channels!.first;
    if (_presetCameras.values.any(
      (p) => p.$2 == host && p.$3 == channel && p.$1 == preset.id,
    )) {
      return const Err(
        AppFailure(FailureKind.unknown, code: 'already_added', status: 409),
      );
    }
    final brand = demoCatalog().brandOf(preset.id)?.name ?? 'Camera';
    _seq++;
    final camera = Camera(
      id: '0192a8f0-0000-7000-8000-${(0xdc400 + _seq).toRadixString(16).padLeft(12, '0')}',
      name: request.name?.trim().isNotEmpty ?? false
          ? request.name!.trim()
          : channel == null
          ? brand
          : '$brand $channel',
      // With the TP-Link password, Tapo's own driver (ADR 0059).
      brand: request.cloudPassword != null && preset.cloudPassword != null
          ? 'tapo'
          : 'rtsp',
      model: brand,
      host: host,
      status: CameraStatus.online,
      capabilities: const CameraCapabilities(),
      streams: const [
        StreamInfo(
          id: 'main',
          codec: 'h264',
          width: 1920,
          height: 1080,
          fps: 15,
          bitrateKbps: 0,
        ),
        StreamInfo(
          id: 'sub',
          codec: 'h264',
          width: 640,
          height: 360,
          fps: 10,
          bitrateKbps: 0,
        ),
      ],
    );
    _presetCameras[camera.id] = (preset.id, host, channel);
    _cameras = [..._cameras, camera];
    push(CameraUpdated(camera));
    return Ok(camera);
  }

  /// The demo account that gets a code first, and the code.
  static const makerCodeAccount = 'code@example.com';
  static const makerCode = '123456';

  /// A camera whose keys come from its maker's cloud (ADR 0060), as the
  /// hub answers: refused without the owner's opt-in, a code for
  /// [makerCodeAccount] first, then the maker's camera.
  Result<Camera> _addMakerCloudCamera(
    AddCameraRequest request,
    CatalogPreset preset,
  ) {
    if (!request.makerCloud) {
      return const Err(
        AppFailure(FailureKind.unknown, code: 'maker_cloud_off', status: 409),
      );
    }
    if (request.username == makerCodeAccount &&
        request.makerCode != makerCode) {
      return const Err(
        AppFailure(
          FailureKind.unknown,
          code: 'maker_code_needed',
          status: 409,
          detail: MakerCodeNeeded(sentTo: 'c***@example.com'),
        ),
      );
    }
    final host = request.host.split(':').first;
    if (_cameras.any((c) => c.host == host && c.brand == preset.driver)) {
      return const Err(
        AppFailure(FailureKind.unknown, code: 'already_added', status: 409),
      );
    }
    final brand = demoCatalog().brandOf(preset.id)?.name ?? 'Camera';
    _seq++;
    final camera = Camera(
      id: '0192a8f0-0000-7000-8000-${(0xdc500 + _seq).toRadixString(16).padLeft(12, '0')}',
      name: request.name?.trim().isNotEmpty ?? false
          ? request.name!.trim()
          : brand,
      brand: preset.driver!,
      model: preset.line,
      host: host,
      status: CameraStatus.online,
      capabilities: const CameraCapabilities(audio: true),
      streams: const [
        StreamInfo(
          id: 'main',
          codec: 'h265',
          width: 2304,
          height: 1296,
          fps: 20,
          bitrateKbps: 0,
        ),
        StreamInfo(
          id: 'sub',
          codec: 'h265',
          width: 640,
          height: 360,
          fps: 20,
          bitrateKbps: 0,
        ),
      ],
    );
    _cameras = [..._cameras, camera];
    push(CameraUpdated(camera));
    return Ok(camera);
  }

  @override
  Future<Result<CatalogResponse>> catalog() async {
    await _wait(0.4);
    if (_managersOnly<CatalogResponse>() case final err?) return err;
    return Ok(demoCatalog());
  }

  /// Ring's code asked for, as the hub says it (`maker_code_needed`, ADR
  /// 0061): to the account's masked phone.
  static const _ringCodeNeeded = AppFailure(
    FailureKind.unknown,
    code: MakerCodeNeeded.code,
    status: 409,
    detail: MakerCodeNeeded(sentTo: '***00'),
  );
  static const _ringCodeWrong = AppFailure(
    FailureKind.unknown,
    code: 'maker_code_wrong',
    status: 409,
  );

  /// A Ring account as the hub answers it (ADR 0061): the account sends a
  /// code first (`maker_code_needed`, to `***00`), a wrong one is
  /// `maker_code_wrong`; signed in, its cameras to choose from
  /// (`choose_channel`, kind `account`), each added with its channel and no
  /// code.
  /// The spec's test code (or any Matter QR text) joins a demo Matter
  /// camera, found on the home network when no address is given; any other
  /// code is refused, as a camera refuses a wrong passcode.
  Result<Camera> _addMatterCamera(AddCameraRequest request) {
    final code = request.matterCode ?? '';
    if (code != DemoHub.matterCode && !code.startsWith('MT:')) {
      return const Err(
        AppFailure(FailureKind.cameraAuthFailed, code: 'camera_auth_failed'),
      );
    }
    final host = request.host.isEmpty ? DemoHub.matterHost : request.host;
    if (_cameras.any((c) => c.brand == 'matter' && c.host == host)) {
      return const Err(
        AppFailure(FailureKind.unknown, code: 'already_added', status: 409),
      );
    }
    _seq++;
    final camera = Camera(
      id: '0192a8f0-0000-7000-8000-${(0xdc300 + _seq).toRadixString(16).padLeft(12, '0')}',
      name: request.name?.trim().isNotEmpty ?? false
          ? request.name!.trim()
          : 'Doorbell',
      brand: 'matter',
      model: 'Matter video doorbell',
      host: host,
      status: CameraStatus.online,
      capabilities: const CameraCapabilities(
        snapshot: true,
        detections: [Detection.motion, Detection.visitor],
      ),
      streams: const [
        StreamInfo(
          id: 'main',
          codec: 'h264',
          width: 0,
          height: 0,
          fps: 0,
          bitrateKbps: 0,
        ),
        StreamInfo(
          id: 'sub',
          codec: 'h264',
          width: 0,
          height: 0,
          fps: 0,
          bitrateKbps: 0,
        ),
      ],
    );
    _cameras = [..._cameras, camera];
    push(CameraUpdated(camera));
    return Ok(camera);
  }

  /// Cameras added from a cloud account other than Ring's (ADR 0065, 0066), by
  /// maker: camera id → channel.
  final _cloudChannels = <String, Map<String, int>>{};

  /// Each maker's demo sign-in, kept as the hub keeps it.
  final _cloudSignedIn = <String, String>{};

  /// An Arlo or Blink account as the hub answers it (ADR 0065, 0066), as
  /// Ring's: a code
  /// first, then the account's cameras to choose, each added with its
  /// channel and no code.
  Result<Camera> _addCloudAccountCamera(
    AddCameraRequest request,
    String maker,
  ) {
    final account = request.username.trim().toLowerCase();
    if (_cloudSignedIn[maker] != account) {
      final code = request.makerCode;
      if (code == null) return const Err(_ringCodeNeeded);
      if (!_ringCodeOk(code)) return const Err(_ringCodeWrong);
      _cloudSignedIn[maker] = account;
    }
    final added = _cloudChannels[maker] ??= {};
    final (listing, idOf) = DemoHub.cloudAccount(
      maker,
      added: added.values.toSet(),
    )!;
    final n = request.channel;
    if (n == null) {
      return Err(
        AppFailure(
          FailureKind.unknown,
          code: 'choose_channel',
          status: 409,
          detail: listing,
        ),
      );
    }
    final c = listing.channels.where((c) => c.channel == n).firstOrNull;
    if (c == null) {
      return const Err(
        AppFailure(FailureKind.unsupported, code: 'unsupported'),
      );
    }
    if (c.added) {
      return const Err(
        AppFailure(FailureKind.unknown, code: 'already_added', status: 409),
      );
    }
    final camera = Camera(
      id: idOf(n),
      name: request.name?.trim().isNotEmpty ?? false
          ? request.name!.trim()
          : c.name,
      brand: maker,
      model: c.model?.split(',').first,
      host: '$maker-5f1c0b6a9d3e',
      status: CameraStatus.online,
      capabilities: c.capabilities,
      streams: const [
        StreamInfo(
          id: 'main',
          codec: 'h264',
          width: 1920,
          height: 1080,
          fps: 0,
          bitrateKbps: 0,
        ),
        StreamInfo(
          id: 'sub',
          codec: 'h264',
          width: 1920,
          height: 1080,
          fps: 0,
          bitrateKbps: 0,
        ),
      ],
      activity: {for (final d in c.capabilities.detections) d: false},
      cloudVideo: CloudVideo.ask,
    );
    added[camera.id] = n;
    _cameras = [..._cameras, camera];
    push(CameraUpdated(camera));
    return Ok(camera);
  }

  Result<Camera> _addRingCamera(AddCameraRequest request) {
    final account = request.username.trim().toLowerCase();
    if (_ringSignedIn != account) {
      final code = request.makerCode;
      if (code == null) return const Err(_ringCodeNeeded);
      if (!_ringCodeOk(code)) return const Err(_ringCodeWrong);
      _ringSignedIn = account;
    }
    final listing = DemoHub.ringAccount(added: _ringChannels.values.toSet());
    final n = request.channel;
    if (n == null) {
      return Err(
        AppFailure(
          FailureKind.unknown,
          code: 'choose_channel',
          status: 409,
          detail: listing,
        ),
      );
    }
    final c = listing.channels.where((c) => c.channel == n).firstOrNull;
    if (c == null) {
      return const Err(
        AppFailure(FailureKind.unsupported, code: 'unsupported'),
      );
    }
    if (c.added) {
      return const Err(
        AppFailure(FailureKind.unknown, code: 'already_added', status: 409),
      );
    }
    final camera = Camera(
      id: n == 0 ? DemoHub.ringDoorId : DemoHub.ringDriveId,
      name: request.name?.trim().isNotEmpty ?? false
          ? request.name!.trim()
          : c.name,
      brand: 'ring',
      model: c.model,
      host: 'ring-5f1c0b6a9d3e',
      status: CameraStatus.online,
      capabilities: c.capabilities,
      streams: const [
        StreamInfo(
          id: 'main',
          codec: 'h264',
          width: 1920,
          height: 1080,
          fps: 0,
          bitrateKbps: 0,
        ),
        StreamInfo(
          id: 'sub',
          codec: 'h264',
          width: 1920,
          height: 1080,
          fps: 0,
          bitrateKbps: 0,
        ),
      ],
      activity: {for (final d in c.capabilities.detections) d: false},
      cloudVideo: CloudVideo.ask,
    );
    _ringChannels[camera.id] = n;
    _cameras = [..._cameras, camera];
    push(CameraUpdated(camera));
    return Ok(camera);
  }

  /// A console's camera: its listing without a channel, as the hub's
  /// `unifi` driver answers; each channel once.
  /// A HomeKit camera (ADR 0062): the demo's setup code pairs it; another
  /// is refused, and one still in Apple Home can't be paired.
  Result<Camera> _addHomekitCamera(AddCameraRequest request) {
    if (request.host == DemoHub.homekitInAppleHomeHost) {
      return const Err(
        AppFailure(FailureKind.unknown, code: 'already_paired', status: 409),
      );
    }
    if (request.password != DemoHub.homekitCode) {
      return const Err(
        AppFailure(FailureKind.cameraAuthFailed, code: 'camera_auth_failed'),
      );
    }
    if (_cameras.any((c) => c.brand == 'homekit' && c.host == request.host)) {
      return const Err(
        AppFailure(FailureKind.unknown, code: 'already_added', status: 409),
      );
    }
    _seq++;
    final camera = Camera(
      id: '0192a8f0-0000-7000-8000-${(0xdc600 + _seq).toRadixString(16).padLeft(12, '0')}',
      name: request.name?.trim().isNotEmpty ?? false
          ? request.name!.trim()
          : 'Porch',
      brand: 'homekit',
      model: 'Eve Cam',
      host: request.host,
      status: CameraStatus.online,
      capabilities: const CameraCapabilities(
        snapshot: true,
        audio: true,
        detections: [Detection.motion],
      ),
      streams: const [
        StreamInfo(
          id: 'main',
          codec: 'h264',
          width: 1920,
          height: 1080,
          fps: 30,
          bitrateKbps: 2000,
        ),
        StreamInfo(
          id: 'sub',
          codec: 'h264',
          width: 640,
          height: 360,
          fps: 30,
          bitrateKbps: 500,
        ),
      ],
      activity: const {Detection.motion: false},
    );
    _cameras = [..._cameras, camera];
    push(CameraUpdated(camera));
    return Ok(camera);
  }

  Result<Camera> _addUnifiCamera(AddCameraRequest request) {
    final listing = DemoHub.unifiConsole(added: _unifiChannels.values.toSet());
    final n = request.channel;
    if (n == null) {
      return Err(
        AppFailure(
          FailureKind.unknown,
          code: 'choose_channel',
          status: 409,
          detail: listing,
        ),
      );
    }
    final c = listing.channels.where((c) => c.channel == n).firstOrNull;
    if (c == null) {
      return const Err(
        AppFailure(FailureKind.unsupported, code: 'unsupported'),
      );
    }
    if (c.added) {
      return const Err(
        AppFailure(FailureKind.unknown, code: 'already_added', status: 409),
      );
    }
    _seq++;
    final camera = Camera(
      id: '0192a8f0-0000-7000-8000-${(0xdc500 + _seq).toRadixString(16).padLeft(12, '0')}',
      name: request.name?.trim().isNotEmpty ?? false
          ? request.name!.trim()
          : c.name,
      brand: 'unifi',
      model: c.model,
      host: request.host,
      status: CameraStatus.online,
      capabilities: c.capabilities,
      streams: const [
        StreamInfo(
          id: 'main',
          codec: 'h264',
          width: 2688,
          height: 1512,
          fps: 0,
          bitrateKbps: 0,
        ),
        StreamInfo(
          id: 'sub',
          codec: 'h264',
          width: 1280,
          height: 720,
          fps: 0,
          bitrateKbps: 0,
        ),
      ],
      activity: {for (final d in c.capabilities.detections) d: false},
    );
    _unifiChannels[camera.id] = n;
    _cameras = [..._cameras, camera];
    push(CameraUpdated(camera));
    return Ok(camera);
  }

  /// A Tapo hub's camera (ADR 0059): its listing without a channel, as the
  /// hub's `tapo` driver answers; each channel once.
  Result<Camera> _addTapoCamera(AddCameraRequest request) {
    final listing = DemoHub.tapoHub(added: _tapoChannels.values.toSet());
    final n = request.channel;
    if (n == null) {
      return Err(
        AppFailure(
          FailureKind.unknown,
          code: 'choose_channel',
          status: 409,
          detail: listing,
        ),
      );
    }
    final c = listing.channels.where((c) => c.channel == n).firstOrNull;
    if (c == null) {
      return const Err(
        AppFailure(FailureKind.unsupported, code: 'unsupported'),
      );
    }
    if (c.added) {
      return const Err(
        AppFailure(FailureKind.unknown, code: 'already_added', status: 409),
      );
    }
    _seq++;
    final camera = Camera(
      id: '0192a8f0-0000-7000-8000-${(0xdc600 + _seq).toRadixString(16).padLeft(12, '0')}',
      name: request.name?.trim().isNotEmpty ?? false
          ? request.name!.trim()
          : c.name,
      brand: 'tapo',
      model: c.model,
      host: request.host,
      status: CameraStatus.online,
      capabilities: c.capabilities,
      streams: const [
        StreamInfo(
          id: 'main',
          codec: 'h264',
          width: 0,
          height: 0,
          fps: 0,
          bitrateKbps: 0,
        ),
        StreamInfo(
          id: 'sub',
          codec: 'h264',
          width: 0,
          height: 0,
          fps: 0,
          bitrateKbps: 0,
        ),
      ],
      activity: {for (final d in c.capabilities.detections) d: false},
    );
    _tapoChannels[camera.id] = n;
    _cameras = [..._cameras, camera];
    push(CameraUpdated(camera));
    return Ok(camera);
  }

  /// The demo NVR, as a hub answers it: its listing without a channel
  /// (`choose_channel`), else that channel as a camera.
  Result<Camera> _addNvrChannel(AddCameraRequest request) {
    final listing = DemoHub.nvr(added: _nvrChannels.values.toSet());
    final n = request.channel;
    if (n == null) {
      return Err(
        AppFailure(
          FailureKind.unknown,
          code: 'choose_channel',
          status: 409,
          detail: listing,
        ),
      );
    }
    final c = listing.channels.where((c) => c.channel == n).firstOrNull;
    if (c == null || !c.online) {
      return const Err(
        AppFailure(FailureKind.unsupported, code: 'unsupported'),
      );
    }
    if (c.added) {
      return const Err(
        AppFailure(FailureKind.unknown, code: 'already_added', status: 409),
      );
    }
    _seq++;
    final camera = Camera(
      id: '0192a8f0-0000-7000-8000-${(0xdc300 + _seq).toRadixString(16).padLeft(12, '0')}',
      name: request.name?.trim().isNotEmpty ?? false
          ? request.name!.trim()
          : c.name,
      brand: 'reolink',
      model: c.model,
      host: request.host,
      status: CameraStatus.online,
      capabilities: c.capabilities,
      streams: const [
        StreamInfo(
          id: 'sub',
          codec: 'h264',
          width: 640,
          height: 360,
          fps: 10,
          bitrateKbps: 512,
        ),
      ],
      activity: {for (final d in c.capabilities.detections) d: false},
    );
    _nvrChannels[camera.id] = n;
    _cameras = [..._cameras, camera];
    push(CameraUpdated(camera));
    return Ok(camera);
  }

  @override
  Future<Result<List<DiscoveredDevice>>> discover() async {
    await _wait(6);
    if (_managersOnly<List<DiscoveredDevice>>() case final err?) return err;
    // An NVR stays addable while some of its channels are.
    final hosts = _cameras
        .where((c) => !_nvrChannels.containsKey(c.id))
        .map((c) => c.host)
        .toSet();
    return Ok([
      for (final d in DemoHub.discovered())
        DiscoveredDevice(
          host: d.host,
          brand: d.brand,
          name: d.name,
          model: d.model,
          added: hosts.contains(d.host),
          preset: d.preset,
          brandName: d.brandName,
        ),
    ]);
  }

  @override
  Future<Result<Uint8List>> snapshot(
    String cameraId, {
    String stream = 'sub',
  }) async {
    await _wait(0.6);
    final c = _find(cameraId);
    if (c == null) return _missing();
    if (_liveOff<Uint8List>(cameraId) case final err?) return err;
    if (c.isPrivate) return const Err(_privacy);
    if (!c.isOnline) {
      return const Err(
        AppFailure(FailureKind.cameraOffline, code: 'camera_offline'),
      );
    }
    if (!c.capabilities.snapshot) {
      return const Err(
        AppFailure(FailureKind.unsupported, code: 'unsupported'),
      );
    }
    return await _asset(DemoHub.sceneAsset(cameraId));
  }

  @override
  Future<Result<void>> ptz(String cameraId, PtzRequest request) async {
    if (_controllersOnly<void>() case final err?) return err;
    commands.add((cameraId, request));
    if (_find(cameraId)?.isPrivate ?? false) return const Err(_privacy);
    if (_find(cameraId)?.capabilities.canMove != true) {
      return const Err(
        AppFailure(FailureKind.unsupported, code: 'unsupported'),
      );
    }
    return const Ok(null);
  }

  @override
  Future<Result<void>> siren(String cameraId, SirenRequest request) async {
    if (_controllersOnly<void>() case final err?) return err;
    await _wait(0.5);
    commands.add((cameraId, request));
    if (_find(cameraId)?.capabilities.siren != true) {
      return const Err(
        AppFailure(FailureKind.unsupported, code: 'unsupported'),
      );
    }
    return const Ok(null);
  }

  final _lights = <String, LightState>{};

  Result<void>? _noLight(String cameraId) {
    final c = _find(cameraId);
    if (c == null) return _missing();
    if (!c.capabilities.light) {
      return const Err(
        AppFailure(FailureKind.unsupported, code: 'unsupported'),
      );
    }
    return null;
  }

  @override
  Future<Result<LightState>> light(String cameraId) async {
    await _wait(0.3);
    if (_noLight(cameraId) case Err(:final failure)) return Err(failure);
    return Ok(_lights[cameraId] ?? const LightState(on: false, brightness: 80));
  }

  @override
  Future<Result<LightState>> setLight(
    String cameraId,
    LightRequest request,
  ) async {
    if (_controllersOnly<LightState>() case final err?) return err;
    await _wait(0.3);
    commands.add((cameraId, request));
    if (_noLight(cameraId) case Err(:final failure)) return Err(failure);
    final before =
        _lights[cameraId] ?? const LightState(on: false, brightness: 80);
    return Ok(
      _lights[cameraId] = LightState(
        on: request.on,
        brightness: request.brightness ?? before.brightness,
      ),
    );
  }

  /// Like the hub: the camera sleeps, activity ends, and a manual recording
  /// is saved up to this moment.
  @override
  Future<Result<Camera>> setPrivacy(String cameraId, {required bool on}) async {
    if (_controllersOnly<Camera>() case final err?) return err;
    await _wait(0.4);
    commands.add((cameraId, PrivacyRequest(on: on)));
    final c = _find(cameraId);
    if (c == null) return _missing();
    if (!c.capabilities.privacy) {
      return const Err(
        AppFailure(FailureKind.unsupported, code: 'unsupported'),
      );
    }
    if (!c.isOnline && !c.isPrivate) {
      return const Err(
        AppFailure(FailureKind.cameraOffline, code: 'camera_offline'),
      );
    }
    final recording = _recordings[cameraId];
    if (on && recording != null) await stopRecording(cameraId, recording);
    final updated = c.copyWith(
      status: on ? CameraStatus.privacy : CameraStatus.online,
      activity: on ? {for (final k in c.activity.keys) k: false} : null,
    );
    push(CameraUpdated(updated));
    return Ok(updated);
  }

  @override
  Future<Result<LiveAnswer>> startLive(String cameraId, LiveOffer offer) async {
    await _wait();
    if (_liveOff<LiveAnswer>(cameraId) case final err?) return err;
    _sessions++;
    return Ok(
      LiveAnswer(
        sessionId: 'demo-session-$_sessions',
        sdp: 'v=0\r\no=- 1 1 IN IP4 127.0.0.1\r\ns=-\r\nt=0 0\r\n',
      ),
    );
  }

  @override
  Future<Result<void>> stopLive(String sessionId) async => const Ok(null);

  // ---- the local AI (ADR 0113)

  /// What `GET /v1/ai` answers; a computer's hub with every task off.
  AiStatus aiStatus = const AiStatus(
    tier: AiTier.desktop,
    tierReason: 'a computer',
    machine: AiMachine(cores: 8, memoryMib: 16384, arch: 'x86_64', os: 'linux'),
    tasks: [
      AiTaskStatus(
        task: AiTaskName.detection,
        on: false,
        allowed: true,
        state: AiModelState.absent,
        model: AiModel(
          id: 'yolox-tiny',
          title: 'YOLOX-Tiny',
          licence: 'Apache-2.0',
          size: 20219662,
        ),
      ),
      AiTaskStatus(
        task: AiTaskName.search,
        on: false,
        allowed: true,
        state: AiModelState.absent,
        model: AiModel(
          id: 'clip-vit-b32',
          title: 'CLIP ViT-B/32 (8-bit)',
          licence: 'MIT',
          size: 155008455,
        ),
      ),
      AiTaskStatus(
        task: AiTaskName.captions,
        on: false,
        allowed: true,
        state: AiModelState.absent,
        model: AiModel(
          id: 'vit-gpt2',
          title: 'ViT-GPT2 captions (8-bit)',
          licence: 'Apache-2.0',
          size: 244529555,
        ),
      ),
    ],
  );

  /// The AI switches the app sent.
  final aiWrites = <AiPatch>[];

  @override
  Future<Result<AiStatus>> ai() async {
    await _wait(0.4);
    if (_managersOnly<AiStatus>() case final err?) return err;
    return Ok(aiStatus);
  }

  @override
  Future<Result<AiStatus>> setAi(AiPatch patch) async {
    await _wait(0.6);
    if (_ownerOnly<AiStatus>() case final err?) return err;
    aiWrites.add(patch);
    aiStatus = aiStatus.copyWith(
      tasks: [
        for (final t in aiStatus.tasks)
          switch (patch.of(t.task)) {
            // The demo hub has its models at once.
            true when t.allowed => t.copyWith(
              on: true,
              state: AiModelState.ready,
              downloaded: t.model?.size ?? 0,
            ),
            false => t.copyWith(
              on: false,
              state: AiModelState.absent,
              downloaded: 0,
            ),
            _ => t,
          },
      ],
    );
    return Ok(aiStatus);
  }

  /// The owner's yes to Cloud AI on this hub (off until turned on); null:
  /// a hub from before it (`404`).
  bool? cloudAiOn = false;

  static const _olderHub = AppFailure(FailureKind.notFound, status: 404);

  /// The Cloud AI switches the app sent to the hub.
  final cloudAiWrites = <bool>[];

  @override
  Future<Result<CloudAiSwitch>> cloudAi() async {
    await _wait(0.3);
    final on = cloudAiOn;
    if (on == null) return const Err(_olderHub);
    return Ok(CloudAiSwitch(on: on));
  }

  @override
  Future<Result<CloudAiSwitch>> setCloudAi({required bool on}) async {
    await _wait(0.4);
    if (cloudAiOn == null) return const Err(_olderHub);
    if (_ownerOnly<CloudAiSwitch>() case final err?) return err;
    cloudAiWrites.add(on);
    cloudAiOn = on;
    return Ok(CloudAiSwitch(on: on));
  }

  @override
  Future<Result<EventSearch>> searchEvents(
    String words, {
    String? cameraId,
    int limit = 50,
  }) async {
    await _wait();
    if (_historyOff<EventSearch>() case final err?) return err;
    final terms = words
        .toLowerCase()
        .split(RegExp('[^a-z0-9]+'))
        .where((w) => w.length > 1)
        .toList();
    bool matches(HubEvent e) {
      final text = [
        e.kind,
        ...?e.ai?.labels,
        e.ai?.caption ?? '',
      ].join(' ').toLowerCase();
      return terms.isNotEmpty && terms.every(text.contains);
    }

    final hits = _events
        .where(
          (e) =>
              _looksBack(e.cameraId) &&
              (cameraId == null || e.cameraId == cameraId) &&
              matches(e),
        )
        .take(limit)
        .map((e) => SearchHit(event: e, score: 1))
        .toList();
    return Ok(EventSearch(by: SearchBy.words, results: hits));
  }

  /// Tests: false is a hub from before `/v1/events/counts` (ADR 0123).
  bool countsRoute = true;

  /// Tests: what each camera counts in a day instead of the demo's.
  Map<String, Map<String, int>>? dayCounts;

  @override
  Future<Result<EventCounts>> eventCounts({
    DateTime? since,
    DateTime? until,
  }) async {
    await _wait(0.3);
    if (_managersOnly<EventCounts>() case final err?) return err;
    if (!countsRoute) return _missing();
    final to = until ?? _clock.now();
    final from = since ?? to.subtract(const Duration(days: 1));
    return Ok(
      demoEventCounts(
        [
          for (final c in _cameras)
            if (_sees(c.id)) c.id,
        ],
        now: _clock.now(),
        since: from,
        until: to,
        days: dayCounts,
      ),
    );
  }

  @override
  Future<Result<EventPage>> events({
    String? cameraId,
    String? kind,
    String? before,
    int limit = 50,
  }) async {
    await _wait();
    if (_historyOff<EventPage>() case final err?) return err;
    if (_historyOff<EventPage>(cameraId) case final err?) return err;
    var list = _events.where(
      (e) =>
          _looksBack(e.cameraId) &&
          (cameraId == null || e.cameraId == cameraId) &&
          (kind == null || e.kind == kind),
    );
    if (before != null) {
      final all = list.toList();
      final i = all.indexWhere((e) => e.id == before);
      list = i < 0 ? const [] : all.skip(i + 1);
    }
    final page = list.take(limit).toList();
    final more = list.length > page.length;
    return Ok(
      EventPage(
        events: page,
        nextBefore: more && page.isNotEmpty ? page.last.id : null,
      ),
    );
  }

  @override
  Future<Result<HubEvent>> event(String eventId) async {
    await _wait(0.3);
    final e = _events.where((e) => e.id == eventId).firstOrNull;
    if (e == null || !_sees(e.cameraId)) return _missing();
    if (_historyOff<HubEvent>(e.cameraId) case final err?) return err;
    return Ok(e);
  }

  @override
  Future<Result<Uint8List>> eventSnapshot(String eventId) async {
    await _wait(0.6);
    final e = _events.where((e) => e.id == eventId).firstOrNull;
    if (e == null || !e.hasSnapshot) return _missing();
    return await _asset(DemoHub.eventAsset(e.cameraId, e.kind));
  }

  @override
  Future<Result<ClipSource>> eventClip(HubEvent event) async {
    await _wait(3);
    final asset = DemoHub.clipAsset(event.cameraId, event.kind);
    if (!event.hasClip || asset == null) return _missing();
    return Ok(ClipAsset(asset));
  }

  /// Length of the bundled demo videos (tool/render_demo_clips.sh).
  static const demoClipMs = 12000;

  /// Where each clip sits in its bundled video (trims make windows).
  final _windows = <String, (int, int)>{};

  /// The demo clip of an event (made on first use).
  HubClip? _clipOf(HubEvent e) {
    final id = e.clipId;
    if (id == null) return null;
    return _clips[id] ??= HubClip(
      id: id,
      cameraId: e.cameraId,
      startedAt: e.startedAt.subtract(const Duration(seconds: 3)),
      durationMs: demoClipMs,
      sizeBytes: 280000 + (id.hashCode % 9) * 23000,
      kinds: [e.kind],
      recording: e.ongoing,
      hasThumbnail: true,
      expiresAt: e.startedAt.add(const Duration(days: 30)),
    );
  }

  /// Every clip, newest first: the events' plus those made by trims.
  List<HubClip> _allClips() {
    _events.forEach(_clipOf);
    return _clips.values.toList()
      ..sort((a, b) => b.startedAt.compareTo(a.startedAt));
  }

  HubClip? _findClip(String id) =>
      _allClips().where((c) => c.id == id).firstOrNull;

  @override
  Future<Result<ClipPage>> clips({
    String? cameraId,
    String? kind,
    bool? kept,
    String? before,
    int limit = 50,
  }) async {
    await _wait();
    if (_historyOff<ClipPage>() case final err?) return err;
    if (_historyOff<ClipPage>(cameraId) case final err?) return err;
    final all = _allClips()
        .where(
          (c) =>
              _looksBack(c.cameraId) &&
              (cameraId == null || c.cameraId == cameraId) &&
              (kind == null || c.kinds.contains(kind)) &&
              (kept == null || c.kept == kept),
        )
        .toList();
    var start = 0;
    if (before != null) start = all.indexWhere((c) => c.id == before) + 1;
    final page = all.skip(start).take(limit).toList();
    final more = start + page.length < all.length;
    return Ok(ClipPage(clips: page, nextBefore: more ? page.last.id : null));
  }

  @override
  Future<Result<HubClip>> clip(String clipId) async {
    await _wait(0.5);
    final c = _findClip(clipId);
    return c == null ? _missing() : Ok(c);
  }

  @override
  Future<Result<Uint8List>> clipThumbnail(String clipId) async {
    await _wait(0.6);
    final c = _findClip(clipId);
    if (c == null || !c.hasThumbnail) return _missing();
    final kind = c.kinds.firstOrNull ?? Detection.motion;
    return await _asset(DemoHub.eventAsset(c.cameraId, kind));
  }

  @override
  Future<Result<ClipSource>> clipVideo(
    HubClip clip, {
    void Function(double progress)? onProgress,
  }) async {
    final asset = DemoHub.clipAsset(
      clip.cameraId,
      clip.kinds.firstOrNull ?? Detection.motion,
    );
    // A minute of continuous video plays the camera's scene (its first
    // subject's clip; the living room's when it has none).
    if (clip.continuous) {
      await _wait();
      final kinds = DemoHub.sceneKinds[DemoHub.scenes[clip.cameraId]] ?? [];
      return Ok(
        ClipAsset(
          DemoHub.clipAsset(clip.cameraId, kinds.firstOrNull ?? '') ??
              DemoHub.clipAsset(DemoHub.livingId, Detection.person)!,
        ),
      );
    }
    if (asset == null || _findClip(clip.id) == null) {
      await _wait();
      return _missing();
    }
    // A download that takes a moment (about 1.4 s), so the ring shows.
    for (final p in const [0.1, 0.3, 0.55, 0.8, 0.95]) {
      await _wait();
      onProgress?.call(p);
    }
    final (start, end) = _windows[clip.id] ?? (0, demoClipMs);
    return Ok(ClipAsset(asset, startMs: start, endMs: end));
  }

  @override
  Future<Result<HubClip>> updateClip(String clipId, ClipPatch patch) async {
    if (_controllersOnly<HubClip>() case final err?) return err;
    await _wait();
    final current = _findClip(clipId);
    if (current == null) return _missing();
    final kept = patch.kept ?? current.kept;
    final title = patch.title;
    final next = current.copyWith(
      kept: kept,
      title: title,
      clearTitle: title != null && title.isEmpty,
      expiresAt: current.startedAt.add(const Duration(days: 30)),
      clearExpires: kept,
    );
    push(ClipChanged(next));
    return Ok(next);
  }

  @override
  Future<Result<HubClip>> trimClip(String clipId, TrimRequest request) async {
    if (_controllersOnly<HubClip>() case final err?) return err;
    await _wait(2);
    final current = _findClip(clipId);
    if (current == null) return _missing();
    if (current.recording) {
      return const Err(
        AppFailure(FailureKind.clipRecording, code: 'clip_recording'),
      );
    }
    if (request.startMs < 0 ||
        request.endMs <= request.startMs ||
        request.endMs > current.durationMs) {
      return const Err(
        AppFailure(FailureKind.invalidRequest, code: 'invalid_request'),
      );
    }
    // Like the hub: cuts round outwards to keyframes (one a second).
    final start = request.startMs ~/ 1000 * 1000;
    final end = math.min(
      current.durationMs,
      (request.endMs + 999) ~/ 1000 * 1000,
    );
    final (w0, _) = _windows[current.id] ?? (0, demoClipMs);
    _seq++;
    final trimmed = current.copyWith(
      id: request.saveAsNew
          ? '0192a8f0-0000-7000-8000-${(0xcc000 + _seq).toRadixString(16).padLeft(12, '0')}'
          : current.id,
      startedAt: current.startedAt.add(Duration(milliseconds: start)),
      durationMs: end - start,
      sizeBytes: current.sizeBytes * (end - start) ~/ current.durationMs,
      kept: request.saveAsNew || current.kept,
      clearExpires: request.saveAsNew || current.kept,
    );
    _windows[trimmed.id] = (w0 + start, w0 + end);
    push(ClipChanged(trimmed));
    return Ok(trimmed);
  }

  @override
  Future<Result<void>> deleteClip(String clipId) async {
    await _wait();
    if (_managersOnly<void>() case final err?) return err;
    if (_findClip(clipId) == null) return _missing();
    push(ClipRemoved(clipId));
    return const Ok(null);
  }

  /// The demo hub is on Camstead cloud, connected.
  CloudSettings _cloud = const CloudSettings(
    mode: CloudMode.camstead,
    url: 'https://api.mycamstead.com',
    chosen: true,
    locked: false,
    status: CloudStatus.online,
  );

  /// The hub's link to an account (homes.md §1): tests seed and read it.
  AccountLink accountState = const AccountLink(linked: false);

  /// The account this phone gave, and the one a member ticket stands for.
  String? myAccountId;
  String ticketAccount = 'demo-account';

  /// Encrypted backup settings, and the key the phone last sent.
  BackupSettings backupState = const BackupSettings(enabled: false);
  String? backupKey;

  /// Join requests approved here: (request id, role).
  final List<(String, HubRole)> approvals = [];

  /// The alert history key (32 zero bytes: a demo, never a real key).
  HistoryAccess historyState = const HistoryAccess(
    key: 'AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA',
    stream: 'demo-history-stream000',
  );

  @override
  Future<Result<AccountLink>> accountLink() async {
    await _wait(0.5);
    if (_ownerOnly<AccountLink>() case final err?) return err;
    return Ok(accountState);
  }

  @override
  Future<Result<AccountLink>> linkAccount(String ticket) async {
    await _wait();
    if (_ownerOnly<AccountLink>() case final err?) return err;
    if (ticket.isEmpty) {
      return const Err(
        AppFailure(FailureKind.invalidRequest, code: 'invalid_ticket'),
      );
    }
    accountState = AccountLink(
      linked: true,
      email: 's***@example.com',
      linkedAt: _clock.now(),
    );
    return Ok(accountState);
  }

  @override
  Future<Result<void>> unlinkAccount() async {
    await _wait();
    if (_ownerOnly<void>() case final err?) return err;
    accountState = const AccountLink(linked: false);
    myAccountId = null;
    return const Ok(null);
  }

  @override
  Future<Result<MyAccount>> myAccount() async {
    await _wait(0.5);
    return Ok(MyAccount(linked: accountState.linked, accountId: myAccountId));
  }

  @override
  Future<Result<MyAccount>> giveMyAccount(String ticket) async {
    await _wait();
    if (!accountState.linked) {
      return const Err(
        AppFailure(FailureKind.unknown, code: 'not_linked', status: 409),
      );
    }
    myAccountId = ticketAccount;
    return await myAccount();
  }

  @override
  Future<Result<void>> approveJoin(
    String requestId,
    JoinApproval approval,
  ) async {
    await _wait();
    if (_managersOnly<void>() case final err?) return err;
    approvals.add((requestId, approval.role));
    return const Ok(null);
  }

  @override
  Future<Result<BackupSettings>> backup() async {
    await _wait(0.5);
    if (_ownerOnly<BackupSettings>() case final err?) return err;
    return Ok(backupState);
  }

  @override
  Future<Result<BackupSettings>> setBackup(BackupRequest request) async {
    await _wait();
    if (_ownerOnly<BackupSettings>() case final err?) return err;
    if (request.enabled && request.key == null && backupKey == null) {
      return const Err(AppFailure(FailureKind.invalidRequest));
    }
    backupKey = request.key ?? backupKey;
    backupState = BackupSettings(
      enabled: request.enabled,
      keyId: backupState.keyId ?? (request.enabled ? 'demo-key-id00000' : null),
      lastAt: request.enabled ? _clock.now() : backupState.lastAt,
    );
    return Ok(backupState);
  }

  @override
  Future<Result<BackupSettings>> backupNow() async {
    await _wait();
    if (_ownerOnly<BackupSettings>() case final err?) return err;
    backupState = BackupSettings(
      enabled: backupState.enabled,
      keyId: backupState.keyId,
      lastAt: _clock.now(),
      lastError: backupState.lastError,
      available: backupState.available,
    );
    return Ok(backupState);
  }

  /// Demo hubs restore nothing.
  @override
  Future<Result<RestoreResponse>> restore(RestoreRequest request) async {
    await _wait();
    if (_ownerOnly<RestoreResponse>() case final err?) return err;
    return const Err(AppFailure(FailureKind.unsupported, code: 'unsupported'));
  }

  @override
  Future<Result<HistoryAccess>> historyAccess() async {
    await _wait(0.5);
    if (_managersOnly<HistoryAccess>() case final err?) return err;
    return Ok(historyState);
  }

  @override
  Future<Result<CloudSettings>> cloudSettings() async {
    await _wait(0.5);
    if (_ownerOnly<CloudSettings>() case final err?) return err;
    return Ok(_cloud);
  }

  @override
  Future<Result<CloudSettings>> setCloud(CloudRequest request) async {
    await _wait();
    if (_ownerOnly<CloudSettings>() case final err?) return err;
    _cloud = CloudSettings(
      mode: request.mode,
      url: switch (request.mode) {
        CloudMode.camstead => 'https://api.mycamstead.com',
        CloudMode.custom => request.url,
        CloudMode.off => null,
      },
      chosen: true,
      locked: false,
      status: request.mode == CloudMode.off
          ? CloudStatus.off
          : CloudStatus.online,
    );
    return Ok(_cloud);
  }

  var _cloudAlerts = false;

  /// The demo cameras that post their own alerts follow Away mode.
  CloudAlerts get _cloudAlertsNow => CloudAlerts(
    enabled: _cloudAlerts,
    cameras: [
      if (_cloudAlerts)
        for (final c in _cameras)
          CloudAlertCamera(
            cameraId: c.id,
            state: !c.capabilities.alertWebhook
                ? CloudAlertState.unsupported
                : _mode.mode == HubMode.away
                ? CloudAlertState.armed
                : CloudAlertState.home,
          ),
    ],
  );

  /// Cloud recording as the demo hub reports it (tests may replace it).
  late CloudRecording cloudRecordingState = DemoHub.cloudRecording(
    _clock.now(),
  );

  /// `POST /v1/cloud-recording/refresh` calls (tests).
  int cloudRefreshes = 0;

  CloudRecording get _cloudSeen => CloudRecording(
    available: cloudRecordingState.available,
    checkedAt: cloudRecordingState.checkedAt,
    lastError: cloudRecordingState.lastError,
    timeZone: cloudRecordingState.timeZone,
    cameras: [
      for (final c in cloudRecordingState.cameras)
        if (_sees(c.cameraId) && _find(c.cameraId) != null) c,
    ],
  );

  @override
  Future<Result<CloudRecording>> cloudRecording() async {
    await _wait(0.5);
    return Ok(_cloudSeen);
  }

  @override
  Future<Result<CloudRecording>> refreshCloudRecording() async {
    await _wait();
    if (_ownerOnly<CloudRecording>() case final err?) return err;
    cloudRefreshes++;
    return Ok(_cloudSeen);
  }

  @override
  Future<Result<List<int>>> cloudClipDays(
    String cameraId,
    DateTime month,
  ) async {
    await _wait(0.5);
    if (!_sees(cameraId)) return _missing();
    return Ok(DemoHub.cloudClipDays(cameraId, _clock.now(), month));
  }

  @override
  Future<Result<List<CloudClip>>> cloudClips(
    String cameraId,
    DateTime day,
  ) async {
    await _wait(0.5);
    if (!_sees(cameraId)) return _missing();
    return Ok(DemoHub.cloudClips(cameraId, day, _clock.now()));
  }

  /// The clip keys the app gave this hub last (`PUT
  /// /v1/cloud-recording/keys`): only the latest set, like the hub's memory.
  CloudRecordingKeys? cloudRecordingKeys;

  /// How many times the app sent them (tests).
  int cloudRecordingKeysSent = 0;

  /// Tests: cloud clips are sealed with this key id (ADR 0035); without it
  /// they answer `409 needs_key`.
  String? cloudClipsSealedWith;

  @override
  Future<Result<void>> setCloudRecordingKeys(CloudRecordingKeys keys) async {
    await _wait();
    if (_ownerOnly<void>() case final err?) return err;
    cloudRecordingKeysSent++;
    cloudRecordingKeys = keys;
    return const Ok(null);
  }

  @override
  Future<Result<ClipSource>> cloudClipVideo(
    String cameraId,
    CloudClip clip, {
    void Function(double progress)? onProgress,
  }) async {
    if (cloudClipsSealedWith case final keyId?
        when !(cloudRecordingKeys?.has(keyId) ?? false)) {
      await _wait();
      return Err(
        AppFailure(
          FailureKind.unknown,
          code: NeedsKey.code,
          status: 409,
          detail: NeedsKey(keyId: keyId),
        ),
      );
    }
    final asset =
        DemoHub.clipAsset(cameraId, Detection.person) ??
        DemoHub.clipAsset(DemoHub.livingId, Detection.person)!;
    for (final p in const [0.25, 0.6, 0.9]) {
      await _wait();
      onProgress?.call(p);
    }
    return Ok(ClipAsset(asset));
  }

  @override
  Future<Result<CloudAlerts>> cloudAlerts() async {
    await _wait(0.5);
    if (_ownerOnly<CloudAlerts>() case final err?) return err;
    return Ok(_cloudAlertsNow);
  }

  @override
  Future<Result<CloudAlerts>> setCloudAlerts({required bool enabled}) async {
    await _wait();
    if (_ownerOnly<CloudAlerts>() case final err?) return err;
    _cloudAlerts = enabled;
    return Ok(_cloudAlertsNow);
  }

  @override
  Future<Result<StorageTarget>> storageTarget() async {
    await _wait(0.5);
    if (_managersOnly<StorageTarget>() case final err?) return err;
    return Ok(_storageTarget);
  }

  @override
  Future<Result<StorageTarget>> setStorageTarget(StorageTarget target) async {
    await _wait(3);
    if (_managersOnly<StorageTarget>() case final err?) return err;
    final reachable = switch (target.target) {
      HubTarget() => true,
      FolderTarget(:final path) => path.startsWith('/'),
      BucketTarget(:final bucket, :final secretAccessKey, :final hasSecret) =>
        bucket.isNotEmpty && (secretAccessKey != null || hasSecret),
    };
    if (!reachable) {
      return const Err(
        AppFailure(
          FailureKind.unknown,
          code: 'storage_unreachable',
          message: 'the test file could not be written',
          status: 502,
        ),
      );
    }
    final saved = switch (target.target) {
      final BucketTarget t => BucketTarget(
        endpoint: t.endpoint,
        region: t.region,
        bucket: t.bucket,
        prefix: t.prefix,
        accessKeyId: t.accessKeyId,
        hasSecret: true,
      ),
      final other => other,
    };
    _storageTarget = StorageTarget(
      target: saved,
      retentionDays: target.retentionDays,
      hubDays: target.hubDays,
      whenFull: target.whenFull,
      keepFreePercent: target.keepFreePercent,
      status: saved is HubTarget
          ? null
          : TargetStatus(pending: _allClips().length, copied: 0),
    );
    return Ok(_storageTarget);
  }

  @override
  Future<Result<Storage>> storage() async {
    await _wait();
    final all = _allClips();
    final kept = all.where((c) => c.kept);
    return Ok(
      Storage(
        clipCount: all.length,
        clipBytes: all.fold(0, (s, c) => s + c.sizeBytes),
        keptCount: kept.length,
        keptBytes: kept.fold(0, (s, c) => s + c.sizeBytes),
        retentionDays: _storageTarget.retentionDays,
        diskFreeBytes: 230000000000,
        diskTotalBytes: 500000000000,
      ),
    );
  }

  @override
  Future<Result<void>> deleteEvent(String eventId) async {
    await _wait();
    if (_managersOnly<void>() case final err?) return err;
    _events = _events.where((e) => e.id != eventId).toList();
    return const Ok(null);
  }

  @override
  Future<Result<ModeState>> mode() async {
    await _wait(0.5);
    return Ok(_mode);
  }

  @override
  Future<Result<ModeState>> setMode(HubMode mode) async {
    if (_controllersOnly<ModeState>() case final err?) return err;
    await _wait();
    _mode = ModeState(mode: mode, since: _clock.now(), changedBy: 'Pixel 9');
    _log('Pixel 9', AuditAction.mode, detail: mode.name, device: true);
    push(ModeChanged(_mode));
    return Ok(_mode);
  }

  @override
  Future<Result<ModeAutomation>> automation() async {
    await _wait(0.5);
    return Ok(_automation);
  }

  @override
  Future<Result<ModeAutomation>> setAutomation(
    ModeAutomation automation,
  ) async {
    await _wait();
    if (_managersOnly<ModeAutomation>() case final err?) return err;
    final invalid = automation.schedule.any(
      (r) => r.days.isEmpty || r.start == r.end,
    );
    if (invalid || automation.timeZone.isEmpty) {
      return const Err(
        AppFailure(
          FailureKind.invalidRequest,
          code: 'invalid_request',
          status: 400,
        ),
      );
    }
    _automation = automation;
    _applyHousehold(null);
    return Ok(_automation);
  }

  @override
  Future<Result<void>> setPresence({required bool? home}) async {
    if (_controllersOnly<void>() case final err?) return err;
    await _wait();
    final me = _devices.firstWhere((d) => d.current);
    _devices = [
      for (final d in _devices)
        if (d.current)
          Device(
            id: d.id,
            name: d.name,
            platform: d.platform,
            role: d.role,
            pairedAt: d.pairedAt,
            lastSeenAt: d.lastSeenAt,
            current: true,
            presence: home == null
                ? null
                : DevicePresence(home: home, at: _clock.now()),
          )
        else
          d,
    ];
    _applyHousehold(me.name);
    return const Ok(null);
  }

  /// Test alerts asked for ([sendTestAlert]); the demo shows none.
  int testAlerts = 0;

  @override
  Future<Result<int>> sendTestAlert() async {
    await _wait();
    testAlerts++;
    return const Ok(1);
  }

  /// The hub's household rule: switch only when the outcome changes.
  void _applyHousehold(String? who) {
    final shared = _devices.map((d) => d.presence).nonNulls;
    final household = !_automation.presence || shared.isEmpty
        ? null
        : shared.any((p) => p.home)
        ? HubMode.home
        : HubMode.away;
    if (household == _household) return;
    _household = household;
    if (household == null || household == _mode.mode) return;
    _mode = ModeState(
      mode: household,
      since: _clock.now(),
      changedBy: household == HubMode.away
          ? 'Everyone left'
          : '${who ?? 'Someone'} is home',
    );
    push(ModeChanged(_mode));
    _log(_mode.changedBy!, AuditAction.mode, detail: household.name);
  }

  @override
  Future<Result<List<int>>> recordingDays(
    String cameraId,
    DateTime month, {
    StreamKind stream = StreamKind.sub,
  }) async {
    await _wait(0.5);
    if (cameraId != DemoHub.livingId) return const Ok([]);
    return Ok(DemoHub.recordingDays(_clock.now(), month));
  }

  /// The SD card's listings asked for, by stream (tests assert on them).
  final recordingStreams = <StreamKind>[];

  @override
  Future<Result<List<Recording>>> recordings(
    String cameraId,
    DateTime day, {
    StreamKind stream = StreamKind.sub,
  }) async {
    await _wait(0.5);
    recordingStreams.add(stream);
    final sub = DemoHub.recordings(cameraId, day, _clock.now());
    if (stream == StreamKind.sub) return Ok(sub);
    // The card records both streams at once: the same moments, in HD.
    return Ok([
      for (final r in sub)
        Recording(
          id: '${r.id}-main',
          start: r.start,
          end: r.end,
          sizeBytes: r.sizeBytes * 3,
          stream: StreamKind.main.name,
        ),
    ]);
  }

  // ---- The card's week and exports (2026-10-17) -----------------------------

  final _sdSchedules = <String, SdSchedule>{};

  /// Around the clock from 22:00 to 06:00 every night (the demo card's
  /// `timer` week).
  static final String _nightHours = [
    for (var d = 0; d < 7; d++)
      for (var h = 0; h < 24; h++)
        if (h >= 22 || h < 6) '1' else '0',
  ].join();

  /// The card's week writes that reached the demo camera.
  final sdScheduleWrites = <(String, SdSchedulePatch)>[];

  @override
  Future<Result<SdSchedule>> sdSchedule(String cameraId) async {
    await _wait(0.6);
    if (_managersOnly<SdSchedule>() case final err?) return err;
    if (_withCap(cameraId, (c) => c.sdCard) case Err(:final failure)) {
      return Err(failure);
    }
    return Ok(
      _sdSchedules.putIfAbsent(
        cameraId,
        () => SdSchedule(
          revision: _revision('sd'),
          schedule: [
            AlarmWeek.always(Trigger.motion),
            AlarmWeek.always(Trigger.person),
            AlarmWeek.always(Trigger.pet),
            AlarmWeek(trigger: Trigger.timer, hours: _nightHours),
          ],
        ),
      ),
    );
  }

  @override
  Future<Result<SdSchedule>> setSdSchedule(
    String cameraId,
    SdSchedulePatch patch,
  ) async {
    final read = await sdSchedule(cameraId);
    if (read case Err(:final failure)) return Err(failure);
    final s = read.valueOrNull!;
    if (patch.revision != s.revision) return Err(_refused('setting_changed'));
    if (patch.schedule.any((w) => w.hours.length != weekHours)) {
      return Err(_refused('invalid_request'));
    }
    if (patch.schedule.any((w) => s.weekOf(w.trigger) == null)) {
      return Err(_refused('unsupported'));
    }
    sdScheduleWrites.add((cameraId, patch));
    final next = s.applied(patch.schedule);
    return Ok(
      _sdSchedules[cameraId] = SdSchedule(
        revision: _revision('sd'),
        schedule: next.schedule,
        streams: next.streams,
      ),
    );
  }

  final _exports = <String, VideoExport>{};

  /// How many polls an export stays `preparing` (tests set 0).
  int exportPolls = 2;
  final _exportPolls = <String, int>{};

  /// Exports deleted (tests assert the sheet cleans up).
  final deletedExports = <String>[];

  @override
  Future<Result<VideoExport>> createExport(
    String cameraId,
    ExportRequest request,
  ) async {
    await _wait(0.5);
    final span = request.to.difference(request.from);
    if (span <= Duration.zero || span > maxExportSpan) {
      return Err(_refused('invalid_request'));
    }
    final segs = DemoTimeline.segments(
      cameraId,
      _localPlan(cameraId),
      request.from,
      _clock.now(),
      61,
    ).where((s) => s.startedAt.isBefore(request.to)).toList();
    if (segs.isEmpty) return Err(_refused('no_video'));
    final id =
        '0192a8f0-0000-7000-8000-${(0xe0000 + ++_seq).toRadixString(16).padLeft(12, '0')}';
    final start = segs.first.startedAt;
    final last = segs.last;
    final end = last.startedAt.add(Duration(milliseconds: last.durationMs));
    final ms = (end.isAfter(request.to) ? request.to : end)
        .difference(start.isBefore(request.from) ? request.from : start)
        .inMilliseconds;
    final export = VideoExport(
      id: id,
      cameraId: cameraId,
      state: ExportState.preparing,
      from: request.from,
      to: request.to,
      stream: request.stream ?? _localPlan(cameraId).stream,
      segments: segs.length,
      audio: _localPlan(cameraId).audio,
    );
    _exports[id] = export;
    _exportPolls[id] = exportPolls;
    // What it holds once ready: whole keyframes, about 60 KB a second.
    _readyExports[id] = VideoExport(
      id: id,
      cameraId: cameraId,
      state: ExportState.ready,
      from: request.from,
      to: request.to,
      stream: export.stream,
      startedAt: start.isBefore(request.from) ? request.from : start,
      durationMs: ms,
      sizeBytes: ms * 60,
      segments: segs.length,
      audio: export.audio,
      expiresAt: _clock.now().add(const Duration(hours: 1)),
    );
    if (exportPolls == 0) _exports[id] = _readyExports[id]!;
    return Ok(_exports[id]!);
  }

  final _readyExports = <String, VideoExport>{};

  @override
  Future<Result<VideoExport>> export(String exportId) async {
    await _wait(0.3);
    final e = _exports[exportId];
    if (e == null) return _missing();
    final left = (_exportPolls[exportId] ?? 0) - 1;
    _exportPolls[exportId] = left;
    if (left <= 0) _exports[exportId] = _readyExports[exportId]!;
    return Ok(_exports[exportId]!);
  }

  @override
  Future<Result<ClipSource>> exportVideo(
    VideoExport export, {
    void Function(double progress)? onProgress,
  }) async {
    if (_exports[export.id]?.ready != true) return Err(_refused('not_found'));
    for (final p in const [0.2, 0.5, 0.8]) {
      await _wait();
      onProgress?.call(p);
    }
    final kinds =
        DemoHub.sceneKinds[DemoHub.scenes[export.cameraId]] ?? const [];
    return Ok(
      ClipAsset(
        DemoHub.clipAsset(export.cameraId, kinds.firstOrNull ?? '') ??
            DemoHub.clipAsset(DemoHub.livingId, Detection.person)!,
      ),
    );
  }

  @override
  Future<Result<void>> deleteExport(String exportId) async {
    await _wait(0.2);
    deletedExports.add(exportId);
    _exports.remove(exportId);
    _readyExports.remove(exportId);
    return const Ok(null);
  }

  @override
  Future<Result<ClipSource>> recordingVideo(
    String cameraId,
    Recording recording, {
    void Function(double progress)? onProgress,
  }) async {
    final asset = DemoHub.clipAsset(cameraId, Detection.person);
    if (asset == null) {
      await _wait();
      return _missing();
    }
    for (final p in const [0.2, 0.5, 0.8]) {
      await _wait();
      onProgress?.call(p);
    }
    return Ok(ClipAsset(asset));
  }

  void _log(
    String actor,
    AuditAction action, {
    String? detail,
    String? subject,
    bool device = false,
  }) {
    _seq++;
    _audit = [
      AuditEntry(
        id: '0192a8f0-0000-7000-8000-0000000b${_seq.toString().padLeft(4, '0')}',
        at: _clock.now(),
        actor: actor,
        deviceId: device ? _devices.firstWhere((d) => d.current).id : null,
        action: action,
        detail: detail,
        subject: subject,
      ),
      ..._audit,
    ];
  }

  @override
  Future<Result<AuditPage>> audit({String? before, int limit = 50}) async {
    await _wait(0.5);
    if (_managersOnly<AuditPage>() case final err?) return err;
    final from = before == null
        ? 0
        : _audit.indexWhere((e) => e.id == before) + 1;
    final page = _audit.skip(from).take(limit).toList();
    return Ok(
      AuditPage(
        entries: page,
        nextBefore: from + page.length < _audit.length && page.isNotEmpty
            ? page.last.id
            : null,
      ),
    );
  }

  @override
  Future<Result<List<Device>>> devices() async {
    await _wait();
    // Only owners and admins see everyone.
    return Ok(
      List.unmodifiable(
        role.manages ? _devices : _devices.where((d) => d.current),
      ),
    );
  }

  @override
  Future<Result<void>> removeDevice(String deviceId) async {
    await _wait();
    final gone = _devices.where((d) => d.id == deviceId).firstOrNull;
    _devices = _devices.where((d) => d.id != deviceId).toList();
    if (gone != null && !gone.current) {
      _log(
        'Pixel 9',
        AuditAction.deviceRemoved,
        subject: gone.name,
        device: true,
      );
    }
    return const Ok(null);
  }

  /// Whether this phone sees [cameraId] (owners and admins see everything).
  bool _sees(String cameraId) => role.manages || scope.sees(cameraId, _groups);

  @override
  Future<Result<Device>> currentDevice() async {
    await _wait();
    return Ok(_devices.firstWhere((d) => d.current));
  }

  @override
  Future<Result<Device>> updateDevice(
    String deviceId,
    DeviceAccessPatch patch,
  ) async {
    await _wait();
    devicePatches.add((deviceId, patch));
    if (_managersOnly<Device>() case final err?) return err;
    final d = _devices.where((d) => d.id == deviceId).firstOrNull;
    if (d == null) return _missing();
    final nextRole = patch.role ?? d.role;
    // The owner hands the hub over: they become an admin.
    if (nextRole == HubRole.owner && role == HubRole.owner && !d.current) {
      final owner = d.copyWith(role: HubRole.owner, scope: Scope.everything);
      _devices = [
        for (final x in _devices)
          if (x.id == deviceId)
            owner
          else if (x.current)
            x.copyWith(role: HubRole.admin)
          else
            x,
      ];
      return Ok(owner);
    }
    if (d.current || !role.canEdit(d.role) || !role.canEdit(nextRole)) {
      return const Err(AppFailure(FailureKind.forbidden, code: 'forbidden'));
    }
    if (nextRole == HubRole.guest && (patch.guest ?? d.guest) == null) {
      return const Err(AppFailure(FailureKind.invalidRequest));
    }
    if ((patch.permissions?.isNone ?? false) ||
        (patch.cameraPermissions?.values.any((p) => p.isNone) ?? false)) {
      return const Err(AppFailure(FailureKind.invalidRequest));
    }
    final nextScope = nextRole.manages
        ? Scope.everything
        : patch.scope ?? d.scope;
    // Owners and admins have both; others keep theirs unless changed.
    final nextPermissions = nextRole.manages
        ? DevicePermissions.full
        : patch.permissions ?? d.permissions;
    // Per camera (ADR 0046), as the hub does: replaced when named, cleared
    // by `permissions` alone, else kept; what the default says, or a camera
    // outside the scope, is left out.
    final cameras = nextRole.manages
        ? const <String, DevicePermissions>{}
        : {
            for (final e
                in (patch.cameraPermissions ??
                        (patch.permissions != null
                            ? const <String, DevicePermissions>{}
                            : d.cameraPermissions))
                    .entries)
              if (e.value != nextPermissions && nextScope.sees(e.key, _groups))
                e.key: e.value,
          };
    final updated = d.copyWith(
      role: nextRole,
      scope: nextScope,
      guest: patch.guest,
      clearGuest: nextRole != HubRole.guest,
      permissions: nextPermissions,
      cameraPermissions: cameras,
      // Live view off: its live video stops at once (like the hub), camera
      // by camera.
      watching: [
        for (final id in d.watching)
          if (nextScope.sees(id, _groups) &&
              (cameras[id] ?? nextPermissions).live)
            id,
      ],
    );
    _devices = [
      for (final x in _devices)
        if (x.id == deviceId) updated else x,
    ];
    if (updated.role != d.role) {
      _log(
        'Pixel 9',
        AuditAction.roleChanged,
        subject: d.name,
        detail: updated.role.name,
        device: true,
      );
    }
    return Ok(updated);
  }

  @override
  Future<Result<PairingCode>> createInvite(InviteRequest request) async {
    inviteRequests.add(request);
    if (request.permissions.isNone ||
        request.cameraPermissions.values.any((p) => p.isNone)) {
      return const Err(AppFailure(FailureKind.invalidRequest));
    }
    if (!role.grantable.contains(request.role)) {
      return const Err(AppFailure(FailureKind.forbidden, code: 'forbidden'));
    }
    if (request.role == HubRole.guest && request.guest == null) {
      return const Err(AppFailure(FailureKind.invalidRequest));
    }
    final code = await createPairingCode();
    return code.map(
      (c) => PairingCode(
        uri: c.uri,
        expiresAt: _clock.now().add(
          Duration(minutes: request.expiresInMinutes ?? 1440),
        ),
      ),
    );
  }

  // ---- Access requests (ADR 0107) ------------------------------------------

  /// Demo and tests: someone scans the hub's code and asks to join (owners
  /// and admins hear it, as from a hub).
  void askToJoin(PairRequestInfo request) {
    if (role.manages) push(PairRequestArrived(request));
  }

  @override
  Future<Result<List<PairRequestInfo>>> pairRequests() async {
    await _wait();
    if (_managersOnly<List<PairRequestInfo>>() case final err?) return err;
    return Ok(List.unmodifiable(_pairRequests));
  }

  @override
  Future<Result<Device>> approvePairRequest(
    String requestId,
    InviteRequest access,
  ) async {
    await _wait();
    pairAnswers.add((requestId, access));
    if (_managersOnly<Device>() case final err?) return err;
    final asked = _pairRequests.where((r) => r.id == requestId).firstOrNull;
    if (asked == null) return _closed();
    if (!role.grantable.contains(access.role)) {
      return const Err(AppFailure(FailureKind.forbidden, code: 'forbidden'));
    }
    if ((access.role == HubRole.guest && access.guest == null) ||
        access.permissions.isNone) {
      return const Err(AppFailure(FailureKind.invalidRequest));
    }
    final manages = access.role.manages;
    final device = Device(
      id: '0192a8f0-0000-7000-8000-0000000d${(_devices.length + 1).toString().padLeft(4, '0')}',
      name: asked.deviceName,
      platform: asked.platform,
      role: access.role,
      pairedAt: _clock.now(),
      lastSeenAt: _clock.now(),
      scope: manages ? Scope.everything : access.scope,
      guest: access.role == HubRole.guest ? access.guest : null,
      permissions: manages ? DevicePermissions.full : access.permissions,
      cameraPermissions: manages ? const {} : access.cameraPermissions,
    );
    _devices = [..._devices, device];
    _log(
      'Pixel 9',
      AuditAction.pairApproved,
      subject: device.name,
      detail: device.role.name,
      device: true,
    );
    push(PairRequestClosed(requestId, PairRequestState.approved));
    return Ok(device);
  }

  @override
  Future<Result<void>> denyPairRequest(String requestId) async {
    await _wait();
    pairAnswers.add((requestId, null));
    if (_managersOnly<void>() case final err?) return err;
    final asked = _pairRequests.where((r) => r.id == requestId).firstOrNull;
    if (asked == null) return _closed();
    _log(
      'Pixel 9',
      AuditAction.pairDenied,
      subject: asked.deviceName,
      device: true,
    );
    push(PairRequestClosed(requestId, PairRequestState.denied));
    return const Ok(null);
  }

  /// `409 request_closed`: answered elsewhere, cancelled or expired.
  Result<T> _closed<T>() => const Err(
    AppFailure(FailureKind.unknown, code: 'request_closed', status: 409),
  );

  /// This phone's view of the groups: cut down to the cameras it sees.
  List<Group> _visibleGroups() => [
    for (final g in _groups)
      if (g.cameraIds.any(_sees))
        g.copyWith(cameraIds: g.cameraIds.where(_sees).toList()),
  ];

  void _groupsChanged() {
    push(GroupsChanged(_visibleGroups()));
    push(const Resynced());
  }

  @override
  Future<Result<List<Group>>> groups() async {
    await _wait();
    return Ok(List.unmodifiable(_visibleGroups()));
  }

  Result<T>? _badGroup<T>(GroupRequest request, {String? except}) {
    final name = request.name.trim();
    if (name.isEmpty || name.length > 32) {
      return const Err(AppFailure(FailureKind.invalidRequest));
    }
    final taken = _groups.any(
      (g) => g.id != except && g.name.toLowerCase() == name.toLowerCase(),
    );
    if (taken) {
      return const Err(AppFailure(FailureKind.unknown, code: 'name_taken'));
    }
    return null;
  }

  @override
  Future<Result<Group>> createGroup(GroupRequest request) async {
    await _wait();
    if (_managersOnly<Group>() case final err?) return err;
    if (_badGroup<Group>(request) case final err?) return err;
    _seq++;
    final group = Group(
      id: '0192a8f0-0000-7000-8000-${(0xda100 + _seq).toRadixString(16).padLeft(12, '0')}',
      name: request.name.trim(),
      cameraIds: request.cameraIds,
    );
    _groups = [..._groups, group];
    _log(
      'Pixel 9',
      AuditAction.groupCreated,
      subject: group.name,
      device: true,
    );
    _groupsChanged();
    return Ok(group);
  }

  @override
  Future<Result<Group>> updateGroup(
    String groupId,
    GroupRequest request,
  ) async {
    await _wait();
    if (_managersOnly<Group>() case final err?) return err;
    final current = _groups.where((g) => g.id == groupId).firstOrNull;
    if (current == null) return _missing();
    if (_badGroup<Group>(request, except: groupId) case final err?) return err;
    final group = current.copyWith(
      name: request.name.trim(),
      cameraIds: request.cameraIds,
    );
    _groups = [
      for (final g in _groups)
        if (g.id == groupId) group else g,
    ];
    _log(
      'Pixel 9',
      AuditAction.groupChanged,
      subject: group.name,
      device: true,
    );
    _groupsChanged();
    return Ok(group);
  }

  @override
  Future<Result<void>> deleteGroup(String groupId) async {
    await _wait();
    if (_managersOnly<void>() case final err?) return err;
    final current = _groups.where((g) => g.id == groupId).firstOrNull;
    if (current == null) return _missing();
    _groups = _groups.where((g) => g.id != groupId).toList();
    _devices = [
      for (final d in _devices)
        d.copyWith(
          scope: Scope(
            all: d.scope.all,
            groups: d.scope.groups.where((g) => g != groupId).toList(),
            cameras: d.scope.cameras,
          ),
        ),
    ];
    _log(
      'Pixel 9',
      AuditAction.groupDeleted,
      subject: current.name,
      device: true,
    );
    _groupsChanged();
    return const Ok(null);
  }

  @override
  Future<Result<List<Group>>> reorderGroups(List<String> groupIds) async {
    await _wait();
    if (_managersOnly<List<Group>>() case final err?) return err;
    final byId = {for (final g in _groups) g.id: g};
    if (groupIds.length != byId.length || !groupIds.every(byId.containsKey)) {
      return const Err(AppFailure(FailureKind.invalidRequest));
    }
    _groups = [for (final id in groupIds) byId[id]!];
    _groupsChanged();
    return Ok(List.unmodifiable(_groups));
  }

  @override
  Future<Result<PairingCode>> createPairingCode() async {
    await _wait();
    if (_managersOnly<PairingCode>() case final err?) return err;
    _seq++;
    final code =
        'q83vEjRWeJq83vEjRWeJq83vEjRWeJq83vEjRWe${_seq.toString().padLeft(4, '0')}';
    return Ok(
      PairingCode(
        uri:
            'camstead://pair?v=1&h=${DemoHub.hubId}&n=Home&a=192.168.1.20:8443'
            '&fp=AbCdEfGhIjKlMnOpQrStUvWxYz0123456789-_AbCdE&c=$code',
        expiresAt: _clock.now().add(const Duration(minutes: 10)),
      ),
    );
  }

  // ---- Automations (ADR 0038) and time lapse (ADR 0039), as the hub answers:
  // owners and admins, a webhook's secret never shown back.

  late List<Automation> _automationRules = DemoAutomations.rules(_clock.now());

  /// The secrets saved per rule (never in a reply).
  final _automationSecrets = <String, Map<String, String>>{};

  /// Automation writes and test runs that reached the demo hub.
  final automationWrites = <(String, Object)>[];

  /// Whether the demo hub has the MQTT bridge on.
  bool mqttBridge = false;

  Result<T>? _invalidAutomation<T>(AutomationRequest r) {
    final leaves = r.trigger.leaves;
    final camerasOk = [
      for (final t in leaves)
        if (t case DetectionTrigger(:final cameras)) ...cameras,
      for (final c in r.conditions.cameras) c.camera,
      for (final s in r.actions)
        if (s.action.camera case final c?)
          if (c != triggerCamera && c != allCameras) c,
    ].every((id) => _find(id) != null);
    // Like the hub (ADR 0042): 2–5 triggers, none combined; `all` has a
    // window, `any` neither a window nor an order.
    final combinedOk = switch (r.trigger) {
      CombinedTrigger(:final match, :final withinSeconds, :final inOrder) =>
        leaves.length >= 2 &&
            leaves.length <= AutomationLimits.maxTriggers &&
            !leaves.any((t) => t is CombinedTrigger) &&
            (match == TriggerMatch.all
                ? withinSeconds != null &&
                      withinSeconds >= 1 &&
                      withinSeconds <= AutomationLimits.maxWithin
                : withinSeconds == null && !inOrder),
      _ => true,
    };
    final conditionsOk =
        r.conditions.cameras.length <= AutomationLimits.maxCameraConditions &&
        r.conditions.cameras.every(
          (c) =>
              c.kind != null &&
              c.kind!.needsDetections ==
                  (c.detections.isNotEmpty && c.withinSeconds != null),
        );
    final valid =
        r.name.trim().isNotEmpty &&
        r.name.trim().length <= AutomationLimits.maxName &&
        r.actions.isNotEmpty &&
        r.actions.length <= AutomationLimits.maxSteps &&
        r.cooldownSeconds >= AutomationLimits.minCooldown &&
        camerasOk &&
        combinedOk &&
        conditionsOk &&
        leaves.every(
          (t) => switch (t) {
            DetectionTrigger(:final detections) => detections.isNotEmpty,
            _ => true,
          },
        ) &&
        (r.trigger.modes.isEmpty || r.conditions.mode == null);
    return valid ? null : Err(_refused('invalid_request'));
  }

  /// [r] as the hub shows it: secrets kept on the side, `hasSecret`.
  Automation _shown(
    String id,
    AutomationRequest r, {
    required DateTime createdAt,
    AutomationRun? lastRun,
    Map<String, String> before = const {},
  }) {
    final secrets = <String, String>{};
    final steps = [
      for (final s in r.actions)
        if (s.action case final WebhookAction w)
          s.copyWith(
            action: () {
              final key = '${w.url}|${w.header}';
              final secret = w.secret ?? before[key];
              if (secret != null && secret.isNotEmpty) secrets[key] = secret;
              return WebhookAction(
                url: w.url,
                header: w.header,
                hasSecret: secrets.containsKey(key),
              );
            }(),
          )
        else
          s,
    ];
    _automationSecrets[id] = secrets;
    return Automation(
      id: id,
      name: r.name.trim(),
      enabled: r.enabled,
      trigger: r.trigger,
      conditions: r.conditions,
      cooldownSeconds: r.cooldownSeconds,
      actions: steps,
      lastRun: lastRun,
      createdAt: createdAt,
    );
  }

  bool get _demoEmail {
    final e = _hubEmail ?? demoHubEmail();
    return e.available &&
        e.server.isNotEmpty &&
        e.from.isNotEmpty &&
        e.recipients.isNotEmpty;
  }

  @override
  Future<Result<AutomationList>> automations() async {
    await _wait(0.5);
    if (_managersOnly<AutomationList>() case final err?) return err;
    return Ok(
      AutomationList(
        automations: _automationRules,
        mqtt: mqttBridge,
        email: _demoEmail,
      ),
    );
  }

  @override
  Future<Result<Automation>> createAutomation(AutomationRequest request) async {
    await _wait(0.6);
    if (_managersOnly<Automation>() case final err?) return err;
    if (_invalidAutomation<Automation>(request) case final err?) return err;
    final id =
        '0192a8f0-0000-7000-8000-${(0xa0000 + ++_seq).toRadixString(16).padLeft(12, '0')}';
    final rule = _shown(id, request, createdAt: _clock.now());
    _automationRules = [..._automationRules, rule];
    automationWrites.add((id, request));
    _log(
      'Pixel 9',
      AuditAction.automationChanged,
      detail: 'created',
      subject: rule.name,
      device: true,
    );
    return Ok(rule);
  }

  @override
  Future<Result<Automation>> updateAutomation(
    String id,
    AutomationRequest request,
  ) async {
    await _wait(0.6);
    if (_managersOnly<Automation>() case final err?) return err;
    final i = _automationRules.indexWhere((a) => a.id == id);
    if (i < 0) return _missing();
    if (_invalidAutomation<Automation>(request) case final err?) return err;
    final old = _automationRules[i];
    final rule = _shown(
      id,
      request,
      createdAt: old.createdAt,
      lastRun: old.lastRun,
      before: _automationSecrets[id] ?? const {},
    );
    _automationRules = [..._automationRules]..[i] = rule;
    automationWrites.add((id, request));
    _log(
      'Pixel 9',
      AuditAction.automationChanged,
      detail: 'changed',
      subject: rule.name,
      device: true,
    );
    return Ok(rule);
  }

  @override
  Future<Result<Automation>> setAutomationEnabled(
    String id, {
    required bool enabled,
  }) async {
    await _wait(0.4);
    if (_managersOnly<Automation>() case final err?) return err;
    final i = _automationRules.indexWhere((a) => a.id == id);
    if (i < 0) return _missing();
    final rule = _automationRules[i].copyWith(enabled: enabled);
    _automationRules = [..._automationRules]..[i] = rule;
    automationWrites.add((id, AutomationPatch(enabled: enabled)));
    _log(
      'Pixel 9',
      AuditAction.automationChanged,
      detail: enabled ? 'on' : 'off',
      subject: rule.name,
      device: true,
    );
    return Ok(rule);
  }

  @override
  Future<Result<void>> deleteAutomation(String id) async {
    await _wait(0.4);
    if (_managersOnly<void>() case final err?) return err;
    final rule = _automationRules.where((a) => a.id == id).firstOrNull;
    if (rule == null) return _missing();
    _automationRules = [..._automationRules]..remove(rule);
    _automationSecrets.remove(id);
    automationWrites.add((id, 'delete'));
    _log(
      'Pixel 9',
      AuditAction.automationChanged,
      detail: 'deleted',
      subject: rule.name,
      device: true,
    );
    return const Ok(null);
  }

  @override
  Future<Result<AutomationRun>> testAutomation(String id) async {
    await _wait(1.5);
    if (_managersOnly<AutomationRun>() case final err?) return err;
    final i = _automationRules.indexWhere((a) => a.id == id);
    if (i < 0) return _missing();
    final rule = _automationRules[i];
    final run = DemoAutomations.testRun(rule.toRequest(), _clock.now());
    _automationRules = [..._automationRules]..[i] = rule.copyWith(lastRun: run);
    automationWrites.add((id, 'test'));
    _log(
      'Automation',
      AuditAction.automationRan,
      detail: 'test',
      subject: rule.name,
    );
    return Ok(run);
  }

  final _timelapses = <String, Timelapse>{};

  Result<Timelapse> _timelapseOf(String cameraId) {
    final camera = _find(cameraId);
    if (camera == null) return _missing();
    return Ok(
      _timelapses.putIfAbsent(
        cameraId,
        () => DemoAutomations.timelapse(camera, _clock.now()),
      ),
    );
  }

  @override
  Future<Result<Timelapse>> timelapse(String cameraId) async {
    await _wait(0.5);
    if (_managersOnly<Timelapse>() case final err?) return err;
    return _timelapseOf(cameraId);
  }

  @override
  Future<Result<Timelapse>> setTimelapse(
    String cameraId,
    TimelapseSettings settings,
  ) async {
    await _wait(0.5);
    if (_managersOnly<Timelapse>() case final err?) return err;
    final current = _timelapseOf(cameraId);
    if (current case Err(:final failure)) return Err(failure);
    final t = current.valueOrNull!;
    if (!t.available) return Err(_refused('unsupported'));
    final daily = settings.daily;
    if (settings.frames > 50000 ||
        (daily != null &&
            settings.spanMinutes > TimelapseSettings.maxDailySpan)) {
      return Err(_refused('invalid_request'));
    }
    final next = t.copyWith(settings: settings);
    _timelapses[cameraId] = next;
    automationWrites.add((cameraId, settings));
    return Ok(next);
  }

  @override
  Future<Result<Timelapse>> startTimelapse(String cameraId) async {
    await _wait(0.8);
    if (_managersOnly<Timelapse>() case final err?) return err;
    final current = _timelapseOf(cameraId);
    if (current case Err(:final failure)) return Err(failure);
    final t = current.valueOrNull!;
    if (!t.available) return Err(_refused('unsupported'));
    if (t.running != null) return Ok(t);
    if (_find(cameraId)?.status == CameraStatus.privacy) {
      return const Err(_privacy);
    }
    final now = _clock.now();
    final next = t.copyWith(
      running: TimelapseRun(
        clipId:
            '0192a8f0-0000-7000-8000-${(0xf0000 + ++_seq).toRadixString(16).padLeft(12, '0')}',
        startedAt: now,
        endsAt: now.add(Duration(minutes: t.settings.spanMinutes)),
        stream: t.settings.stream,
      ),
    );
    _timelapses[cameraId] = next;
    automationWrites.add((cameraId, 'start'));
    return Ok(next);
  }

  @override
  Future<Result<Timelapse>> stopTimelapse(String cameraId) async {
    await _wait(0.5);
    if (_managersOnly<Timelapse>() case final err?) return err;
    final current = _timelapseOf(cameraId);
    if (current case Err(:final failure)) return Err(failure);
    final next = current.valueOrNull!.copyWith(clearRunning: true);
    _timelapses[cameraId] = next;
    automationWrites.add((cameraId, 'stop'));
    return Ok(next);
  }

  @override
  Future<void> dispose() async {
    _ticker?.cancel();
    for (final t in _timers) {
      t.cancel();
    }
    unawaited(_updates.close());
  }
}
