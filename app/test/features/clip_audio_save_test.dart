import 'dart:async';

import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/manual_recording_dto.dart';
import 'package:camstead/core/api/dto/timeline_dto.dart';
import 'package:camstead/core/gallery/gallery_saver.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/cloud_clips_cubit.dart';
import 'package:camstead/features/history/presentation/cubit/clip_player_cubit.dart';
import 'package:camstead/features/hub_recording/presentation/cubit/hub_recording_cubit.dart';
import 'package:camstead/features/hub_recording/presentation/screens/hub_recording_screen.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/recordings/presentation/cubit/recordings_cubit.dart';
import 'package:camstead/features/recordings/presentation/screens/recordings_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/fake_live.dart';
import '../helpers/fakes.dart';
import '../helpers/golden_support.dart';
import '../helpers/themed.dart';

/// Sound in the hub's video, longer manual recordings, downloads to the
/// gallery and the card's HD files (2026-10-17).
void main() {
  late FakeHubRepository hub;
  late RecordingSharer sharer;
  late RecordingGallerySaver gallery;

  setUp(() {
    hub = fakeHub();
    sharer = RecordingSharer();
    gallery = RecordingGallerySaver();
  });

  group('Record audio', () {
    blocTest<HubRecordingCubit, HubRecordingState>(
      'says whether the camera sends sound and who decides; the switch saves',
      build: () => HubRecordingCubit(hub, cameraId: DemoHub.livingId),
      act: (c) async {
        await c.load();
        expect(
          c.state.recording!.audio,
          const LocalAudio(available: true, followsCamera: true),
        );
        expect(c.state.plan!.audio, isTrue, reason: 'on by default');
        await c.setAudio(on: false);
      },
      verify: (c) async {
        expect(c.state.plan!.audio, isFalse);
        final saved = (await hub.localRecording(DemoHub.livingId)).valueOrNull!;
        expect(saved.plan.audio, isFalse);
      },
    );

    blocTest<HubRecordingCubit, HubRecordingState>(
      'an older hub (no audio status) gets no audio write',
      build: () => HubRecordingCubit(hub, cameraId: DemoHub.livingId),
      seed: () => const HubRecordingState(
        loading: false,
        recording: LocalRecording(plan: LocalRecordingPlan()),
      ),
      act: (c) => c.setAudio(on: false),
      expect: () => const <HubRecordingState>[],
    );
  });

  group('Manual recording', () {
    late FakeLiveEngine engine;
    setUp(() => engine = FakeLiveEngine());

    LiveCubit live() => LiveCubit(
      hub: hub,
      engine: engine,
      sharer: sharer,
      gallery: gallery,
      clock: testClock,
      cameraId: DemoHub.livingId,
    );

    test('runs up to 30 minutes with sound', () async {
      final r = (await hub.recording(DemoHub.livingId)).valueOrNull!;
      expect((r.limitSeconds, r.withSound), (1800, true));
    });

    test(
      'a recording that stops by itself says why when it is saved',
      () async {
        hub.captureAfter = Duration.zero;
        final c = live();
        await c.start();
        engine.opened.single.play();
        await c.toggleRecording();
        final id = c.state.recording.clip!.id;
        expect(c.state.recording.capturing, isTrue);
        final effects = <LiveEffect>[];
        final sub = c.stream.listen((s) {
          if (s.effect case final e?) effects.add(e);
        });
        hub.push(
          RecordingStopped(
            cameraId: DemoHub.livingId,
            clipId: id,
            reason: RecordingStopReason.timeLimit,
          ),
        );
        await hub.stopRecording(DemoHub.livingId, id);
        await Future<void>.delayed(Duration.zero);
        expect(effects, [LiveEffect.recordingSaved]);
        expect(c.state.recordStopReason, RecordingStopReason.timeLimit);
        expect(c.state.recording.active, isFalse);
        expect(c.state.recording.limitSeconds, 1800, reason: 'limits kept');
        await sub.cancel();
        await c.close();
      },
    );

    test('a snapshot opens the sheet; Download and Share use it', () async {
      final c = live();
      await c.start();
      final effects = <LiveEffect>[];
      final sub = c.stream.listen((s) {
        if (s.effect case final e?) effects.add(e);
      });
      await c.takeSnapshot();
      await Future<void>.delayed(Duration.zero);
      expect(effects, [LiveEffect.snapshotReady]);
      final jpeg = c.state.snapshot!;
      expect(sharer.shared, isEmpty, reason: 'nothing shared until asked');
      expect(await c.saveSnapshot(jpeg), SaveOutcome.saved);
      await c.shareSnapshot(jpeg);
      expect(gallery.saved.single, startsWith('camstead-living-room-'));
      expect(sharer.shared.single, gallery.saved.single);
      await sub.cancel();
      await c.close();
    });

    test('a refused gallery says so', () async {
      gallery.outcome = SaveOutcome.denied;
      final c = live();
      await c.start();
      await c.takeSnapshot();
      expect(await c.saveSnapshot(c.state.snapshot!), SaveOutcome.denied);
      expect(gallery.saved, isEmpty);
      await c.close();
    });
  });

  group('Download', () {
    late HubClip clip;
    setUp(() async {
      clip = (await hub.clips(limit: 1)).valueOrNull!.clips.single;
    });

    blocTest<ClipPlayerCubit, ClipPlayerState>(
      "a clip goes to the gallery once it's here, with a spinner meanwhile",
      build: () {
        return ClipPlayerCubit(
          hub: hub,
          sharer: sharer,
          gallery: gallery,
          clip: clip,
        );
      },
      act: (c) async {
        expect(await c.saveToGallery(), isNull, reason: 'not here yet');
        await c.start();
        expect(await c.saveToGallery(), SaveOutcome.saved);
      },
      verify: (c) {
        expect(gallery.saved.single, 'camstead-${c.state.clip.id}.mp4');
        expect(c.state.pending, isNull);
      },
    );

    test('a cloud clip, from what plays', () async {
      final c = CloudClipsCubit(
        hub,
        cameraId: DemoHub.livingId,
        clock: testClock,
        sharer: sharer,
        gallery: gallery,
      );
      await c.load();
      expect(await c.saveToGallery(), isNull, reason: 'nothing plays yet');
      await c.play(c.state.clips.first);
      expect(c.state.source, isNotNull);
      expect(await c.saveToGallery(), SaveOutcome.saved);
      expect(gallery.saved.single, startsWith('camstead-'));
      await c.close();
    });
  });

  group("The card's HD files", () {
    RecordingsCubit card(HubRepository h) => RecordingsCubit(
      h,
      cameraId: DemoHub.livingId,
      clock: testClock,
      sharer: sharer,
      gallery: gallery,
    );

    blocTest<RecordingsCubit, RecordingsState>(
      'HD lists the same moments from the main stream, and plays nothing yet',
      build: () => card(hub),
      act: (c) async {
        await c.load();
        expect(c.state.source, isNotNull, reason: 'Standard plays at once');
        await c.setStream(StreamKind.main);
      },
      verify: (c) {
        expect(hub.recordingStreams.last, StreamKind.main);
        expect(c.state.stream, StreamKind.main);
        expect(c.state.recordings, isNotEmpty);
        expect(
          c.state.recordings.every((r) => r.stream == StreamKind.main.name),
          isTrue,
        );
        expect(c.state.source, isNull);
      },
    );

    test('a card recording downloads and shares', () async {
      final c = card(hub);
      await c.load();
      expect(await c.saveToGallery(), SaveOutcome.saved);
      await c.share();
      expect(gallery.saved.single, startsWith('camstead-card-'));
      expect(sharer.shared.single, gallery.saved.single);
      await c.close();
    });

    testWidgets('Standard and HD on the screen, with Download and Share', (
      tester,
    ) async {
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
      final c = card(hub);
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
      expect(find.byKey(const Key('recordings.download')), findsOneWidget);
      expect(find.byKey(const Key('recordings.share')), findsOneWidget);
      expect(find.byKey(const Key('recordings.hdNote')), findsNothing);
      await tester.tap(find.byKey(const Key('recordings.stream.main')));
      for (var i = 0; i < 10; i++) {
        await tester.pump(const Duration(milliseconds: 100));
      }
      expect(c.state.stream, StreamKind.main);
      expect(find.byKey(const Key('recordings.hdNote')), findsOneWidget);
    });
  });

  testWidgets('Record audio on the hub recording screen', (tester) async {
    tester.view.physicalSize = const Size(390, 1200) * 3;
    tester.view.devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    final c = HubRecordingCubit(hub, cameraId: DemoHub.livingId);
    addTearDown(c.close);
    await tester.pumpWidget(
      themedApp(BlocProvider.value(value: c, child: const HubRecordingView())),
    );
    await c.load();
    await tester.pumpAndSettle();
    final row = find.byKey(const Key('hubRecording.audio'));
    expect(row, findsOneWidget);
    expect(find.text("Also needs the camera's Record audio"), findsOneWidget);
    await tester.tap(row);
    await tester.pumpAndSettle();
    expect(c.state.plan!.audio, isFalse);
  });

  testWidgets("the camera's own Record audio off: the switch says so", (
    tester,
  ) async {
    tester.view.physicalSize = const Size(390, 1200) * 3;
    tester.view.devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    final c = _Seeded(
      hub,
      const HubRecordingState(
        loading: false,
        recording: LocalRecording(
          plan: LocalRecordingPlan(),
          audio: LocalAudio(available: false, followsCamera: true),
        ),
      ),
    );
    addTearDown(c.close);
    await tester.pumpWidget(
      themedApp(
        BlocProvider<HubRecordingCubit>.value(
          value: c,
          child: const HubRecordingView(),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text("The camera's Record audio is off"), findsOneWidget);
    expect(find.text('The camera sends no audio'), findsNothing);
  });

  testWidgets('an older hub says nothing about sound: no switch', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(390, 1200) * 3;
    tester.view.devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    final c = _Seeded(
      hub,
      const HubRecordingState(
        loading: false,
        recording: LocalRecording(plan: LocalRecordingPlan()),
      ),
    );
    addTearDown(c.close);
    await tester.pumpWidget(
      themedApp(
        BlocProvider<HubRecordingCubit>.value(
          value: c,
          child: const HubRecordingView(),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('hubRecording.record')), findsOneWidget);
    expect(find.byKey(const Key('hubRecording.audio')), findsNothing);
  });
}

class _Seeded extends HubRecordingCubit {
  _Seeded(super.hub, HubRecordingState s) : super(cameraId: DemoHub.livingId) {
    emit(s);
  }
}
