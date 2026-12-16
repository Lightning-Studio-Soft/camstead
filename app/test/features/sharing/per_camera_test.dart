import 'dart:async';

import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/cameras/data/camera_cache.dart';
import 'package:camstead/features/cameras/presentation/cubit/cameras_cubit.dart';
import 'package:camstead/features/history/presentation/cubit/history_cubit.dart';
import 'package:camstead/features/history/presentation/screens/history_screen.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:camstead/features/sharing/domain/access_draft.dart';
import 'package:camstead/features/sharing/presentation/cubit/invite_cubit.dart';
import 'package:camstead/features/sharing/presentation/cubit/person_cubit.dart';
import 'package:camstead/features/sharing/presentation/screens/person_screen.dart';
import 'package:camstead/features/sharing/presentation/widgets/role_labels.dart';
import 'package:camstead/l10n/app_localizations.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_live.dart';
import '../../helpers/fake_video.dart';
import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

const _mum = '0192a8f0-0000-7000-8000-00000000dd03';
const String _door = DemoHub.doorId;
const String _yard = DemoHub.yardId;
const String _garage = DemoHub.garageId;
const _liveOnly = DevicePermissions(history: false);
const _historyOnly = DevicePermissions(live: false);

Future<void> _frames(WidgetTester t, [int n = 10]) async {
  for (var i = 0; i < n; i++) {
    await t.pump(const Duration(milliseconds: 100));
  }
}

/// Mum's phone on the Outside group (the doorbell and the yard), whose
/// cameras' own permissions the owner changes while it runs (the hub says
/// so with an `access` message).
class _MumsPhone extends FakeHubRepository {
  _MumsPhone(this.mine)
    : super(
        clock: testClock,
        bundle: DiskBundle(),
        role: HubRole.viewer,
        scope: const Scope(all: false, groups: [DemoHub.outsideGroupId]),
      );

  Map<String, DevicePermissions> mine;

  @override
  Map<String, DevicePermissions> get cameraPermissions => mine;

  void change(Map<String, DevicePermissions> next) {
    mine = next;
    push(
      AccessChanged(
        DemoHub.devices(testNow).first
            .copyWith(role: HubRole.viewer, cameraPermissions: next),
      ),
    );
  }
}

