import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/sharing/domain/access_draft.dart';
import 'package:camstead/features/sharing/presentation/cubit/group_edit_cubit.dart';
import 'package:camstead/features/sharing/presentation/cubit/groups_cubit.dart';
import 'package:camstead/features/sharing/presentation/cubit/invite_cubit.dart';
import 'package:camstead/features/sharing/presentation/cubit/person_cubit.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';

const _mumsIpad = '0192a8f0-0000-7000-8000-00000000dd03';
const _sam = '0192a8f0-0000-7000-8000-00000000dd02';

/// Records the invites and edits the cubits send.
class _SpyHub extends FakeHubRepository {
  _SpyHub() : super(clock: testClock, bundle: DiskBundle());

  final invites = <InviteRequest>[];
  final patches = <(String, DeviceAccessPatch)>[];

  @override
  Future<Result<PairingCode>> createInvite(InviteRequest request) {
    invites.add(request);
    return super.createInvite(request);
  }

  @override
  Future<Result<Device>> updateDevice(String id, DeviceAccessPatch patch) {
    patches.add((id, patch));
    return super.updateDevice(id, patch);
  }
}

void main() {
  group('InviteCubit', () {
    blocTest<InviteCubit, InviteState>(
      'an owner invites a member to every camera by default',
      build: () => InviteCubit(fakeHub(), clock: testClock),
      act: (c) => c.load(),
      verify: (c) {
        expect(c.roles, [
          HubRole.admin,
          HubRole.member,
          HubRole.viewer,
          HubRole.guest,
        ]);
        expect(c.state.draft.role, HubRole.member);
        expect(c.state.draft.scope, Scope.everything);
        expect(c.state.groups.map((g) => g.name), ['Outside', 'Indoors']);
        expect(c.canCreate, isTrue);
      },
    );

    test('a viewer of the Outside group, for a week', () async {
      final hub = _SpyHub();
      final c = InviteCubit(hub, clock: testClock);
      await c.load();
      c
        ..edit(c.state.draft.withRole(HubRole.viewer, testNow))
        ..edit(c.state.draft.withAll(all: false));
      expect(c.canCreate, isFalse, reason: 'nothing picked');
      c
        ..edit(c.state.draft.toggleGroup(DemoHub.outsideGroupId))
        ..setLasts(10080);
      await c.create();
      expect(hub.invites.single.role, HubRole.viewer);
      expect(hub.invites.single.scope.groups, [DemoHub.outsideGroupId]);
      expect(hub.invites.single.expiresInMinutes, 10080);
      expect(c.state.invite?.uri, startsWith('camstead://pair?v=1'));
      expect(c.state.invite?.expiresAt, testNow.add(const Duration(days: 7)));
      c.again();
      expect(c.state.invite, isNull);
      await c.close();
    });

    test('a guest invite carries the end date; admins send no scope', () async {
      final hub = _SpyHub();
      final c = InviteCubit(hub, clock: testClock);
      await c.load();
      c.edit(c.state.draft.withRole(HubRole.guest, testNow));
      await c.create();
      expect(hub.invites.last.guest?.until.isAfter(testNow), isTrue);
      c.edit(
        c.state.draft.withRole(HubRole.admin, testNow).withAll(all: false),
      );
      await c.create();
      expect(hub.invites.last.scope, Scope.everything);
      expect(hub.invites.last.guest, isNull);
      await c.close();
    });

    blocTest<InviteCubit, InviteState>(
      'a member may invite nobody',
      build: () => InviteCubit(fakeHub(role: HubRole.member), clock: testClock),
      act: (c) async {
        await c.load();
        await c.create();
      },
      verify: (c) {
        expect(c.roles, isEmpty);
        expect(c.canCreate, isFalse);
        expect(c.state.invite, isNull);
      },
    );
  });

  // A camera page's Share row (2026-12-05).
  group('InviteCubit from a camera', () {
    test('a viewer of this camera alone, widened to every camera', () async {
      final hub = _SpyHub();
      final c = InviteCubit(hub, clock: testClock, cameraId: DemoHub.doorId);
      expect(c.state.draft.role, HubRole.viewer);
      await c.load();
      expect(c.canCreate, isTrue);
      await c.create();
      expect(hub.invites.last.role, HubRole.viewer);
      expect(
        hub.invites.last.scope,
        const Scope(all: false, cameras: [DemoHub.doorId]),
      );
      c
        ..again()
        ..edit(
          c.state.draft.withAll(all: true).withRole(HubRole.member, testNow),
        );
      await c.create();
      expect(hub.invites.last.role, HubRole.member);
      expect(hub.invites.last.scope, Scope.everything);
      await c.close();
    });

    test("an admin's starts the same", () async {
      final c = InviteCubit(
        fakeHub(role: HubRole.admin),
        clock: testClock,
        cameraId: DemoHub.doorId,
      );
      expect(c.state.draft.role, HubRole.viewer);
      expect(c.state.draft.scope.cameras, [DemoHub.doorId]);
      await c.close();
    });

    test('a camera removed meanwhile leaves nothing picked', () async {
      final c = InviteCubit(fakeHub(), clock: testClock, cameraId: 'gone');
      await c.load();
      expect(c.state.draft.scope, const Scope(all: false));
      expect(c.canCreate, isFalse);
      await c.close();
    });
  });

  group('PersonCubit', () {
    test('loads a scoped viewer and saves a new pick', () async {
      final hub = _SpyHub();
      final c = PersonCubit(hub, _mumsIpad, clock: testClock);
      await c.load();
      expect(c.state.device?.name, "Mum's iPad");
      expect(c.canEdit, isTrue);
      expect(c.canHandOver, isTrue);
      expect(c.dirty, isFalse);
      c.edit(c.state.draft!.toggleCamera(DemoHub.garageId));
      expect(c.canSave, isTrue);
      await c.save();
      final (id, patch) = hub.patches.single;
      expect(id, _mumsIpad);
      expect(patch.role, isNull, reason: 'unchanged');
      expect(patch.scope?.cameras, [DemoHub.garageId]);
      expect(c.state.effect, PersonEffect.saved);
      expect(c.dirty, isFalse);
      await c.close();
    });

    test('hands the hub over, or removes the person', () async {
      final hub = _SpyHub();
      final c = PersonCubit(hub, _sam, clock: testClock);
      await c.load();
      await c.handOver();
      expect(hub.patches.single.$2.role, HubRole.owner);
      expect(c.state.effect, PersonEffect.handedOver);
      await c.close();
      final r = PersonCubit(hub, _mumsIpad, clock: testClock);
      await r.load();
      await r.remove();
      expect(r.state.effect, PersonEffect.removed);
      expect(
        (await hub.devices()).valueOrNull!.map((d) => d.id),
        isNot(contains(_mumsIpad)),
      );
      await r.close();
    });

    test("an admin can't edit the owner or hand the hub over", () async {
      final c = PersonCubit(
        fakeHub(role: HubRole.admin),
        // Pixel 9 is the demo's current device; as an admin here, the owner
        // is someone else: Sam stands in for a member it may edit.
        _sam,
        clock: testClock,
      );
      await c.load();
      expect(c.canEdit, isTrue);
      expect(c.canHandOver, isFalse);
      expect(c.roles, isNot(contains(HubRole.admin)));
      await c.close();
    });

    test('nobody edits themselves', () async {
      final c = PersonCubit(
        fakeHub(),
        '0192a8f0-0000-7000-8000-00000000dd01',
        clock: testClock,
      );
      await c.load();
      expect(c.state.device?.current, isTrue);
      expect(c.canEdit, isFalse);
      expect(c.canHandOver, isFalse);
      await c.close();
    });
  });

  group('GroupsCubit', () {
    test('moves a group and the hub keeps the order', () async {
      final hub = fakeHub();
      final c = GroupsCubit(hub);
      await c.load();
      expect(c.state.groups.map((g) => g.name), ['Outside', 'Indoors']);
      await c.move(1, 0);
      expect(c.state.groups.map((g) => g.name), ['Indoors', 'Outside']);
      expect((await hub.groups()).valueOrNull!.map((g) => g.name), [
        'Indoors',
        'Outside',
      ]);
      await c.close();
    });
  });

  group('GroupEditCubit', () {
    test('a new group with cameras, in the grid order', () async {
      final hub = fakeHub();
      final updates = <HubUpdate>[];
      final sub = hub.updates.listen(updates.add);
      final c = GroupEditCubit(hub);
      await c.load();
      expect(c.canSave, isFalse, reason: 'no name');
      c
        ..setName('  Garage ')
        ..toggleCamera(DemoHub.garageId)
        ..toggleCamera(DemoHub.livingId);
      await c.save();
      expect(c.state.effect, GroupEditEffect.saved);
      expect(c.state.group?.name, 'Garage');
      expect(c.state.group?.cameraIds, [DemoHub.livingId, DemoHub.garageId]);
      await Future<void>.delayed(Duration.zero);
      expect(updates.whereType<GroupsChanged>(), isNotEmpty);
      await sub.cancel();
      await c.close();
    });

    blocTest<GroupEditCubit, GroupEditState>(
      'a taken name says so',
      build: () => GroupEditCubit(fakeHub()),
      act: (c) async {
        await c.load();
        c.setName('outside');
        await c.save();
      },
      verify: (c) => expect(c.state.effect, GroupEditEffect.nameTaken),
    );

    test('edits and deletes an existing group', () async {
      final hub = fakeHub();
      final c = GroupEditCubit(hub, groupId: DemoHub.outsideGroupId);
      await c.load();
      expect(c.state.name, 'Outside');
      expect(c.canSave, isFalse, reason: 'unchanged');
      c.toggleCamera(DemoHub.doorId);
      expect(c.canSave, isTrue);
      await c.save();
      expect(c.state.group?.cameraIds, [DemoHub.yardId]);
      await c.delete();
      expect(c.state.effect, GroupEditEffect.deleted);
      expect(
        (await hub.groups()).valueOrNull!.map((g) => g.id),
        isNot(contains(DemoHub.outsideGroupId)),
      );
      await c.close();
    });
  });

  test('a viewer sees only the cameras of its scope', () async {
    final hub = FakeHubRepository(
      clock: testClock,
      bundle: DiskBundle(),
      role: HubRole.viewer,
      scope: const Scope(all: false, groups: [DemoHub.outsideGroupId]),
    );
    final cameras = (await hub.cameras()).valueOrNull!;
    expect(cameras.map((c) => c.id), [DemoHub.doorId, DemoHub.yardId]);
    expect(
      (await hub.camera(DemoHub.livingId)).failureOrNull?.kind,
      FailureKind.notFound,
    );
    final groups = (await hub.groups()).valueOrNull!;
    expect(groups.map((g) => g.name), ['Outside']);
    final events = (await hub.events()).valueOrNull!.events;
    expect(
      events.every(
        (e) => [DemoHub.doorId, DemoHub.yardId].contains(e.cameraId),
      ),
      isTrue,
    );
    expect(
      (await hub.ptz(
        DemoHub.doorId,
        const PtzRequest.stop(),
      )).failureOrNull?.kind,
      FailureKind.forbidden,
    );
    expect(const AccessDraft(role: HubRole.viewer).pickCameras, isTrue);
  });
}
