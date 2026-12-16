import 'package:camstead/core/api/dto/admin_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/hub_keep_alive.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/network/phone_network.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/admin/presentation/cubit/admin_cubits.dart';
import 'package:camstead/features/admin/presentation/screens/users_screen.dart';
import 'package:camstead/features/automations/presentation/widgets/step_sheets.dart';
import 'package:camstead/features/cameras/data/camera_cache.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_settings_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/cameras_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:camstead/features/cameras/presentation/screens/camera_settings_screen.dart';
import 'package:camstead/features/cameras/presentation/screens/cameras_screen.dart';
import 'package:camstead/features/settings/presentation/cubit/cloud_alerts_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/hub_settings_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/use_as_hub_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/hub_settings_screen.dart';
import 'package:camstead/features/settings/presentation/screens/settings_screen.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/camera_settings_fixtures.dart';
import '../helpers/fakes.dart';
import '../helpers/golden_support.dart';
import '../helpers/themed.dart';

class _SeededHubSettings extends HubSettingsCubit {
  _SeededHubSettings(HubSettingsState s) : super(fakeHub()) {
    emit(s);
  }
}

class _SeededUsers extends CameraUsersCubit {
  _SeededUsers(CameraUsers u) : super(fakeHub(), DemoHub.livingId) {
    emit(AdminState(loading: false, value: u));
  }
}

class _SeededCameras extends CamerasCubit {
  _SeededCameras(CamerasState s)
    : super(hub: fakeHub(), cache: MemoryCameraCache(), clock: testClock) {
    emit(s);
  }

  @override
  Future<void> refresh() async {}
}

class _SeededAdd extends AddCameraCubit {
  _SeededAdd(AddCameraState s) : super(fakeHub()) {
    emit(s);
  }
}

const _users = CameraUsers(
  users: [
    CameraUser(name: 'admin', level: UserLevel.admin, hub: true),
    CameraUser(name: 'family', level: UserLevel.guest),
  ],
  levels: [UserLevel.admin, UserLevel.guest],
  nameLength: Bounds(min: 1, max: 31),
  passwordLength: Bounds(min: 6, max: 31),
  factoryPassword: false,
);

