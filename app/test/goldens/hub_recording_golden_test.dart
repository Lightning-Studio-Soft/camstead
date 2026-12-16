import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/timeline_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/demo_timeline.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/history/presentation/cubit/history_cubit.dart';
import 'package:camstead/features/history/presentation/screens/history_screen.dart';
import 'package:camstead/features/hub_recording/presentation/cubit/hub_recording_cubit.dart';
import 'package:camstead/features/hub_recording/presentation/cubit/timeline_cubit.dart';
import 'package:camstead/features/hub_recording/presentation/screens/hub_recording_screen.dart';
import 'package:camstead/features/hub_recording/presentation/widgets/day_list_sheet.dart';
import 'package:camstead/features/hub_recording/presentation/widgets/timeline_view.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/fakes.dart';
import '../helpers/themed.dart';

class _SeededRecording extends HubRecordingCubit {
  _SeededRecording(super.hub, HubRecordingState s)
    : super(cameraId: DemoHub.livingId) {
    emit(s);
  }
}

class _SeededTimeline extends TimelineCubit {
  _SeededTimeline(super.hub, TimelineState s)
    : super(cameraId: s.cameraId, clock: testClock) {
    emit(s);
  }

  // Seeded: nothing loads.
  @override
  Future<void> load() async {}
}

class _SeededHistory extends HistoryCubit {
  _SeededHistory(super.hub, HistoryState s) {
    emit(s);
  }
}

