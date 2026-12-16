import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/live/data/live_grid_store.dart';
import 'package:camstead/features/live/domain/live_engine.dart';
import 'package:camstead/features/live/domain/live_grid.dart';
import 'package:camstead/features/live/presentation/cubit/live_grid_cubit.dart';
import 'package:flutter/widgets.dart' show Size;
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fake_live.dart';
import '../../helpers/fakes.dart';

/// The demo hub with every camera online, its access, route and relay
/// under the test's control.
class _Hub extends FakeHubRepository {
  _Hub({super.cameras, this.remote = false, super.relay, bool live = true})
    : _live = live,
      super(clock: testClock, bundle: DiskBundle());

  bool remote;
  bool _live;

  set live(bool on) => _live = on;

  @override
  DevicePermissions get permissions => DevicePermissions(live: _live);

  @override
  bool get isRemote => remote;
}

const String _living = DemoHub.livingId;
const String _door = DemoHub.doorId;
const String _yard = DemoHub.yardId;
const String _garage = DemoHub.garageId;

/// The demo's four cameras, the garage online too.
List<Camera> _four() => [
  for (final c in DemoHub.cameras(testClock.now()))
    if (c.status == CameraStatus.offline)
      c.copyWith(status: CameraStatus.online)
    else
      c,
];

Camera _camera(String id) => _four().firstWhere((c) => c.id == id);

const _noVideo = AppFailure(FailureKind.offline, code: 'no_video');

