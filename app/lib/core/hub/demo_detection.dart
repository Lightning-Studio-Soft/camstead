import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/demo_hub.dart';

/// The grid Reolink cameras keep zones on (E1 Pro, fw 3.1.0.4417).
const demoZoneCols = 90;
const demoZoneRows = 50;

/// A 90 × 50 zone with the cells [on] says.
DetectionZone demoZone(bool Function(int col, int row) on) => DetectionZone(
  cols: demoZoneCols,
  rows: demoZoneRows,
  cells: [
    for (var r = 0; r < demoZoneRows; r++)
      for (var c = 0; c < demoZoneCols; c++)
        if (on(c, r)) '1' else '0',
  ].join(),
);

/// Synthetic detection settings with the E1 Pro's ranges: motion with
/// times of day, people and pets (the yard camera also vehicles). Zones
/// leave out the top of the picture, the people zone its right edge too.
DetectionSettings demoDetection(String cameraId) {
  final yard = cameraId == DemoHub.yardId;
  DetectionType ai(String kind, {required bool on, int delay = 0}) =>
      DetectionType(
        kind: kind,
        revision: 'demo-$kind-0',
        enabled: on,
        sensitivity: const DetectionLevel(value: 60, min: 0, max: 100),
        delay: DetectionLevel(value: delay, min: 0, max: 8),
        zone: demoZone(
          (c, r) => r >= 8 && (kind != Detection.person || c < 74),
        ),
        targetSize: kind == Detection.vehicle
            ? const TargetSize(minWidth: 10, minHeight: 10)
            : const TargetSize(),
      );
  return DetectionSettings(
    types: [
      DetectionType(
        kind: Detection.motion,
        revision: 'demo-motion-0',
        sensitivity: const DetectionLevel(value: 41, min: 1, max: 50),
        zone: demoZone((c, r) => r >= 8),
        periods: const [
          SensitivityPeriod(
            enabled: true,
            start: '00:00',
            end: '06:00',
            sensitivity: 30,
          ),
          SensitivityPeriod(
            enabled: false,
            start: '06:00',
            end: '12:00',
            sensitivity: 41,
          ),
          SensitivityPeriod(
            enabled: false,
            start: '12:00',
            end: '18:00',
            sensitivity: 41,
          ),
          SensitivityPeriod(
            enabled: false,
            start: '18:00',
            end: '23:59',
            sensitivity: 41,
          ),
        ],
      ),
      ai(Detection.person, on: true, delay: 1),
      if (yard) ai(Detection.vehicle, on: true),
      ai(Detection.pet, on: !yard),
    ],
  );
}

/// Synthetic masks: one area over the living room's window, none outside.
PrivacyMasks demoMasks(String cameraId) => PrivacyMasks(
  revision: 'demo-masks-0',
  enabled: cameraId == DemoHub.livingId,
  maxAreas: 4,
  areas: cameraId == DemoHub.livingId
      ? const [MaskArea(x: 0.62, y: 0.08, width: 0.26, height: 0.34)]
      : const [],
);
