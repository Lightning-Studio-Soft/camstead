import 'dart:math' as math;

import 'package:camstead/core/api/dto/camera_rules_dto.dart';
import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/demo_ivideon.dart';
import 'package:camstead/core/hub/demo_nest.dart';
import 'package:camstead/core/hub/demo_simplisafe.dart';
import 'package:camstead/core/hub/demo_tuya.dart';
import 'package:camstead/core/hub/demo_verkada.dart';
import 'package:camstead/core/hub/demo_vivint.dart';

/// The demo hub's content: four cameras (one offline) and a few days of
/// events, generated deterministically relative to "now" so screenshots and
/// goldens are stable. Pictures are bundled in `assets/demo/`
/// (rendered by `make demo-assets`).
abstract final class DemoHub {
  static const hubId = '0192a8f0-0000-7000-8000-00000000de01';
  static const livingId = '0192a8f0-0000-7000-8000-00000000dc01';
  static const doorId = '0192a8f0-0000-7000-8000-00000000dc02';
  static const yardId = '0192a8f0-0000-7000-8000-00000000dc03';
  static const garageId = '0192a8f0-0000-7000-8000-00000000dc04';

  /// A Wyze camera whose video comes from home over TUTK first (ADR 0082),
  /// Wyze's cloud only when it can't be reached there (tests).
  static const wyzeHomeId = '0192a8f0-0000-7000-8000-00000000de02';

  /// What it can do: video and talk at home, the cloud's way off.
  static const wyzeHome = CameraCapabilities(
    talk: true,
    audio: true,
    snapshot: true,
    detections: [Detection.motion, Detection.person],
    cloudVideo: 'wyze',
    localVideo: true,
  );

  /// A Ring account's doorbell and camera, once added through Ring's
  /// sign-in (ADR 0061; [ringAccount]).
  static const ringDoorId = '0192a8f0-0000-7000-8000-00000000dc61';
  static const ringDriveId = '0192a8f0-0000-7000-8000-00000000dc62';

  /// An Arlo account's cameras (two on a base station) and doorbell, once
  /// added through Arlo's sign-in (ADR 0065; [arloAccount]).
  static const arloYardId = '0192a8f0-0000-7000-8000-00000000dc71';
  static const arloGarageId = '0192a8f0-0000-7000-8000-00000000dc72';
  static const arloDoorId = '0192a8f0-0000-7000-8000-00000000dc73';

  /// A Blink account's cameras (two on a Sync Module), Mini and doorbell,
  /// once added through Blink's sign-in (ADR 0066; [blinkAccount]).
  static const blinkYardId = '0192a8f0-0000-7000-8000-00000000dc81';
  static const blinkDriveId = '0192a8f0-0000-7000-8000-00000000dc82';
  static const blinkHallId = '0192a8f0-0000-7000-8000-00000000dc83';
  static const blinkDoorId = '0192a8f0-0000-7000-8000-00000000dc84';
  static const outsideGroupId = '0192a8f0-0000-7000-8000-00000000da01';
  static const indoorsGroupId = '0192a8f0-0000-7000-8000-00000000da02';
  static const publicKey = 'Zm9vYmFyYmF6cXV4Zm9vYmFyYmF6cXV4Zm9vYmFyYmE';

  /// Scene picture per camera (`assets/demo/<scene>.png`).
  static const Map<String, String> scenes = {
    livingId: 'living',
    doorId: 'door',
    yardId: 'yard',
    garageId: 'garage',
    // Google Nest's (ADR 0064).
    DemoNest.doorId: 'door',
    DemoNest.cameraId: 'garage',
    ringDoorId: 'door',
    ringDriveId: 'yard',
    arloYardId: 'yard',
    arloGarageId: 'garage',
    arloDoorId: 'door',
    blinkYardId: 'yard',
    blinkDriveId: 'garage',
    blinkHallId: 'living',
    blinkDoorId: 'door',
    // Tuya's, through its cloud (ADR 0067).
    DemoTuya.cameraId: 'garage',
    DemoTuya.doorId: 'door',
    // SimpliSafe's (ADR 0068).
    DemoSimplisafe.indoorId: 'living',
    DemoSimplisafe.outdoorId: 'yard',
    DemoSimplisafe.doorId: 'door',
    // Vivint's, on the home network (ADR 0072).
    DemoVivint.doorId: 'door',
    DemoVivint.yardId: 'yard',
    DemoVivint.garageId: 'garage',
    // Verkada's, through its cloud (ADR 0073).
    DemoVerkada.lobbyId: 'living',
    DemoVerkada.dockId: 'garage',
    DemoVerkada.deskId: 'door',
    // Ivideon's, through its cloud (ADR 0101).
    DemoIvideon.shopId: 'living',
    DemoIvideon.backId: 'garage',
  };

