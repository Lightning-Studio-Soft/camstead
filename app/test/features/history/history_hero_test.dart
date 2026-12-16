import 'dart:async';

import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/router/route_args.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/core/theme/builtin_palettes.dart';
import 'package:camstead/core/theme/theme_engine.dart';
import 'package:camstead/features/history/presentation/cubit/clip_player_cubit.dart';
import 'package:camstead/features/history/presentation/cubit/history_cubit.dart';
import 'package:camstead/features/history/presentation/screens/clip_player_screen.dart';
import 'package:camstead/features/history/presentation/screens/history_screen.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_localizations/flutter_localizations.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_video.dart';
import '../../helpers/fakes.dart';

/// A clip opened from History flies its picture into the player: one Hero
/// per tag on each side of the flight (the whole-app journey
/// history-open-clip threw "multiple heroes that share the same tag").
void main() {
  late FakeHubRepository hub;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
    hub = fakeHub();
    FakeVideoPlatform.install();
  });
  tearDown(() => GetIt.I.reset());

  testWidgets('a clip opens from History and back, without a Hero clash', (
    tester,
  ) async {
    tester.view
      ..physicalSize = const Size(1170, 2532)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    final clip = (await hub.clips(limit: 1)).valueOrNull!.clips.single;
    final router = GoRouter(
      routes: [
        GoRoute(
          path: '/',
          builder: (_, _) => BlocProvider(
            create: (_) {
              final c = HistoryCubit(hub);
              unawaited(c.start());
              return c;
            },
            child: Scaffold(body: HistoryView(hub: hub)),
          ),
        ),
        GoRoute(
          path: '/clip/:id',
          pageBuilder: (_, state) {
            final args = state.extra! as ClipRouteArgs;
            return csPage(
              key: state.pageKey,
              child: BlocProvider(
                create: (_) {
                  final c = ClipPlayerCubit(
                    hub: hub,
                    sharer: RecordingSharer(),
                    clip: args.clip,
                  );
                  unawaited(c.start());
                  return c;
                },
                child: ClipPlayerView(hub: hub, cameraName: args.cameraName),
              ),
            );
          },
        ),
      ],
    );
    await tester.pumpWidget(
      MaterialApp.router(
        routerConfig: router,
        theme: ThemeEngine.build(BuiltinPalettes.lagoon, const Appearance()),
        localizationsDelegates: const [
          AppLocalizations.delegate,
          GlobalMaterialLocalizations.delegate,
          GlobalWidgetsLocalizations.delegate,
          GlobalCupertinoLocalizations.delegate,
        ],
        supportedLocales: AppLocalizations.supportedLocales,
      ),
    );
    for (var i = 0; i < 10; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
    await tester.tap(find.byKey(Key('clip.${clip.id}')));
    for (var i = 0; i < 20; i++) {
      await tester.pump(const Duration(milliseconds: 50));
      expect(tester.takeException(), isNull);
    }
    expect(find.byType(ClipPlayerView), findsOneWidget);
    router.pop();
    for (var i = 0; i < 20; i++) {
      await tester.pump(const Duration(milliseconds: 50));
      expect(tester.takeException(), isNull);
    }
    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pump(const Duration(milliseconds: 300));
  });
}
