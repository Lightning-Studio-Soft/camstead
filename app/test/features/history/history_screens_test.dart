import 'dart:async';

import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/hub_zones_dto.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/core/theme/builtin_palettes.dart';
import 'package:camstead/core/theme/theme_engine.dart';
import 'package:camstead/features/cloud_ai/data/fake_ai_cloud.dart';
import 'package:camstead/features/cloud_ai/presentation/cubit/cloud_ai_cubit.dart';
import 'package:camstead/features/events/presentation/widgets/event_tile.dart';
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
import '../../helpers/themed.dart';

Future<void> frames(WidgetTester t, [int n = 10]) async {
  for (var i = 0; i < n; i++) {
    await t.pump(const Duration(milliseconds: 100));
  }
}

void main() {
  late FakeHubRepository hub;
  late FakeVideoPlatform video;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
    hub = fakeHub();
    video = FakeVideoPlatform.install();
  });
  tearDown(() => GetIt.I.reset());

  void phoneView(WidgetTester tester) {
    tester.view
      ..physicalSize = const Size(1170, 2532)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
  }

  Widget history() => themedApp(
    BlocProvider(
      create: (_) {
        final c = HistoryCubit(hub);
        unawaited(c.start());
        return c;
      },
      child: HistoryView(hub: hub),
    ),
  );

  /// The player on top of a home route, so it can close itself.
  Widget player(HubClip clip, {FakeHubRepository? on}) {
    final h = on ?? hub;
    final router = GoRouter(
      initialLocation: '/clip',
      routes: [
        GoRoute(
          path: '/',
          builder: (_, _) => const Scaffold(body: Text('home')),
          routes: [
            GoRoute(
              path: 'clip',
              builder: (_, _) => BlocProvider(
                create: (_) {
                  final c = ClipPlayerCubit(
                    hub: h,
                    sharer: RecordingSharer(),
                    clip: clip,
                  );
                  unawaited(c.start());
                  return c;
                },
                child: ClipPlayerView(hub: h, cameraName: 'Front Door'),
              ),
            ),
          ],
        ),
      ],
    );
    return MaterialApp.router(
      routerConfig: router,
      theme: ThemeEngine.build(BuiltinPalettes.lagoon, const Appearance()),
      localizationsDelegates: const [
        AppLocalizations.delegate,
        GlobalMaterialLocalizations.delegate,
        GlobalWidgetsLocalizations.delegate,
        GlobalCupertinoLocalizations.delegate,
      ],
      supportedLocales: AppLocalizations.supportedLocales,
    );
  }

  Future<HubClip> firstClip() async =>
      (await hub.clips(limit: 1)).valueOrNull!.clips.single;

  ClipPlayerCubit cubitOf(WidgetTester tester) =>
      tester.element(find.byType(ClipPlayerView)).read<ClipPlayerCubit>();

  Future<void> unmount(WidgetTester tester) async {
    await tester.pumpWidget(const SizedBox.shrink());
    await frames(tester, 3);
  }

  testWidgets('History: clip cards and event rows; Saved shows storage', (
    tester,
  ) async {
    phoneView(tester);
    final clip = await firstClip();
    await hub.updateClip(clip.id, const ClipPatch(kept: true));
    await tester.pumpWidget(history());
    await frames(tester);
    expect(find.byKey(Key('clip.${clip.id}')), findsOneWidget);
    expect(find.byType(EventTile), findsWidgets);
    expect(find.text('Today'), findsOneWidget);
    await tester.tap(find.text('Saved'));
    await frames(tester);
    expect(find.byKey(const Key('history.storage')), findsOneWidget);
    expect(find.byKey(Key('clip.${clip.id}')), findsOneWidget);
    expect(find.byType(EventTile), findsNothing);
    await unmount(tester);
  });

  testWidgets(
    "a clip shows its event's Cloud AI line; a pull brings new ones",
    (tester) async {
      phoneView(tester);
      final clip = await firstClip();
      final event = (await hub.events()).valueOrNull!.events.firstWhere(
        (e) => e.clipId == clip.id,
      );
      final cloud = FakeAiCloud()..seed(hub.hubId);
      final ai = CloudAiCubit(hubId: hub.hubId, cloud: cloud, clock: testClock);
      await ai.load();
      await tester.pumpWidget(
        themedApp(
          MultiBlocProvider(
            providers: [
              BlocProvider(
                create: (_) {
                  final c = HistoryCubit(hub);
                  unawaited(c.start());
                  return c;
                },
              ),
              BlocProvider.value(value: ai),
            ],
            child: HistoryView(hub: hub),
          ),
        ),
      );
      await frames(tester);
      expect(find.byKey(Key('clip.${clip.id}')), findsOneWidget);
      expect(find.byKey(Key('clip.${clip.id}.caption')), findsNothing);
      // Described after History opened: a pull brings it.
      cloud.seed(hub.hubId, captions: {event.id: 'A cat walks past.'});
      await tester.fling(
        find.byKey(const Key('history.list')),
        const Offset(0, 400),
        1000,
      );
      await frames(tester, 20);
      expect(find.byKey(Key('clip.${clip.id}.caption')), findsOneWidget);
      expect(find.text('A cat walks past.'), findsOneWidget);
      await unmount(tester);
      await ai.close();
    },
  );

  testWidgets('a clip made elsewhere slides in; a deleted one folds away', (
    tester,
  ) async {
    phoneView(tester);
    await tester.pumpWidget(history());
    await frames(tester);
    final fresh = HubClip(
      id: 'fresh',
      cameraId: DemoHub.doorId,
      startedAt: testNow.add(const Duration(minutes: 1)),
      durationMs: 3000,
      sizeBytes: 1000,
      kinds: const ['person'],
      recording: true,
      hasThumbnail: true,
    );
    hub.push(ClipChanged(fresh));
    await frames(tester, 2);
    expect(find.byType(GrowIn), findsOneWidget);
    expect(find.text('Recording'), findsOneWidget);
    await frames(tester);
    expect(find.byType(GrowIn), findsNothing);
    hub.push(const ClipRemoved('fresh'));
    await frames(tester, 2);
    expect(find.byType(FoldAway), findsOneWidget);
    await frames(tester);
    expect(find.byKey(const Key('clip.fresh')), findsNothing);
    await unmount(tester);
  });

  // ADR 0112: the clip still holds the camera's privacy zones; the player
  // covers them.
  testWidgets("the player covers the camera's privacy zones", (tester) async {
    phoneView(tester);
    final clip = await firstClip();
    final zones = (await hub.hubZones(clip.cameraId)).valueOrNull!;
    await hub.setHubZones(
      clip.cameraId,
      HubZonesPatch(
        revision: zones.revision,
        privacy: const HubPrivacyZones(
          enabled: true,
          areas: [MaskArea(x: 0.1, y: 0.1, width: 0.3, height: 0.3)],
        ),
      ),
    );
    await tester.pumpWidget(player(clip));
    await frames(tester);
    expect(find.byKey(const Key('live.privacyZones')), findsOneWidget);
  });

  testWidgets('the player plays at once; pause, 2× and scrubbing', (
    tester,
  ) async {
    phoneView(tester);
    await tester.pumpWidget(player(await firstClip()));
    await frames(tester);
    expect(video.calls, contains('play'));
    await tester.tap(find.byKey(const Key('clip.speed')));
    await frames(tester, 2);
    expect(video.calls, contains('speed 2.0'));
    expect(find.text('2×'), findsOneWidget);
    await tester.tap(find.byKey(const Key('clip.scrubber')));
    await frames(tester, 2);
    expect(video.calls.where((c) => c.startsWith('seek ')), isNotEmpty);
    await tester.tap(find.byKey(const Key('clip.play')));
    await frames(tester, 2);
    expect(video.calls, contains('pause'));
    await unmount(tester);
  });

  testWidgets('Save fills the bookmark; Rename names the clip', (tester) async {
    phoneView(tester);
    await tester.pumpWidget(player(await firstClip()));
    await frames(tester);
    await tester.tap(find.byKey(const Key('clip.save')));
    await frames(tester);
    expect(cubitOf(tester).state.clip.kept, isTrue);
    expect(
      find.descendant(
        of: find.byKey(const Key('clip.save')),
        matching: find.text('Saved'),
      ),
      findsOneWidget,
    );
    await tester.tap(find.byKey(const Key('clip.rename')));
    await frames(tester);
    final field = find.byKey(const Key('clip.renameField'));
    expect(tester.widget<TextField>(field).maxLength, 80);
    await tester.enterText(field, 'Front step');
    await tester.tap(find.byKey(const Key('clip.renameSave')));
    await frames(tester);
    expect(find.text('Front step'), findsOneWidget);
    await unmount(tester);
  });

  testWidgets('Trim: drag the end in, save as new; the length is real', (
    tester,
  ) async {
    phoneView(tester);
    await tester.pumpWidget(player(await firstClip()));
    await frames(tester);
    await tester.tap(find.byKey(const Key('clip.trim')));
    await frames(tester);
    final range = find.byKey(const Key('trim.range'));
    expect(range, findsOneWidget);
    final box = tester.getRect(range);
    await tester.dragFrom(
      Offset(box.right - 9, box.center.dy),
      Offset(-box.width / 2, 0),
    );
    await frames(tester, 3);
    await tester.tap(find.byKey(const Key('trim.save')));
    await frames(tester);
    final made = cubitOf(tester).state.trimmed!;
    expect(made.durationMs, lessThan(FakeHubRepository.demoClipMs));
    expect(made.durationMs % 1000, 0, reason: 'snapped to keyframes');
    expect(made.kept, isTrue);
    await unmount(tester);
  });

  testWidgets('a manual recording says so, not "Motion"', (tester) async {
    phoneView(tester);
    hub.captureAfter = Duration.zero;
    final pressed = (await hub.startRecording(
      DemoHub.livingId,
      'sub',
    )).valueOrNull!.clip!;
    final clip = (await hub.stopRecording(
      DemoHub.livingId,
      pressed.id,
    )).valueOrNull!.clip!;
    expect(clip.manual, isTrue);
    expect(clip.kinds, isEmpty);
    await tester.pumpWidget(player(clip));
    await frames(tester);
    expect(
      find.text('Manual recording'),
      findsNWidgets(2),
      reason: 'title, row',
    );
    expect(find.text('Motion'), findsNothing);
    await unmount(tester);
    await hub.dispose();
  });

  testWidgets('members get no Delete', (tester) async {
    phoneView(tester);
    final member = fakeHub(role: HubRole.member);
    final clip = (await member.clips(limit: 1)).valueOrNull!.clips.single;
    await tester.pumpWidget(player(clip, on: member));
    await frames(tester);
    expect(find.byKey(const Key('clip.delete')), findsNothing);
    expect(find.byKey(const Key('clip.save')), findsOneWidget);
    await unmount(tester);
  });

  testWidgets('the owner confirms Delete and the player closes', (
    tester,
  ) async {
    phoneView(tester);
    final clip = await firstClip();
    await tester.pumpWidget(player(clip));
    await frames(tester);
    await tester.tap(find.byKey(const Key('clip.delete')));
    await frames(tester);
    await tester.tap(find.byKey(const Key('clip.confirmDelete')));
    await frames(tester);
    expect(find.text('home'), findsOneWidget);
    final left = (await hub.clips(limit: 200)).valueOrNull!.clips;
    expect(left.any((c) => c.id == clip.id), isFalse);
    await unmount(tester);
  });
}