  /// The kinds each scene has a picture for (`<scene>_<kind>.png`).
  static const sceneKinds = {
    'living': ['person', 'pet'],
    'door': ['person'],
    'yard': ['person', 'pet', 'vehicle'],
    'garage': <String>[],
  };

  /// The bundled clip of [kind] on a camera (`assets/demo/clip_<scene>_<kind>.mp4`:
  /// the empty scene, then the subject walks in), so the video always shows
  /// what its card says. Null for motion and scenes without that subject.
  static String? clipAsset(String cameraId, String kind) {
    final scene = scenes[cameraId];
    final k = kind == Detection.visitor ? Detection.person : kind;
    if (scene == null || !(sceneKinds[scene] ?? const []).contains(k)) {
      return null;
    }
    return 'assets/demo/clip_${scene}_$k.mp4';
  }

  /// The demo clip id that goes with an event id.
  static String clipIdFor(String eventId) =>
      '${eventId.substring(0, 24)}c${eventId.substring(25)}';

  static String sceneAsset(String cameraId) =>
      'assets/demo/${scenes[cameraId] ?? 'living'}.png';

  /// The picture for an event: the scene with the subject in it, or the bare
  /// scene for motion.
  static String eventAsset(String cameraId, String kind) {
    final scene = scenes[cameraId] ?? 'living';
    final k = kind == Detection.visitor ? Detection.person : kind;
    return (sceneKinds[scene] ?? const []).contains(k)
        ? 'assets/demo/${scene}_$k.png'
        : 'assets/demo/$scene.png';
  }

  static HubInfo hub(
    DateTime now, {
    required int cameraCount,
    HubMode mode = HubMode.home,
  }) => HubInfo(
    id: hubId,
    name: 'Home',
    version: '0.1.0',
    time: now,
    cameraCount: cameraCount,
    mode: mode,
    publicKey: publicKey,
  );

  static const _sub = StreamInfo(
    id: 'sub',
    codec: 'h264',
    width: 896,
    height: 512,
    fps: 10,
    bitrateKbps: 1024,
  );

  static List<Camera> cameras(DateTime now) => [
    Camera(
      id: livingId,
      name: 'Living Room',
      brand: 'reolink',
      model: 'E1 Pro',
      firmware: 'v3.1.0.4417_2412122130',
      host: '192.168.1.157',
      status: CameraStatus.online,
      capabilities: const CameraCapabilities(
        ptz: PtzCapabilities(
          pan: true,
          tilt: true,
          presets: true,
          guard: true,
          tracking: true,
          calibrate: true,
        ),
        siren: true,
        audio: true,
        talk: true,
        snapshot: true,
        detections: [Detection.motion, Detection.person, Detection.pet],
        privacy: true,
        sdCard: true,
        // Like the test E1 Pro: it can upload its own video (ADR 0034).
        selfUpload: true,
        detectionSettings: true,
        privacyMasks: true,
        cameraEmail: true,
        cameraFtp: true,
        sirenSettings: true,
        // Camera administration and network (2026-10-17, ADR 0041).
        admin: AdminCapabilities(
          users: true,
          time: true,
          firmware: true,
          restart: true,
          factoryReset: true,
          network: true,
          // Its Wi-Fi (2026-10-18, ADR 0045).
          wifi: true,
        ),
        // ---- media and storage (2026-10-17): its card, speaker and talk.
        card: true,
        sounds: true,
      ),
      streams: const [
        StreamInfo(
          id: 'main',
          codec: 'h264',
          width: 2880,
          height: 1616,
          fps: 20,
          bitrateKbps: 3072,
        ),
        _sub,
      ],
      activity: const {'motion': true, 'person': false, 'pet': true},
      lastEventAt: now.subtract(const Duration(minutes: 2)),
    ),
    Camera(
      id: doorId,
      name: 'Front Door',
      brand: 'reolink',
      model: 'Video Doorbell',
      firmware: 'v3.0.0.3142',
      host: '192.168.1.158',
      status: CameraStatus.online,
      capabilities: const CameraCapabilities(
        snapshot: true,
        talk: true,
        detections: [Detection.motion, Detection.person, Detection.visitor],
        // ---- media and storage (2026-10-17): its button sound, chimes.
        sounds: true,
      ),
      streams: const [
        StreamInfo(
          id: 'main',
          codec: 'h264',
          width: 2560,
          height: 1920,
          fps: 15,
          bitrateKbps: 2048,
        ),
        StreamInfo(
          id: 'sub',
          codec: 'h264',
          width: 640,
          height: 480,
          fps: 10,
          bitrateKbps: 512,
        ),
      ],
      activity: const {'motion': false, 'person': true, 'visitor': false},
      lastEventAt: now.subtract(const Duration(minutes: 14)),
    ),
    Camera(
      id: yardId,
      name: 'Backyard',
      brand: 'reolink',
      model: 'RLC-811A',
      firmware: 'v3.1.0.2368',
      host: '192.168.1.159',
      status: CameraStatus.online,
      capabilities: const CameraCapabilities(
        siren: true,
        light: true,
        snapshot: true,
        detections: [
          Detection.motion,
          Detection.person,
          Detection.vehicle,
          Detection.pet,
        ],
        detectionSettings: true,
        privacyMasks: true,
        cameraEmail: true,
        cameraFtp: true,
        sirenSettings: true,
        lightSettings: true,
        admin: AdminCapabilities(
          users: true,
          time: true,
          firmware: true,
          restart: true,
          factoryReset: true,
          network: true,
        ),
        // Its own rules, made in Reolink's app (ADR 0042).
        cameraRules: true,
      ),
      streams: const [
        StreamInfo(
          id: 'main',
          codec: 'h264',
          width: 3840,
          height: 2160,
          fps: 20,
          bitrateKbps: 6144,
        ),
        _sub,
      ],
      activity: const {
        'motion': false,
        'person': false,
        'vehicle': false,
        'pet': false,
      },
      lastEventAt: now.subtract(const Duration(hours: 1, minutes: 5)),
    ),
    Camera(
      id: garageId,
      name: 'Garage',
      brand: 'reolink',
      model: 'E1 Outdoor',
      host: '192.168.1.160',
      status: CameraStatus.offline,
      capabilities: const CameraCapabilities(),
      lastEventAt: now.subtract(const Duration(days: 1, hours: 3)),
    ),
  ];

