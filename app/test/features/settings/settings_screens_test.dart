import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/hub_settings_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/appearance_screen.dart';
import 'package:camstead/features/settings/presentation/screens/hub_settings_screen.dart';
import 'package:camstead/features/settings/presentation/screens/settings_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_phone_hub.dart' show fakeB64;
import '../../helpers/fakes.dart';
import '../../helpers/golden_support.dart';
import '../../helpers/themed.dart';

Future<void> frames(WidgetTester t, [int n = 10]) async {
  for (var i = 0; i < n; i++) {
    await t.pump(const Duration(milliseconds: 100));
  }
}

/// A real (not demo) hub reached through the owner's VPN, with its own helper.
class AwayHub extends FakeHubRepository {
  AwayHub({
    this.reach = HubRoute.vpn,
    this.helperUrl,
    this.vpn = const [],
    this.camstead = false,
  }) : super(clock: testClock, bundle: DiskBundle());

  final HubRoute reach;
  final String? helperUrl;
  final List<String> vpn;
  final bool camstead;

  @override
  bool get isDemo => false;

  @override
  HubRoute get route => reach;

  @override
  HubLink get link => HubLink.online;

  @override
  Future<Result<CloudSettings>> cloudSettings() async => Ok(
    CloudSettings(
      mode: camstead
          ? CloudMode.camstead
          : (helperUrl == null ? CloudMode.off : CloudMode.custom),
      url: helperUrl,
      chosen: true,
      locked: false,
      status: CloudStatus.online,
    ),
  );

  @override
  Future<Result<HubInfo>> hub() async {
    final demo = (await super.hub()).valueOrNull!;
    return Ok(
      HubInfo(
        id: demo.id,
        name: demo.name,
        version: demo.version,
        time: demo.time,
        cameraCount: demo.cameraCount,
        mode: demo.mode,
        publicKey: demo.publicKey,
        lanAddresses: const ['192.168.1.76:8443'],
        vpnAddresses: vpn,
        helperUrl: helperUrl,
      ),
    );
  }
}

