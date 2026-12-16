import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/timeline_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/hub_recording/hub_recording_module.dart';
import 'package:camstead/features/hub_recording/presentation/cubit/timeline_cubit.dart';
import 'package:camstead/features/hub_recording/presentation/widgets/day_bar.dart';
import 'package:camstead/features/hub_recording/presentation/widgets/timeline_view.dart';
import 'package:camstead/l10n/app_localizations.dart';
import 'package:flutter/material.dart';
import 'package:flutter/semantics.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_video.dart';
import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

/// The demo hub, whose card doesn't answer [failures] times (then does),
/// and never with [always].
class _BusyCard extends FakeHubRepository {
  _BusyCard({this.failures = 0, this.always = false})
    : super(clock: testClock, bundle: DiskBundle());
  int failures;
  final bool always;
  int cardReads = 0;

  @override
  Future<Result<Timeline>> timeline(
    String cameraId,
    DateTime day, {
    Set<TimelineSource> sources = const {
      TimelineSource.hub,
      TimelineSource.cloud,
      TimelineSource.sd,
    },
  }) async {
    if (!sources.contains(TimelineSource.sd)) {
      return await super.timeline(cameraId, day, sources: sources);
    }
    cardReads++;
    if (always || failures > 0) {
      failures--;
      // Every other time the hub answers that the card didn't.
      if (cardReads.isEven) {
        return const Err(AppFailure(FailureKind.cameraOffline));
      }
      final ok = (await super.timeline(
        cameraId,
        day,
        sources: sources,
      )).valueOrNull!;
      return Ok(
        Timeline(
          cameraId: ok.cameraId,
          date: ok.date,
          timeZone: ok.timeZone,
          from: ok.from,
          to: ok.to,
          sources: const TimelineSources(
            hub: SourceStatus.skipped,
            sd: SourceStatus.unavailable,
          ),
        ),
      );
    }
    return await super.timeline(cameraId, day, sources: sources);
  }
}

