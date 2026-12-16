import 'dart:async';

import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/recordings/presentation/cubit/recordings_cubit.dart';
import 'package:camstead/features/recordings/presentation/screens/recordings_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import '../../helpers/golden_support.dart';
import '../../helpers/themed.dart';

void main() {
  RecordingsCubit cubit({String camera = DemoHub.livingId}) =>
      RecordingsCubit(fakeHub(), cameraId: camera, clock: testClock);

  group('RecordingsCubit', () {
    blocTest<RecordingsCubit, RecordingsState>(
      'opens on the newest day and plays its newest recording',
      build: cubit,
      act: (c) => c.load(),
      verify: (c) {
        final s = c.state;
        final today = testNow.toLocal();
        expect(s.days.first, DateTime(today.year, today.month, today.day));
        expect(s.days, hasLength(today.day.clamp(1, 5)));
        expect(s.recordings, isNotEmpty);
        expect(
          s.recordings.every((r) => r.start.isBefore(testNow)),
          isTrue,
          reason: 'nothing from later today',
        );
        expect(s.selected, s.recordings.first);
        expect(s.source, isA<ClipAsset>());
        expect(s.progress, isNull);
      },
    );

    test('another day, another recording', () async {
      final c = cubit();
      await c.load();
      final yesterday = c.state.days[1];
      await c.selectDay(yesterday);
      expect(c.state.day, yesterday);
      expect(c.state.recordings, hasLength(12), reason: 'a whole day');
      final pick = c.state.recordings.last;
      await c.play(pick);
      expect(c.state.selected, pick);
      expect(c.state.source, isNotNull);
      await c.close();
    });

    blocTest<RecordingsCubit, RecordingsState>(
      'a camera without recordings',
      build: () => cubit(camera: DemoHub.yardId),
      act: (c) => c.load(),
      verify: (c) {
        expect(c.state.days, isEmpty);
        expect(c.state.selected, isNull);
      },
    );
  });

  testWidgets('picking a recording from the list', (tester) async {
    SharedPreferences.setMockInitialValues({});
    final prefs = await LocalPrefs.open();
    await registerScreenDeps(prefs: prefs);
    final themes = await themeCubit(prefs);
    addTearDown(() async {
      await themes.close();
      await GetIt.I.reset();
    });
    tester.view
      ..physicalSize = const Size(1170, 5000)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    final c = cubit();
    await tester.pumpWidget(
      themedApp(
        BlocProvider<RecordingsCubit>(
          create: (_) {
            unawaited(c.load());
            return c;
          },
          child: const RecordingsView(cameraName: 'Living Room'),
        ),
        providers: [BlocProvider<ThemeCubit>.value(value: themes)],
      ),
    );
    for (var i = 0; i < 20; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
    expect(find.byKey(const Key('recordings.timeline')), findsOneWidget);
    final last = c.state.recordings.last;
    await tester.tap(find.byKey(Key('recordings.${last.id}')));
    for (var i = 0; i < 10; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
    expect(c.state.selected, last);
    // The day chips switch days.
    final day = c.state.days[1];
    await tester.tap(find.byKey(Key('recordings.day.${day.day}')));
    for (var i = 0; i < 10; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
    expect(c.state.day, day);
  });
}
