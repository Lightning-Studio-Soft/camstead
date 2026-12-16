import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/hub_zones_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_detection.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/detection/presentation/cubit/detection_cubit.dart';
import 'package:camstead/features/detection/presentation/cubit/privacy_masks_cubit.dart';
import 'package:camstead/features/detection/presentation/screens/detection_screen.dart';
import 'package:camstead/features/detection/presentation/screens/privacy_masks_screen.dart';
import 'package:camstead/features/detection/presentation/screens/zone_editor_screen.dart';
import 'package:camstead/features/detection/presentation/widgets/detection_controls.dart';
import 'package:camstead/features/live/presentation/widgets/privacy_zones_overlay.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

import '../helpers/fakes.dart';
import '../helpers/themed.dart';

final Camera _living = DemoHub.cameras(testNow)
    .firstWhere((c) => c.id == DemoHub.livingId);

class _SeededDetection extends DetectionCubit {
  _SeededDetection(HubRepository hub, DetectionState s)
    : super(hub, DemoHub.livingId) {
    emit(s);
  }
}

class _SeededMasks extends PrivacyMasksCubit {
  _SeededMasks(HubRepository hub, PrivacyMasksState s)
    : super(hub, DemoHub.livingId) {
    emit(s);
  }
}

class _SeededHubDetection extends DetectionCubit {
  _SeededHubDetection(HubRepository hub, HubZones zones)
    : super(hub, DemoHub.livingId, onHub: true) {
    seededZones = zones;
    emit(
      DetectionState(
        loading: false,
        settings: zones.motionAsDetection(),
        camera: _living,
      ),
    );
  }
}

class _SeededHubMasks extends PrivacyMasksCubit {
  _SeededHubMasks(HubRepository hub, PrivacyMasksState s)
    : super(hub, DemoHub.livingId, onHub: true) {
    emit(s);
  }
}

/// The hub's zones on a camera (ADR 0112): motion on the left half.
HubZones _hubZones(HubZonesStatus status) {
  final cells = StringBuffer();
  for (var r = 0; r < hubZoneRows; r++) {
    for (var c = 0; c < hubZoneCols; c++) {
      cells.write(c < hubZoneCols / 2 ? '1' : '0');
    }
  }
  return HubZones.initial('rev').copyWith(
    motion: HubMotionZone(
      enabled: true,
      sensitivity: 7,
      zone: DetectionZone(
        cols: hubZoneCols,
        rows: hubZoneRows,
        cells: cells.toString(),
      ),
    ),
    status: status,
  );
}

DetectionState _detection() => DetectionState(
  loading: false,
  settings: demoDetection(DemoHub.livingId),
  camera: _living,
);

Widget _detectionScreen(HubRepository hub, DetectionState s) =>
    BlocProvider<DetectionCubit>(
      create: (_) => _SeededDetection(hub, s),
      child: const DetectionView(),
    );

/// A sheet as it sits over a screen.
Widget _sheet(String title, Widget child) => Builder(
  builder: (context) {
    final t = context.cs;
    return Scaffold(
      body: Container(
        color: t.colors.scrim.withValues(alpha: 0.45),
        alignment: Alignment.bottomCenter,
        child: Material(
          color: t.colors.surfaceRaised,
          shape: RoundedRectangleBorder(borderRadius: t.radii.sheetTopBr),
          child: Padding(
            padding: const EdgeInsets.only(top: CsSpace.s24),
            child: CsSheet(title: title, scrollable: true, child: child),
          ),
        ),
      ),
    );
  },
);

