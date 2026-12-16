import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_passwords_cubit.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_passwords.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_sheets.dart';
import 'package:camstead/features/lock/data/biometrics.dart';
import 'package:camstead/features/lock/presentation/widgets/lock_offer.dart';
import 'package:camstead/features/plans/presentation/widgets/plan_info.dart';
import 'package:camstead/features/settings/presentation/widgets/needs_hub_sheet.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/fakes.dart';
import '../helpers/themed.dart';

const _door = Camera(
  id: DemoHub.doorId,
  name: 'Front Door',
  brand: 'reolink',
  host: '10.0.0.2',
  status: CameraStatus.online,
  capabilities: CameraCapabilities(),
);

const _groups = [
  Group(
    id: DemoHub.outsideGroupId,
    name: 'Outside',
    cameraIds: [DemoHub.doorId, DemoHub.yardId],
  ),
  Group(
    id: DemoHub.indoorsGroupId,
    name: 'Indoors',
    cameraIds: [DemoHub.livingId],
  ),
];

/// The passwords sheet with each kind of line.
class _SeededPasswords extends CameraPasswordsCubit {
  _SeededPasswords()
    : super(hub: fakeHub(), cameras: const [_door, _yard, _garage]) {
    emit(
      const CameraPasswordsState([
        PasswordRow(camera: _door, status: PasswordRowStatus.saved),
        PasswordRow(
          camera: _yard,
          status: PasswordRowStatus.failed,
          failure: AppFailure(
            FailureKind.cameraAuthFailed,
            code: 'camera_auth_failed',
          ),
        ),
        PasswordRow(camera: _garage),
      ]),
    );
  }
}

const _yard = Camera(
  id: DemoHub.yardId,
  name: 'Backyard',
  brand: 'reolink',
  host: '10.0.0.3',
  status: CameraStatus.authFailed,
  capabilities: CameraCapabilities(),
  needsPassword: true,
);

const _garage = Camera(
  id: DemoHub.garageId,
  name: 'Garage',
  brand: 'rtsp',
  host: '10.0.0.4',
  status: CameraStatus.authFailed,
  capabilities: CameraCapabilities(),
  needsPassword: true,
);

/// Organising cameras: a camera's settings, the long-press sheet, its
/// groups, and why a feature needs a hub (Phone only).
void main() {
  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
  });
  tearDown(GetIt.I.reset);

  // Camera settings: camera_settings_golden_test.dart.
  screenGolden(
    'camera actions',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      _sheet('Front Door', CameraActionsList(manages: true, onPick: (_) {})),
    ),
  );

  // The cameras' passwords given again (ADR 0044): one taken, one the
  // camera refused, one to give.
  screenGolden(
    'camera passwords',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      Builder(
        builder: (context) => _sheet(
          context.l10n.cameraPasswordsTitle,
          BlocProvider<CameraPasswordsCubit>(
            create: (_) => _SeededPasswords(),
            child: CameraPasswordsList(onDone: () {}),
          ),
        ),
      ),
    ),
  );

  screenGolden(
    'camera groups',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      Builder(
        builder: (context) => _sheet(
          context.l10n.camerasGroupsOf('Front Door'),
          CameraGroupPicker(
            camera: _door,
            groups: _groups,
            create: (_) async => throw UnimplementedError(),
          ),
        ),
      ),
    ),
  );

  screenGolden(
    'needs a hub',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      Builder(
        builder: (context) => _sheet(
          context.l10n.settingsHubOnlyTitle,
          NeedsHubBody(
            feature: HubOnly.cloudRecording,
            canBeHome: false,
            cardPath: SettingsPaths.cameras,
            onGo: (_) {},
          ),
        ),
      ),
    ),
  );

  screenGolden(
    'lock offer',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      Builder(
        builder: (context) => _sheet(
          context.l10n.lockOfferTitle,
          LockOfferBody(biometrics: BiometricKind.faceId, onAnswer: (_) {}),
        ),
      ),
    ),
  );

  screenGolden(
    'plans relay info',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      Builder(
        builder: (context) => _sheet(
          context.l10n.plansInfoRelayTitle,
          const PlanInfoBody(topic: PlanInfo.relay),
        ),
      ),
    ),
  );
}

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