/// Phone only (ADR 0018): the hub is this app, so the main screens never
/// talk about "the hub" as if one were at home. Only the lines that offer
/// one, or say what needs one, may name it.
void main() {
  late ThemeCubit themes;
  final l = lookupAppLocalizations(const Locale('en'));
  final allowed = {
    l.settingsHubOnlyBadge,
    l.settingsHubOnlyTitle,
    l.settingsPairHub,
    l.settingsMoveToHub,
    l.settingsUseAsHub,
    l.automationsReasonNeedsHub,
    l.commonPhoneCantRunHub,
    // Watching away from home needs one (2026-10-18).
    l.networkAwayHelper,
    // …and offers one there (ADR 0103).
    l.pairingSetUpHub,
  };

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    final prefs = await LocalPrefs.open();
    await registerScreenDeps(prefs: prefs);
    await registerPhoneOnly();
    themes = await themeCubit(prefs);
  });
  tearDown(GetIt.I.reset);

  /// Every line on screen that names a hub, but for [allowed] ones and
  /// Reolink's Home Hub.
  Set<String> hubLines(WidgetTester tester) =>
      {
        for (final t in tester.widgetList<RichText>(
          find.byType(RichText, skipOffstage: false),
        ))
          t.text.toPlainText(),
      }.where((t) {
        if (allowed.contains(t) || t.contains('Home Hub')) return false;
        return RegExp(r'\bhubs?\b', caseSensitive: false).hasMatch(t);
      }).toSet();

  Future<void> show(WidgetTester tester, Widget child) async {
    tester.view
      ..physicalSize = const Size(1170, 9000)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(themedApp(child));
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
  }

  testWidgets('Settings', (tester) async {
    await show(
      tester,
      BlocProvider<ThemeCubit>.value(
        value: themes,
        child: const SettingsScreen(),
      ),
    );
    expect(find.text('This phone'), findsOneWidget);
    // The local AI's one name (localAiName): this phone's.
    expect(find.text('AI on this phone'), findsOneWidget);
    expect(hubLines(tester), isEmpty);
  });

  testWidgets('Settings → This phone', (tester) async {
    await show(
      tester,
      MultiBlocProvider(
        providers: [
          BlocProvider<HubSettingsCubit>(
            create: (_) => _SeededHubSettings(
              HubSettingsState(
                loading: false,
                hub: DemoHub.hub(testNow, cameraCount: 2),
                devices: DemoHub.devices(testNow).take(1).toList(),
              ),
            ),
          ),
          BlocProvider<UseAsHubCubit>(
            create: (_) => UseAsHubCubit(
              phone: GetIt.I<PhoneHub>(),
              keepAlive: const NoHubKeepAlive(),
              hub: fakeHub(),
            ),
          ),
          BlocProvider<CloudAlertsCubit>(
            create: (_) => CloudAlertsCubit(fakeHub()),
          ),
        ],
        child: const HubSettingsView(),
      ),
    );
    // The page is titled as Settings names it.
    expect(
      find.descendant(
        of: find.byType(AppBar),
        matching: find.text('This phone'),
      ),
      findsOneWidget,
    );
    expect(hubLines(tester), isEmpty);
  });

  testWidgets('Camera settings', (tester) async {
    await registerCloudEnv();
    await show(
      tester,
      BlocProvider<CameraSettingsCubit>(
        create: (_) => SeededCameraSettings(fullCamera),
        child: const CameraSettingsView(),
      ),
    );
    expect(find.text('Record to this phone'), findsOneWidget);
    expect(hubLines(tester), isEmpty);
  });

  testWidgets('Users, secured', (tester) async {
    final cubit = _SeededUsers(_users);
    addTearDown(cubit.close);
    await show(
      tester,
      BlocProvider<CameraUsersCubit>.value(
        value: cubit,
        child: const UsersView(),
      ),
    );
    expect(find.text('Only this phone knows its password'), findsOneWidget);
    expect(hubLines(tester), isEmpty);
  });

  testWidgets('Add camera, done, with Secure offered', (tester) async {
    final now = testNow;
    await show(
      tester,
      BlocProvider<AddCameraCubit>(
        create: (_) => _SeededAdd(
          AddCameraState(
            step: AddStep.done,
            camera: DemoHub.cameras(now).first,
            added: [DemoHub.cameras(now).first],
            factoryLogin: true,
          ),
        ),
        child: const AddCameraView(),
      ),
    );
    expect(find.byKey(const Key('admin.secureCard')), findsOneWidget);
    expect(hubLines(tester), isEmpty);
  });

  testWidgets('Cameras, away from home (ADR 0048)', (tester) async {
    await show(
      tester,
      MultiBlocProvider(
        providers: [
          BlocProvider<ThemeCubit>.value(value: themes),
          BlocProvider<CamerasCubit>(
            create: (_) => _SeededCameras(
              CamerasState(
                status: CamerasStatus.ready,
                hub: DemoHub.hub(testNow, cameraCount: 2),
                cameras: [
                  for (final c in DemoHub.cameras(testNow).take(2))
                    c.copyWith(status: CameraStatus.offline),
                ],
                link: HubLink.online,
                network: PhoneNetwork.mobile,
                phoneOnly: true,
              ),
            ),
          ),
        ],
        child: const CamerasView(),
      ),
    );
    expect(find.byKey(const Key('cameras.away')), findsOneWidget);
    expect(hubLines(tester), isEmpty);
  });

  testWidgets('Add step', (tester) async {
    await show(
      tester,
      const Scaffold(
        body: SingleChildScrollView(
          child: AddStepSheet(mqtt: false, email: false, phone: true),
        ),
      ),
    );
    expect(find.text('Needs a hub at home'), findsNWidgets(2));
    expect(hubLines(tester), isEmpty);
  });
}
