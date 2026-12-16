import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/cameras/data/camera_cache.dart';
import 'package:camstead/features/cameras/presentation/cubit/cameras_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/cameras_screen.dart';
import 'package:camstead/features/settings/presentation/cubit/camera_manage_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/cameras_settings_screen.dart';
import 'package:camstead/features/sharing/domain/access_draft.dart';
import 'package:camstead/features/sharing/presentation/cubit/group_edit_cubit.dart';
import 'package:camstead/features/sharing/presentation/cubit/groups_cubit.dart';
import 'package:camstead/features/sharing/presentation/cubit/invite_cubit.dart';
import 'package:camstead/features/sharing/presentation/cubit/person_cubit.dart';
import 'package:camstead/features/sharing/presentation/screens/group_edit_screen.dart';
import 'package:camstead/features/sharing/presentation/screens/groups_screen.dart';
import 'package:camstead/features/sharing/presentation/screens/invite_screen.dart';
import 'package:camstead/features/sharing/presentation/screens/person_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/fakes.dart';
import '../helpers/golden_support.dart';
import '../helpers/themed.dart';

class _SeededInvite extends InviteCubit {
  _SeededInvite(super.hub, InviteState s) : super(clock: testClock) {
    emit(s);
  }
}

class _SeededPerson extends PersonCubit {
  _SeededPerson(HubRepository hub, PersonState s)
    : super(hub, s.device!.id, clock: testClock) {
    emit(s);
  }
}

class _SeededGroups extends GroupsCubit {
  _SeededGroups(super.hub, GroupsState s) {
    emit(s);
  }
}

class _SeededGroupEdit extends GroupEditCubit {
  _SeededGroupEdit(super.hub, GroupEditState s) : super(groupId: s.group?.id) {
    emit(s);
  }
}

class _SeededManage extends CameraManageCubit {
  _SeededManage(super.hub, CameraManageState s) {
    emit(s);
  }
}

class _SeededCameras extends CamerasCubit {
  _SeededCameras(HubRepository hub, CamerasState s)
    : super(hub: hub, cache: MemoryCameraCache(), clock: testClock) {
    emit(s);
  }
}