  /// Events over the last three days, newest first. Same output for the
  /// same [now].
  static List<HubEvent> events(DateTime now) {
    final rng = math.Random(42);
    final online = cameras(now)
        .where((c) => c.capabilities.detections.isNotEmpty);
    final out = <HubEvent>[];
    var t = now.subtract(const Duration(minutes: 2));
    var n = 0;
    while (now.difference(t) < const Duration(days: 3)) {
      final camera = online.elementAt(rng.nextInt(online.length));
      final kinds = camera.capabilities.detections;
      final kind = kinds[rng.nextInt(kinds.length)];
      final length = Duration(seconds: 8 + rng.nextInt(50));
      n++;
      out.add(
        HubEvent(
          id: '0192a8f0-0000-7000-8000-${(0xe0000 + n).toRadixString(16).padLeft(12, '0')}',
          cameraId: camera.id,
          kind: kind,
          startedAt: t,
          endedAt: n == 1 ? null : t.add(length),
          hasSnapshot: kind != Detection.motion || rng.nextBool(),
          hasClip: clipAsset(camera.id, kind) != null,
          clipId: clipAsset(camera.id, kind) != null
              ? clipIdFor(
                  '0192a8f0-0000-7000-8000-${(0xe0000 + n).toRadixString(16).padLeft(12, '0')}',
                )
              : null,
        ),
      );
      t = t.subtract(Duration(minutes: 11 + rng.nextInt(140)));
    }
    return out;
  }

  static List<Device> devices(DateTime now) => [
    Device(
      id: '0192a8f0-0000-7000-8000-00000000dd01',
      name: 'Pixel 9',
      platform: 'android',
      role: HubRole.owner,
      pairedAt: now.subtract(const Duration(days: 12)),
      lastSeenAt: now,
      current: true,
    ),
    Device(
      id: '0192a8f0-0000-7000-8000-00000000dd02',
      name: "Sam's iPhone",
      platform: 'ios',
      role: HubRole.member,
      pairedAt: now.subtract(const Duration(days: 9)),
      lastSeenAt: now.subtract(const Duration(hours: 3)),
      presence: DevicePresence(
        home: false,
        at: now.subtract(const Duration(hours: 3)),
      ),
    ),
    Device(
      id: '0192a8f0-0000-7000-8000-00000000dd03',
      name: "Mum's iPad",
      platform: 'ios',
      role: HubRole.viewer,
      pairedAt: now.subtract(const Duration(days: 6)),
      lastSeenAt: now.subtract(const Duration(days: 1)),
      scope: const Scope(all: false, groups: [outsideGroupId]),
      // Per camera (ADR 0046): both at the door, history only on the yard.
      cameraPermissions: const {yardId: DevicePermissions(live: false)},
    ),
    Device(
      id: '0192a8f0-0000-7000-8000-00000000dd04',
      name: 'Dog walker',
      platform: 'android',
      role: HubRole.guest,
      pairedAt: now.subtract(const Duration(days: 2)),
      lastSeenAt: now.subtract(const Duration(minutes: 2)),
      scope: const Scope(all: false, cameras: [yardId]),
      // Share device v2 (ADR 0042): live view only, watching right now.
      permissions: const DevicePermissions(history: false),
      watching: const [yardId],
      guest: GuestAccess(
        until: DateTime.utc(
          now.year,
          now.month,
          now.day,
        ).add(const Duration(days: 14)),
        hours: const GuestHours(
          days: [
            Weekday.mon,
            Weekday.tue,
            Weekday.wed,
            Weekday.thu,
            Weekday.fri,
          ],
          start: '09:00',
          end: '17:00',
          timeZone: 'UTC',
        ),
      ),
    ),
  ];

