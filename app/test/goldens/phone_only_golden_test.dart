import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_keep_alive.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/builtin_palettes.dart';
import 'package:camstead/features/pairing/presentation/cubit/phone_setup_cubit.dart';
import 'package:camstead/features/pairing/presentation/screens/welcome_screen.dart';
import 'package:camstead/features/settings/presentation/cubit/cloud_alerts_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/hub_settings_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/use_as_hub_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/hub_settings_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/app_fonts.dart';
import '../helpers/fake_phone_hub.dart';
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

class _SeededHubSettings extends HubSettingsCubit {
  _SeededHubSettings(super._hub, HubSettingsState s) {
    emit(s);
  }
}

/// The hub inside the app as a real hub (the fake is the demo hub).
class _PhoneHubRepo extends FakeHubRepository {
  _PhoneHubRepo() : super(clock: testClock);
  @override
  bool get isDemo => false;
}

class _SeededCloudAlerts extends CloudAlertsCubit {
  _SeededCloudAlerts(CloudAlertsState s) : super(fakeHub()) {
    emit(s);
  }
}

class _SeededUseAsHub extends UseAsHubCubit {
  _SeededUseAsHub(UseAsHubState s)
    : super(
        phone: GetIt.I<PhoneHub>(),
        keepAlive: const NoHubKeepAlive(),
        hub: fakeHub(),
      ) {
    emit(s);
  }
}

/// "Phone only" (ADR 0018): Welcome offers it, and Settings → Hub on the hub
/// inside the app keeps only what applies there, until "Use as hub" makes it
/// the hub of the home.
void main() {
  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
    final phone = FakePhoneHub()..hubId = 'phone-hub';
    GetIt.I
      ..unregister<PhoneHub>()
      ..registerSingleton<PhoneHub>(phone);
    await GetIt.I<HubSessions>().addPaired(
      PairedHub(
        id: 'phone-hub',
        name: 'Home',
        addresses: const [],
        fingerprint: fakeB64,
        publicKey: fakeB64,
        deviceId: 'd1',
        role: HubRole.owner,
        pairedAt: testNow,
      ),
      'token',
    );
  });
  tearDownAll(GetIt.I.reset);

  screenGolden(
    'welcome phone only',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1000),
      BlocProvider(
        create: (_) => PhoneSetupCubit(
          phoneHub: GetIt.I<PhoneHub>(),
          sessions: GetIt.I<HubSessions>(),
          pair: (_) async => throw UnimplementedError(),
        ),
        child: const WelcomeView(),
      ),
    ),
  );

  // A 6.3-inch iPhone's room (402 × 874 pt less its 62 and 34 pt insets), as
  // the stores' app is, with accounts: everything down to "Try demo" shows
  // at 1× text with no scrolling.
  group('with accounts', () {
    late Env before;
    setUp(() async {
      before = GetIt.I<Env>();
      await GetIt.I.unregister<Env>();
      GetIt.I.registerSingleton<Env>(
        const Env(
          name: 'test',
          devMenu: true,
          demoLiveEvents: false,
          cloudUrl: 'https://api.example',
        ),
      );
    });
    tearDown(() async {
      await GetIt.I.unregister<Env>();
      GetIt.I.registerSingleton<Env>(before);
    });

    BlocProvider<PhoneSetupCubit> welcome() => BlocProvider(
      create: (_) => PhoneSetupCubit(
        phoneHub: GetIt.I<PhoneHub>(),
        sessions: GetIt.I<HubSessions>(),
        pair: (_) async => throw UnimplementedError(),
      ),
      child: const WelcomeView(),
    );

    screenGolden(
      'welcome phone only short phone',
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        size: const Size(402, 802),
        welcome(),
      ),
    );

    testWidgets('all of it shows without scrolling at 1x', (tester) async {
      if (skipOffLinux('welcome without scrolling')) return;
      await tester.runAsync(loadAppFonts);
      tester.view
        ..physicalSize = const Size(402, 802) * 3
        ..devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        phone(
          spec: BuiltinPalettes.lagoon,
          scale: 1,
          size: const Size(402, 802),
          welcome(),
        ),
      );
      await tester.pump(const Duration(seconds: 2));
      final page = tester.state<ScrollableState>(find.byType(Scrollable).first);
      expect(page.position.maxScrollExtent, 0);
      expect(find.byKey(const Key('welcome.restore')), findsOneWidget);
    });
  });

  // A phone whose hub library doesn't load: Phone only off, and why.
  group('unsupported', () {
    late PhoneHub before;
    setUp(() async {
      before = GetIt.I<PhoneHub>();
      await GetIt.I.unregister<PhoneHub>();
      GetIt.I.registerSingleton<PhoneHub>(FakePhoneHub(unsupported: true));
    });
    tearDown(() async {
      await GetIt.I.unregister<PhoneHub>();
      GetIt.I.registerSingleton<PhoneHub>(before);
    });

    screenGolden(
      'welcome phone unsupported',
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        size: const Size(390, 1000),
        BlocProvider(
          create: (_) => PhoneSetupCubit(
            phoneHub: GetIt.I<PhoneHub>(),
            sessions: GetIt.I<HubSessions>(),
            pair: (_) async => throw UnimplementedError(),
          ),
          child: const WelcomeView(),
        ),
      ),
    );
  });

  screenGolden(
    'hub settings phone',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      // Tall enough for People's Invite family at 2x too.
      size: const Size(390, 1700),
      providers: [
        BlocProvider<HubSettingsCubit>(
          create: (_) => _SeededHubSettings(
            fakeHub(),
            HubSettingsState(
              loading: false,
              hub: DemoHub.hub(testNow, cameraCount: 2),
              devices: DemoHub.devices(testNow).take(1).toList(),
            ),
          ),
        ),
        BlocProvider<UseAsHubCubit>(
          create: (_) => _SeededUseAsHub(const UseAsHubState()),
        ),
        BlocProvider<CloudAlertsCubit>(
          create: (_) => _SeededCloudAlerts(
            const CloudAlertsState(
              alerts: CloudAlerts(
                enabled: true,
                cameras: [
                  CloudAlertCamera(cameraId: 'c1', state: CloudAlertState.home),
                ],
              ),
            ),
          ),
        ),
      ],
      const HubSettingsView(),
    ),
  );

  screenGolden(
    'hub settings use as hub',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1100),
      providers: [
        BlocProvider<HubSettingsCubit>(
          create: (_) => _SeededHubSettings(
            _PhoneHubRepo(),
            HubSettingsState(
              loading: false,
              hub: DemoHub.hub(testNow, cameraCount: 2),
              devices: DemoHub.devices(testNow).take(2).toList(),
              cloud: const CloudSettings(
                mode: CloudMode.camstead,
                chosen: true,
                locked: false,
                status: CloudStatus.online,
              ),
            ),
          ),
        ),
        BlocProvider<CloudAlertsCubit>(
          create: (_) => _SeededCloudAlerts(const CloudAlertsState()),
        ),
        BlocProvider<UseAsHubCubit>(
          create: (_) => _SeededUseAsHub(
            const UseAsHubState(
              on: true,
              lan: ['192.168.1.20:47443'],
              batteryUnrestricted: false,
            ),
          ),
        ),
      ],
      const HubSettingsView(),
    ),
  );
}
