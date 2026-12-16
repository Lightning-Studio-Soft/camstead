import 'dart:async';

import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/desktop/desktop_shell.dart';
import 'package:camstead/core/hub/hub_keep_alive.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/hub_setup/hub_setup_paths.dart';
import 'package:camstead/features/settings/presentation/cubit/cloud_alerts_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/hub_settings_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/use_as_hub_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/hub_settings_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_phone_hub.dart';
import '../../helpers/fakes.dart';
import '../../helpers/golden_support.dart';
import '../../helpers/themed.dart';
import 'away_access_test.dart' show CloudHub, fresh;
import 'settings_screens_test.dart' show AwayHub, frames;

/// The Android service, as the test sets it.
class FakeKeepAlive implements HubKeepAlive {
  KeepAliveStatus current = const KeepAliveStatus(running: true);
  int batterySettings = 0;

  @override
  bool get available => true;

  @override
  Future<void> start(String config) async {}

  @override
  Future<void> stop() async {}

  @override
  Future<KeepAliveStatus> status() async => current;

  @override
  Future<void> openBatterySettings() async => batterySettings++;

  /// A computer (ADR 0109): what the switches asked.
  final asked = <String>[];

  /// What the computer holds when asked to keep awake.
  bool holdsAwake = true;

  /// What Windows answers when asked for the firewall's rules.
  bool allows = true;

  @override
  Future<bool> setKeepAwake({required bool on}) async {
    asked.add('awake:$on');
    return on && holdsAwake;
  }

  @override
  Future<LoginItemState?> setOpenAtLogin({required bool on}) async {
    asked.add('login:$on');
    return on ? LoginItemState.on : LoginItemState.off;
  }

  @override
  Future<bool> allowIncoming() async {
    asked.add('incoming');
    return allows;
  }
}

/// Counts the reconnects asked of it.
class NudgedHub extends CloudHub {
  NudgedHub(super.current);
  int nudges = 0;

  @override
  void nudge() => nudges++;
}

const chosen = CloudSettings(
  mode: CloudMode.camstead,
  chosen: true,
  locked: false,
  status: CloudStatus.online,
);