/// Per-camera permissions (ADR 0046): live view and history camera by
/// camera, on the person's page and invites, and what a phone with some
/// cameras limited shows.
void main() {
  final l = lookupAppLocalizations(const Locale('en'));
  final groups = DemoHub.groups();

  group('AccessDraft', () {
    const mum = AccessDraft(
      role: HubRole.viewer,
      scope: Scope(all: false, groups: [DemoHub.outsideGroupId]),
      cameraPermissions: {_yard: _historyOnly},
    );

    test("each camera's own, else the default; none for admins", () {
      expect(mum.permissionsOn(_door), DevicePermissions.full);
      expect(mum.permissionsOn(_yard), _historyOnly);
      expect(mum.permissionsOn('later'), DevicePermissions.full);
      final admin = mum.withRole(HubRole.admin, testNow);
      expect(admin.permissionsOn(_yard), DevicePermissions.full);
      expect(admin.cameraPermissionsIn(groups), isEmpty);
    });

    test('a camera that says what the default says is no longer its own', () {
      final back = mum.withCameraPermissions(_yard, DevicePermissions.full);
      expect(back.cameraPermissions, isEmpty);
      final garden = mum.withCameraPermissions(_door, _liveOnly);
      expect(garden.cameraPermissions, {_yard: _historyOnly, _door: _liveOnly});
      expect(
        mum.withCameraPermissions(
          _yard,
          const DevicePermissions(live: false, history: false),
        ),
        mum,
        reason: 'one stays on',
      );
    });

    test('the default changes; no camera of its own gains anything', () {
      // History off for every camera: the yard keeps its own (no live).
      final noHistory = mum.withPermissions(_liveOnly);
      expect(noHistory.permissionsOn(_door), _liveOnly);
      expect(noHistory.permissionsOn(_yard), _historyOnly);
      // Live off for every camera: the yard's own now says the same.
      final noLive = mum.withPermissions(_historyOnly);
      expect(noLive.cameraPermissions, isEmpty);
    });

    test('only cameras in the scope that differ are sent', () {
      final draft = mum
          .withCameraPermissions(_garage, _liveOnly)
          .toggleGroup(DemoHub.outsideGroupId)
          .toggleCamera(_yard);
      expect(draft.cameraPermissionsIn(groups), {_yard: _historyOnly});
      // Picking the garage again brings its own back.
      expect(draft.toggleCamera(_garage).cameraPermissionsIn(groups), {
        _yard: _historyOnly,
        _garage: _liveOnly,
      });
    });
  });

  group('PersonCubit', () {
    blocTest<PersonCubit, PersonState>(
      "Mum's yard gets live view back: the hub is told the yard's own go",
      build: () => PersonCubit(fakeHub(), _mum, clock: testClock),
      act: (c) async {
        await c.load();
        final d = c.state.device!;
        expect(d.cameraPermissions, {_yard: _historyOnly});
        expect(c.state.draft!.permissionsOn(_yard), _historyOnly);
        c.edit(
          c.state.draft!.withCameraPermissions(_yard, DevicePermissions.full),
        );
        await c.save();
      },
      verify: (c) {
        expect(c.state.effect, PersonEffect.saved);
        expect(c.state.device!.cameraPermissions, isEmpty);
        expect(c.dirty, isFalse);
      },
    );

    test(
      'what is sent: the cameras when they change, with the default',
      () async {
        final hub = fakeHub();
        final c = PersonCubit(hub, _mum, clock: testClock);
        addTearDown(c.close);
        await c.load();
        // The doorbell live only too.
        c.edit(c.state.draft!.withCameraPermissions(_door, _liveOnly));
        await c.save();
        var patch = hub.devicePatches.last.$2;
        expect(patch.permissions, isNull, reason: 'the default is the same');
        expect(patch.cameraPermissions, {
          _yard: _historyOnly,
          _door: _liveOnly,
        });
        expect(patch.toJson()['cameraPermissions'], {
          _yard: {'live': false, 'history': true},
          _door: {'live': true, 'history': false},
        });
        // The default changes while cameras keep their own: both are sent
        // (the default alone would be for every camera).
        c.edit(c.state.draft!.withPermissions(_liveOnly));
        await c.save();
        patch = hub.devicePatches.last.$2;
        expect(patch.permissions, _liveOnly);
        expect(patch.cameraPermissions, {_yard: _historyOnly});
        expect(c.state.device!.permissionsOn(_door), _liveOnly);
        // Unchanged: nothing about permissions.
        c.edit(c.state.draft!.toggleCamera(_garage));
        await c.save();
        patch = hub.devicePatches.last.$2;
        expect((patch.permissions, patch.cameraPermissions), (null, null));
        // An admin has none to send.
        c.edit(c.state.draft!.withRole(HubRole.admin, testNow));
        await c.save();
        patch = hub.devicePatches.last.$2;
        expect(patch.cameraPermissions, isNull);
        expect(c.state.device!.cameraPermissions, isEmpty);
      },
    );

    test('the demo hub keeps them as the hub does', () async {
      final hub = fakeHub();
      Future<Device> patch(DeviceAccessPatch p) async =>
          (await hub.updateDevice(_mum, p)).valueOrNull!;
      // Entries outside the scope, or saying the default, are left out.
      var d = await patch(
        const DeviceAccessPatch(
          cameraPermissions: {
            _door: DevicePermissions.full,
            _yard: _historyOnly,
            _garage: _liveOnly,
          },
        ),
      );
      expect(d.cameraPermissions, {_yard: _historyOnly});
      // An older app's `permissions` alone is for every camera.
      d = await patch(const DeviceAccessPatch(permissions: _liveOnly));
      expect(d.permissions, _liveOnly);
      expect(d.cameraPermissions, isEmpty);
      expect(
        (await hub.updateDevice(
          _mum,
          const DeviceAccessPatch(
            cameraPermissions: {
              _yard: DevicePermissions(live: false, history: false),
            },
          ),
        )).failureOrNull,
        isNotNull,
      );
    });
  });

  group('InviteCubit', () {
    test("sends the picked cameras' own only", () async {
      final hub = fakeHub();
      final c = InviteCubit(hub, clock: testClock);
      addTearDown(c.close);
      await c.load();
      c
        ..edit(c.state.draft.withAll(all: false))
        ..edit(c.state.draft.toggleCamera(_door))
        ..edit(c.state.draft.toggleCamera(_yard))
        ..edit(c.state.draft.withCameraPermissions(_yard, _historyOnly))
        ..edit(c.state.draft.withCameraPermissions(_garage, _liveOnly));
      await c.create();
      final sent = hub.inviteRequests.single;
      expect(sent.cameraPermissions, {_yard: _historyOnly});
      expect(sent.toJson()['cameraPermissions'], {
        _yard: {'live': false, 'history': true},
      });
      expect(c.state.invite, isNotNull);
    });

    test('none: the request is what older hubs read', () async {
      final hub = fakeHub();
      final c = InviteCubit(hub, clock: testClock);
      addTearDown(c.close);
      await c.load();
      await c.create();
      expect(
        hub.inviteRequests.single.toJson().containsKey('cameraPermissions'),
        isFalse,
      );
    });
  });

  group('labels', () {
    test('"By camera" when a camera has its own', () {
      final mum = DemoHub.devices(testNow).firstWhere((d) => d.id == _mum);
      expect(accessLabel(l, mum), 'By camera');
      expect(accessLabel(l, mum.copyWith(cameraPermissions: const {})), isNull);
      expect(
        accessLabel(l, mum.copyWith(role: HubRole.admin)),
        isNull,
        reason: 'admins have no limits',
      );
    });
  });

  group('a phone with some cameras limited', () {
    late FakeLiveEngine engine;
    setUp(() => engine = FakeLiveEngine());

    LiveCubit live(HubRepository hub, String camera) => LiveCubit(
      hub: hub,
      engine: engine,
      sharer: RecordingSharer(),
      clock: testClock,
      cameraId: camera,
    );

    test("live view off on the yard: the yard's video only", () async {
      final hub = _MumsPhone({_yard: _historyOnly});
      final yard = live(hub, _yard);
      final door = live(hub, _door);
      addTearDown(yard.close);
      addTearDown(door.close);
      await yard.start();
      await door.start();
      await Future<void>.delayed(Duration.zero);
      expect(yard.state.failure?.code, LiveCubit.liveOffCode);
      expect(engine.opened, hasLength(1), reason: 'the doorbell connects');
      // The owner turns the doorbell's off too: its video ends at once.
      hub.change({_yard: _historyOnly, _door: _historyOnly});
      await Future<void>.delayed(Duration.zero);
      expect(door.state.failure?.code, LiveCubit.liveOffCode);
      expect(door.state.view, isNull);
      // And the yard's back on: it connects.
      hub.change({_door: _historyOnly});
      await Future<void>.delayed(Duration.zero);
      expect(engine.opened, hasLength(2));
      expect(yard.state.failure?.code, isNot(LiveCubit.liveOffCode));
    });

    test('history off on the yard: History lists the doorbell only', () async {
      final hub = _MumsPhone({_yard: _liveOnly});
      final c = HistoryCubit(hub);
      addTearDown(c.close);
      await c.start();
      await Future<void>.delayed(const Duration(milliseconds: 50));
      expect(c.state.status, HistoryStatus.ready);
      final cameras = {
        for (final item in c.state.feed.events) item.cameraId,
        for (final item in c.state.feed.clips) item.cameraId,
      };
      expect(cameras, {_door});
      // Off on both: History says so and asks for nothing.
      hub.change({_yard: _liveOnly, _door: _liveOnly});
      await Future<void>.delayed(const Duration(milliseconds: 50));
      expect(c.state.failure?.code, HistoryCubit.historyOffCode);
    });

    test("the grid doesn't ask for the yard's picture now", () async {
      final hub = _MumsPhone({_yard: _historyOnly});
      final c = CamerasCubit(
        hub: hub,
        cache: MemoryCameraCache(),
        clock: testClock,
      );
      addTearDown(c.close);
      await c.refresh();
      expect(c.state.cameras.map((x) => x.id), containsAll([_door, _yard]));
      expect(c.state.snapshots.keys, [_door]);
    });

    test('the demo hub refuses camera by camera', () async {
      final hub = _MumsPhone({_yard: _historyOnly});
      expect((await hub.snapshot(_yard)).failureOrNull?.code, 'live_off');
      expect((await hub.snapshot(_door)).isOk, isTrue);
      final noYard = _MumsPhone({_yard: _liveOnly});
      expect(
        (await noYard.events(cameraId: _yard)).failureOrNull?.code,
        'history_off',
      );
      final events = (await noYard.events()).valueOrNull!.events;
      expect(events.map((e) => e.cameraId).toSet(), {_door});
      expect(
        (await noYard.clips()).valueOrNull!.clips.map((c) => c.cameraId),
        everyElement(_door),
      );
      expect(noYard.permissionsOn(_yard), _liveOnly);
      expect(noYard.historyAnywhere, isTrue);
    });
  });

  group('the screens', () {
    setUp(() async {
      SharedPreferences.setMockInitialValues({});
      await registerScreenDeps(prefs: await LocalPrefs.open());
    });
    tearDown(GetIt.I.reset);

    void tall(WidgetTester tester, [double height = 6000]) {
      tester.view
        ..physicalSize = Size(1170, height)
        ..devicePixelRatio = 3;
      addTearDown(tester.view.reset);
    }

    testWidgets("Mum's page: each camera's live view and history", (
      tester,
    ) async {
      tall(tester);
      final hub = fakeHub();
      final c = PersonCubit(hub, _mum, clock: testClock);
      addTearDown(c.close);
      await tester.pumpWidget(
        themedApp(BlocProvider.value(value: c, child: const PersonView())),
      );
      await c.load();
      await _frames(tester);
      expect(find.text('By camera'), findsOneWidget);
      expect(find.byKey(const Key('access.newCameras')), findsOneWidget);
      Finder chip(String camera, String what) =>
          find.byKey(Key('access.camera.$camera.$what'));
      // The yard's history is its last one on: it can't go off.
      final yardHistory = tester.widget<CsChip>(chip(_yard, 'history'));
      expect(yardHistory.onTap, isNull);
      // The doorbell: live only. Then the yard's live view back.
      await tester.tap(chip(_door, 'history'));
      await tester.pump();
      await tester.tap(chip(_yard, 'live'));
      await _frames(tester);
      expect(c.state.draft!.cameraPermissions, {_door: _liveOnly});
      await tester.ensureVisible(find.byKey(const Key('person.save')));
      await tester.pump();
      await tester.tap(find.byKey(const Key('person.save')));
      await _frames(tester);
      final patch = hub.devicePatches.single.$2;
      expect(patch.cameraPermissions, {_door: _liveOnly});
      expect(patch.permissions, isNull);
      expect(find.text('Access saved'), findsOneWidget);
    });

    testWidgets('one camera picked and none of its own: no By camera', (
      tester,
    ) async {
      tall(tester);
      final c = PersonCubit(
        fakeHub(),
        '0192a8f0-0000-7000-8000-00000000dd04',
        clock: testClock,
      );
      addTearDown(c.close);
      await tester.pumpWidget(
        themedApp(BlocProvider.value(value: c, child: const PersonView())),
      );
      await c.load();
      await _frames(tester);
      expect(find.byKey(const Key('access.byCamera')), findsNothing);
      expect(find.byKey(const Key('access.permissionsNote')), findsOneWidget);
    });

    testWidgets('History says which camera it leaves out', (tester) async {
      tester.view
        ..physicalSize = const Size(1170, 2532)
        ..devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      FakeVideoPlatform.install();
      final hub = _MumsPhone({_yard: _liveOnly});
      await tester.pumpWidget(
        themedApp(
          BlocProvider(
            create: (_) {
              final c = HistoryCubit(hub);
              unawaited(c.start());
              return c;
            },
            child: HistoryView(hub: hub),
          ),
        ),
      );
      await _frames(tester);
      expect(find.byKey(const Key('history.someOff')), findsOneWidget);
      expect(find.text('No history from Backyard'), findsOneWidget);
    });

    testWidgets("the yard's page: no history from it, in one line", (
      tester,
    ) async {
      tester.view
        ..physicalSize = const Size(1170, 2532)
        ..devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      final hub = _MumsPhone({_yard: _liveOnly});
      await tester.pumpWidget(
        themedApp(
          BlocProvider(
            create: (_) {
              final c = LiveCubit(
                hub: hub,
                engine: FakeLiveEngine(),
                sharer: RecordingSharer(),
                clock: testClock,
                cameraId: _yard,
                camera: DemoHub.cameras(testNow)
                    .firstWhere((x) => x.id == _yard),
              );
              unawaited(c.start());
              return c;
            },
            child: CameraView(hub: hub),
          ),
        ),
      );
      await _frames(tester);
      expect(find.byKey(const Key('live.historyOff')), findsOneWidget);
      expect(find.text('No history from this camera'), findsOneWidget);
      expect(find.byKey(const Key('live.events')), findsNothing);
      expect(find.byKey(const Key('live.snapshot')), findsOneWidget);
    });

    testWidgets("the yard's live view off: no snapshot, still its events", (
      tester,
    ) async {
      tester.view
        ..physicalSize = const Size(1170, 2532)
        ..devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      final hub = _MumsPhone({_yard: _historyOnly});
      await tester.pumpWidget(
        themedApp(
          BlocProvider(
            create: (_) {
              final c = LiveCubit(
                hub: hub,
                engine: FakeLiveEngine(),
                sharer: RecordingSharer(),
                clock: testClock,
                cameraId: _yard,
                camera: DemoHub.cameras(testNow)
                    .firstWhere((x) => x.id == _yard),
              );
              unawaited(c.start());
              return c;
            },
            child: CameraView(hub: hub),
          ),
        ),
      );
      await _frames(tester);
      expect(find.text('Live view is off'), findsOneWidget);
      expect(find.byKey(const Key('live.snapshot')), findsNothing);
      expect(find.byKey(const Key('live.historyOff')), findsNothing);
    });
  });
}
