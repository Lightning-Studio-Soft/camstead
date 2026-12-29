import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/nearby_hubs.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/features/homes/domain/homes_dto.dart';
import 'package:camstead/features/homes/presentation/cubit/ask_home_cubit.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';
import 'homes_fakes.dart';

const home = NearbyHub(id: 'h1', name: 'Home');
const link =
    'camstead://pair?v=1&h=0192a8f0-0000-7000-8000-000000000001&n=Home'
    '&a=192.168.1.76:8443&fp=AbCdEfGhIjKlMnOpQrStUvWxYz0123456789-_AbCdE'
    '&c=q83vEjRWeJq83vEjRWeJq83vEjRWeJq83vEjRWeJq80';

/// Someone signed in whom no hub knows (contracts/homes.md §2a).
void main() {
  late FakeHomesRepository homes;
  late List<List<NearbyHub>> found;
  late int looks;
  late List<bool> wides;
  late List<PairLink> paired;
  late Result<PairedHub> pairs;
  String? invite;

  final hub = PairedHub(
    id: 'h1',
    name: 'Home',
    addresses: const [],
    fingerprint: 'fp',
    publicKey: 'k',
    deviceId: 'd1',
    role: HubRole.viewer,
    pairedAt: testNow,
  );

  OutgoingJoinRequest request(JoinState state, {String id = 'r1'}) =>
      OutgoingJoinRequest(
        id: id,
        state: state,
        cameraName: 'Home',
        createdAt: testNow,
        expiresAt: testNow.add(const Duration(days: 7)),
        home: true,
        invite: state == JoinState.approved ? 'sealed' : null,
      );
  void answers(List<OutgoingJoinRequest> outgoing) =>
      homes.requests = Ok(JoinRequests(outgoing: outgoing));

  setUp(() {
    homes = FakeHomesRepository();
    answers(const []);
    homes.asked = Ok(request(JoinState.pending));
    found = [
      [home],
    ];
    looks = 0;
    wides = [];
    paired = [];
    pairs = Ok(hub);
    invite = link;
  });

  AskHomeCubit build() => AskHomeCubit(
    homes: homes,
    find: (except, {required wider}) async {
      expect(except, {'mine'});
      wides.add(wider);
      return found[looks++ < found.length ? looks - 1 : found.length - 1];
    },
    pairedIds: () => const ['mine'],
    publicKey: () async => 'key',
    deviceName: () async => "Sam's Pixel",
    openInvite: (sealed, id) async => invite,
    pair: (l) async {
      paired.add(l);
      return pairs;
    },
  );

  void run(void Function(FakeAsync async, AskHomeCubit cubit) body) =>
      fakeAsync((async) {
        final cubit = build();
        body(async, cubit);
        cubit.close().ignore();
        async.elapse(const Duration(minutes: 1));
        expect(async.periodicTimerCount, 0, reason: 'nothing left running');
      });

  test('finds the home, asks, waits, and joins by itself', () {
    run((async, cubit) {
      cubit.start().ignore();
      async.flushMicrotasks();
      expect(cubit.state.step, AskHomeStep.found);
      expect(cubit.state.hubs, const [home]);

      cubit.ask(home).ignore();
      async.flushMicrotasks();
      expect(
        homes.lastAsk,
        const JoinRequestCreate.home(
          hubId: 'h1',
          publicKey: 'key',
          deviceName: "Sam's Pixel",
        ),
      );
      expect(cubit.state.step, AskHomeStep.waiting);

      // Not yet, then offline for a moment: it goes on waiting.
      answers([request(JoinState.pending)]);
      async.elapse(AskHomeCubit.pollEvery);
      homes.requests = const Err(AppFailure(FailureKind.offline));
      async.elapse(AskHomeCubit.pollEvery);
      expect(cubit.state.step, AskHomeStep.waiting);
      expect(paired, isEmpty);

      answers([request(JoinState.approved)]);
      async.elapse(AskHomeCubit.pollEvery);
      expect(paired.single.hubId, '0192a8f0-0000-7000-8000-000000000001');
      expect(cubit.state.effect, AskHomeEffect.joined);
      expect(homes.calls, contains('delete r1'));
    });
  });

  // The first look is what makes an iPhone ask about the local network.
  test('looks again before it says there is nothing', () {
    found = [
      [],
      [],
      [home],
    ];
    run((async, cubit) {
      cubit.start().ignore();
      async.elapse(AskHomeCubit.lookEvery);
      expect(cubit.state.step, AskHomeStep.looking);
      async.elapse(AskHomeCubit.lookEvery);
      expect(cubit.state.step, AskHomeStep.found);
    });
    found = [[]];
    looks = 0;
    wides.clear();
    run((async, cubit) {
      cubit.start().ignore();
      async.elapse(const Duration(seconds: 30));
      expect(cubit.state.step, AskHomeStep.nothing);
      expect(looks, AskHomeCubit.looks);
      expect(wides, [false, true, false, true]);
      found = [
        [home],
      ];
      cubit.look().ignore();
      async.flushMicrotasks();
      expect(cubit.state.step, AskHomeStep.found);
    });
  });

  test('a request made before the app closed is picked up', () {
    answers([request(JoinState.pending)]);
    run((async, cubit) {
      cubit.start().ignore();
      async.flushMicrotasks();
      expect(cubit.state.step, AskHomeStep.waiting);
      expect(looks, 0);
    });
    // Approved while it was closed: it joins at once.
    answers([
      request(JoinState.denied, id: 'old'),
      request(JoinState.approved),
    ]);
    run((async, cubit) {
      cubit.start().ignore();
      async.flushMicrotasks();
      expect(paired, hasLength(1));
      expect(cubit.state.effect, AskHomeEffect.joined);
    });
  });

  // Requests about one camera are on their own page (§3).
  test("a camera's request isn't one of these", () {
    homes.requests = Ok(fixtureRequests);
    run((async, cubit) {
      cubit.start().ignore();
      async.flushMicrotasks();
      expect(cubit.state.step, AskHomeStep.found);
      expect(paired, isEmpty);
    });
  });

  test('denied: says so, and the home can be asked again', () {
    run((async, cubit) {
      cubit.start().ignore();
      async.flushMicrotasks();
      cubit.ask(home).ignore();
      async.flushMicrotasks();
      final effects = <AskHomeEffect?>[];
      final sub = cubit.stream.listen((s) => effects.add(s.effect));
      answers([request(JoinState.denied)]);
      async.elapse(AskHomeCubit.pollEvery);
      expect(effects, contains(AskHomeEffect.denied));
      expect(cubit.state.step, AskHomeStep.found);
      sub.cancel().ignore();
    });
  });

  test('cancel takes the request back', () {
    run((async, cubit) {
      cubit.start().ignore();
      async.flushMicrotasks();
      cubit.ask(home).ignore();
      async.flushMicrotasks();
      cubit.cancel().ignore();
      async.flushMicrotasks();
      expect(homes.calls, contains('delete r1'));
      expect(cubit.state.step, AskHomeStep.found);
      expect(cubit.state.request, isNull);
    });
  });

  test("a hub nobody linked can't be asked; another failure says why", () {
    run((async, cubit) {
      cubit.start().ignore();
      async.flushMicrotasks();
      homes.asked = const Err(AppFailure(FailureKind.notFound));
      cubit.ask(home).ignore();
      async.flushMicrotasks();
      expect(cubit.state.closed, {'h1'});
      expect(cubit.state.step, AskHomeStep.found);
      expect(cubit.state.effect, isNull);
      homes.asked = const Err(AppFailure(FailureKind.offline));
      cubit.ask(home).ignore();
      async.flushMicrotasks();
      expect(cubit.state.effect, AskHomeEffect.failed);
      expect(cubit.state.asking, isNull);
    });
  });

  test('approved but the hub is away: it keeps the invite to try again', () {
    pairs = const Err(AppFailure(FailureKind.offline));
    answers([request(JoinState.approved)]);
    run((async, cubit) {
      cubit.start().ignore();
      async.flushMicrotasks();
      expect(cubit.state.step, AskHomeStep.approved);
      expect(cubit.state.effect, AskHomeEffect.failed);
      expect(homes.calls, isNot(contains('delete r1')));
      pairs = Ok(hub);
      cubit.join(cubit.state.request!).ignore();
      async.flushMicrotasks();
      expect(cubit.state.effect, AskHomeEffect.joined);
      expect(homes.calls, contains('delete r1'));
    });
  });

  test("an invite this phone can't open is dropped, to ask again", () {
    invite = null;
    answers([request(JoinState.approved)]);
    run((async, cubit) {
      cubit.start().ignore();
      async.flushMicrotasks();
      expect(paired, isEmpty);
      expect(homes.calls, contains('delete r1'));
      expect(cubit.state.step, AskHomeStep.found);
    });
  });
}