/// Recording to the hub and the History timeline (ADR 0036), on the demo
/// hub's data.
void main() {
  late FakeHubRepository hub;
  late LocalRecording living;
  late LocalRecording yard;
  late Timeline day;
  late Map<String, Camera> cameras;
  final local = testNow.toLocal();
  final today = DateTime(local.year, local.month, local.day);

  final at = DateTime(today.year, today.month, today.day, 14, 12, 30).toUtc();

  /// The day without the card's recordings: still being read, or not
  /// answering ([card]).
  Timeline withoutCard([SourceStatus card = SourceStatus.skipped]) => Timeline(
    cameraId: day.cameraId,
    date: day.date,
    timeZone: day.timeZone,
    from: day.from,
    to: day.to,
    items: day.items.where((i) => i is! TimelineSd).toList(),
    sources: TimelineSources(cloud: SourceStatus.ok, sd: card),
  );

  TimelineState timelineState({
    bool loadingCard = false,
    bool retryingCard = false,
    bool cardUnavailable = false,
  }) => TimelineState(
    cameraId: DemoHub.livingId,
    day: today,
    loading: false,
    loadingCard: loadingCard,
    retryingCard: retryingCard,
    timeline: loadingCard
        ? withoutCard()
        : (retryingCard || cardUnavailable)
        ? withoutCard(SourceStatus.unavailable)
        : day,
    at: at,
    playing: day.items.whereType<TimelineContinuous>().last,
  );

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
    hub = fakeHub();
    living = (await hub.localRecording(DemoHub.livingId)).valueOrNull!;
    yard = (await hub.localRecording(DemoHub.yardId)).valueOrNull!;
    final first = (await hub.timeline(
      DemoHub.livingId,
      today,
      sources: const {TimelineSource.hub, TimelineSource.cloud},
    )).valueOrNull!;
    final card = (await hub.timeline(
      DemoHub.livingId,
      today,
      sources: const {TimelineSource.sd},
    )).valueOrNull!;
    day = first.merge(card);
    cameras = {for (final c in (await hub.cameras()).valueOrNull!) c.id: c};
    // History's tab builds the camera's timeline from GetIt.
    GetIt.I.registerFactoryParam<TimelineCubit, HubRepository, String>(
      (h, _) => _SeededTimeline(h, timelineState()),
    );
  });
  tearDownAll(GetIt.I.reset);

  screenGolden(
    'hub recording continuous',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1000),
      providers: [
        BlocProvider<HubRecordingCubit>(
          create: (_) => _SeededRecording(
            hub,
            HubRecordingState(loading: false, recording: living),
          ),
        ),
      ],
      const HubRecordingView(cameraName: 'Living Room'),
    ),
  );

  screenGolden(
    'hub recording schedule waiting',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1100),
      providers: [
        BlocProvider<HubRecordingCubit>(
          create: (_) => _SeededRecording(
            hub,
            HubRecordingState(
              loading: false,
              recording: LocalRecording(
                plan: yard.plan,
                streams: yard.streams,
                status: LocalRecordingStatus(
                  recording: true,
                  waitingSince: testNow.subtract(const Duration(minutes: 6)),
                  reason: GapReason.noVideo,
                  segments: yard.status.segments,
                  bytes: yard.status.bytes,
                  oldestAt: yard.status.oldestAt,
                ),
              ),
            ),
          ),
        ),
      ],
      const HubRecordingView(cameraName: 'Backyard'),
    ),
  );

  screenGolden(
    'hub recording phone only',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<HubRecordingCubit>(
          create: (_) => _SeededRecording(
            hub,
            HubRecordingState(
              loading: false,
              recording: living.copyWith(plan: const LocalRecordingPlan()),
            ),
          ),
        ),
      ],
      const HubRecordingView(cameraName: 'Living Room', phone: true),
    ),
  );

  screenGolden(
    'timeline',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 900),
      providers: [
        BlocProvider<TimelineCubit>(
          create: (_) => _SeededTimeline(hub, timelineState()),
        ),
      ],
      const Scaffold(
        body: SingleChildScrollView(
          padding: EdgeInsets.all(CsSpace.screen),
          child: TimelineView(),
        ),
      ),
    ),
  );

  screenGolden(
    'timeline reading the card',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 900),
      providers: [
        BlocProvider<TimelineCubit>(
          create: (_) => _SeededTimeline(hub, timelineState(loadingCard: true)),
        ),
      ],
      const Scaffold(
        body: SingleChildScrollView(
          padding: EdgeInsets.all(CsSpace.screen),
          child: TimelineView(phone: true),
        ),
      ),
    ),
  );

  // A card that didn't answer: read again on its own, then Retry.
  for (final (name, s) in [
    ('timeline card busy', () => timelineState(retryingCard: true)),
    ('timeline card unreachable', () => timelineState(cardUnavailable: true)),
  ]) {
    screenGolden(
      name,
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        size: const Size(390, 900),
        providers: [
          BlocProvider<TimelineCubit>(create: (_) => _SeededTimeline(hub, s())),
        ],
        const Scaffold(
          body: SingleChildScrollView(
            padding: EdgeInsets.all(CsSpace.screen),
            child: TimelineView(),
          ),
        ),
      ),
    );
  }

  // History → Day → Show list: the day's videos, newest first.
  screenGolden(
    'timeline list',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 900),
      Builder(
        builder: (context) {
          final t = context.cs;
          return Scaffold(
            body: Container(
              color: t.colors.scrim.withValues(alpha: 0.45),
              alignment: Alignment.bottomCenter,
              child: Material(
                color: t.colors.surfaceRaised,
                shape: RoundedRectangleBorder(borderRadius: t.radii.sheetTopBr),
                child: Padding(
                  padding: const EdgeInsets.only(top: CsSpace.s24),
                  child: CsSheet(
                    title: context.l10n.dayBarListTitle,
                    scrollable: true,
                    child: DayListBody(
                      items: day.items.where(TimelineCubit.playable).toList(),
                      onPlay: (_) {},
                    ),
                  ),
                ),
              ),
            ),
          );
        },
      ),
    ),
  );

  screenGolden(
    'history timeline',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1000),
      providers: [
        BlocProvider<HistoryCubit>(
          create: (_) => _SeededHistory(
            hub,
            HistoryState(
              status: HistoryStatus.ready,
              mode: HistoryMode.timeline,
              cameras: cameras,
              cameraId: DemoHub.livingId,
            ),
          ),
        ),
      ],
      HistoryView(hub: hub),
    ),
  );

  test('the demo plans are what the goldens show', () {
    expect(living.plan.record, LocalRecord.continuous);
    expect(yard.plan.schedule, DemoTimeline.nights);
    expect(yard.plan.stream, StreamKind.main);
  });
}
