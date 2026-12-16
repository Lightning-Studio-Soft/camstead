import 'dart:async';

import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/timeline_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/history/presentation/cubit/history_cubit.dart';
import 'package:camstead/features/history/presentation/screens/history_screen.dart';
import 'package:camstead/features/history/presentation/widgets/clip_card.dart';
import 'package:camstead/features/hub_recording/hub_recording_module.dart';
import 'package:camstead/features/hub_recording/presentation/cubit/hub_recording_cubit.dart';
import 'package:camstead/features/hub_recording/presentation/cubit/timeline_cubit.dart';
import 'package:camstead/features/hub_recording/presentation/screens/hub_recording_screen.dart';
import 'package:camstead/features/hub_recording/presentation/widgets/timeline_view.dart';
import 'package:camstead/l10n/app_localizations.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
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

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
    registerHubRecording(GetIt.I);
    hub = fakeHub();
    FakeVideoPlatform.install();
  });
  tearDown(() => GetIt.I.reset());

  void phoneView(WidgetTester tester) {
    tester.view
      ..physicalSize = const Size(1170, 3600)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
  }

  Widget recording(HubRecordingCubit c, {bool phone = false}) => themedApp(
    BlocProvider.value(
      value: c,
      child: HubRecordingView(cameraName: 'Front Door', phone: phone),
    ),
  );

  test('a saved minute of 24/7 video says so in History', () {
    final l = lookupAppLocalizations(const Locale('en'));
    final minute = HubClip(
      id: 'm',
      cameraId: DemoHub.livingId,
      startedAt: testNow,
      durationMs: 60000,
      sizeBytes: 1,
      kept: true,
      continuous: true,
    );
    expect(clipKindsLabel(l, minute), '24/7 video');
  });

  testWidgets('choosing 24/7, HD and the days kept', (tester) async {
    phoneView(tester);
    final c = HubRecordingCubit(hub, cameraId: DemoHub.doorId);
    addTearDown(c.close);
    await tester.pumpWidget(recording(c));
    await c.load();
    await frames(tester);
    expect(find.text('Recording events'), findsOneWidget);
    // Not continuous yet: no stream or days.
    expect(find.byKey(const Key('hubRecording.stream')), findsNothing);
    await tester.tap(find.byKey(const Key('hubRecording.record.continuous')));
    await frames(tester);
    expect(c.state.plan?.record, LocalRecord.continuous);
    expect(find.text('Every minute, plus event clips'), findsOneWidget);
    await tester.tap(find.byKey(const Key('hubRecording.stream.main')));
    await frames(tester);
    expect(c.state.plan?.stream, StreamKind.main);
    await tester.tap(find.byKey(const Key('hubRecording.keep.14')));
    await frames(tester);
    expect(c.state.plan?.retentionDays, 14);
    expect(find.byKey(const Key('hubRecording.phoneNote')), findsNothing);
  });

  testWidgets('a schedule asks when first', (tester) async {
    phoneView(tester);
    final c = HubRecordingCubit(hub, cameraId: DemoHub.doorId);
    addTearDown(c.close);
    await tester.pumpWidget(recording(c));
    await c.load();
    await frames(tester);
    await tester.tap(find.byKey(const Key('hubRecording.record.schedule')));
    await frames(tester);
    // The cloud plans' schedule sheet: nights by default.
    await tester.tap(find.byKey(const Key('cloudRecording.schedule.save')));
    await frames(tester);
    expect(c.state.plan?.record, LocalRecord.schedule);
    expect(c.state.plan?.schedule, isA<HoursSchedule>());
    expect(find.byKey(const Key('hubRecording.when')), findsOneWidget);
  });

  testWidgets('a single-stream camera keeps Standard; Phone only says so', (
    tester,
  ) async {
    phoneView(tester);
    final c = HubRecordingCubit(hub, cameraId: DemoHub.livingId);
    addTearDown(c.close);
    await tester.pumpWidget(recording(c, phone: true));
    await c.load();
    await frames(tester);
    expect(find.text('Record to this phone'), findsOneWidget);
    expect(
      find.byKey(const Key('hubRecording.phoneNote')),
      findsOneWidget,
      reason: 'a phone records only while the app runs',
    );
    // Its info: a hub records all the time; the camera's card needs no hub.
    await tester.tap(find.byKey(const Key('hubRecording.phoneNote.info')));
    await frames(tester);
    expect(
      find.text('A hub records 24/7 with the app closed.'),
      findsOneWidget,
    );
    expect(find.byKey(const Key('needsHub.card')), findsOneWidget);
    await tester.tapAt(const Offset(10, 10));
    await frames(tester);
    expect(find.byKey(const Key('hubRecording.singleStream')), findsOneWidget);
    // No HD to pick: it records HD only while someone watches it.
    expect(find.byKey(const Key('hubRecording.stream.main')), findsNothing);
    expect(c.state.plan?.stream, StreamKind.sub);
    expect(find.text('Recording now'), findsOneWidget);
  });

  testWidgets('tapping the day plays that moment', (tester) async {
    phoneView(tester);
    final c = TimelineCubit(hub, cameraId: DemoHub.livingId, clock: testClock);
    addTearDown(c.close);
    await tester.pumpWidget(
      themedApp(
        BlocProvider.value(
          value: c,
          child: const Scaffold(
            body: SingleChildScrollView(child: TimelineView()),
          ),
        ),
      ),
    );
    await c.load();
    await frames(tester, 30);
    expect(find.byKey(const Key('timeline.legend')), findsOneWidget);
    // One combined row first (finding 22); each source's on demand.
    expect(find.text('Card'), findsNothing);
    await tester.tap(find.byKey(const Key('timeline.split')));
    await frames(tester, 5);
    expect(find.text('Card'), findsWidgets, reason: 'the SD card row');
    expect(find.text('Cloud'), findsWidgets);
    await tester.tap(find.byKey(const Key('timeline.split')));
    await frames(tester, 5);
    expect(find.text('Card'), findsNothing);
    // Halfway along the day: early afternoon, in the 24/7 video.
    final bar = find.byKey(const Key('timeline.bar'));
    await tester.tap(bar);
    await frames(tester, 20);
    expect(c.state.playing, isA<TimelineContinuous>());
    expect(c.state.source, isNotNull);
    expect(find.byKey(const Key('timeline.now')), findsOneWidget);
    // Another day.
    await tester.tap(find.byKey(const Key('timeline.day.1')));
    await frames(tester, 30);
    final local = testNow.toLocal();
    expect(c.state.day, DateTime(local.year, local.month, local.day - 1));
    expect(c.state.playing, isNull);
  });

  testWidgets("History → Timeline shows one camera's day", (tester) async {
    phoneView(tester);
    final c = HistoryCubit(hub);
    addTearDown(c.close);
    await tester.pumpWidget(
      themedApp(
        BlocProvider.value(
          value: c,
          child: HistoryView(hub: hub),
        ),
      ),
    );
    unawaited(c.start());
    await frames(tester, 20);
    expect(find.byKey(const Key('timeline.view')), findsNothing);
    await tester.tap(find.byKey(const Key('history.mode.timeline')));
    await frames(tester, 30);
    expect(c.state.mode, HistoryMode.timeline);
    expect(find.byKey(const Key('timeline.view')), findsOneWidget);
    expect(find.byKey(const Key('history.timeline.camera')), findsOneWidget);
    // Back to All: the list as it was.
    await tester.tap(find.text('Recent'));
    await frames(tester, 20);
    expect(find.byKey(const Key('timeline.view')), findsNothing);
    expect(c.state.items, isNotEmpty);
  });

  testWidgets('Day without the camera list: why, and Retry', (tester) async {
    phoneView(tester);
    final failing = _CamerasFail();
    final c = HistoryCubit(failing);
    addTearDown(c.close);
    await tester.pumpWidget(
      themedApp(
        BlocProvider.value(
          value: c,
          child: HistoryView(hub: failing),
        ),
      ),
    );
    unawaited(c.start());
    await frames(tester, 20);
    await tester.tap(find.byKey(const Key('history.mode.timeline')));
    await frames(tester, 20);
    // Not "No cameras yet", and no camera chip with nothing to pick.
    expect(find.byKey(const Key('history.timeline.failed')), findsOneWidget);
    expect(find.byKey(const Key('history.timeline.camera')), findsNothing);
    failing.fail = false;
    await tester.tap(find.text('Retry'));
    await frames(tester, 30);
    expect(find.byKey(const Key('history.timeline.failed')), findsNothing);
    expect(find.byKey(const Key('history.timeline.camera')), findsOneWidget);
  });
}

/// The demo hub, whose camera list doesn't answer while [fail].
class _CamerasFail extends FakeHubRepository {
  _CamerasFail() : super(clock: testClock, bundle: DiskBundle());
  bool fail = true;

  @override
  Future<Result<List<Camera>>> cameras() async =>
      fail ? const Err(AppFailure(FailureKind.offline)) : await super.cameras();
}
