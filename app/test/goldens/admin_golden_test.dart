import 'package:alchemist/alchemist.dart';
import 'package:camstead/core/api/dto/admin_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_admin.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/admin/presentation/cubit/admin_cubits.dart';
import 'package:camstead/features/admin/presentation/screens/firmware_screen.dart';
import 'package:camstead/features/admin/presentation/screens/network_screen.dart';
import 'package:camstead/features/admin/presentation/screens/restart_screen.dart';
import 'package:camstead/features/admin/presentation/screens/time_screen.dart';
import 'package:camstead/features/admin/presentation/screens/users_screen.dart';
import 'package:camstead/features/admin/presentation/widgets/admin_widgets.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_settings_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:camstead/features/cameras/presentation/screens/camera_settings_screen.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/camera_settings_fixtures.dart';
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

class _SeededUsers extends CameraUsersCubit {
  _SeededUsers(HubRepository hub, CameraUsers u)
    : super(hub, DemoHub.livingId) {
    emit(AdminState(loading: false, value: u));
  }
}

class _SeededTime extends CameraTimeCubit {
  _SeededTime(HubRepository hub, CameraTime t)
    : super(
        hub,
        DemoHub.yardId,
        timeZone: const LocalTimeZone('America/New_York'),
      ) {
    emit(AdminState(loading: false, value: t));
  }
}

class _SeededFirmware extends FirmwareCubit {
  _SeededFirmware(HubRepository hub, Firmware f)
    : super(hub, DemoHub.livingId) {
    emit(AdminState(loading: false, value: f));
  }
}

class _SeededNetwork extends NetworkCubit {
  _SeededNetwork(HubRepository hub, NetworkSettings n)
    : super(hub, DemoHub.yardId) {
    emit(AdminState(loading: false, value: n));
  }
}

class _SeededRestart extends RestartCubit {
  _SeededRestart(HubRepository hub) : super(hub, DemoHub.yardId) {
    emit(const AdminState(loading: false, value: true));
  }
}

class _SeededAdd extends AddCameraCubit {
  _SeededAdd(super._hub, AddCameraState s) {
    emit(s);
  }
}

/// Taps Secure in every scenario, then lets the offer turn into its line.
Future<void> _tapSecure(WidgetTester tester) async {
  await precacheImages(tester);
  final buttons = find.byKey(const Key('admin.secure'));
  final n = buttons.evaluate().length;
  for (var i = 0; i < n; i++) {
    await tester.tap(buttons.at(i));
  }
  await tester.pumpAndSettle();
}

/// A sheet as it sits over a screen.
Widget _sheet(String Function(AppLocalizations l) title, Widget child) =>
    Builder(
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
                child: CsSheet(
                  title: title(context.l10n),
                  scrollable: true,
                  child: child,
                ),
              ),
            ),
          ),
        );
      },
    );