void main() {
  late FakePhoneHub phone;
  late FakeKeepAlive keepAlive;

  setUp(() {
    phone = FakePhoneHub()..hubId = 'phone-hub';
    keepAlive = FakeKeepAlive();
  });

  UseAsHubCubit cubit([CloudSettings cloud = chosen]) =>
      UseAsHubCubit(phone: phone, keepAlive: keepAlive, hub: CloudHub(cloud));

  blocTest<UseAsHubCubit, UseAsHubState>(
    'off: nothing to ask the phone',
    build: cubit,
    act: (c) => c.load(),
    expect: () => <UseAsHubState>[],
    verify: (_) => expect(phone.calls, isEmpty),
  );

  blocTest<UseAsHubCubit, UseAsHubState>(
    'on: where other phones reach it and the battery setting',
    setUp: () {
      phone.home = true;
      keepAlive.current = const KeepAliveStatus(running: true);
    },
    build: cubit,
    act: (c) => c.load(),
    expect: () => const [
      UseAsHubState(
        on: true,
        lan: FakePhoneHub.lan,
        batteryUnrestricted: false,
      ),
    ],
  );

  test('turning it on restarts the same hub at home', () async {
    final c = cubit();
    expect(await c.turnOn(), isFalse, reason: 'away access already chosen');
    expect(phone.calls, ['home:true']);
    expect(c.state.on, isTrue);
    expect(c.state.lan, FakePhoneHub.lan);
    expect(c.state.effect, UseAsHubEffect.on);
    expect(c.state.busy, isFalse);
    await c.close();
  });

  test('the first time, the owner chooses away access next', () async {
    final c = cubit(fresh);
    expect(await c.turnOn(), isTrue);
    await c.close();
  });

  blocTest<UseAsHubCubit, UseAsHubState>(
    'turning it off: this phone only again',
    setUp: () => phone.home = true,
    build: cubit,
    seed: () => const UseAsHubState(on: true, lan: FakePhoneHub.lan),
    act: (c) => c.turnOff(),
    expect: () => const [
      UseAsHubState(on: true, busy: true, lan: FakePhoneHub.lan),
      UseAsHubState(effect: UseAsHubEffect.off, effectId: 1),
    ],
    verify: (_) => expect(phone.calls, ['home:false']),
  );

  test('on or off, the app reconnects to the restarted hub at once', () async {
    final hub = NudgedHub(chosen);
    final c = UseAsHubCubit(phone: phone, keepAlive: keepAlive, hub: hub);
    await c.turnOn();
    expect(hub.nudges, 1);
    await c.turnOff();
    expect(hub.nudges, 2);
    await c.close();
  });

  blocTest<UseAsHubCubit, UseAsHubState>(
    "a hub that can't restart says so and stays as it was",
    setUp: () => phone.startError = StateError('port taken'),
    build: cubit,
    act: (c) => c.turnOn(),
    expect: () => const [
      UseAsHubState(busy: true),
      UseAsHubState(effect: UseAsHubEffect.failed, effectId: 1),
    ],
  );

  blocTest<UseAsHubCubit, UseAsHubState>(
    'back from battery settings: the new setting shows',
    build: cubit,
    seed: () => const UseAsHubState(on: true, batteryUnrestricted: false),
    act: (c) async {
      await c.openBatterySettings();
      keepAlive.current = const KeepAliveStatus(
        running: true,
        batteryUnrestricted: true,
      );
      await c.refreshBattery();
    },
    expect: () => const [UseAsHubState(on: true)],
    verify: (_) => expect(keepAlive.batterySettings, 1),
  );

  /// Settings → Hub on the hub inside the app.
  Future<void> pumpPhoneHubSettings(WidgetTester tester) async {
    SharedPreferences.setMockInitialValues({});
    final prefs = await LocalPrefs.open();
    await registerScreenDeps(prefs: prefs);
    addTearDown(GetIt.I.reset);
    final themes = await themeCubit(prefs);
    addTearDown(themes.close);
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
    tester.view
      ..physicalSize = const Size(1170, 4000)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    final hub = AwayHub(camstead: true);
    await tester.pumpWidget(
      themedApp(
        MultiBlocProvider(
          providers: [
            BlocProvider(
              create: (_) {
                final c = HubSettingsCubit(hub);
                unawaited(c.load());
                return c;
              },
            ),
            BlocProvider(create: (_) => CloudAlertsCubit(hub)),
            BlocProvider(
              create: (_) {
                final c = UseAsHubCubit(
                  phone: phone,
                  keepAlive: keepAlive,
                  hub: hub,
                );
                unawaited(c.load());
                return c;
              },
            ),
          ],
          child: const HubSettingsView(),
        ),
        providers: [BlocProvider<ThemeCubit>.value(value: themes)],
      ),
    );
    await frames(tester);
  }

  // The owner, 2026-12-05: "do we not have sharing built?" People shows in
  // Phone only too, its Invite family saying it needs a hub; it opens the
  // Set up a hub guide.
  testWidgets('Phone only: People has Invite family, which needs a hub', (
    tester,
  ) async {
    await pumpPhoneHubSettings(tester);
    final opened = <String>[];
    // The same page under a router, to see where the row goes.
    final page = tester.widget<MultiBlocProvider>(
      find.byType(MultiBlocProvider).first,
    );
    final themes = await themeCubit(GetIt.I<LocalPrefs>());
    addTearDown(themes.close);
    await tester.pumpWidget(
      BlocProvider<ThemeCubit>.value(
        value: themes,
        child: themedRouterApp(
          GoRouter(
            routes: [
              GoRoute(path: '/', builder: (context, state) => page),
              GoRoute(
                path: HubSetupPaths.root,
                builder: (context, state) {
                  opened.add(state.uri.toString());
                  return const SizedBox.shrink();
                },
              ),
            ],
          ),
        ),
      ),
    );
    await frames(tester);
    expect(find.text('People'), findsOneWidget);
    expect(find.byKey(const Key('hub.invite')), findsNothing);
    final row = find.byKey(const Key('hub.inviteNeedsHub'));
    expect(tester.widget<CsRow>(row).title, 'Invite family');
    expect(tester.widget<CsRow>(row).subtitle, 'Needs a hub at home');
    await tester.ensureVisible(row);
    await tester.pump();
    await tester.tap(row);
    await frames(tester);
    expect(opened, [HubSetupPaths.root]);
  });

  testWidgets("Settings → Hub on a phone that can't run it: one line", (
    tester,
  ) async {
    phone
      ..unsupported = true
      ..canBeHome = false;
    await pumpPhoneHubSettings(tester);
    expect(
      find.descendant(
        of: find.byKey(const Key('hub.phoneUnsupported')),
        matching: find.text("This phone can't run the hub"),
      ),
      findsOneWidget,
    );
    expect(find.byKey(const Key('hub.useAsHub')), findsNothing);
    expect(phone.calls, isEmpty);
  });

  testWidgets('Settings → Hub: use this phone as the hub, then stop', (
    tester,
  ) async {
    await pumpPhoneHubSettings(tester);
    expect(find.byKey(const Key('hub.phoneUnsupported')), findsNothing);
    String? value(String key) =>
        tester.widget<CsRow>(find.byKey(Key(key))).value;

    // This phone's own hub: no people, no away access yet.
    expect(value('hub.useAsHub'), 'Off');
    expect(find.byKey(const Key('hub.invite')), findsNothing);
    expect(find.byKey(const Key('hub.away')), findsNothing);
    expect(find.byKey(const Key('hub.battery')), findsNothing);

    await tester.tap(find.byKey(const Key('hub.useAsHub')));
    await frames(tester);
    expect(find.text('Make this phone the hub?'), findsOneWidget);
    await tester.tap(find.byKey(const Key('hub.confirmUseAsHub')));
    await frames(tester);
    expect(phone.calls, contains('home:true'));
    expect(find.text('This phone is the hub'), findsOneWidget);
    expect(value('hub.useAsHub'), 'On');
    expect(find.text('192.168.1.20'), findsOneWidget);
    expect(value('hub.battery'), 'Optimized');
    expect(find.byKey(const Key('hub.invite')), findsOneWidget);
    expect(find.byKey(const Key('hub.away')), findsOneWidget);

    await tester.tap(find.byKey(const Key('hub.battery')));
    await frames(tester);
    expect(keepAlive.batterySettings, 1);

    await tester.tap(find.byKey(const Key('hub.useAsHub')));
    await frames(tester);
    expect(find.text('Stop using as hub?'), findsOneWidget);
    await tester.tap(find.byKey(const Key('hub.confirmUseAsHub')));
    await frames(tester, 30);
    expect(phone.calls.last, 'home:false');
    expect(value('hub.useAsHub'), 'Off');
    expect(find.byKey(const Key('hub.invite')), findsNothing);
  });
}