/// Detection settings and privacy masks (contracts/hub-api.md): the
/// detection page as the owner and as an admin, a camera without them, the
/// zone editor, the object size and time-of-day sheets, and the masks.
void main() {
  final picture = assetBytes('assets/demo/living.png');

  screenGolden(
    'detection',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1500),
      _detectionScreen(fakeHub(), _detection()),
    ),
  );

  screenGolden(
    'detection read only',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      _detectionScreen(fakeHub(role: HubRole.admin), _detection()),
    ),
  );

  screenGolden(
    'detection unsupported',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      _detectionScreen(
        fakeHub(),
        const DetectionState(
          loading: false,
          failure: AppFailure(FailureKind.unsupported, code: 'unsupported'),
        ),
      ),
    ),
  );

  screenGolden(
    'detection zone',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      ZoneEditorScreen(
        args: ZoneEditorArgs(
          kind: Detection.person,
          zone: demoDetection(DemoHub.livingId).type(Detection.person)!.zone!,
          aspect: 896 / 512,
          editable: true,
          picture: picture,
        ),
      ),
    ),
  );

  screenGolden(
    'detection object size',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      Builder(
        builder: (context) => _sheet(
          context.l10n.detectionSize,
          const TargetSizeForm(
            initial: TargetSize(minWidth: 10, minHeight: 5, maxHeight: 80),
          ),
        ),
      ),
    ),
  );

  screenGolden(
    'detection periods',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1100),
      Builder(
        builder: (context) {
          final motion = demoDetection(DemoHub.livingId)
              .type(Detection.motion)!;
          return _sheet(
            context.l10n.detectionPeriods,
            PeriodsForm(initial: motion.periods, range: motion.sensitivity!),
          );
        },
      ),
    ),
  );

  final masks = demoMasks(DemoHub.livingId);
  final areas = [
    ...masks.areas,
    const MaskArea(x: 0.06, y: 0.55, width: 0.22, height: 0.3),
  ];
  screenGolden(
    'detection masks',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      BlocProvider<PrivacyMasksCubit>(
        create: (_) => _SeededMasks(
          fakeHub(),
          PrivacyMasksState(
            loading: false,
            masks: masks,
            areas: areas,
            enabled: true,
            selected: 1,
            camera: _living,
            picture: picture,
          ),
        ),
        child: const PrivacyMasksView(),
      ),
    ),
  );

  // Saved: the camera's own picture is being taken again.
  screenGolden(
    'detection masks updating',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      BlocProvider<PrivacyMasksCubit>(
        create: (_) => _SeededMasks(
          fakeHub(),
          PrivacyMasksState(
            loading: false,
            masks: masks,
            areas: masks.areas,
            enabled: true,
            camera: _living,
            picture: picture,
            refreshingPicture: true,
          ),
        ),
        child: const PrivacyMasksView(),
      ),
    ),
    pump: precacheThenPump(4),
  );

  // The hub's own zones (ADR 0112): how it watches, why it can't, the
  // privacy zones page and the zones over video.
  screenGolden(
    'detection hub motion',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      BlocProvider<DetectionCubit>(
        create: (_) => _SeededHubDetection(
          fakeHub(),
          _hubZones(
            const HubZonesStatus(motion: HubMotionBy.pixels, cpuPercent: 3.5),
          ),
        ),
        child: const DetectionView(),
      ),
    ),
  );

  screenGolden(
    'detection hub motion unavailable',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      BlocProvider<DetectionCubit>(
        create: (_) => _SeededHubDetection(
          fakeHub(),
          _hubZones(
            const HubZonesStatus(
              motion: HubMotionBy.unavailable,
              reason: 'h265',
            ),
          ),
        ),
        child: const DetectionView(),
      ),
    ),
  );

  screenGolden(
    'detection hub privacy',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      BlocProvider<PrivacyMasksCubit>(
        create: (_) => _SeededHubMasks(
          fakeHub(),
          PrivacyMasksState(
            loading: false,
            masks: HubZones.initial('rev').privacyAsMasks(),
            areas: areas,
            enabled: true,
            camera: _living,
            picture: picture,
          ),
        ),
        child: const PrivacyMasksView(),
      ),
    ),
  );

  screenGolden(
    'detection hub zones over video',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      Scaffold(
        body: Center(
          child: AspectRatio(
            aspectRatio: 16 / 9,
            child: Stack(
              fit: StackFit.expand,
              children: [
                Image.memory(picture, fit: BoxFit.cover),
                PrivacyZonesOverlay(areas: areas, aspect: 16 / 9),
              ],
            ),
          ),
        ),
      ),
    ),
  );
  screenGolden(
    'detection masks empty',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      BlocProvider<PrivacyMasksCubit>(
        create: (_) => _SeededMasks(
          fakeHub(),
          PrivacyMasksState(
            loading: false,
            masks: demoMasks(DemoHub.yardId),
            camera: _living,
          ),
        ),
        child: const PrivacyMasksView(),
      ),
    ),
  );
}