/// Camera administration and advanced network (2026-10-17, ADR 0041):
/// every page, the sheets that change something, the offer after a camera
/// is added with its factory login, and a camera without them.
void main() {
  final hub = fakeHub();
  final now = testNow;
  const users = CameraUsers(
    users: [
      CameraUser(name: 'admin', level: UserLevel.admin, hub: true),
      CameraUser(name: 'family', level: UserLevel.guest),
    ],
    levels: [UserLevel.admin, UserLevel.guest],
    nameLength: Bounds(min: 1, max: 31),
    passwordLength: Bounds(min: 6, max: 31),
    factoryPassword: true,
  );

  screenGolden(
    'admin users',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      BlocProvider<CameraUsersCubit>(
        create: (_) => _SeededUsers(hub, users),
        child: const UsersView(),
      ),
    ),
  );

  screenGolden(
    'admin add user',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      _sheet((l) => l.adminAddUserTitle, const NewUserForm(users: users)),
    ),
  );

  screenGolden(
    'admin time',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1000),
      BlocProvider<CameraTimeCubit>(
        create: (_) => _SeededTime(hub, demoTime(DemoHub.yardId, now)),
        child: const TimeView(),
      ),
    ),
  );

  screenGolden(
    'admin firmware',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1000),
      BlocProvider<FirmwareCubit>(
        create: (_) => _SeededFirmware(
          hub,
          Firmware(
            version: 'v3.1.0.4417_2412122130',
            buildDate: '2412122130',
            hardware: 'IPC_NT1NA45MP',
            onlineCheck: true,
            upload: true,
            fileTypes: const ['pak', 'paks'],
            lastCheck: FirmwareCheck(
              checkedAt: now,
              available: true,
              version: 'v3.1.0.5000',
            ),
            installing: FirmwareInstall(
              file: 'IPC_NT1NA45MP.5000.E1-Pro.pak',
              state: InstallState.sending,
              since: now,
            ),
          ),
        ),
        child: const FirmwareView(),
      ),
    ),
  );

  screenGolden(
    'admin firmware install',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      _sheet(
        (l) => l.adminInstallTitle,
        const FirmwareInstallConfirm(name: 'IPC_NT1NA45MP.5000.E1-Pro.pak'),
      ),
    ),
  );

  screenGolden(
    'admin network',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1500),
      BlocProvider<NetworkCubit>(
        create: (_) {
          final n = demoNetwork(DemoHub.yardId, '192.168.1.159');
          return _SeededNetwork(
            hub,
            NetworkSettings(
              revision: n.revision,
              mode: n.mode,
              address: n.address,
              mask: n.mask,
              gateway: n.gateway,
              dnsAuto: n.dnsAuto,
              dnsPrimary: n.dnsPrimary,
              dnsSecondary: n.dnsSecondary,
              mac: n.mac,
              link: n.link,
              services: n.services,
              upnp: n.upnp,
              p2p: n.p2p,
              moving: NetworkMove(
                state: MoveState.lost,
                from: '192.168.1.159',
                to: '192.168.1.70',
                since: now,
              ),
            ),
          );
        },
        child: const NetworkView(),
      ),
    ),
  );

  screenGolden(
    'admin network address',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      _sheet(
        (l) => l.adminAddressTitle,
        NetworkAddressForm(
          initial: demoNetwork(DemoHub.yardId, '192.168.1.159'),
        ),
      ),
    ),
  );

  screenGolden(
    'admin restart',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      BlocProvider<RestartCubit>(
        create: (_) => _SeededRestart(hub),
        child: const RestartView(),
      ),
    ),
  );

  screenGolden(
    'admin reset confirm',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      Builder(
        builder: (context) {
          final l = context.l10n;
          return _sheet(
            (l) => l.adminResetConfirm2,
            CsConfirmBody(
              helper: l.adminResetConfirm2Helper,
              confirmLabel: l.adminResetAction,
              cancelLabel: l.commonCancel,
              destructive: true,
            ),
          );
        },
      ),
    ),
  );

  screenGolden(
    'admin unsupported',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      Builder(
        builder: (context) => AdminPage<CameraTime>(
          title: context.l10n.adminTimeTitle,
          state: const AdminState(
            loading: false,
            failure: AppFailure(FailureKind.unsupported, code: 'unsupported'),
          ),
          canEdit: true,
          onReload: () {},
          body: (_) => const [],
          unsupportedIcon: CsIcons.clock,
        ),
      ),
    ),
  );

  screenGolden(
    'add camera secure',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      BlocProvider<AddCameraCubit>(
        create: (_) => _SeededAdd(
          hub,
          AddCameraState(
            step: AddStep.done,
            camera: DemoHub.cameras(now).first,
            added: [DemoHub.cameras(now).first],
            factoryLogin: true,
          ),
        ),
        child: const AddCameraView(),
      ),
    ),
  );

  // After Secure: the hub's login says who knows its password.
  const secured = CameraUsers(
    users: [
      CameraUser(name: 'admin', level: UserLevel.admin, hub: true),
      CameraUser(name: 'family', level: UserLevel.guest),
    ],
    levels: [UserLevel.admin, UserLevel.guest],
    nameLength: Bounds(min: 1, max: 31),
    passwordLength: Bounds(min: 6, max: 31),
    factoryPassword: false,
  );

  screenGolden(
    'add camera secured',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      BlocProvider<AddCameraCubit>(
        create: (_) => _SeededAdd(
          fakeHub(),
          AddCameraState(
            step: AddStep.done,
            camera: DemoHub.cameras(now).first,
            added: [DemoHub.cameras(now).first],
            factoryLogin: true,
          ),
        ),
        child: const AddCameraView(),
      ),
    ),
    pump: _tapSecure,
  );

  screenGolden(
    'admin users secured',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      BlocProvider<CameraUsersCubit>(
        create: (_) => _SeededUsers(hub, secured),
        child: const UsersView(),
      ),
    ),
  );

  // Phone only (2026-10-18): the hub is this app. Secure says that
  // deleting the app means a reset, then that only this phone knows the
  // password.
  group('phone only', () {
    setUp(() async {
      SharedPreferences.setMockInitialValues({});
      await registerScreenDeps();
      await registerPhoneOnly();
    });
    tearDown(GetIt.I.reset);

    screenGolden(
      'add camera secure phone',
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        BlocProvider<AddCameraCubit>(
          create: (_) => _SeededAdd(
            hub,
            AddCameraState(
              step: AddStep.done,
              camera: DemoHub.cameras(now).first,
              added: [DemoHub.cameras(now).first],
              factoryLogin: true,
            ),
          ),
          child: const AddCameraView(),
        ),
      ),
    );

    screenGolden(
      'add camera secured phone',
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        BlocProvider<AddCameraCubit>(
          create: (_) => _SeededAdd(
            fakeHub(),
            AddCameraState(
              step: AddStep.done,
              camera: DemoHub.cameras(now).first,
              added: [DemoHub.cameras(now).first],
              factoryLogin: true,
            ),
          ),
          child: const AddCameraView(),
        ),
      ),
      pump: _tapSecure,
    );

    screenGolden(
      'admin users phone',
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        BlocProvider<CameraUsersCubit>(
          create: (_) => _SeededUsers(hub, users),
          child: const UsersView(),
        ),
      ),
    );

    screenGolden(
      'admin users secured phone',
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        BlocProvider<CameraUsersCubit>(
          create: (_) => _SeededUsers(hub, secured),
          child: const UsersView(),
        ),
      ),
    );
  });

  // Camera settings → Advanced, with every administration row.
  group('camera settings', () {
    setUp(() async {
      SharedPreferences.setMockInitialValues({});
      await registerScreenDeps();
    });
    tearDown(GetIt.I.reset);

    screenGolden(
      'admin camera settings',
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        size: const Size(390, 1100),
        BlocProvider<CameraSettingsCubit>(
          create: (_) => SeededCameraSettings(
            const Camera(
              id: DemoHub.livingId,
              name: 'Living Room',
              brand: 'reolink',
              host: '192.0.2.157',
              status: CameraStatus.online,
              capabilities: CameraCapabilities(admin: fullAdmin),
            ),
          ),
          child: const CameraSettingsView(),
        ),
      ),
    );
  });
}