  /// The Backyard camera's own rules, made in Reolink's app (ADR 0042).
  static const cameraRules = CameraRules(
    rules: [
      CameraRule(id: 0, name: 'Night alarm', enabled: true),
      CameraRule(id: 3, name: 'Porch light', enabled: false),
    ],
  );

  /// Two groups: the doorbell and yard outside, the living room inside.
  /// The garage camera is in none.
  static List<Group> groups() => const [
    Group(id: outsideGroupId, name: 'Outside', cameraIds: [doorId, yardId]),
    Group(id: indoorsGroupId, name: 'Indoors', cameraIds: [livingId]),
  ];

  /// Days of [now]'s month, up to today, with SD recordings: the last five.
  static List<int> recordingDays(DateTime now, DateTime month) {
    final today = now.toLocal();
    if (month.year != today.year || month.month != today.month) return [];
    return [
      for (var d = today.day - 4; d <= today.day; d++)
        if (d >= 1) d,
    ];
  }

  /// A day's SD recordings on the Living Room camera: short motion files at
  /// the same times every day, none in the future.
  static List<Recording> recordings(
    String cameraId,
    DateTime day,
    DateTime now,
  ) {
    if (cameraId != livingId) return [];
    const times = [
      (6, 52, 29),
      (7, 41, 31),
      (8, 15, 24),
      (8, 16, 30),
      (12, 3, 28),
      (12, 47, 33),
      (15, 22, 26),
      (17, 58, 30),
      (18, 2, 35),
      (19, 30, 29),
      (21, 14, 27),
      (23, 35, 26),
    ];
    final local = day.toLocal();
    return [
      for (final (i, (h, m, secs)) in times.indexed)
        if (DateTime(local.year, local.month, local.day, h, m).isBefore(now))
          Recording(
            id: 'demo-${local.year}${local.month}${local.day}-$i',
            start: DateTime(local.year, local.month, local.day, h, m).toUtc(),
            end: DateTime(
              local.year,
              local.month,
              local.day,
              h,
              m,
              secs,
            ).toUtc(),
            sizeBytes: 880000 + i * 1300,
          ),
    ];
  }

  /// A day of activity, newest first.
  static List<AuditEntry> audit(DateTime now) {
    const pixel = '0192a8f0-0000-7000-8000-00000000dd01';
    const sam = '0192a8f0-0000-7000-8000-00000000dd02';
    var n = 0;
    AuditEntry e(
      Duration ago,
      String actor,
      AuditAction action, {
      String? device,
      String? subject,
      String? subjectId,
      String? detail,
    }) {
      n++;
      return AuditEntry(
        id: '0192a8f0-0000-7000-8000-0000000a${(100 - n).toString().padLeft(4, '0')}',
        at: now.subtract(ago),
        actor: actor,
        deviceId: device,
        action: action,
        subject: subject,
        subjectId: subjectId,
        detail: detail,
      );
    }

    return [
      e(
        const Duration(minutes: 4),
        'Pixel 9',
        AuditAction.watched,
        device: pixel,
        subject: 'Front Door',
        subjectId: doorId,
        detail: 'main',
      ),
      e(
        const Duration(minutes: 38),
        "Sam's iPhone is home",
        AuditAction.mode,
        detail: 'home',
      ),
      e(
        const Duration(hours: 2, minutes: 5),
        "Sam's iPhone",
        AuditAction.light,
        device: sam,
        subject: 'Backyard',
        subjectId: yardId,
        detail: 'on',
      ),
      e(
        const Duration(hours: 5),
        'Everyone left',
        AuditAction.mode,
        detail: 'away',
      ),
      e(
        const Duration(hours: 6),
        'Pixel 9',
        AuditAction.privacy,
        device: pixel,
        subject: 'Living Room',
        subjectId: livingId,
        detail: 'off',
      ),
      e(
        const Duration(hours: 26),
        'Pixel 9',
        AuditAction.cameraAdded,
        device: pixel,
        subject: 'Garage',
        subjectId: garageId,
      ),
      e(
        const Duration(hours: 27),
        "Sam's iPhone",
        AuditAction.paired,
        device: sam,
        detail: 'member',
      ),
    ];
  }

