import 'dart:async';

import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/api/hub_client.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_read_cache.dart';
import 'package:camstead/core/hub/real_hub_repository.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/core/widgets/hub_status.dart';
import 'package:camstead/features/settings/presentation/cubit/hub_settings_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/hub_settings_screen.dart';
import 'package:dio/dio.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../core/hub/real_hub_repository_test.dart'
    show FakeAdapter, Handler, fixture, home;
import '../../helpers/fakes.dart';
import '../../helpers/golden_support.dart';
import '../../helpers/themed.dart';

/// Settings → Hub over a hub that answers late or never (ADR 0120): what
/// this phone kept shows at once; offline it says so, never skeletons.
void main() {
  late ThemeCubit themes;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    final prefs = await LocalPrefs.open();
    await registerScreenDeps(prefs: prefs);
    themes = await themeCubit(prefs);
  });
  tearDown(() async {
    await themes.close();
    await GetIt.I.reset();
  });

  /// What this phone kept of the hub ten minutes ago.
  HubReadCache kept({String name = 'Home'}) {
    final at = testNow.subtract(const Duration(minutes: 10));
    return HubReadCache(hubId: home.id, clock: testClock)
      ..put('/v1/hub', {...asJson(fixture('hub.json')), 'name': name}, at: at)
      ..put('/v1/devices', asJson(fixture('device_list.json')), at: at)
      ..put('/v1/groups', asJson(fixture('group_list.json')), at: at)
      ..put('/v1/hub/cloud', asJson(fixture('cloud_settings.json')), at: at);
  }

  RealHubRepository repo(HubReadCache cache, Handler handler) {
    final r = RealHubRepository(
      hub: home,
      token: 'tok',
      clock: testClock,
      cache: cache,
      clientFactory: (a, {token}) => HubClient(
        address: a,
        pin: home.fingerprint,
        dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
          ..httpClientAdapter = FakeAdapter(a, handler),
      ),
      connector: (_) => Completer<Never>().future,
    );
    addTearDown(r.dispose);
    return r;
  }

  Future<void> show(
    WidgetTester tester,
    RealHubRepository r, {
    bool homes = false,
  }) async {
    tester.view
      ..physicalSize = const Size(1170, 3000)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      themedApp(
        BlocProvider(
          create: (_) {
            final c = HubSettingsCubit(r);
            unawaited(c.load());
            return c;
          },
          child: HubSettingsView(homes: homes),
        ),
        providers: [BlocProvider<ThemeCubit>.value(value: themes)],
      ),
    );
  }

  Future<void> frames(WidgetTester t, [int n = 5]) async {
    for (var i = 0; i < n; i++) {
      await t.pump(const Duration(milliseconds: 100));
    }
  }

  String? value(WidgetTester t, String key) =>
      t.widget<CsRow>(find.byKey(Key(key))).value;
  String title(WidgetTester t, String key) =>
      t.widget<CsRow>(find.byKey(Key(key))).title;

  testWidgets("what this phone kept shows at once, then the hub's answer", (
    tester,
  ) async {
    final gate = Completer<void>();
    final r = repo(kept(name: 'Cabin'), (a, o) async {
      if (o.path == '/v1/hub') {
        await gate.future;
        return (200, {...asJson(fixture('hub.json')), 'name': 'Lake house'});
      }
      return switch (o.path) {
        '/v1/devices' => (200, fixture('device_list.json')),
        '/v1/groups' => (200, fixture('group_list.json')),
        '/v1/hub/cloud' => (200, fixture('cloud_settings.json')),
        _ => (200, <String, dynamic>{}),
      };
    });
    await show(tester, r);
    await tester.pump();
    await tester.pump();
    // No skeleton: the kept name and people at once.
    expect(find.text('Cabin'), findsOneWidget);
    expect(find.textContaining('Pixel 9'), findsOneWidget);
    expect(find.text("Can't reach hub"), findsNothing);

    gate.complete();
    await frames(tester);
    expect(find.text('Lake house'), findsOneWidget);
    expect(find.text('Cabin'), findsNothing);
  });

  testWidgets('offline with what was kept: the last values, the line, and '
      'Away from home explains', (tester) async {
    final r = repo(
      kept(),
      (a, o) async =>
          throw DioException.connectionError(requestOptions: o, reason: 'x'),
    );
    await show(tester, r);
    await frames(tester);
    expect(title(tester, 'hub.status'), "Can't reach hub");
    expect(find.text('Last seen 10 min ago'), findsOneWidget);
    expect(find.text('0.1.0'), findsOneWidget, reason: 'Version, kept');
    expect(value(tester, 'hub.away'), isNot('Offline'));
    expect(find.textContaining('Pixel 9'), findsOneWidget);
    expect(find.byKey(const Key('hub.offlineState')), findsNothing);

    await tester.tap(find.byKey(const Key('hub.away')));
    await frames(tester);
    expect(find.text('Change this on your home Wi-Fi'), findsOneWidget);
    // Toasts leave on their own.
    await tester.pump(const Duration(seconds: 5));
  });

  testWidgets('offline with nothing kept: Offline rows and Try again within '
      '5 s, never an empty People', (tester) async {
    final never = Completer<(int, Object?)>();
    final r = repo(
      HubReadCache(hubId: home.id, clock: testClock),
      (a, o) => never.future,
    );
    await show(tester, r);
    await tester.pump(const Duration(seconds: 3));
    expect(find.byKey(const Key('hub.offlineState')), findsNothing);
    await tester.pump(const Duration(seconds: 3));
    await tester.pump();
    expect(find.byKey(const Key('hub.offlineState')), findsOneWidget);
    expect(title(tester, 'hub.status'), "Can't reach hub");
    expect(value(tester, 'hub.away'), 'Offline');
    expect(find.text('Hub out of reach'), findsOneWidget);

    // Try again: offline again within 5 s, never a skeleton meanwhile.
    await tester.tap(find.byKey(const Key('hub.offlineRetry')));
    await tester.pump(const Duration(seconds: 6));
    await tester.pump();
    expect(find.byKey(const Key('hub.offlineState')), findsOneWidget);
    expect(find.byType(CsSkeleton), findsNothing);
  });

  testWidgets('offline: the account rows are dimmed with Needs the hub, not '
      'gone (ADR 0121)', (tester) async {
    final r = repo(
      kept(),
      (a, o) async =>
          throw DioException.connectionError(requestOptions: o, reason: 'x'),
    );
    await show(tester, r, homes: true);
    await frames(tester);
    expect(find.byType(HubNeededRow), findsNWidgets(3));
    for (final k in ['hub.account', 'hub.backup', 'hub.history']) {
      final row = tester.widget<CsRow>(
        find.descendant(of: find.byKey(Key(k)), matching: find.byType(CsRow)),
      );
      expect(row.subtitle, 'Needs the hub', reason: k);
      expect(row.dimmed, isTrue, reason: k);
    }
    // A tap says why.
    await tester.tap(find.byKey(const Key('hub.backup')));
    await frames(tester);
    expect(find.byKey(const Key('hub.statusSheet')), findsOneWidget);
    expect(find.text("Can't reach hub"), findsNWidgets(2));
  });
}
