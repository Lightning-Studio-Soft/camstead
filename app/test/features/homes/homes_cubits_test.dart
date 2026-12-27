import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/hub_homes_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/push/push_cipher.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/homes/data/rejoin_repository.dart';
import 'package:camstead/features/homes/domain/homes_dto.dart';
import 'package:camstead/features/homes/presentation/cubit/account_link_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/claim_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/homes_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/join_requests_cubit.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:camstead/features/sharing/domain/access_draft.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../contracts/homes_fixtures_test.dart' show homesFixture;
import '../../helpers/fakes.dart';
import 'homes_fakes.dart';

final Home _home = fixtureHomes.single;
final _paired = PairedHub(
  id: _home.hubId,
  name: _home.name,
  addresses: const [],
  fingerprint: _home.certFingerprint,
  publicKey: _home.publicKey,
  deviceId: 'd1',
  role: HubRole.owner,
  pairedAt: testNow,
);

/// A hub whose `POST /v1/cameras` answers like a claimed camera's would.
class _ClaimedHub extends FakeHubRepository {
  _ClaimedHub() : super(clock: testClock, bundle: DiskBundle());

  final requests = <AddCameraRequest>[];

  /// `not_reset` to a takeover until the camera is reset.
  bool reset = false;

  @override
  Future<Result<Camera>> addCamera(AddCameraRequest request) async {
    requests.add(request);
    if (!request.takeOver) {
      return const Err(
        AppFailure(
          FailureKind.unknown,
          code: 'claimed',
          status: 409,
          detail: ClaimDetail(ask: 'ask-ticket'),
        ),
      );
    }
    if (!reset) {
      return const Err(
        AppFailure(FailureKind.unknown, code: 'not_reset', status: 409),
      );
    }
    return await super.addCamera(
      request.asTakeOver(username: 'admin', password: 'x'),
    );
  }
}