void main() {
  late ThemeCubit themes;
  late FakeHubRepository hub;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    final prefs = await LocalPrefs.open();
    await registerScreenDeps(prefs: prefs);
    themes = await themeCubit(prefs);
    hub = fakeHub();
  });
  tearDown(() async {
    await themes.close();
    await GetIt.I.reset();
  });

  Widget app(Widget child) => themedApp(
    child,
    providers: [BlocProvider<ThemeCubit>.value(value: themes)],
  );

  testWidgets('Settings lists appearance, hub, cameras, about', (tester) async {
    await tester.pumpWidget(app(const SettingsScreen()));
    await frames(tester);
    for (final k in [
      'settings.appearance',
      'settings.hub',
      'settings.cameras',
      'settings.pair',
      'settings.about',
    ]) {
      expect(find.byKey(Key(k)), findsOneWidget, reason: k);
    }
    expect(find.text('Auto'), findsOneWidget);
  });

  testWidgets('The pair row says Add another home once a hub is paired', (
    tester,
  ) async {
    String title() =>
        tester.widget<CsRow>(find.byKey(const Key('settings.pair'))).title;

    await tester.pumpWidget(app(const SettingsScreen()));
    await frames(tester);
    expect(title(), 'Pair a hub');

    await GetIt.I<HubSessions>().addPaired(
      PairedHub(
        id: 'home-hub',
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
    await tester.pumpWidget(const SizedBox());
    await tester.pumpWidget(app(const SettingsScreen()));
    await frames(tester);
    expect(title(), 'Add another home');
  });

  testWidgets('Appearance changes apply at once and persist', (tester) async {
    tester.view
      ..physicalSize = const Size(1170, 6000)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(app(const AppearanceScreen()));
    await frames(tester);
    await tester.tap(find.byKey(const Key('theme.lagoon_night')));
    await tester.tap(find.byKey(const Key('accent.10')));
    await tester.tap(find.byKey(const Key('font.manrope')));
    await tester.tap(find.byKey(const Key('corners.round')));
    await tester.tap(find.text('Reduced'));
    await tester.tap(find.text('List'));
    await tester.tap(find.byKey(const Key('overlay.timestamp')));
    await frames(tester);
    final a = themes.state.appearance;
    expect(a.themeId, 'lagoon_night');
    expect(a.accentHue, 10);
    expect(a.fontPair, 'manrope');
    expect(a.corners, CornerStyle.round);
    expect(a.motion, MotionPref.reduced);
    expect(a.grid, GridLayout.list);
    expect(a.overlays.timestamp, isFalse);
    expect(
      GetIt.I<LocalPrefs>().getString(LocalPrefs.kAppearance),
      contains('"grid":"list"'),
    );
    await tester.tap(find.byKey(const Key('appearance.reset')));
    await frames(tester);
    expect(themes.state.appearance, const Appearance());
  });

  testWidgets('Hub: people with their role and cameras; owners invite', (
    tester,
  ) async {
    tester.view
      ..physicalSize = const Size(1170, 3000)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      app(
        BlocProvider(
          create: (_) {
            final c = HubSettingsCubit(hub);
            unawaited(c.load());
            return c;
          },
          child: const HubSettingsView(),
        ),
      ),
    );
    await frames(tester);
    expect(find.text('Pixel 9 · This device'), findsOneWidget);
    expect(find.textContaining("Sam's iPhone"), findsOneWidget);
    // A viewer of the "Outside" group, a guest of one camera.
    expect(find.textContaining('Viewer · Outside'), findsOneWidget);
    expect(find.textContaining('Guest · 1 camera'), findsOneWidget);
    expect(find.byKey(const Key('hub.invite')), findsOneWidget);
    // Camera time from the hub (ADR 0043): owners and admins.
    expect(find.byKey(const Key('hub.cameraTime')), findsOneWidget);
    // Removing a person is on their own page.
    expect(find.byIcon(CsIcons.trash), findsNothing);
  });

  testWidgets('Hub: a viewer sees only themselves and no invite', (
    tester,
  ) async {
    tester.view
      ..physicalSize = const Size(1170, 3000)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      app(
        BlocProvider(
          create: (_) {
            final c = HubSettingsCubit(
              FakeHubRepository(
                clock: testClock,
                bundle: DiskBundle(),
                role: HubRole.viewer,
              ),
            );
            unawaited(c.load());
            return c;
          },
          child: const HubSettingsView(),
        ),
      ),
    );
    await frames(tester);
    expect(find.text('Viewer'), findsOneWidget);
    expect(find.byKey(const Key('hub.invite')), findsNothing);
    expect(find.byKey(const Key('hub.activity')), findsNothing);
    expect(find.byKey(const Key('hub.cameraTime')), findsNothing);
    expect(find.byIcon(CsIcons.trash), findsNothing);
  });

  testWidgets('Hub: how the phone reaches it, at home and away', (
    tester,
  ) async {
    Future<void> show(HubRepository h) async {
      await tester.pumpWidget(
        app(
          BlocProvider(
            key: UniqueKey(),
            create: (_) {
              final c = HubSettingsCubit(h);
              unawaited(c.load());
              return c;
            },
            child: const HubSettingsView(),
          ),
        ),
      );
      await frames(tester);
    }

    String value(String key) =>
        tester.widget<CsRow>(find.byKey(Key(key))).value!;
    String title(String key) =>
        tester.widget<CsRow>(find.byKey(Key(key))).title;

    await show(
      AwayHub(
        vpn: const ['100.101.102.103:8443'],
        helperUrl: 'https://helper.example.net',
      ),
    );
    expect(title('hub.status'), 'Connected through VPN');
    expect(value('hub.away'), 'Works');
    // What it runs on is one tap in, not on this row.
    expect(find.text('helper.example.net'), findsNothing);

    await show(
      AwayHub(reach: HubRoute.relay, helperUrl: 'https://helper.example.net'),
    );
    expect(title('hub.status'), 'Connected away from home');
    expect(value('hub.away'), 'Works');

    // Camstead cloud reads the same: it works.
    await show(
      AwayHub(
        reach: HubRoute.relay,
        helperUrl: 'https://d17.execute-api.us-east-1.amazonaws.com',
        camstead: true,
      ),
    );
    expect(value('hub.away'), 'Works');

    await show(AwayHub(reach: HubRoute.lan));
    expect(title('hub.status'), 'Connected at home');
    expect(value('hub.away'), 'Home only');

    // The demo hub has no real connection to describe.
    await show(hub);
    expect(find.byKey(const Key('hub.status')), findsNothing);
  });
}
