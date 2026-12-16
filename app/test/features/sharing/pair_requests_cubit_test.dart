import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/settings/presentation/cubit/hub_settings_cubit.dart';
import 'package:camstead/features/sharing/domain/access_draft.dart';
import 'package:camstead/features/sharing/presentation/cubit/pair_requests_cubit.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';

/// Two phones asking to join (ADR 0107): one at home, one from away.
List<PairRequestInfo> asking() => [
  PairRequestInfo(
    id: '0192a8f0-0000-7000-8000-0000000000f1',
    deviceName: 'Kid tablet',
    platform: 'android',
    requestedAt: testNow.subtract(const Duration(minutes: 3)),
    expiresAt: testNow.add(const Duration(hours: 24)),
  ),
  PairRequestInfo(
    id: '0192a8f0-0000-7000-8000-0000000000f2',
    deviceName: "Grandpa's iPhone",
    platform: 'ios',
    requestedAt: testNow.subtract(const Duration(hours: 2)),
    expiresAt: testNow.add(const Duration(hours: 22)),
    away: true,
  ),
];

FakeHubRepository hubAsked({HubRole role = HubRole.owner}) => FakeHubRepository(
  clock: testClock,
  bundle: DiskBundle(),
  role: role,
  pairRequests: asking(),
);

void main() {
  late FakeHubRepository hub;
  final kid = asking().first;
  final grandpa = asking().last;

  PairRequestsCubit build() => PairRequestsCubit(hub, clock: testClock);

  blocTest<PairRequestsCubit, PairRequestsState>(
    'lists the requests, with cameras and groups for the sheet',
    setUp: () => hub = hubAsked(),
    build: build,
    act: (c) => c.load(),
    verify: (c) {
      expect(c.state.requests, asking());
      expect(c.state.cameras, isNotEmpty);
      expect(c.state.groups, isNotEmpty);
      // A new answer starts with the least: a viewer of every camera.
      expect(c.draft.role, HubRole.viewer);
      expect(c.roles, HubRole.owner.grantable);
    },
  );

  blocTest<PairRequestsCubit, PairRequestsState>(
    'approves with a role and cameras; the request goes',
    setUp: () => hub = hubAsked(),
    build: build,
    act: (c) async {
      await c.load();
      const draft = AccessDraft(
        role: HubRole.viewer,
        scope: Scope(all: false, cameras: [DemoHub.doorId]),
        permissions: DevicePermissions(history: false),
      );
      await c.approve(kid, draft);
    },
    verify: (c) {
      expect(c.state.requests, [grandpa]);
      expect(c.state.effect, PairRequestsEffect.approved);
      expect(c.state.effectName, 'Kid tablet');
      final (id, access) = hub.pairAnswers.single;
      expect(id, kid.id);
      expect(access?.role, HubRole.viewer);
      expect(access?.scope.cameras, [DemoHub.doorId]);
      expect(access?.permissions, const DevicePermissions(history: false));
      expect(access?.expiresInMinutes, isNull);
    },
  );

  blocTest<PairRequestsCubit, PairRequestsState>(
    'denies; a request answered elsewhere just goes',
    setUp: () => hub = hubAsked(),
    build: build,
    act: (c) async {
      await c.load();
      await c.deny(grandpa);
      expect(c.state.effect, PairRequestsEffect.denied);
      expect(c.state.effectName, "Grandpa's iPhone");
      // Another admin let the kid in meanwhile.
      hub.push(PairRequestClosed(kid.id, PairRequestState.approved));
      await Future<void>.delayed(Duration.zero);
    },
    verify: (c) {
      expect(c.state.requests, isEmpty);
      expect(hub.pairAnswers.single, (grandpa.id, null));
    },
  );

  blocTest<PairRequestsCubit, PairRequestsState>(
    'answering one that closed meanwhile says so',
    setUp: () => hub = hubAsked(),
    build: build,
    act: (c) async {
      await c.load();
      // Gone on the hub (expired), still on this screen.
      hub.push(PairRequestClosed(kid.id, PairRequestState.expired));
      await c.deny(kid);
    },
    verify: (c) {
      expect(c.state.requests, [grandpa]);
    },
  );

  blocTest<PairRequestsCubit, PairRequestsState>(
    "a new one shows up live from the hub's socket",
    setUp: () => hub = hubAsked(),
    build: build,
    act: (c) async {
      await c.load();
      hub.askToJoin(
        PairRequestInfo(
          id: 'new',
          deviceName: 'Pixel 8',
          platform: 'android',
          requestedAt: testNow,
          expiresAt: testNow.add(const Duration(hours: 24)),
        ),
      );
      await Future<void>.delayed(Duration.zero);
    },
    verify: (c) =>
        expect(c.state.requests?.map((r) => r.id), [kid.id, grandpa.id, 'new']),
  );

  blocTest<PairRequestsCubit, PairRequestsState>(
    'an admin cannot make an admin',
    setUp: () => hub = hubAsked(role: HubRole.admin),
    build: build,
    act: (c) async {
      await c.load();
      await c.approve(kid, const AccessDraft(role: HubRole.admin));
    },
    verify: (c) {
      expect(c.roles, isNot(contains(HubRole.admin)));
      expect(hub.pairAnswers, isEmpty, reason: 'never sent');
      expect(c.state.requests, asking());
    },
  );

  blocTest<PairRequestsCubit, PairRequestsState>(
    'a guest without an end date is not sent',
    setUp: () => hub = hubAsked(),
    build: build,
    act: (c) async {
      await c.load();
      await c.approve(kid, const AccessDraft(role: HubRole.guest));
    },
    verify: (_) => expect(hub.pairAnswers, isEmpty),
  );

  group('People', () {
    blocTest<HubSettingsCubit, HubSettingsState>(
      'owners and admins see the requests, live',
      setUp: () => hub = hubAsked(),
      build: () => HubSettingsCubit(hub),
      act: (c) async {
        await c.load();
        hub.push(PairRequestClosed(kid.id, PairRequestState.denied));
        await Future<void>.delayed(Duration.zero);
      },
      verify: (c) => expect(c.state.requests, [grandpa]),
    );

    blocTest<HubSettingsCubit, HubSettingsState>(
      'members never ask for them',
      setUp: () => hub = hubAsked(role: HubRole.member),
      build: () => HubSettingsCubit(hub),
      act: (c) => c.load(),
      verify: (c) => expect(c.state.requests, isEmpty),
    );
  });
}