  /// Clips copied to a NAS folder, the hub keeping two days.
  static StorageTarget storageTarget(DateTime now) => StorageTarget(
    target: const FolderTarget(path: '/mnt/nas/camstead'),
    status: TargetStatus(
      pending: 1,
      copied: 87,
      lastCopyAt: now.subtract(const Duration(minutes: 2)),
    ),
  );

  /// Weekday working hours away, and the household rule on.
  static const automation = ModeAutomation(
    presence: true,
    schedule: [
      ScheduleRule(
        days: [Weekday.mon, Weekday.tue, Weekday.wed, Weekday.thu, Weekday.fri],
        start: '09:00',
        end: '17:30',
        mode: HubMode.away,
      ),
      ScheduleRule(
        days: [Weekday.fri, Weekday.sat],
        start: '23:00',
        end: '07:00',
        mode: HubMode.home,
      ),
    ],
    timeZone: 'Europe/Lisbon',
  );

  /// What the demo hub measured of each camera (cloud recording prices).
  static CameraUsage cloudUsage(String cameraId) => switch (cameraId) {
    livingId => const CameraUsage(
      mainBps: 2850000,
      subBps: 486000,
      eventsPerDay: 37,
      eventSecondsPerDay: 702,
      awayPermille: 412,
    ),
    doorId => const CameraUsage(
      mainBps: 2048000,
      subBps: 512000,
      eventsPerDay: 64,
      eventSecondsPerDay: 1480,
      awayPermille: 412,
    ),
    yardId => const CameraUsage(
      mainBps: 3072000,
      subBps: 1024000,
      eventsPerDay: 22,
      eventSecondsPerDay: 540,
      awayPermille: 412,
    ),
    _ => const CameraUsage(
      mainBps: 3000000,
      subBps: 512000,
      eventsPerDay: 50,
      eventSecondsPerDay: 1250,
      awayPermille: 412,
      estimated: [
        UsageField.mainBps,
        UsageField.subBps,
        UsageField.eventsPerDay,
        UsageField.eventSecondsPerDay,
      ],
    ),
  };

  /// The Living Room's demo plan: Standard event clips, two weeks.
  static const livingPlan = [
    StreamPlan(
      stream: StreamKind.sub,
      record: RecordWhat.events,
      retentionDays: 14,
    ),
  ];

  /// The Front Door's demo plan: HD event clips, a month.
  static const doorPlan = [
    StreamPlan(
      stream: StreamKind.main,
      record: RecordWhat.events,
      retentionDays: 30,
    ),
  ];

  /// When the Front Door's plan ended, for a demo that shows it ended (its
  /// clips stay 30 days).
  static DateTime doorEndedAt(DateTime now) =>
      now.subtract(const Duration(days: 18));

  /// Cloud recording on the demo hub: the Living Room and the Front
  /// Door upload, the yard and garage have none.
  /// [doorEnded]: the Front Door's plan ended instead (the screens and tests
  /// that show that state).
  static CloudRecording cloudRecording(
    DateTime now, {
    bool doorEnded = false,
  }) => CloudRecording(
    available: true,
    checkedAt: now.subtract(const Duration(minutes: 4)),
    timeZone: 'America/New_York',
    cameras: [
      CloudRecordingCamera(
        cameraId: livingId,
        state: CloudCameraState.active,
        streams: livingPlan,
        singleStream: true,
        usage: cloudUsage(livingId),
        upload: UploadStatus(
          uploaded: 412,
          uploadedBytes: 1502331904,
          lastUploadAt: now.subtract(const Duration(minutes: 2)),
        ),
      ),
      CloudRecordingCamera(
        cameraId: doorId,
        state: doorEnded ? CloudCameraState.ended : CloudCameraState.active,
        streams: doorPlan,
        endedAt: doorEnded ? doorEndedAt(now) : null,
        deleteAt: doorEnded
            ? doorEndedAt(now).add(const Duration(days: 30))
            : null,
        usage: cloudUsage(doorId),
        upload: UploadStatus(
          uploaded: 980,
          uploadedBytes: 3621000000,
          lastUploadAt: doorEnded
              ? doorEndedAt(now)
              : now.subtract(const Duration(minutes: 3)),
        ),
      ),
      CloudRecordingCamera(
        cameraId: yardId,
        state: CloudCameraState.off,
        usage: cloudUsage(yardId),
      ),
      CloudRecordingCamera(
        cameraId: garageId,
        state: CloudCameraState.off,
        usage: cloudUsage(garageId),
      ),
    ],
  );