void main() {
  late FakeLiveEngine engine;
  late MemoryLiveGridStore store;

  setUp(() {
    engine = FakeLiveEngine();
    store = MemoryLiveGridStore();
    LiveGridCubit.resetRelayAnswers();
  });

  LiveGridCubit grid(
    HubRepository hub, {
    int maxTiles = 4,
    Duration retryAfter = const Duration(milliseconds: 20),
    int retries = 1,
    int? startLimit,
    Duration stallCheck = const Duration(minutes: 5),
  }) => LiveGridCubit(
    hub: hub,
    engine: engine,
    store: store,
    maxTiles: maxTiles,
    startLimit: startLimit,
    retryAfter: retryAfter,
    retries: retries,
    stallCheck: stallCheck,
    stallAfter: stallCheck * 2,
  );

  List<TileStatus> statuses(LiveGridCubit c) => [
    for (final t in c.state.tiles) t.status,
  ];

  FakeConnection session(String cameraId) =>
      engine.opened.lastWhere((s) => s.cameraId == cameraId);

  group('start limit', () {
    blocTest<LiveGridCubit, LiveGridState>(
      'two sessions connect at once at home, each video only on the sub '
      'stream; the next starts when one plays',
      build: () => grid(_Hub(cameras: _four())),
      act: (c) async {
        await c.start();
        expect([for (final s in engine.opened) s.cameraId], [_living, _door]);
        expect(statuses(c), [
          TileStatus.connecting,
          TileStatus.connecting,
          TileStatus.waiting,
          TileStatus.waiting,
        ]);
        engine.opened[0].play();
        expect(engine.opened, hasLength(3));
        engine.opened[1].play();
        engine.opened[2].play();
        expect(engine.opened, hasLength(4));
        engine.opened[3].play();
      },
      verify: (c) {
        expect(statuses(c), List.filled(4, TileStatus.live));
        for (final s in engine.opened) {
          expect(s.stream, 'sub');
          expect(s.audio, isFalse, reason: 'sound off: a video-only offer');
        }
      },
    );

    blocTest<LiveGridCubit, LiveGridState>(
      'one at a time away from home',
      build: () => grid(_Hub(cameras: _four(), remote: true)),
      act: (c) async {
        await c.start();
        expect(engine.opened, hasLength(1));
        engine.opened[0].play();
        expect(engine.opened, hasLength(2));
      },
    );

    blocTest<LiveGridCubit, LiveGridState>(
      'an offline camera takes no session and says so',
      // The demo's garage is offline.
      build: () => grid(_Hub()),
      act: (c) async {
        await c.start();
        while (engine.opened.any(
          (s) => s.phase.value == LivePhase.connecting,
        )) {
          engine.opened
              .firstWhere((s) => s.phase.value == LivePhase.connecting)
              .play();
        }
      },
      verify: (c) {
        expect(c.state.tile(_garage)!.status, TileStatus.offline);
        expect(engine.opened.map((s) => s.cameraId), isNot(contains(_garage)));
        expect(c.state.tiles.where((t) => t.status == TileStatus.live), [
          isA<LiveTile>(),
          isA<LiveTile>(),
          isA<LiveTile>(),
        ]);
      },
    );
  });

  group('a tile on its own', () {
    blocTest<LiveGridCubit, LiveGridState>(
      'one that fails says "No video", the others go on; it tries again '
      'once, then stays calm',
      build: () => grid(_Hub(cameras: _four())),
      act: (c) async {
        await c.start();
        session(_living).play();
        session(_door).fail(_noVideo);
        expect(c.state.tile(_door)!.status, TileStatus.noVideo);
        // Its slot went to the next tiles.
        expect(engine.opened.map((s) => s.cameraId), [
          _living,
          _door,
          _yard,
          _garage,
        ]);
        session(_yard).play();
        session(_garage).play();
        await Future<void>.delayed(const Duration(milliseconds: 60));
        // The retry.
        expect(engine.opened, hasLength(5));
        expect(c.state.tile(_door)!.status, TileStatus.connecting);
        session(_door).fail(_noVideo);
        await Future<void>.delayed(const Duration(milliseconds: 60));
      },
      verify: (c) {
        expect(engine.opened, hasLength(5), reason: 'no endless retries');
        expect(statuses(c), [
          TileStatus.live,
          TileStatus.noVideo,
          TileStatus.live,
          TileStatus.live,
        ]);
        expect(c.state.tile(_door)!.view, isNull);
      },
    );

    blocTest<LiveGridCubit, LiveGridState>(
      "a camera that's gone leaves the grid; the rest play on",
      build: () => grid(_Hub(cameras: _four())),
      act: (c) async {
        await c.start();
        session(_living).play();
        await c.hub.removeCamera(_door);
        session(_door).fail(_noVideo);
        await pumpEventQueue();
      },
      verify: (c) {
        expect(c.state.selection, [_living, _yard, _garage]);
        expect(c.state.cameras.map((x) => x.id), isNot(contains(_door)));
        expect(c.state.tile(_living)!.status, TileStatus.live);
      },
    );

    blocTest<LiveGridCubit, LiveGridState>(
      'a camera removed elsewhere leaves with the next camera list, its '
      'session closed',
      build: () => grid(_Hub(cameras: _four())),
      act: (c) async {
        await c.start();
        session(_living).play();
        session(_door).play();
        await c.hub.removeCamera(_living);
        (c.hub as FakeHubRepository).push(const GroupsChanged([]));
        await pumpEventQueue();
      },
      verify: (c) {
        expect(c.state.selection, [_door, _yard, _garage]);
        expect(engine.opened.first.closed, isTrue);
        expect(c.state.tile(_door)!.status, TileStatus.live);
      },
    );

    blocTest<LiveGridCubit, LiveGridState>(
      'privacy mode ends its video and hides its picture; leaving it '
      'reconnects',
      build: () => grid(_Hub(cameras: _four()), startLimit: 4),
      act: (c) async {
        await c.start();
        session(_living).play();
        final hub = (c.hub as FakeHubRepository)
          ..push(
            CameraUpdated(
              _camera(_living).copyWith(status: CameraStatus.privacy),
            ),
          );
        await pumpEventQueue();
        expect(c.state.tile(_living)!.status, TileStatus.privacy);
        expect(c.state.tile(_living)!.picture, isNull);
        expect(engine.opened.first.closed, isTrue);
        hub.push(CameraUpdated(_camera(_living)));
        await pumpEventQueue();
      },
      verify: (c) {
        expect(c.state.tile(_living)!.status, TileStatus.connecting);
        expect(engine.opened.where((s) => s.cameraId == _living), hasLength(2));
      },
    );

    blocTest<LiveGridCubit, LiveGridState>(
      'a camera going offline stops its tile; back online, it plays again',
      build: () => grid(_Hub(cameras: _four())),
      act: (c) async {
        await c.start();
        session(_door).play();
        final hub = (c.hub as FakeHubRepository)
          ..push(
            CameraUpdated(
              _camera(_door).copyWith(status: CameraStatus.offline),
            ),
          );
        await pumpEventQueue();
        expect(c.state.tile(_door)!.status, TileStatus.offline);
        session(_living).play();
        session(_yard).play();
        hub.push(CameraUpdated(_camera(_door)));
        await pumpEventQueue();
      },
      verify: (c) {
        expect(c.state.tile(_door)!.status, TileStatus.connecting);
      },
    );

    blocTest<LiveGridCubit, LiveGridState>(
      'a frozen tile connects again',
      build: () => grid(
        _Hub(cameras: _four()),
        startLimit: 4,
        stallCheck: const Duration(milliseconds: 10),
      ),
      act: (c) async {
        await c.start();
        final first = session(_living)
          ..liveStats = const LiveStats(framesDecoded: 10)
          ..play();
        await Future<void>.delayed(const Duration(milliseconds: 80));
        expect(first.closed, isTrue);
      },
      verify: (c) {
        expect(engine.opened.where((s) => s.cameraId == _living).length, 2);
      },
    );
  });

  group('on and off screen', () {
    blocTest<LiveGridCubit, LiveGridState>(
      'in the background every session ends; back in front they start '
      'again, two at a time',
      build: () => grid(_Hub(cameras: _four())),
      act: (c) async {
        await c.start();
        for (var i = 0; i < 4; i++) {
          engine.opened[i].play();
        }
        await c.setVisible(visible: false);
        expect(engine.opened.every((s) => s.closed), isTrue);
        expect(statuses(c), List.filled(4, TileStatus.waiting));
        expect(c.state.paused, isTrue);
        c.resume();
        await pumpEventQueue();
      },
      verify: (c) {
        expect(engine.opened, hasLength(6));
        expect(statuses(c), [
          TileStatus.connecting,
          TileStatus.connecting,
          TileStatus.waiting,
          TileStatus.waiting,
        ]);
      },
    );

    blocTest<LiveGridCubit, LiveGridState>(
      'nothing starts while paused, even when a camera comes back',
      build: () => grid(_Hub()),
      act: (c) async {
        await c.start();
        await c.pause();
        final opened = engine.opened.length;
        (c.hub as FakeHubRepository).push(CameraUpdated(_camera(_garage)));
        await pumpEventQueue();
        expect(engine.opened, hasLength(opened));
        expect(c.state.tile(_garage)!.status, TileStatus.waiting);
      },
    );

    blocTest<LiveGridCubit, LiveGridState>(
      'leaving closes every session',
      build: () => grid(_Hub(cameras: _four())),
      act: (c) async {
        await c.start();
        engine.opened[0].play();
      },
      verify: (_) async {
        await pumpEventQueue();
        expect(engine.opened, hasLength(3));
        expect(engine.opened.every((s) => s.closed), isTrue);
      },
    );
  });

  group('access', () {
    blocTest<LiveGridCubit, LiveGridState>(
      'live view off for this phone: no sessions, every tile says so; on '
      'again, they play',
      build: () => grid(_Hub(cameras: _four(), live: false)),
      act: (c) async {
        await c.start();
        expect(engine.opened, isEmpty);
        expect(statuses(c), List.filled(4, TileStatus.notAllowed));
        expect(c.state.tiles.first.failure?.code, 'live_off');
        (c.hub as _Hub)
          ..live = true
          ..push(const GroupsChanged([]));
        await pumpEventQueue();
      },
      verify: (c) {
        expect(engine.opened, hasLength(2));
      },
    );

    blocTest<LiveGridCubit, LiveGridState>(
      'a camera the hub refuses this phone says "not shared"',
      build: () => grid(_Hub(cameras: _four())),
      act: (c) async {
        await c.start();
        session(_door).fail(const AppFailure(FailureKind.forbidden));
        await pumpEventQueue();
      },
      verify: (c) {
        expect(c.state.tile(_door)!.status, TileStatus.notAllowed);
      },
    );

    blocTest<LiveGridCubit, LiveGridState>(
      'a camera this phone can not decode says so and is not retried '
      '(ADR 0049)',
      build: () => grid(_Hub(cameras: _four())),
      act: (c) async {
        await c.start();
        final opened = engine.opened.length;
        session(_door).fail(
          const AppFailure(FailureKind.unknown, code: 'codec_unsupported'),
        );
        await Future<void>.delayed(const Duration(milliseconds: 60));
        expect(
          engine.opened.where((s) => s.cameraId == _door),
          hasLength(1),
          reason: 'no retry after retryAfter',
        );
        expect(engine.opened.length, greaterThanOrEqualTo(opened));
      },
      verify: (c) {
        final tile = c.state.tile(_door)!;
        expect(tile.status, TileStatus.offline);
        expect(tile.failure?.code, 'codec_unsupported');
      },
    );
  });

  group('picking', () {
    blocTest<LiveGridCubit, LiveGridState>(
      "the hub's first cameras until picked; a pick is kept per hub, in "
      'its order, and keeps the sessions of the cameras it keeps',
      build: () => grid(_Hub(cameras: _four()), maxTiles: 3),
      act: (c) async {
        await c.start();
        expect(c.state.selection, [_living, _door, _yard]);
        expect(c.state.picked, isFalse);
        session(_door).play();
        await c.pick([_garage, _door, _garage, _living, _yard]);
      },
      verify: (c) {
        expect(c.state.selection, [_garage, _door, _living]);
        expect(store.saved[DemoHub.hubId], [_garage, _door, _living]);
        expect(c.state.picked, isTrue);
        expect(c.state.tile(_door)!.status, TileStatus.live);
        expect(engine.opened.where((s) => s.cameraId == _door), hasLength(1));
        // The yard left the grid.
        expect(session(_yard).closed, isTrue);
      },
    );

    blocTest<LiveGridCubit, LiveGridState>(
      'a saved pick is read back; cameras gone since are left out',
      setUp: () => store.saved[DemoHub.hubId] = ['gone', _yard, _living],
      build: () => grid(_Hub(cameras: _four())),
      act: (c) => c.start(),
      verify: (c) => expect(c.state.selection, [_yard, _living]),
    );

    blocTest<LiveGridCubit, LiveGridState>(
      'a pick with none of its cameras left, or an empty pick, starts with '
      'every camera',
      setUp: () => store.saved[DemoHub.hubId] = ['gone', 'also-gone'],
      build: () => grid(_Hub(cameras: _four())),
      act: (c) async {
        await c.start();
        expect(c.state.tiles, hasLength(4));
        expect(c.state.picked, isFalse);
        await c.pick(const []);
      },
      verify: (c) {
        expect(c.state.selection, [for (final cam in _four()) cam.id]);
        expect(c.state.picked, isFalse);
      },
    );
  });

  group('relay allowance', () {
    const metered = RelayStatus(
      state: RelayState.ok,
      usedBytes: 100,
      limitBytes: 1000,
    );

    blocTest<LiveGridCubit, LiveGridState>(
      'away over the metered relay: the first tile plays, the rest wait '
      'for "Play all", asked once per hub',
      build: () => grid(_Hub(cameras: _four(), remote: true, relay: metered)),
      act: (c) async {
        await c.start();
        session(_living)
          ..isRelayed = true
          ..play();
        await pumpEventQueue();
        expect(c.state.relayAsk, isTrue);
        expect(engine.opened, hasLength(1));
        expect(statuses(c), [
          TileStatus.live,
          TileStatus.held,
          TileStatus.held,
          TileStatus.held,
        ]);
        c.allowRelay();
        expect(c.state.relayAsk, isFalse);
        expect(engine.opened, hasLength(2));
      },
    );

    test('after "Play all" the same hub is not asked again', () async {
      final hub = _Hub(cameras: _four(), remote: true, relay: metered);
      final first = grid(hub);
      await first.start();
      session(_living)
        ..isRelayed = true
        ..play();
      await pumpEventQueue();
      first.allowRelay();
      await first.close();
      final second = grid(hub);
      await second.start();
      session(_living)
        ..isRelayed = true
        ..play();
      await pumpEventQueue();
      expect(second.state.relayAsk, isFalse);
      expect(engine.opened.where((s) => !s.closed), hasLength(2));
      await second.close();
    });

    blocTest<LiveGridCubit, LiveGridState>(
      'direct (P2P), nothing is asked',
      build: () => grid(_Hub(cameras: _four(), remote: true, relay: metered)),
      act: (c) async {
        await c.start();
        session(_living).play();
        await pumpEventQueue();
      },
      verify: (c) {
        expect(c.state.relayAsk, isFalse);
        expect(engine.opened, hasLength(2));
      },
    );

    blocTest<LiveGridCubit, LiveGridState>(
      'past the allowance the rest stop trying; what plays goes on',
      build: () => grid(
        _Hub(
          cameras: _four(),
          remote: true,
          relay: RelayStatus(
            state: RelayState.limited,
            usedBytes: 1000,
            limitBytes: 1000,
            resetsAt: DateTime.utc(2026, 11),
          ),
        ),
      ),
      act: (c) async {
        await c.start();
        c.allowRelay();
        session(_living).play();
        session(_door).fail(const AppFailure(FailureKind.relayLimit));
        await pumpEventQueue();
      },
      verify: (c) {
        expect(c.state.relayLimited, isTrue);
        expect(c.state.relayResetsAt, DateTime.utc(2026, 11));
        expect(statuses(c), [
          TileStatus.live,
          TileStatus.relayLimit,
          TileStatus.relayLimit,
          TileStatus.relayLimit,
        ]);
        expect(engine.opened, hasLength(2), reason: 'no more tries');
      },
    );
  });

  test('the store keeps a pick per hub', () async {
    final s = MemoryLiveGridStore();
    await s.write('a', [_living]);
    expect(s.read('a'), [_living]);
    expect(s.read('b'), isNull);
  });

  test('a tablet gets 3 × 3, a phone 2 × 2; tiles fit the box', () {
    expect(LiveGridLayout.maxTilesFor(const Size(390, 844)), 4);
    expect(LiveGridLayout.maxTilesFor(const Size(844, 390)), 4);
    expect(LiveGridLayout.maxTilesFor(const Size(820, 1180)), 9);
    // A phone held upright: as wide as fits.
    expect(
      LiveGridLayout.tileWidth(
        box: const Size(358, 700),
        count: 4,
        columns: 2,
        gap: 8,
      ),
      175,
    );
    // Sideways: as tall as fits (two rows of 16:9 in 300 px).
    expect(
      LiveGridLayout.tileWidth(
        box: const Size(800, 300),
        count: 4,
        columns: 2,
        gap: 8,
      ),
      closeTo((300 - 8) / 2 * 16 / 9, 0.01),
    );
  });
}