void main() {
  final local = testNow.toLocal();
  final from = DateTime(local.year, local.month, local.day).toUtc();
  final to = DateTime(local.year, local.month, local.day + 1).toUtc();
  DateTime at(int h, int m, [int s = 0]) =>
      DateTime(local.year, local.month, local.day, h, m, s).toUtc();

  // A 2 min 50 s run between two card recordings, as on the owner's E1
  // Pro (2026-10-17): half a pixel on a 270 px bar.
  final run = TimelineContinuous(
    start: at(14, 42, 15),
    end: at(14, 45, 5),
    stream: StreamKind.sub,
    segments: 3,
  );
  final morning = TimelineContinuous(
    start: at(6, 0),
    end: at(10, 0),
    stream: StreamKind.sub,
    segments: 240,
  );
  final cardBefore = TimelineSd(
    start: at(14, 0),
    end: at(14, 30),
    recordingId: 'a',
  );
  final cardAfter = TimelineSd(
    start: at(14, 50),
    end: at(15, 20),
    recordingId: 'b',
  );
  final items = <TimelineItem>[morning, cardBefore, run, cardAfter];
  const lanes = [TimelineLane.hub, TimelineLane.card];
  const width = 270.0;
  double x(DateTime t) => DayBar.xOf(from, to, t, width);
  const hubRow = DayBar.laneHeight / 2;
  const cardRow = DayBar.laneStep + DayBar.laneHeight / 2;
  DayHit? hit(double dx, double dy) => DayBar.hitAt(
    items: items,
    lanes: lanes,
    from: from,
    to: to,
    position: Offset(dx, dy),
    width: width,
  );

  group('DayBar.hitAt', () {
    test('a short run is under half a pixel', () {
      expect(x(run.end) - x(run.start), lessThan(1));
    });

    test('a tap on the run picks it, from that moment', () {
      final h = hit(x(run.start) + 0.2, hubRow)!;
      expect(h.item, run);
      expect(h.at.isBefore(run.start), isFalse);
      expect(h.at.isAfter(run.end), isFalse);
    });

    test('a tap near it on its row picks it too, from its start', () {
      for (final dx in [-20.0, -8.0, 8.0, 20.0]) {
        final h = hit(x(run.start) + dx, hubRow)!;
        expect(h.item, run, reason: '$dx px away');
        expect(h.at, run.start, reason: '$dx px away');
      }
    });

    test('the card row picks the card, even with the run nearer', () {
      final h = hit(x(run.start), cardRow)!;
      expect(h.item, isA<TimelineSd>());
    });

    test('too far from anything on the row: nothing (the caller picks)', () {
      // Midday: 27 px after the morning's run, 26 px before the short one.
      expect(hit(x(at(12, 20)), hubRow), isNull);
    });

    test('just after a long run: its last minute, not its start', () {
      final h = hit(x(morning.end) + 10, hubRow)!;
      expect(h.item, morning);
      expect(h.at, morning.end.subtract(const Duration(minutes: 1)));
    });
  });

  test('the moment a tap reaches plays the run, not a card nearby', () {
    // What the cubit plays at the moment: the best source holding it.
    final h = hit(x(run.start) + 12, hubRow)!;
    expect(TimelineCubit.pick(items, h.at), run);
    // Before: the moment under the finger, 12 px on, was a card's.
    final under = DayBar.timeAt(from, to, x(run.start) + 12, width);
    expect(TimelineCubit.pick(items, under), isNot(run));
  });

  group('DayBar', () {
    late List<DateTime> picked;
    late List<(TimelineItem, DateTime)> played;

    Future<void> show(WidgetTester tester) async {
      picked = [];
      played = [];
      await tester.pumpWidget(
        themedApp(
          Scaffold(
            body: Center(
              child: SizedBox(
                // The bar itself is what's left after the lane names.
                width: 390,
                child: DayBar(
                  from: from,
                  to: to,
                  items: items,
                  lanes: lanes,
                  onScrub: (_) {},
                  onPick: picked.add,
                  onPlayItem: (item, at) => played.add((item, at)),
                ),
              ),
            ),
          ),
        ),
      );
    }

    testWidgets('a finger near the run plays the run', (tester) async {
      await show(tester);
      final bar = tester.getRect(find.byKey(const Key('timeline.bar')));
      final runX = DayBar.xOf(from, to, run.start, bar.width);
      // 12 px off: where a fingertip lands.
      await tester.tapAt(Offset(bar.left + runX + 12, bar.top + hubRow));
      expect(picked.single, run.start);
      expect(TimelineCubit.pick(items, picked.single), run);
      // Its row's video, on the card's row.
      await tester.tapAt(Offset(bar.left + runX, bar.top + cardRow));
      expect(TimelineCubit.pick(items, picked.last), isA<TimelineSd>());
    });

    testWidgets('each video is a button for screen readers', (tester) async {
      final semantics = tester.ensureSemantics();
      await show(tester);
      final l = lookupAppLocalizations(const Locale('en'));
      final label = find.semantics.byLabel(dayItemLabel(l, run, 'en'));
      expect(label, findsOne);
      expect(dayItemLabel(l, run, 'en'), startsWith('24/7 video, 2:42'));
      expect(dayItemLabel(l, run, 'en'), endsWith(', 2 min 50 s'));
      expect(dayItemLabel(l, morning, 'en'), endsWith(', 4 h 0 min'));
      // Every video: the morning's run and both card recordings too.
      for (final i in [morning, cardBefore, cardAfter]) {
        expect(find.semantics.byLabel(dayItemLabel(l, i, 'en')), findsOne);
      }
      expect(dayItemLabel(l, cardAfter, 'en'), startsWith('Card recording'));
      final node = label.evaluate().single;
      final data = node.getSemanticsData();
      expect(data.hasAction(SemanticsAction.tap), isTrue);
      expect(data.flagsCollection.isButton, isTrue);
      // Wide enough to touch: at least 48 px.
      expect(node.rect.width, greaterThanOrEqualTo(48));
      tester.semantics.tap(label);
      expect(played.single, (run, run.start));
      expect(picked, isEmpty);
      semantics.dispose();
    });
  });

  group('History → Day', () {
    setUp(() async {
      SharedPreferences.setMockInitialValues({});
      await registerScreenDeps(prefs: await LocalPrefs.open());
      registerHubRecording(GetIt.I);
      FakeVideoPlatform.install();
    });
    tearDown(() => GetIt.I.reset());

    Future<TimelineCubit> show(
      WidgetTester tester,
      FakeHubRepository hub, {
      List<Duration> retries = TimelineCubit.defaultCardRetries,
    }) async {
      tester.view
        ..physicalSize = const Size(1170, 3600)
        ..devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      final c = TimelineCubit(
        hub,
        cameraId: DemoHub.livingId,
        clock: testClock,
        cardRetries: retries,
      );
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
      await tester.pump();
      return c;
    }

    Future<void> frames(WidgetTester t, [int n = 10]) async {
      for (var i = 0; i < n; i++) {
        await t.pump(const Duration(milliseconds: 100));
      }
    }

    testWidgets('Show list: every video of the day, newest first, plays', (
      tester,
    ) async {
      final c = await show(tester, fakeHub());
      await frames(tester);
      await tester.tap(find.byKey(const Key('timeline.list')));
      await frames(tester, 6);
      expect(find.text("The day's video"), findsOneWidget);
      final videos = c.state.items.where(TimelineCubit.playable).toList()
        ..sort((a, b) => b.start.compareTo(a.start));
      expect(find.byKey(const Key('timeline.list.0')), findsOneWidget);
      // Each row says what it is and where it's kept.
      expect(find.text('24/7 video'), findsWidgets);
      expect(find.text('Card recording'), findsWidgets);
      await tester.tap(find.byKey(const Key('timeline.list.0')));
      await frames(tester, 10);
      expect(find.text("The day's video"), findsNothing);
      expect(c.state.playing, videos.first);
    });

    testWidgets('a busy card is read again on its own', (tester) async {
      final hub = _BusyCard(failures: 2);
      final c = await show(
        tester,
        hub,
        retries: const [Duration(seconds: 5), Duration(seconds: 15)],
      );
      expect(hub.cardReads, 1);
      expect(c.state.retryingCard, isTrue);
      expect(find.text('Card busy, retrying…'), findsOneWidget);
      expect(find.text('Card not reachable now'), findsNothing);
      // The card's row stays, waiting (behind By source).
      expect(find.byKey(const Key('timeline.split')), findsOneWidget);
      await tester.pump(const Duration(seconds: 5));
      await tester.pump();
      expect(hub.cardReads, 2);
      expect(find.text('Card busy, retrying…'), findsOneWidget);
      await tester.pump(const Duration(seconds: 15));
      await tester.pump();
      expect(hub.cardReads, 3);
      expect(c.state.retryingCard, isFalse);
      expect(c.state.timeline!.sources.sd, SourceStatus.ok);
      expect(c.state.items.whereType<TimelineSd>(), isNotEmpty);
      expect(find.text('Card busy, retrying…'), findsNothing);
    });

    testWidgets('a card that never answers: said once, with Retry', (
      tester,
    ) async {
      final hub = _BusyCard(always: true);
      final c = await show(tester, hub, retries: const [Duration(seconds: 5)]);
      expect(find.text('Card busy, retrying…'), findsOneWidget);
      await tester.pump(const Duration(seconds: 5));
      await tester.pump();
      expect(hub.cardReads, 2);
      expect(c.state.cardUnreachable, isTrue);
      expect(find.text('Card not reachable now'), findsOneWidget);
      // Nothing more on its own: each search pauses the camera's video.
      await tester.pump(const Duration(minutes: 2));
      expect(hub.cardReads, 2);
      // Retry: read again (and again on its own if it's still busy).
      await tester.tap(find.byKey(const Key('timeline.card.retry')));
      await tester.pump();
      expect(hub.cardReads, 3);
      expect(find.text('Card busy, retrying…'), findsOneWidget);
      await tester.pump(const Duration(seconds: 5));
      await tester.pump();
      expect(hub.cardReads, 4);
      expect(find.byKey(const Key('timeline.card.retry')), findsOneWidget);
    });

    testWidgets('another day stops the retries', (tester) async {
      final hub = _BusyCard(always: true);
      final c = await show(tester, hub, retries: const [Duration(seconds: 5)]);
      expect(hub.cardReads, 1);
      await tester.pump(const Duration(seconds: 2));
      // The new day reads its card once (busy too), with its own retry.
      await c.selectDay(c.state.day.subtract(const Duration(days: 1)));
      expect(hub.cardReads, 2);
      // The first day's retry would have come now: it doesn't.
      await tester.pump(const Duration(seconds: 3));
      expect(hub.cardReads, 2);
      await tester.pump(const Duration(seconds: 2));
      await tester.pump();
      expect(hub.cardReads, 3, reason: "only the new day's retry");
      expect(c.state.cardUnreachable, isTrue);
    });
  });

  group('the combined row (finding 22)', () {
    final start = DateTime.utc(2026, 12, 4);
    TimelineEvent event(String id, int hour) => TimelineEvent(
      start: start.add(Duration(hours: hour)),
      endOrNull: start.add(Duration(hours: hour, seconds: 20)),
      eventId: id,
      kind: 'person',
    );

    test('a tap on it reaches any source', () {
      final card = TimelineSd(
        start: start.add(const Duration(hours: 12)),
        end: start.add(const Duration(hours: 13)),
        recordingId: 'r1',
        stream: StreamKind.main,
      );
      final hit = DayBar.hitAt(
        items: [card],
        lanes: const [TimelineLane.hub, TimelineLane.card],
        from: start,
        to: start.add(const Duration(days: 1)),
        position: const Offset(512, 4),
        width: 1000,
        combined: true,
      );
      expect(hit?.item, card);
      expect(onLane(card, null), isTrue);
      expect(onLane(card, TimelineLane.hub), isFalse);
    });

    test("the cursor's picture: the last event by then, else the next", () {
      TimelineClip clip(String id, int hour, List<String> kinds) =>
          TimelineClip(
            start: start.add(Duration(hours: hour)),
            end: start.add(Duration(hours: hour, minutes: 1)),
            clipId: id,
            kinds: kinds,
            manual: kinds.isEmpty,
            kept: false,
            recording: false,
          );
      String? near(List<TimelineItem> items, int hour) =>
          switch (eventNear(items, start.add(Duration(hours: hour)))) {
            TimelineEvent(:final eventId) => eventId,
            TimelineClip(:final clipId) => clipId,
            _ => null,
          };
      final items = [event('a', 3), event('b', 9), event('c', 15)];
      expect(near(items, 10), 'b');
      expect(near(items, 1), 'a');
      expect(near(items, 20), 'c');
      expect(near(const [], 0), isNull);
      // An event with a clip counts; a clip made by hand doesn't.
      final clips = [
        event('a', 3),
        clip('k', 6, const ['person']),
        clip('m', 8, const []),
      ];
      expect(near(clips, 9), 'k');
    });

    test("the axis in the locale's clock", () {
      expect(axisLabels('en_US', bigText: false).map(_plain), [
        '12 AM',
        '6 AM',
        '12 PM',
        '6 PM',
        '12 AM',
      ]);
      expect(axisLabels('en_US', bigText: true).map(_plain), [
        '12 AM',
        '12 PM',
        '12 AM',
      ]);
      expect(axisLabels('en_GB', bigText: false), [
        '00',
        '06',
        '12',
        '18',
        '00',
      ]);
    });
  });
}

/// intl puts a narrow no-break space before AM and PM.
String _plain(String s) => s.replaceAll(' ', ' ');