  /// Days of [month] with cloud clips: the Living Room's last five days,
  /// and the Front Door's.
  static List<int> cloudClipDays(
    String cameraId,
    DateTime now,
    DateTime month,
  ) {
    final last = now.toLocal();
    if (cameraId != livingId && cameraId != doorId) return [];
    if (month.year != last.year || month.month != last.month) return [];
    return [
      for (var d = last.day - 4; d <= last.day; d++)
        if (d >= 1) d,
    ];
  }

  /// A day's cloud clips: an event clip at each of the day's SD recording
  /// times (sealed by the hub), newest first, none in the future.
  static List<CloudClip> cloudClips(
    String cameraId,
    DateTime day,
    DateTime now,
  ) {
    if (cameraId != livingId && cameraId != doorId) return [];
    final local = day.toLocal();
    final stream = cameraId == doorId ? StreamKind.main : StreamKind.sub;
    final rate = cloudUsage(cameraId).bps(stream);
    final list = [
      for (final (i, r) in recordings(livingId, day, now).indexed)
        CloudClip(
          id:
              'r${cameraId == doorId ? 30 : 14}~${stream.name}~'
              '${local.year}-${local.month.toString().padLeft(2, '0')}-'
              '${local.day.toString().padLeft(2, '0')}~'
              '${r.start.millisecondsSinceEpoch}_${r.duration.inMilliseconds}_e_'
              '0192a8f0-0000-7000-8000-${(0xce000 + i).toRadixString(16).padLeft(12, '0')}.mp4.sealed',
          cameraId: cameraId,
          stream: stream,
          kind: CloudClipKind.event,
          startedAt: r.start,
          durationMs: r.duration.inMilliseconds,
          sizeBytes: rate * r.duration.inSeconds ~/ 8 + 40 + i * 1300,
        ),
    ];
    return list.reversed.toList();
  }

  static List<DiscoveredDevice> discovered() => const [
    DiscoveredDevice(
      host: '192.168.1.157',
      brand: 'reolink',
      name: 'Living Room',
      model: 'E1 Pro',
      added: true,
    ),
    DiscoveredDevice(
      host: '192.168.1.161',
      brand: 'reolink',
      name: 'Side Gate',
      model: 'Argus 3',
      added: false,
    ),
    DiscoveredDevice(host: '192.168.1.162', brand: 'reolink', added: false),
    // Discovery can't tell an NVR before login: it looks like any address.
    DiscoveredDevice(host: nvrHost, brand: 'reolink', added: false),
    // Other brands, by their fingerprints (ADR 0052): a Hikvision found by
    // its SADP reply, a Tapo by its ports, and an RTSP server of no
    // brand the hub knows.
    DiscoveredDevice(
      host: '192.168.1.64',
      brand: 'rtsp',
      model: 'DS-2CD2143G2-I',
      added: false,
      preset: 'hikvision',
      brandName: 'Hikvision',
    ),
    DiscoveredDevice(
      host: '192.168.1.70',
      brand: 'onvif',
      name: 'TP-Link',
      model: 'C200',
      added: false,
      preset: 'tapo',
      brandName: 'TP-Link Tapo',
    ),
    DiscoveredDevice(host: '192.168.1.90', brand: 'rtsp', added: false),
  ];

  /// The demo NVR (`choose_channel` when added without a channel).
  static const nvrHost = '192.168.1.180';

  /// The demo's HomeKit camera code (ADR 0062; HAP-python's example
  /// code), and the address of one still in Apple Home.
  static const homekitCode = '031-45-154';
  static const homekitInAppleHomeHost = '192.168.1.43';

  /// The setup code the demo hub takes for a Matter camera (ADR 0063): the
  /// spec's test device's manual code, and where it's found without an
  /// address.
  static const matterCode = '34970112332';
  static const matterHost = '192.168.1.81';

