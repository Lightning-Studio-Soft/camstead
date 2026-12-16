import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/ptz_settings_dto.dart';
import 'package:camstead/core/hub/demo_hub.dart';

/// Demo PTZ presets, guard and patrol, siren and light settings: the demo
/// cameras as the hub would read them (contracts/hub-api.md). The living
/// room is the test E1 Pro (presets, guard, tracking, no patrol); the
/// backyard has a floodlight.

PtzPresets demoPresets(String cameraId) => PtzPresets(
  presets: cameraId == DemoHub.livingId
      ? const [
          PtzPreset(id: 0, name: 'Front door'),
          PtzPreset(id: 1, name: 'Sofa'),
          PtzPreset(id: 2, name: 'Window'),
        ]
      : const [],
  maxPresets: 64,
);

PtzGuard demoGuard(String cameraId) => const PtzGuard(
  revision: 'demo-guard',
  enabled: true,
  set: true,
  returnAfter: DetectionLevel(value: 60, min: 10, max: 300),
);

PtzPatrol demoPatrol(String cameraId) => const PtzPatrol(
  revision: 'demo-patrol',
  running: false,
  stops: [
    PatrolStop(preset: 0, dwellSeconds: 10, speed: 32),
    PatrolStop(preset: 2, dwellSeconds: 5, speed: 32),
  ],
  dwell: Bounds(min: 1, max: 300),
  speed: Bounds(min: 1, max: 64),
);

/// Every hour of the week.
final String demoAlways = '1' * weekHours;

/// 22:00 to 06:00, every night.
final String demoNights = List.generate(
  weekHours,
  (h) => (h % 24 >= 22 || h % 24 < 6) ? '1' : '0',
).join();

SirenSettings demoSiren(String cameraId) => SirenSettings(
  revision: 'demo-siren',
  enabled: cameraId == DemoHub.yardId,
  volume: const DetectionLevel(value: 90, min: 0, max: 100),
  schedule: [
    SirenSchedule(kind: Detection.motion, hours: '0' * weekHours),
    SirenSchedule(kind: Detection.person, hours: demoNights),
    if (cameraId == DemoHub.yardId)
      SirenSchedule(kind: Detection.vehicle, hours: '0' * weekHours),
    SirenSchedule(kind: Detection.pet, hours: demoAlways),
  ],
  plays: const DetectionLevel(value: 2, min: 1, max: 10),
);

LightSettings demoLight(String cameraId) => const LightSettings(
  revision: 'demo-light',
  brightness: DetectionLevel(value: 80, min: 0, max: 100),
  mode: LightMode.motion,
  modes: [LightMode.off, LightMode.motion, LightMode.night, LightMode.schedule],
  schedule: LightWindow(start: '18:00', end: '06:00'),
  triggers: [
    LightTrigger(kind: Detection.person, on: true),
    LightTrigger(kind: Detection.vehicle, on: true),
    LightTrigger(kind: Detection.pet, on: false),
  ],
  duration: DetectionLevel(value: 180, min: 30, max: 900),
);
