import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_address.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/features/pairing/data/pairing_repository.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:camstead/features/pairing/presentation/cubit/pairing_cubit.dart';
import 'package:clock/clock.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';
import 'pair_flow_fake.dart';
import 'pair_link_test.dart' show link;

PairedHub paired(PairLink l) => PairedHub(
  id: l.hubId,
  name: 'Home',
  addresses: l.addresses,
  fingerprint: l.fingerprint,
  publicKey: 'k',
  deviceId: 'd',
  role: HubRole.owner,
  pairedAt: testNow,
  lastAddress: const HubAddress('192.168.1.76'),
);

Matcher stage(PairStage s) =>
    isA<PairingState>().having((x) => x.stage, 'stage', s);

void main() {
  final valid = link();

  blocTest<PairingCubit, PairingState>(
    'a valid link connects, then pairs',
    build: () => PairingCubit(FakePairFlow.direct((l) async => Ok(paired(l)))),
    act: (c) => c.submit(valid),
    expect: () => [
      isA<PairingState>()
          .having((s) => s.stage, 'stage', PairStage.connecting)
          .having((s) => s.hubName, 'name', 'Home'),
      isA<PairingState>().having((s) => s.stage, 'stage', PairStage.paired),
    ],
  );

  blocTest<PairingCubit, PairingState>(
    'text that is not a pairing link fails without a network call',
    build: () =>
        PairingCubit(FakePairFlow.direct((l) async => fail('should not pair'))),
    act: (c) => c.submit('https://example.com'),
    expect: () => [
      isA<PairingState>()
          .having((s) => s.stage, 'stage', PairStage.failed)
          .having((s) => s.failure?.kind, 'kind', FailureKind.invalidLink),
    ],
  );

  blocTest<PairingCubit, PairingState>(
    'a hub that answers with another certificate is refused; retry tries again',
    build: () {
      var calls = 0;
      return PairingCubit(
        FakePairFlow.direct((l) async {
          calls++;
          return calls == 1
              ? const Err<PairedHub>(AppFailure(FailureKind.pinMismatch))
              : Ok(paired(l));
        }),
      );
    },
    act: (c) async {
      await c.submit(valid);
      await c.retry();
    },
    expect: () => [
      isA<PairingState>().having((s) => s.stage, 'stage', PairStage.connecting),
      isA<PairingState>().having(
        (s) => s.failure?.kind,
        'kind',
        FailureKind.pinMismatch,
      ),
      isA<PairingState>().having((s) => s.stage, 'stage', PairStage.connecting),
      isA<PairingState>().having((s) => s.stage, 'stage', PairStage.paired),
    ],
  );

  blocTest<PairingCubit, PairingState>(
    'scans are ignored while busy or showing a failure; reset scans again',
    build: () => PairingCubit(
      FakePairFlow.direct(
        (l) async =>
            const Err<PairedHub>(AppFailure(FailureKind.pairingCodeInvalid)),
      ),
    ),
    act: (c) async {
      await c.submit(valid);
      await c.submit(valid);
      c.reset();
    },
    expect: () => [
      isA<PairingState>().having((s) => s.stage, 'stage', PairStage.connecting),
      isA<PairingState>().having((s) => s.stage, 'stage', PairStage.failed),
      const PairingState(),
    ],
  );

  // ---- a link opened from outside the app: confirm first (2026-12-10)

  group('an offered link', () {
    blocTest<PairingCubit, PairingState>(
      'shows what it names and sends nothing; Pair connects',
      build: () {
        var starts = 0;
        return PairingCubit(
          FakePairFlow.direct((l) async {
            starts++;
            expect(starts, 1);
            return Ok(paired(l));
          }),
        );
      },
      act: (c) async {
        c
          ..offer(valid)
          // A second link while one is offered is ignored.
          ..offer(valid);
        await c.confirm();
      },
      expect: () => [
        isA<PairingState>()
            .having((s) => s.stage, 'stage', PairStage.confirming)
            .having((s) => s.hubName, 'name', 'Home')
            .having((s) => s.link, 'link', PairLink.parse(valid)),
        stage(PairStage.connecting),
        stage(PairStage.paired),
      ],
    );

    test('nothing reaches the hub without Pair', () async {
      final c = PairingCubit(
        FakePairFlow.direct((l) async => fail('should not pair')),
      )..offer(valid);
      await Future<void>.delayed(Duration.zero);
      expect(c.state.stage, PairStage.confirming);
      await c.close();
    });

    blocTest<PairingCubit, PairingState>(
      'junk fails as not a Camstead link',
      build: () => PairingCubit(
        FakePairFlow.direct((l) async => fail('should not pair')),
      ),
      act: (c) => c.offer('camstead://pair?v=1'),
      expect: () => [
        isA<PairingState>()
            .having((s) => s.stage, 'stage', PairStage.failed)
            .having((s) => s.failure?.kind, 'kind', FailureKind.invalidLink),
      ],
    );

    blocTest<PairingCubit, PairingState>(
      'a hub this phone has with another certificate is refused at once',
      build: () => PairingCubit(
        FakePairFlow(pinned: true, start: (l) async => fail('should not pair')),
      ),
      act: (c) async {
        c.offer(valid);
        await c.confirm();
      },
      expect: () => [
        isA<PairingState>()
            .having((s) => s.stage, 'stage', PairStage.failed)
            .having((s) => s.failure, 'failure', hubPinnedElsewhere)
            .having((s) => s.hubName, 'name', 'Home'),
      ],
    );
  });

  // ---- access requests (ADR 0107)
  group('waiting for approval', () {
    late FakePairFlow flow;
    late List<Duration> delays;
    var waited = 0;
    var left = 0;

    PairingCubit cubit({Clock? clock}) => PairingCubit(
      flow,
      clock: clock ?? testClock,
      // Recorded, then a turn of the event loop (no real 10 s).
      delay: (d) async {
        delays.add(d);
        await Future<void>.delayed(Duration.zero);
      },
      onWait: () => waited++,
      onLeave: () => left++,
    );

    FakePairFlow asks({List<Result<PairRequestStatus>> statuses = const []}) =>
        FakePairFlow(
          start: (l) async => Ok(Waiting(pendingPair())),
          statuses: statuses,
          paired: paired(PairLink.parse(valid)),
        );

    setUp(() {
      delays = [];
      waited = 0;
      left = 0;
    });

    blocTest<PairingCubit, PairingState>(
      'waits, long polls, and pairs once approved',
      setUp: () => flow = asks(
        statuses: [
          const Ok(PairRequestStatus(state: PairRequestState.pending)),
          const Err(AppFailure(FailureKind.offline)),
          const Ok(
            PairRequestStatus(
              state: PairRequestState.approved,
              role: HubRole.viewer,
              deviceId: 'd',
            ),
          ),
        ],
      ),
      build: cubit,
      act: (c) => c.submit(valid),
      wait: const Duration(milliseconds: 50),
      expect: () => [
        stage(PairStage.connecting),
        isA<PairingState>()
            .having((s) => s.stage, 'stage', PairStage.waiting)
            .having((s) => s.hubName, 'hub', 'Home')
            .having((s) => s.pending, 'pending', pendingPair()),
        stage(PairStage.paired),
      ],
      verify: (_) {
        expect(flow.waits, everyElement(const Duration(seconds: 25)));
        expect(flow.waits, hasLength(3));
        // A pending answer and a hub that didn't answer: the next check
        // starts 10 s after the last one did (a fixed clock: 10 s each).
        expect(delays, [
          const Duration(seconds: 10),
          const Duration(seconds: 10),
        ]);
        expect(flow.completed, 1);
        expect(waited, 1, reason: 'the background check pauses');
      },
    );

    blocTest<PairingCubit, PairingState>(
      'denied: a failure, and the request is forgotten',
      setUp: () => flow = asks(
        statuses: [const Ok(PairRequestStatus(state: PairRequestState.denied))],
      ),
      build: cubit,
      act: (c) => c.submit(valid),
      wait: const Duration(milliseconds: 50),
      expect: () => [
        stage(PairStage.connecting),
        stage(PairStage.waiting),
        isA<PairingState>()
            .having((s) => s.stage, 'stage', PairStage.failed)
            .having((s) => s.failure, 'failure', pairDenied),
      ],
      verify: (_) => expect(flow.saved, isNull),
    );

    blocTest<PairingCubit, PairingState>(
      'expired at the hub, or forgotten by it: expired',
      setUp: () =>
          flow = asks(statuses: [const Err(AppFailure(FailureKind.notFound))]),
      build: cubit,
      act: (c) => c.submit(valid),
      wait: const Duration(milliseconds: 50),
      expect: () => [
        stage(PairStage.connecting),
        stage(PairStage.waiting),
        isA<PairingState>().having((s) => s.failure, 'failure', pairExpired),
      ],
      verify: (_) => expect(flow.saved, isNull),
    );

    blocTest<PairingCubit, PairingState>(
      'a request kept from before is picked up again at launch',
      setUp: () => flow = FakePairFlow(
        saved: pendingPair(),
        statuses: [
          const Ok(
            PairRequestStatus(
              state: PairRequestState.approved,
              role: HubRole.member,
              deviceId: 'd',
            ),
          ),
        ],
        paired: paired(PairLink.parse(valid)),
      ),
      build: cubit,
      act: (c) => c.resume(),
      wait: const Duration(milliseconds: 50),
      expect: () => [stage(PairStage.waiting), stage(PairStage.paired)],
    );

    blocTest<PairingCubit, PairingState>(
      'past its day on this phone: expired without asking the hub',
      setUp: () => flow = FakePairFlow(saved: pendingPair(expiresAt: testNow)),
      build: cubit,
      act: (c) => c.resume(),
      wait: const Duration(milliseconds: 50),
      expect: () => [
        stage(PairStage.waiting),
        isA<PairingState>().having((s) => s.failure, 'failure', pairExpired),
      ],
      verify: (_) {
        expect(flow.waits, isEmpty);
        expect(flow.saved, isNull);
      },
    );

    blocTest<PairingCubit, PairingState>(
      'Cancel gives up: the hub forgets it too, and it scans again',
      setUp: () => flow = asks(),
      build: cubit,
      act: (c) async {
        await c.submit(valid);
        await c.cancel();
      },
      expect: () => [
        stage(PairStage.connecting),
        stage(PairStage.waiting),
        const PairingState(),
      ],
      verify: (_) {
        expect(flow.cancelled, 1);
        expect(left, 0, reason: 'nothing left to check');
      },
    );

    test('leaving while waiting hands it to the background check', () async {
      flow = asks();
      final c = cubit();
      await c.submit(valid);
      expect(c.state.stage, PairStage.waiting);
      await c.close();
      expect(left, 1);
    });
  });
}
