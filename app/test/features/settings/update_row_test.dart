import 'package:camstead/core/links/links.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/core/updates/app_updates.dart';
import 'package:camstead/features/settings/presentation/screens/settings_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/app_updates.dart';
import '../../helpers/fakes.dart';
import '../../helpers/golden_support.dart';
import '../../helpers/themed.dart';

/// Settings' "Update available" on a computer (ADR 0109, packaging).
void main() {
  late LocalPrefs prefs;
  late ThemeCubit themes;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    prefs = await LocalPrefs.open();
    await registerScreenDeps(prefs: prefs);
    themes = await themeCubit(prefs);
    addTearDown(
      PlatformCaps.debugOverride(
        const PlatformCaps(AppOs.linux, native: false),
      ),
    );
  });
  tearDown(() async {
    await themes.close();
    await GetIt.I.reset();
  });

  Widget app() => themedApp(
    const SettingsScreen(),
    providers: [BlocProvider<ThemeCubit>.value(value: themes)],
  );

  testWidgets(
    'a newer release: the row, with its version, opens the download page',
    (tester) async {
      final updates = await tester.runAsync(() => seededUpdates(prefs));
      GetIt.I.registerSingleton<AppUpdates>(updates!);
      final opened = <Uri>[];
      final before = Links.externalOpener;
      Links.externalOpener = (uri) async {
        opened.add(uri);
        return true;
      };
      addTearDown(() => Links.externalOpener = before);

      await tester.pumpWidget(app());
      await tester.pumpAndSettle();
      final row = find.byKey(const Key('settings.update'));
      expect(row, findsOneWidget);
      expect(
        find.descendant(of: row, matching: find.text('Update available')),
        findsOneWidget,
      );
      expect(
        find.descendant(of: row, matching: find.text('0.2.0')),
        findsOneWidget,
      );
      await tester.tap(row);
      await tester.pump();
      expect(opened, [SiteLinks.download]);
    },
  );

  testWidgets('the same version, or nothing read: no row', (tester) async {
    final updates = await tester.runAsync(
      () => seededUpdates(prefs, version: '0.1.0', build: 23),
    );
    GetIt.I.registerSingleton<AppUpdates>(updates!);
    await tester.pumpWidget(app());
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('settings.update')), findsNothing);
    expect(find.byKey(const Key('settings.about')), findsOneWidget);
  });

  testWidgets('a release read while Settings is open shows at once', (
    tester,
  ) async {
    var answer = '{"version": "0.1.0", "build": 23, "files": []}';
    final updates = AppUpdates(
      prefs: prefs,
      clock: testClock,
      version: '0.1.0',
      build: 23,
      os: AppOs.linux,
      url: Uri.parse('https://example.test/release.json'),
      fetch: (_) async => answer,
    );
    GetIt.I.registerSingleton<AppUpdates>(updates);
    await tester.pumpWidget(app());
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('settings.update')), findsNothing);

    answer = '{"version": "0.3.0", "build": 1, "files": [{"platform": "linux-x86_64"}]}';
    await prefs.remove(LocalPrefs.kUpdateCheckedAt);
    await tester.runAsync(updates.check);
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('settings.update')), findsOneWidget);
    expect(find.text('0.3.0'), findsOneWidget);
  });
}