  /// What the demo NVR lists: three cameras (one battery camera on Wi-Fi),
  /// one offline and four empty channels.
  static DeviceChannels nvr({Set<int> added = const {}}) {
    DeviceChannel channel(
      int n,
      String name, {
      String? model,
      bool online = true,
      CameraCapabilities capabilities = const CameraCapabilities(),
    }) => DeviceChannel(
      channel: n,
      name: name,
      online: online,
      model: model,
      added: added.contains(n),
      capabilities: capabilities,
    );
    return DeviceChannels(
      kind: DeviceKind.nvr,
      name: 'NVR',
      model: 'RLN8-410',
      channels: [
        channel(
          0,
          'Driveway',
          model: 'RLC-810A',
          capabilities: const CameraCapabilities(
            siren: true,
            snapshot: true,
            detections: [Detection.motion, Detection.person, Detection.vehicle],
          ),
        ),
        channel(
          1,
          'Back Garden',
          model: 'TrackMix PoE',
          capabilities: const CameraCapabilities(
            ptz: PtzCapabilities(pan: true, tilt: true, zoom: true),
            siren: true,
            light: true,
            snapshot: true,
            detections: [Detection.motion, Detection.person, Detection.pet],
          ),
        ),
        channel(
          2,
          'Shed',
          model: 'Argus 4 Pro',
          capabilities: const CameraCapabilities(
            snapshot: true,
            battery: true,
            detections: [Detection.motion, Detection.person],
          ),
        ),
        channel(3, 'Side Path', model: 'RLC-510A', online: false),
        for (var n = 4; n < 8; n++)
          channel(n, 'Channel ${n + 1}', online: false),
      ],
    );
  }

  /// A Ring account's cameras and doorbells (ADR 0061: `choose_channel`
  /// once signed in), whatever account signs in.
  static DeviceChannels ringAccount({Set<int> added = const {}}) =>
      DeviceChannels(
        kind: DeviceKind.account,
        name: 'Ring',
        channels: [
          DeviceChannel(
            channel: 0,
            name: 'Front Porch',
            online: true,
            model: 'Battery Doorbell Plus',
            added: added.contains(0),
            capabilities: ringDoorbell,
          ),
          DeviceChannel(
            channel: 1,
            name: 'Driveway',
            online: true,
            model: 'Spotlight Cam',
            added: added.contains(1),
            capabilities: const CameraCapabilities(
              siren: true,
              light: true,
              talk: true,
              audio: true,
              snapshot: true,
              detections: [Detection.motion, Detection.person],
              cloudVideo: 'ring',
            ),
          ),
        ],
      );

  /// An Arlo account's cameras (ADR 0065: `choose_channel` once signed
  /// in): two on a base station, named with it, and a doorbell on Wi-Fi
  /// alone, whatever account signs in.
  static DeviceChannels arloAccount({Set<int> added = const {}}) =>
      DeviceChannels(
        kind: DeviceKind.account,
        name: 'Arlo',
        channels: [
          DeviceChannel(
            channel: 0,
            name: 'Back Yard',
            online: true,
            model: 'Pro 3, Home Base',
            added: added.contains(0),
            capabilities: arloCamera,
          ),
          DeviceChannel(
            channel: 1,
            name: 'Garage',
            online: true,
            model: 'Pro 4, Home Base',
            added: added.contains(1),
            capabilities: arloCamera,
          ),
          DeviceChannel(
            channel: 2,
            name: 'Front Door',
            online: true,
            model: 'Essential Video Doorbell',
            added: added.contains(2),
            capabilities: const CameraCapabilities(
              audio: true,
              snapshot: true,
              detections: [
                Detection.motion,
                Detection.person,
                Detection.visitor,
              ],
              battery: true,
              cloudVideo: 'arlo',
            ),
          ),
        ],
      );

  /// What an Arlo camera can do through Arlo's cloud (no talk).
  static const arloCamera = CameraCapabilities(
    audio: true,
    snapshot: true,
    detections: [Detection.motion, Detection.person],
    battery: true,
    cloudVideo: 'arlo',
  );

  /// A Blink account's cameras (ADR 0066): two on its Sync Module, named
  /// with it, a Mini and a doorbell, whatever account signs in.
  static DeviceChannels blinkAccount({Set<int> added = const {}}) {
    DeviceChannel channel(
      int n,
      String name,
      String model, {
      bool battery = true,
      bool doorbell = false,
    }) => DeviceChannel(
      channel: n,
      name: name,
      online: true,
      model: model,
      added: added.contains(n),
      capabilities: CameraCapabilities(
        audio: true,
        snapshot: true,
        detections: [Detection.motion, if (doorbell) Detection.visitor],
        battery: battery,
        cloudVideo: 'blink',
      ),
    );
    return DeviceChannels(
      kind: DeviceKind.account,
      name: 'Blink',
      channels: [
        channel(0, 'Back Yard', 'Outdoor 4, Home'),
        channel(1, 'Driveway', 'XT2, Home'),
        channel(2, 'Hallway', 'Mini', battery: false),
        channel(3, 'Front Door', 'Video Doorbell', doorbell: true),
      ],
    );
  }

