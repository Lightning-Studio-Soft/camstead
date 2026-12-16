import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/history/domain/history_feed.dart';
import 'package:camstead/features/history/presentation/cubit/history_cubit.dart';
import 'package:camstead/features/history/presentation/screens/history_screen.dart';
import 'package:camstead/features/live/domain/live_engine.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:camstead/features/sharing/domain/access_draft.dart';
import 'package:camstead/features/sharing/presentation/cubit/invite_cubit.dart';
import 'package:camstead/features/sharing/presentation/cubit/person_cubit.dart';
import 'package:camstead/features/sharing/presentation/screens/invite_screen.dart';
import 'package:camstead/features/sharing/presentation/screens/person_screen.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/fake_live.dart';
import '../helpers/fake_video.dart';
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

class _SeededHistory extends HistoryCubit {
  _SeededHistory(super.hub, HistoryState s) {
    emit(s);
  }
}

class _SeededLive extends LiveCubit {
  _SeededLive(HubRepository hub, LiveState s)
    : super(
        hub: hub,
        engine: FakeLiveEngine(),
        sharer: RecordingSharer(),
        clock: testClock,
        cameraId: s.cameraId,
      ) {
    emit(s);
  }
}

/// Per-camera permissions (ADR 0046): live view and history camera by
/// camera on a person's page and an invite, and what a phone with some
/// cameras limited shows: History without the yard, the yard's live view
/// with no history, and live view off on the yard alone.
void main() {
  final cameras = DemoHub.cameras(testNow);
  final groups = DemoHub.groups();
  final byId = {for (final c in cameras) c.id: c};
  final owner = fakeHub();
  // Mum's phone: the doorbell both, the yard as each test says.
  FakeHubRepository mumWith(DevicePermissions yard) => FakeHubRepository(
    clock: testClock,
    bundle: DiskBundle(),
    role: HubRole.viewer,
    scope: const Scope(all: false, groups: [DemoHub.outsideGroupId]),
    cameraPermissions: {DemoHub.yardId: yard},
  );
  final noYardHistory = mumWith(const DevicePermissions(history: false));
  final noYardLive = mumWith(const DevicePermissions(live: false));
  final outside = {
    for (final id in [DemoHub.doorId, DemoHub.yardId]) id: byId[id]!,
  };
  late HistoryFeed doorFeed;

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
    await warmEventThumbs(owner);
    // What the hub lists for her: the doorbell's history alone.
    doorFeed = HistoryFeed(
      clips: (await noYardHistory.clips(limit: 6)).valueOrNull!.clips,
      events: (await noYardHistory.events(limit: 12)).valueOrNull!.events,
    );
    await warmClipThumbs(owner, doorFeed.clips);
    FakeVideoPlatform.install();
  });
  tearDownAll(GetIt.I.reset);

  final mum = DemoHub.devices(testNow)
      .firstWhere((d) => d.role == HubRole.viewer);
  screenGolden(
    'person by camera',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 3000),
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

  screenGolden(
    'invite by camera',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 2100),
      providers: [
        BlocProvider<InviteCubit>(
          create: (_) => _SeededInvite(
            owner,
            InviteState(
              draft: const AccessDraft(
                role: HubRole.viewer,
                scope: Scope(
                  all: false,
                  groups: [DemoHub.outsideGroupId],
                  cameras: [DemoHub.garageId],
                ),
                cameraPermissions: {
                  DemoHub.yardId: DevicePermissions(live: false),
                  DemoHub.garageId: DevicePermissions(history: false),
                },
              ),
              loading: false,
              cameras: cameras,
              groups: groups,
              timeZone: 'Europe/Lisbon',
            ),
          ),
        ),
      ],
      // Behind "Choose cameras" (finding 27): the sheet over the form.
      Builder(
        builder: (context) => Scaffold(
          body: SingleChildScrollView(
            padding: const EdgeInsets.only(top: CsSpace.s24),
            child: CsSheet(
              title: context.l10n.sharingChooseCameras,
              child: const InviteCamerasView(),
            ),
          ),
        ),
      ),
    ),
  );

  screenGolden(
    'history some cameras off',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<HistoryCubit>(
          create: (_) => _SeededHistory(
            noYardHistory,
            HistoryState(
              status: HistoryStatus.ready,
              cameras: outside,
              feed: doorFeed,
            ),
          ),
        ),
      ],
      HistoryView(hub: noYardHistory),
    ),
    pump: precacheThenPump(16),
  );

  screenGolden(
    'camera view history off',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1100),
      providers: [
        BlocProvider<LiveCubit>(
          create: (_) => _SeededLive(
            noYardHistory,
            LiveState(
              cameraId: DemoHub.yardId,
              camera: byId[DemoHub.yardId],
              placeholder: assetBytes(DemoHub.sceneAsset(DemoHub.yardId)),
            ),
          ),
        ),
      ],
      CameraView(hub: noYardHistory),
    ),
    // The connecting shimmer never settles.
    pump: precacheThenPump(8),
  );

  screenGolden(
    'camera view live off',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1100),
      providers: [
        BlocProvider<LiveCubit>(
          create: (_) => _SeededLive(
            noYardLive,
            LiveState(
              cameraId: DemoHub.yardId,
              camera: byId[DemoHub.yardId],
              phase: LivePhase.failed,
              failure: const AppFailure(
                FailureKind.forbidden,
                code: LiveCubit.liveOffCode,
              ),
              events: DemoHub.events(testNow)
                  .where((e) => e.cameraId == DemoHub.yardId)
                  .take(6)
                  .toList(),
            ),
          ),
        ),
      ],
      CameraView(hub: noYardLive),
    ),
    pump: precacheThenPump(8),
  );
}