/// Phase 2c screens: invites, a person's access, groups, the grid in
/// sections for a scoped viewer, a guest outside their hours (ADR 0009).
void main() {
  late LocalPrefs prefs;
  late ThemeCubit themes;
  final cameras = DemoHub.cameras(testNow);
  final groups = DemoHub.groups();
  final devices = DemoHub.devices(testNow);
  final owner = fakeHub();
  final viewer = FakeHubRepository(
    clock: testClock,
    bundle: DiskBundle(),
    role: HubRole.viewer,
    scope: const Scope(all: false, groups: [DemoHub.outsideGroupId]),
  );
  final snapshots = {
    for (final c in cameras.where((c) => c.isOnline))
      c.id: assetBytes(DemoHub.sceneAsset(c.id)),
  };

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    prefs = await LocalPrefs.open();
    await registerScreenDeps(prefs: prefs);
    themes = await themeCubit(prefs, const Appearance());
  });
  tearDownAll(GetIt.I.reset);

  InviteState invite(AccessDraft draft) => InviteState(
    draft: draft,
    loading: false,
    cameras: cameras,
    groups: groups,
    timeZone: 'Europe/Lisbon',
  );

  screenGolden(
    'invite',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 844),
      providers: [
        BlocProvider<InviteCubit>(
          create: (_) => _SeededInvite(
            owner,
            invite(
              const AccessDraft(
                role: HubRole.viewer,
                scope: Scope(
                  all: false,
                  groups: [DemoHub.outsideGroupId],
                  cameras: [DemoHub.garageId],
                ),
              ),
            ),
          ),
        ),
      ],
      const InviteView(),
    ),
  );

  // From a camera's Share row: a viewer of that camera alone (2026-12-05).
  screenGolden(
    'invite one camera',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 844),
      providers: [
        BlocProvider<InviteCubit>(
          create: (_) => _SeededInvite(
            owner,
            invite(
              const AccessDraft(
                role: HubRole.viewer,
                scope: Scope(all: false, cameras: [DemoHub.livingId]),
              ),
            ),
          ),
        ),
      ],
      const InviteView(),
    ),
  );

  screenGolden(
    'invite guest',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1500),
      providers: [
        BlocProvider<InviteCubit>(
          create: (_) => _SeededInvite(
            owner,
            invite(
              AccessDraft(
                role: HubRole.guest,
                scope: const Scope(all: false, cameras: [DemoHub.yardId]),
                guest: GuestAccess(
                  until: DateTime.utc(2026, 10, 18, 22, 59),
                  hours: AccessDraft.freshHours('Europe/Lisbon'),
                ),
              ),
            ),
          ),
        ),
      ],
      const InviteView(),
    ),
  );

  // Share device v2 (ADR 0042): a guest for 24 hours, live view only.
  screenGolden(
    'invite guest day',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1300),
      providers: [
        BlocProvider<InviteCubit>(
          create: (_) => _SeededInvite(
            owner,
            invite(
              AccessDraft(
                role: HubRole.guest,
                scope: const Scope(all: false, cameras: [DemoHub.doorId]),
                guest: AccessDraft.freshGuest(testNow),
                permissions: const DevicePermissions(history: false),
                lasts: GuestLasts.day,
              ),
            ),
          ),
        ),
      ],
      const InviteView(),
    ),
  );

  screenGolden(
    'invite link',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<InviteCubit>(
          create: (_) => _SeededInvite(
            owner,
            InviteState(
              draft: const AccessDraft(role: HubRole.member),
              loading: false,
              invite: PairingCode(
                uri:
                    'camstead://pair?v=1&h=${DemoHub.hubId}&n=Home'
                    '&a=192.168.1.20:8443'
                    '&fp=AbCdEfGhIjKlMnOpQrStUvWxYz0123456789-_AbCdE'
                    '&c=q83vEjRWeJq83vEjRWeJq83vEjRWeJq83vEjRWeJq80',
                expiresAt: testNow.add(const Duration(days: 1)),
              ),
            ),
          ),
        ),
      ],
      const InviteView(),
    ),
  );

  final mum = devices.firstWhere((d) => d.role == HubRole.viewer);
  screenGolden(
    'person',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1900),
      providers: [
        BlocProvider<PersonCubit>(
          create: (_) => _SeededPerson(
            owner,
            PersonState(
              loading: false,
              device: mum,
              draft: draftOf(mum),
              cameras: cameras,
              groups: groups,
            ),
          ),
        ),
      ],
      const PersonView(),
    ),
  );

  // Share device v2 (ADR 0042): the dog walker, watching the backyard now,
  // live view only, a guest until a date.
  final walker = devices.firstWhere((d) => d.role == HubRole.guest);
  screenGolden(
    'person limited',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 2300),
      providers: [
        BlocProvider<PersonCubit>(
          create: (_) => _SeededPerson(
            owner,
            PersonState(
              loading: false,
              device: walker,
              draft: draftOf(walker),
              cameras: cameras,
              groups: groups,
              timeZone: 'Europe/Lisbon',
            ),
          ),
        ),
      ],
      const PersonView(),
    ),
  );

  screenGolden(
    'groups',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<GroupsCubit>(
          create: (_) => _SeededGroups(
            owner,
            GroupsState(loading: false, groups: groups, cameras: cameras),
          ),
        ),
      ],
      const GroupsView(),
    ),
  );

  screenGolden(
    'group edit',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<GroupEditCubit>(
          create: (_) => _SeededGroupEdit(
            owner,
            GroupEditState(
              loading: false,
              group: groups.first,
              name: groups.first.name,
              cameraIds: groups.first.cameraIds,
              cameras: cameras,
            ),
          ),
        ),
      ],
      const GroupEditView(),
    ),
  );

  final outside = cameras
      .where((c) => groups.first.cameraIds.contains(c.id))
      .toList();
  screenGolden(
    'cameras viewer',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1000),
      providers: [
        BlocProvider<ThemeCubit>.value(value: themes),
        BlocProvider<CamerasCubit>(
          create: (_) => _SeededCameras(
            viewer,
            CamerasState(
              status: CamerasStatus.ready,
              hub: DemoHub.hub(testNow, cameraCount: 4),
              cameras: outside,
              groups: [groups.first],
              snapshots: snapshots,
              snapshotAt: {for (final id in snapshots.keys) id: testNow},
              link: HubLink.online,
            ),
          ),
        ),
      ],
      const CamerasView(),
    ),
  );

  screenGolden(
    'cameras sections',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1500),
      providers: [
        BlocProvider<ThemeCubit>.value(value: themes),
        BlocProvider<CamerasCubit>(
          create: (_) => _SeededCameras(
            owner,
            CamerasState(
              status: CamerasStatus.ready,
              hub: DemoHub.hub(testNow, cameraCount: 4),
              cameras: cameras,
              groups: groups,
              snapshots: snapshots,
              snapshotAt: {for (final id in snapshots.keys) id: testNow},
              mode: ModeState(
                mode: HubMode.home,
                since: testNow,
                changedBy: 'This phone',
              ),
              link: HubLink.online,
            ),
          ),
        ),
      ],
      const CamerasView(),
    ),
  );

  screenGolden(
    'cameras outside hours',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<ThemeCubit>.value(value: themes),
        BlocProvider<CamerasCubit>(
          create: (_) => _SeededCameras(
            viewer,
            CamerasState(
              status: CamerasStatus.failed,
              hub: DemoHub.hub(testNow, cameraCount: 4),
              link: HubLink.online,
              failure: const AppFailure(
                FailureKind.outsideHours,
                code: 'outside_hours',
              ),
              accessFrom: DateTime.utc(2026, 10, 5, 8),
            ),
          ),
        ),
      ],
      const CamerasView(),
    ),
  );

  screenGolden(
    'cameras settings',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1000),
      providers: [
        BlocProvider<CameraManageCubit>(
          create: (_) => _SeededManage(
            owner,
            CameraManageState(loading: false, cameras: cameras),
          ),
        ),
      ],
      const CamerasSettingsView(),
    ),
  );
}
