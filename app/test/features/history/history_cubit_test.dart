import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/events/domain/event_filter.dart';
import 'package:camstead/features/history/domain/history_feed.dart';
import 'package:camstead/features/history/presentation/cubit/history_cubit.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';

class _Offline extends FakeHubRepository {
  _Offline() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<ClipPage>> clips({
    String? cameraId,
    String? kind,
    bool? kept,
    String? before,
    int limit = 50,
  }) async => const Err(AppFailure(FailureKind.offline));
}

HubClip _clip(String id, {bool kept = false, String kind = 'person'}) =>
    HubClip(
      id: id,
      cameraId: DemoHub.doorId,
      startedAt: testNow.add(const Duration(minutes: 1)),
      durationMs: 4000,
      sizeBytes: 1000,
      kinds: [kind],
      kept: kept,
      recording: true,
      hasThumbnail: true,
    );

void main() {
  late FakeHubRepository hub;
  setUp(() => hub = fakeHub());

  List<String> ids(HistoryCubit c) => c.state.items.map((i) => i.id).toList();

  blocTest<HistoryCubit, HistoryState>(
    'All: clips and video-less events in one newest-first timeline',
    build: () => HistoryCubit(hub, pageSize: 10),
    act: (c) => c.start(),
    verify: (c) {
      expect(c.state.status, HistoryStatus.ready);
      expect(c.state.items.whereType<ClipItem>(), isNotEmpty);
      expect(c.state.items.whereType<EventItem>(), isNotEmpty);
      expect(
        c.state.items.whereType<EventItem>().every(
          (i) => i.event.clipId == null,
        ),
        isTrue,
        reason: 'events with video show inside their clip card',
      );
      final times = c.state.items.map((i) => i.at).toList();
      expect([...times]..sort((a, b) => b.compareTo(a)), times);
      expect(c.state.cameras.keys, contains(DemoHub.livingId));
      expect(c.state.hasMore, isTrue);
    },
  );

  blocTest<HistoryCubit, HistoryState>(
    'scrolling pages whichever source is behind until both run out',
    build: () => HistoryCubit(hub, pageSize: 5),
    act: (c) async {
      await c.start();
      while (c.state.hasMore) {
        await c.loadMore();
      }
    },
    verify: (c) {
      final all = DemoHub.events(testNow);
      final clips = all.where((e) => e.clipId != null).length;
      final bare = all.where((e) => e.clipId == null).length;
      expect(c.state.items.whereType<ClipItem>(), hasLength(clips));
      expect(c.state.items.whereType<EventItem>(), hasLength(bare));
      expect(ids(c).toSet(), hasLength(clips + bare), reason: 'no duplicates');
      expect(c.state.loadingMore, isFalse);
    },
  );

  blocTest<HistoryCubit, HistoryState>(
    'Saved lists kept clips only, with the storage summary',
    build: () => HistoryCubit(hub),
    act: (c) async {
      final first = (await hub.clips(limit: 1)).valueOrNull!.clips.single;
      await hub.updateClip(first.id, const ClipPatch(kept: true));
      await c.start();
      await c.setMode(HistoryMode.saved);
    },
    verify: (c) {
      expect(c.state.items, hasLength(1));
      expect(c.state.items.single, isA<ClipItem>());
      expect(c.state.storage?.keptCount, 1);
      expect(c.state.hasMore, isFalse);
    },
  );

  blocTest<HistoryCubit, HistoryState>(
    'kind and camera filters reload both sources',
    build: () => HistoryCubit(hub),
    act: (c) async {
      await c.start();
      await c.setFilter(EventFilter.people);
      await c.setCamera(DemoHub.doorId);
    },
    verify: (c) {
      expect(c.state.items, isNotEmpty);
      for (final i in c.state.items) {
        switch (i) {
          case ClipItem(:final clip):
            expect(clip.kinds, contains('person'));
            expect(clip.cameraId, DemoHub.doorId);
          case EventItem(:final event):
            expect(event.kind, 'person');
            expect(event.cameraId, DemoHub.doorId);
        }
      }
    },
  );

  test('a new clip slides in, then updates in place', () async {
    final c = HistoryCubit(hub);
    await c.start();
    hub.push(ClipChanged(_clip('new')));
    await Future<void>.delayed(Duration.zero);
    expect(ids(c).first, 'clip:new');
    expect(c.state.fresh, {'clip:new'});
    c.markSeen('clip:new');
    expect(c.state.fresh, isEmpty);
    hub.push(
      ClipChanged(_clip('new').copyWith(recording: false, title: 'Mail')),
    );
    await Future<void>.delayed(Duration.zero);
    final item = c.state.items.first as ClipItem;
    expect(item.clip.title, 'Mail');
    expect(item.clip.recording, isFalse);
    expect(c.state.fresh, isEmpty, reason: 'an edit does not slide in again');
    await c.close();
  });

  test('a clip that no longer matches, or is deleted, animates out', () async {
    final first = (await hub.clips(limit: 1)).valueOrNull!.clips.single;
    await hub.updateClip(first.id, const ClipPatch(kept: true));
    final c = HistoryCubit(hub);
    await c.start();
    await c.setMode(HistoryMode.saved);
    await hub.updateClip(first.id, const ClipPatch(kept: false));
    await Future<void>.delayed(Duration.zero);
    expect(c.state.leaving, {'clip:${first.id}'});
    expect(ids(c), contains('clip:${first.id}'), reason: 'still animating');
    c.gone('clip:${first.id}');
    expect(ids(c), isEmpty);
    await c.close();
  });

  test(
    'deleted elsewhere: the card leaves; its events lose their video',
    () async {
      final c = HistoryCubit(hub);
      await c.start();
      final clip = c.state.items.whereType<ClipItem>().first.clip;
      await hub.deleteClip(clip.id);
      await Future<void>.delayed(Duration.zero);
      expect(c.state.leaving, contains('clip:${clip.id}'));
      c.gone('clip:${clip.id}');
      expect(ids(c), isNot(contains('clip:${clip.id}')));
      expect(c.state.feed.events.where((e) => e.clipId == clip.id), isEmpty);
      await c.close();
    },
  );

  test('a live event without video joins as a row when it matches', () async {
    final c = HistoryCubit(hub);
    await c.start();
    await c.setFilter(EventFilter.pets);
    HubEvent ev(String id, String kind) => HubEvent(
      id: id,
      cameraId: DemoHub.garageId,
      kind: kind,
      startedAt: testNow.add(const Duration(minutes: 2)),
      hasSnapshot: true,
    );
    hub
      ..push(EventArrived(ev('p1', 'pet')))
      ..push(EventArrived(ev('m1', 'motion')));
    await Future<void>.delayed(Duration.zero);
    expect(ids(c).first, 'event:p1');
    expect(ids(c), isNot(contains('event:m1')));
    expect(c.state.fresh, {'event:p1'});
    c.eventRemoved('p1');
    expect(ids(c), isNot(contains('event:p1')));
    await c.close();
  });

  blocTest<HistoryCubit, HistoryState>(
    'out of reach with nothing loaded: a failed state',
    build: () => HistoryCubit(_Offline()),
    act: (c) => c.start(),
    verify: (c) {
      expect(c.state.status, HistoryStatus.failed);
      expect(c.state.failure?.kind, FailureKind.offline);
    },
  );

  test('the horizon keeps older items back until their page arrives', () {
    HubEvent ev(String id, int minutesAgo) => HubEvent(
      id: id,
      cameraId: 'c',
      kind: 'motion',
      startedAt: testNow.subtract(Duration(minutes: minutesAgo)),
      hasSnapshot: true,
    );
    HubClip clip(String id, int minutesAgo) => HubClip(
      id: id,
      cameraId: 'c',
      startedAt: testNow.subtract(Duration(minutes: minutesAgo)),
      durationMs: 1000,
      sizeBytes: 1,
    );
    final feed = HistoryFeed(
      clips: [clip('a', 1), clip('b', 10)],
      clipsNext: 'b',
      events: [ev('x', 2), ev('y', 30)],
      eventsNext: 'y',
    );
    // Clips are only known down to 10 min ago: the 30-min event waits.
    expect(feed.items.map((i) => i.id), ['clip:a', 'event:x', 'clip:b']);
    expect(feed.nextSource, HistorySource.clips);
    final done = feed.copyWith(clearClipsNext: true);
    expect(done.items.map((i) => i.id).last, 'event:y');
    expect(done.nextSource, HistorySource.events);
  });
}