void main() {
  late FakeHomesRepository homes;
  setUp(() => homes = FakeHomesRepository());

  group('HomesCubit', () {
    blocTest<HomesCubit, HomesState>(
      'loads the homes, which are on this phone, and waiting requests',
      build: () => HomesCubit(
        homes: homes,
        rejoin: (_) async => Ok(_paired),
        pairedIds: () => const ['other'],
      ),
      act: (c) => c.load(),
      expect: () => [
        const HomesState(loading: true, paired: {'other'}),
        HomesState(homes: fixtureHomes, paired: const {'other'}, incoming: 1),
      ],
    );

    blocTest<HomesCubit, HomesState>(
      'rejoins: busy, then on this phone (and opens)',
      build: () => HomesCubit(
        homes: homes,
        rejoin: (_) async => Ok(_paired),
        pairedIds: () => const [],
      ),
      seed: () => HomesState(homes: fixtureHomes),
      act: (c) => c.rejoin(_home),
      expect: () => [
        HomesState(homes: fixtureHomes, rejoining: _home.hubId),
        HomesState(
          homes: fixtureHomes,
          paired: {_home.hubId},
          effect: HomesEffect.rejoined,
          effectId: 1,
          rejoinedAs: HubRole.owner,
        ),
      ],
    );

    blocTest<HomesCubit, HomesState>(
      'away from home: says so, and can be tried again',
      build: () => HomesCubit(
        homes: homes,
        rejoin: (_) async => const Err(RejoinRepository.notHome),
        pairedIds: () => const [],
      ),
      seed: () => HomesState(homes: fixtureHomes),
      act: (c) => c.rejoin(_home),
      expect: () => [
        HomesState(homes: fixtureHomes, rejoining: _home.hubId),
        HomesState(homes: fixtureHomes, notHome: {_home.hubId}),
      ],
    );

    blocTest<HomesCubit, HomesState>(
      'a refusal is an effect with its failure',
      build: () => HomesCubit(
        homes: homes,
        rejoin: (_) async => const Err(
          AppFailure(FailureKind.unauthorized, code: 'rejoin_refused'),
        ),
        pairedIds: () => const [],
      ),
      seed: () => HomesState(homes: fixtureHomes),
      act: (c) => c.rejoin(_home),
      skip: 1,
      expect: () => [
        HomesState(
          homes: fixtureHomes,
          effect: HomesEffect.failed,
          effectId: 1,
          effectFailure: const AppFailure(
            FailureKind.unauthorized,
            code: 'rejoin_refused',
          ),
        ),
      ],
    );
  });

  group('AccountLinkCubit', () {
    late FakeHubRepository hub;
    setUp(() => hub = fakeHub());

    blocTest<AccountLinkCubit, AccountLinkState>(
      'reads the link',
      build: () =>
          AccountLinkCubit(hub: hub, homes: homes, signedIn: () async => true),
      act: (c) => c.load(),
      expect: () => [
        const AccountLinkState(
          loading: false,
          link: AccountLink(linked: false),
        ),
      ],
    );

    blocTest<AccountLinkCubit, AccountLinkState>(
      'signed out: asks to sign in first, nothing asked of the cloud',
      build: () =>
          AccountLinkCubit(hub: hub, homes: homes, signedIn: () async => false),
      seed: () => const AccountLinkState(
        loading: false,
        link: AccountLink(linked: false),
      ),
      act: (c) => c.link(),
      expect: () => [
        const AccountLinkState(
          loading: false,
          link: AccountLink(linked: false),
          effect: AccountLinkEffect.needsSignIn,
          effectId: 1,
        ),
      ],
      verify: (_) => expect(homes.calls, isEmpty),
    );

    blocTest<AccountLinkCubit, AccountLinkState>(
      'links with a ticket from the cloud, then unlinks',
      build: () =>
          AccountLinkCubit(hub: hub, homes: homes, signedIn: () async => true),
      seed: () => const AccountLinkState(
        loading: false,
        link: AccountLink(linked: false),
      ),
      act: (c) async {
        await c.link();
        expect(c.state.linked, isTrue);
        expect(c.state.link?.email, 's***@example.com');
        await c.unlink();
      },
      verify: (c) {
        expect(homes.calls, ['ticket']);
        // Once linked, the hub asks for a plan bought before.
        expect(hub.cloudRefreshes, 1);
        expect(c.state.linked, isFalse);
        expect(c.state.effect, AccountLinkEffect.unlinked);
        expect(hub.accountState.linked, isFalse);
      },
    );

    blocTest<AccountLinkCubit, AccountLinkState>(
      "a ticket the cloud won't give is a failure; the hub isn't asked",
      setUp: () => homes.ticket = const Err(AppFailure(FailureKind.offline)),
      build: () =>
          AccountLinkCubit(hub: hub, homes: homes, signedIn: () async => true),
      seed: () => const AccountLinkState(
        loading: false,
        link: AccountLink(linked: false),
      ),
      act: (c) => c.link(),
      verify: (c) {
        expect(c.state.effect, AccountLinkEffect.failed);
        expect(c.state.failure?.kind, FailureKind.offline);
        expect(hub.accountState.linked, isFalse);
      },
    );
  });

  group('ClaimCubit', () {
    ClaimCubit build({bool signedIn = true}) => ClaimCubit(
      homes: homes,
      signedIn: () async => signedIn,
      pushPublicKey: () async => 'x25519-public',
      deviceName: () async => 'Pixel 9',
    );

    blocTest<ClaimCubit, ClaimState>(
      "asks with the push key and the phone's name",
      build: build,
      act: (c) => c.askToJoin(const ClaimDetail(ask: 'ask-ticket')),
      expect: () => const [
        ClaimState(status: ClaimStatus.asking),
        ClaimState(status: ClaimStatus.sent),
      ],
      verify: (_) => expect(
        homes.lastAsk,
        const JoinRequestCreate(
          ask: 'ask-ticket',
          publicKey: 'x25519-public',
          deviceName: 'Pixel 9',
        ),
      ),
    );

    blocTest<ClaimCubit, ClaimState>(
      'signed out: sign in first',
      build: () => build(signedIn: false),
      act: (c) => c.askToJoin(const ClaimDetail(ask: 'a')),
      expect: () => const [ClaimState(status: ClaimStatus.needsSignIn)],
      verify: (_) => expect(homes.calls, isEmpty),
    );

    blocTest<ClaimCubit, ClaimState>(
      'a refusal is a failure',
      setUp: () => homes.asked = const Err(
        AppFailure(FailureKind.unknown, code: 'conflict', status: 409),
      ),
      build: build,
      act: (c) => c.askToJoin(const ClaimDetail(ask: 'a')),
      skip: 1,
      expect: () => const [
        ClaimState(
          status: ClaimStatus.failed,
          failure: AppFailure(
            FailureKind.unknown,
            code: 'conflict',
            status: 409,
          ),
        ),
      ],
    );
  });

  group('AddCameraCubit and claims', () {
    late _ClaimedHub hub;
    setUp(() => hub = _ClaimedHub());

    blocTest<AddCameraCubit, AddCameraState>(
      'a claimed camera asks; nothing is added',
      build: () => AddCameraCubit(hub)..manual('10.0.0.9'),
      act: (c) => c.submit(username: 'admin', password: 'their-password'),
      skip: 1,
      expect: () => [
        const AddCameraState(
          step: AddStep.credentials,
          host: '10.0.0.9',
          claim: ClaimDetail(ask: 'ask-ticket'),
          claimId: 1,
        ),
      ],
    );

    blocTest<AddCameraCubit, AddCameraState>(
      'take over: the same camera, admin with no password, takeOver',
      build: () => AddCameraCubit(hub)..manual('10.0.0.9'),
      act: (c) async {
        await c.submit(username: 'me', password: 'their-password', name: 'X');
        await c.takeOver();
      },
      verify: (c) {
        final t = hub.requests.last;
        expect(t.takeOver, isTrue);
        expect(t.username, 'admin');
        expect(t.password, isEmpty);
        expect(t.name, 'X');
        expect(c.state.step, AddStep.credentials);
        expect(c.state.failure?.code, 'not_reset');
        expect(c.state.claim, isNull);
      },
    );

    blocTest<AddCameraCubit, AddCameraState>(
      'after a reset the takeover adds it',
      setUp: () => hub.reset = true,
      build: () => AddCameraCubit(hub)..manual('10.0.0.9'),
      act: (c) async {
        await c.submit(username: 'admin', password: 'their-password');
        await c.takeOver(password: 'new');
      },
      verify: (c) {
        expect(hub.requests.last.password, 'new');
        expect(c.state.step, AddStep.done);
      },
    );
  });

  group('JoinRequestsCubit', () {
    final incoming = fixtureRequests.incoming.single;
    final approved = fixtureRequests.outgoing.first;
    final approvals = <(String, String, HubRole)>[];
    final invited = <(String, InviteRequest)>[];
    PairLink? paired;

    JoinRequestsCubit build({
      HubRole? role = HubRole.owner,
      String? invite =
          'camstead://pair?v=1&h=0192a8f0-0000-7000-8000-'
          '000000000001&n=Home&a=192.168.1.76:8443&fp=AbCdEfGhIjKlMnOpQrStUvWx'
          'Yz0123456789-_AbCdE&c=q83vEjRWeJq83vEjRWeJq83vEjRWeJq83vEjRWeJq80',
      bool paired_ = true,
    }) => JoinRequestsCubit(
      homes: homes,
      approveOnHub: (hubId, id, approval) async {
        if (!paired_) return null;
        approvals.add((hubId, id, approval.role));
        return const Ok(null);
      },
      roleOn: (_) => role,
      openInvite: (sealed, id) async => invite,
      pair: (link) async {
        paired = link;
        return Ok(_paired);
      },
      accessOn: (hubId) async => paired_
          ? (
              cameras: const <Camera>[],
              groups: const <Group>[],
              roles: (role ?? HubRole.viewer).grantable,
              timeZone: 'UTC',
            )
          : null,
      inviteOnHub: (hubId, request) async {
        if (!paired_) return null;
        invited.add((hubId, request));
        return Ok(PairingCode(uri: 'camstead://pair?v=1', expiresAt: testNow));
      },
      clock: testClock,
    );

    setUp(() {
      approvals.clear();
      invited.clear();
      paired = null;
    });

    blocTest<JoinRequestsCubit, JoinRequestsState>(
      'loads incoming and outgoing',
      build: build,
      act: (c) => c.load(),
      expect: () => [
        JoinRequestsState(loading: false, requests: fixtureRequests),
      ],
    );

    test('only owners and admins of the hub approve', () {
      expect(build().canApprove(incoming.hubId), isTrue);
      expect(build(role: HubRole.member).canApprove(incoming.hubId), isFalse);
      expect(build(role: null).canApprove(incoming.hubId), isFalse);
    });

    blocTest<JoinRequestsCubit, JoinRequestsState>(
      'approve: the hub makes the invite, as the role chosen',
      build: build,
      seed: () => JoinRequestsState(loading: false, requests: fixtureRequests),
      act: (c) => c.approve(incoming, role: HubRole.member),
      verify: (c) {
        expect(approvals, [(incoming.hubId, incoming.id, HubRole.member)]);
        expect(c.state.requests!.incoming.single.state, JoinState.approved);
        expect(c.state.effect, JoinEffect.approved);
        expect(c.state.busy, isNull);
      },
    );

    blocTest<JoinRequestsCubit, JoinRequestsState>(
      "approve on a hub this phone isn't paired with: refused here",
      build: () => build(paired_: false),
      seed: () => JoinRequestsState(loading: false, requests: fixtureRequests),
      act: (c) => c.approve(incoming),
      verify: (c) {
        expect(c.state.effect, JoinEffect.failed);
        expect(c.state.requests!.incoming.single.state, JoinState.pending);
      },
    );

    // §2a: the hub makes an ordinary invite, sealed here to their phone.
    group('someone asking to join the whole home', () {
      final asked = fixtureHomeRequests.incoming.single;
      final seed = JoinRequestsState(
        loading: false,
        requests: fixtureHomeRequests,
      );
      const draft = AccessDraft(role: HubRole.member);

      Future<PushCipher> theirPhone() async {
        final secrets = MemorySecretStore();
        final v = homesFixture('join_invite_vector.json');
        await secrets.write(PushCipher.seedKey, v['deviceSeed'] as String);
        return PushCipher(secrets, clock: testClock);
      }

      blocTest<JoinRequestsCubit, JoinRequestsState>(
        'approve: an invite with the access chosen, only their phone opens it',
        build: build,
        seed: () => seed,
        act: (c) => c.approveHome(asked, draft),
        verify: (c) async {
          final (hubId, invite) = invited.single;
          expect(hubId, asked.hubId);
          expect(invite.role, HubRole.member);
          expect(invite.scope.all, isTrue);
          expect(invite.expiresInMinutes, 7 * 24 * 60);
          expect(approvals, isEmpty, reason: 'not the camera route');
          final sealed = homes.invites[asked.id]!;
          expect(
            await (await theirPhone()).openInvite(sealed, asked.id),
            'camstead://pair?v=1',
          );
          expect(c.state.requests!.incoming.single.state, JoinState.approved);
          expect(c.state.effect, JoinEffect.approved);
        },
      );

      blocTest<JoinRequestsCubit, JoinRequestsState>(
        'the cloud says no: it still waits for an answer',
        build: build,
        seed: () => seed,
        setUp: () =>
            homes.inviteAnswer = const Err(AppFailure(FailureKind.offline)),
        act: (c) => c.approveHome(asked, draft),
        verify: (c) {
          expect(c.state.effect, JoinEffect.failed);
          expect(c.state.busy, isNull);
          expect(c.state.requests!.incoming.single.state, JoinState.pending);
        },
      );

      blocTest<JoinRequestsCubit, JoinRequestsState>(
        "on a hub this phone isn't paired with: nothing is made",
        build: () => build(paired_: false),
        seed: () => seed,
        act: (c) async {
          expect(await c.access(asked), isNull);
          await c.approveHome(asked, draft);
        },
        verify: (c) {
          expect(invited, isEmpty);
          expect(homes.invites, isEmpty);
          expect(c.state.effect, JoinEffect.failed);
        },
      );
    });

    blocTest<JoinRequestsCubit, JoinRequestsState>(
      'deny goes to the cloud',
      build: build,
      seed: () => JoinRequestsState(loading: false, requests: fixtureRequests),
      act: (c) => c.deny(incoming),
      verify: (c) {
        expect(homes.calls, ['deny ${incoming.id}']);
        expect(c.state.requests!.incoming.single.state, JoinState.denied);
        expect(c.state.effect, JoinEffect.denied);
      },
    );

    blocTest<JoinRequestsCubit, JoinRequestsState>(
      'join: opens the invite, pairs with it, removes the request',
      build: build,
      seed: () => JoinRequestsState(loading: false, requests: fixtureRequests),
      act: (c) => c.join(approved),
      verify: (c) {
        expect(paired?.hubId, '0192a8f0-0000-7000-8000-000000000001');
        expect(homes.calls, ['delete ${approved.id}']);
        expect(c.state.effect, JoinEffect.joined);
        expect(c.state.requests!.outgoing.map((o) => o.id), [
          fixtureRequests.outgoing.last.id,
        ]);
      },
    );

    blocTest<JoinRequestsCubit, JoinRequestsState>(
      "an invite that doesn't open isn't followed",
      build: () => build(invite: null),
      seed: () => JoinRequestsState(loading: false, requests: fixtureRequests),
      act: (c) => c.join(approved),
      verify: (c) {
        expect(paired, isNull);
        expect(c.state.effect, JoinEffect.failed);
        expect(c.state.effectFailure?.kind, FailureKind.invalidLink);
      },
    );
  });
}