  /// A Wyze account's cameras (ADR 0070), by name as the hub lists them: a
  /// Battery Cam Pro, a Video Doorbell v2 and a Cam v3, whatever account
  /// signs in.
  static DeviceChannels wyzeAccount({Set<int> added = const {}}) {
    DeviceChannel channel(
      int n,
      String name,
      String model, {
      bool battery = false,
      bool doorbell = false,
    }) => DeviceChannel(
      channel: n,
      name: name,
      online: true,
      model: model,
      added: added.contains(n),
      capabilities: CameraCapabilities(
        audio: true,
        snapshot: true,
        detections: [
          Detection.motion,
          Detection.person,
          Detection.vehicle,
          Detection.pet,
          if (doorbell) Detection.visitor,
        ],
        battery: battery,
        cloudVideo: 'wyze',
      ),
    );
    return DeviceChannels(
      kind: DeviceKind.account,
      name: 'Wyze',
      channels: [
        channel(0, 'Back Yard', 'Battery Cam Pro', battery: true),
        channel(1, 'Front Door', 'Video Doorbell v2', doorbell: true),
        channel(2, 'Front Porch', 'Cam v3'),
      ],
    );
  }

  /// The demo's Wyze cameras, once added (ADR 0070; [wyzeAccount]).
  static const wyzeYardId = '0192a8f0-0000-7000-8000-00000000dcd1';
  static const wyzeDoorId = '0192a8f0-0000-7000-8000-00000000dcd2';
  static const wyzePorchId = '0192a8f0-0000-7000-8000-00000000dcd3';

  /// A cloud account's cameras by its maker (ADR 0065, 0066, 0070), and
  /// the demo camera id of each channel; null for a maker the demo has
  /// none of.
  static (DeviceChannels, String Function(int))? cloudAccount(
    String maker, {
    Set<int> added = const {},
  }) => switch (maker) {
    'wyze' => (
      wyzeAccount(added: added),
      (n) => [wyzeYardId, wyzeDoorId, wyzePorchId][n.clamp(0, 2)],
    ),
    'arlo' => (
      arloAccount(added: added),
      (n) => [arloYardId, arloGarageId, arloDoorId][n.clamp(0, 2)],
    ),
    'blink' => (
      blinkAccount(added: added),
      (n) =>
          [blinkYardId, blinkDriveId, blinkHallId, blinkDoorId][n.clamp(0, 3)],
    ),
    _ => null,
  };

  /// What a Ring doorbell can do through Ring's cloud (talk goes back on
  /// the same session).
  static const ringDoorbell = CameraCapabilities(
    talk: true,
    audio: true,
    snapshot: true,
    detections: [Detection.motion, Detection.person, Detection.visitor],
    battery: true,
    cloudVideo: 'ring',
  );

  /// A UniFi Protect console's cameras (ADR 0056: `choose_channel` when the
  /// preset is added without one), whatever address it's given.
  /// A Tapo H200 and its battery cameras (ADR 0059), as the hub's `tapo`
  /// driver lists them.
  static DeviceChannels tapoHub({Set<int> added = const {}}) => DeviceChannels(
    kind: DeviceKind.hub,
    name: 'Tapo hub',
    model: 'H200',
    channels: [
      DeviceChannel(
        channel: 0,
        name: 'Garden',
        online: true,
        model: 'C420',
        added: added.contains(0),
        capabilities: const CameraCapabilities(
          battery: true,
          snapshot: true,
          talk: true,
          audio: true,
        ),
      ),
      DeviceChannel(
        channel: 1,
        name: 'Front door',
        online: true,
        model: 'D230',
        added: added.contains(1),
        capabilities: const CameraCapabilities(
          battery: true,
          snapshot: true,
          talk: true,
          audio: true,
          detections: [Detection.visitor],
        ),
      ),
    ],
  );

  static DeviceChannels unifiConsole({Set<int> added = const {}}) =>
      DeviceChannels(
        kind: DeviceKind.nvr,
        name: 'Home console',
        model: 'UCG-Max',
        channels: [
          DeviceChannel(
            channel: 0,
            name: 'Driveway',
            online: true,
            model: 'UVC G4 Bullet',
            added: added.contains(0),
            capabilities: const CameraCapabilities(
              snapshot: true,
              detections: [
                Detection.motion,
                Detection.person,
                Detection.vehicle,
                Detection.pet,
              ],
            ),
          ),
          DeviceChannel(
            channel: 1,
            name: 'Front door',
            online: true,
            model: 'UVC G4 Doorbell Pro',
            added: added.contains(1),
            capabilities: const CameraCapabilities(
              talk: true,
              snapshot: true,
              detections: [
                Detection.motion,
                Detection.person,
                Detection.visitor,
              ],
            ),
          ),
        ],
      );
}
