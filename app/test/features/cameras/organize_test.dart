import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/features/cameras/data/camera_cache.dart';
import 'package:camstead/features/cameras/domain/camera_organizer.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_settings_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/cameras_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/camera_settings_screen.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_sheets.dart';
import 'package:camstead/features/settings/presentation/widgets/needs_hub_sheet.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

const _door = Camera(
  id: DemoHub.doorId,
  name: 'Front Door',
  brand: 'reolink',
  host: '10.0.0.2',
  status: CameraStatus.online,
  capabilities: CameraCapabilities(),
);

FakeHubRepository _hub({HubRole role = HubRole.owner}) =>
    FakeHubRepository(clock: testClock, bundle: DiskBundle(), role: role);

Future<Map<String, Group>> _groups(FakeHubRepository hub) async => {
  for (final g in (await hub.groups()).valueOrNull!) g.id: g,
};

/// A hub whose camera list waits for [gate] (a slow hub), counting asks.
class _SlowList extends FakeHubRepository {
  _SlowList() : super(clock: testClock, bundle: DiskBundle());
  Completer<void>? gate;
  int asked = 0;

  @override
  Future<Result<List<Camera>>> cameras() async {
    asked++;
    await gate?.future;
    return await super.cameras();
  }
}

void main() {
  group('CameraOrganizer', () {
    test(
      'setGroups adds and takes out, and leaves the other cameras',
      () async {
        final hub = _hub();
        final all = (await hub.groups()).valueOrNull!;
        // The front door: from Outside to Indoors.
        final r = await CameraOrganizer(hub)
            .setGroups(DemoHub.doorId, {DemoHub.indoorsGroupId}, all);
        expect(r.isOk, isTrue);
        final g = await _groups(hub);
        expect(g[DemoHub.outsideGroupId]!.cameraIds, [DemoHub.yardId]);
        expect(g[DemoHub.indoorsGroupId]!.cameraIds, [
          DemoHub.livingId,
          DemoHub.doorId,
        ]);
        expect(groupsOf(DemoHub.doorId, g.values.toList()), {
          DemoHub.indoorsGroupId,
        });
      },
    );
  });

  group('CamerasCubit: organising from the list', () {
    late FakeHubRepository hub;
    late CamerasCubit cubit;
    setUp(() async {
      hub = _hub();
      cubit = CamerasCubit(
        hub: hub,
        cache: MemoryCameraCache(),
        clock: testClock,
      );
      await cubit.refresh();
    });
    tearDown(() => cubit.close());

    Camera door() =>
        cubit.state.cameras.firstWhere((c) => c.id == DemoHub.doorId);

    test('rename, then the list has the new name', () async {
      expect(await cubit.renameCamera(DemoHub.doorId, ' Porch '), isNull);
      expect(door().name, 'Porch');
    });

    test('regroup, then the list has the new sections', () async {
      expect(
        await cubit.setCameraGroups(DemoHub.doorId, {DemoHub.indoorsGroupId}),
        isNull,
      );
      final indoors = cubit.state.groups.firstWhere(
        (g) => g.id == DemoHub.indoorsGroupId,
      );
      expect(indoors.cameraIds, contains(DemoHub.doorId));
    });

    test('a group made from a camera has it in it', () async {
      final r = await cubit.createGroup('Garden', withCamera: DemoHub.yardId);
      expect(r.valueOrNull?.cameraIds, [DemoHub.yardId]);
      await pumpEventQueue();
      expect(cubit.state.groups.map((g) => g.name), contains('Garden'));
    });

    test('remove, then it is gone', () async {
      expect(await cubit.removeCamera(DemoHub.garageId), isNull);
      expect(
        cubit.state.cameras.map((c) => c.id),
        isNot(contains(DemoHub.garageId)),
      );
    });

    test("a viewer can't rename", () async {
      final viewer = CamerasCubit(
        hub: _hub(role: HubRole.viewer),
        cache: MemoryCameraCache(),
        clock: testClock,
      );
      await viewer.refresh();
      expect(await viewer.renameCamera(DemoHub.doorId, 'Porch'), isNotNull);
      await viewer.close();
    });

    test('a refresh asked for while one runs, runs after it', () async {
      final slow = _SlowList();
      final c = CamerasCubit(
        hub: slow,
        cache: MemoryCameraCache(),
        clock: testClock,
      );
      addTearDown(c.close);
      slow.gate = Completer<void>();
      final first = c.refresh();
      await pumpEventQueue();
      unawaited(c.refresh());
      expect(slow.asked, 1, reason: 'waits for the one running');
      slow.gate!.complete();
      await first;
      await pumpEventQueue();
      expect(slow.asked, 2, reason: 'not dropped');
    });

    test('a rename shows at once, before the list comes back', () async {
      final slow = _SlowList();
      final c = CamerasCubit(
        hub: slow,
        cache: MemoryCameraCache(),
        clock: testClock,
      );
      addTearDown(c.close);
      await c.refresh();
      slow.gate = Completer<void>();
      final renamed = c.renameCamera(DemoHub.doorId, 'Porch');
      await pumpEventQueue();
      expect(
        c.state.cameras.firstWhere((x) => x.id == DemoHub.doorId).name,
        'Porch',
      );
      slow.gate!.complete();
      expect(await renamed, isNull);
    });
  });

  test(
    'CameraSettingsCubit: load, rename, regroup, a new group, remove',
    () async {
      final c = CameraSettingsCubit(_hub(), DemoHub.doorId);
      await c.load();
      expect(c.state.camera?.id, DemoHub.doorId);
      expect(c.state.inGroups.map((g) => g.id), [DemoHub.outsideGroupId]);
      expect(await c.rename('Porch'), isNull);
      expect(c.state.camera?.name, 'Porch');
      expect(await c.setGroups({}), isNull);
      expect(c.state.inGroups, isEmpty);
      expect((await c.createGroup('Front')).isOk, isTrue);
      expect(c.state.inGroups.map((g) => g.name), ['Front']);
      expect(await c.remove(), isNull);
      expect(c.state.removed, isTrue);
      await c.close();
    },
  );

  group('screens', () {
    setUp(() async {
      SharedPreferences.setMockInitialValues({});
      await registerScreenDeps();
      await GetIt.I<HubSessions>().startDemo();
    });
    tearDown(GetIt.I.reset);

    Future<void> frames(WidgetTester t, [int n = 8]) async {
      for (var i = 0; i < n; i++) {
        await t.pump(const Duration(milliseconds: 100));
      }
    }

    testWidgets('a long press offers settings to all, the rest to managers', (
      tester,
    ) async {
      CameraAction? picked;
      Widget host({required bool manages}) => themedApp(
        Builder(
          builder: (context) => Center(
            child: TextButton(
              key: const Key('open'),
              onPressed: () async => picked = await showCameraActions(
                context,
                camera: _door,
                manages: manages,
              ),
              child: const Text('open'),
            ),
          ),
        ),
      );
      await tester.pumpWidget(host(manages: true));
      await tester.tap(find.byKey(const Key('open')));
      await frames(tester);
      for (final k in ['settings', 'rename', 'groups', 'remove']) {
        expect(find.byKey(Key('cameraActions.$k')), findsOneWidget);
      }
      await tester.tap(find.byKey(const Key('cameraActions.groups')));
      await frames(tester);
      expect(picked, CameraAction.groups);

      await tester.pumpWidget(host(manages: false));
      await tester.tap(find.byKey(const Key('open')));
      await frames(tester);
      expect(find.byKey(const Key('cameraActions.settings')), findsOneWidget);
      expect(find.byKey(const Key('cameraActions.rename')), findsNothing);
    });

    testWidgets('camera settings: rename and regroup it', (tester) async {
      tester.view
        ..physicalSize = const Size(1170, 2532)
        ..devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        themedApp(const CameraSettingsScreen(cameraId: DemoHub.doorId)),
      );
      await frames(tester);
      // The row says it; the page's top too (2026-12-04).
      Finder row(String key, String text) => find.descendant(
        of: find.byKey(Key('cameraSettings.$key')),
        matching: find.text(text),
        matchRoot: true,
      );
      expect(row('name', 'Front Door'), findsOneWidget);
      expect(row('groups', 'Outside'), findsOneWidget);
      expect(row('heroName', 'Front Door'), findsOneWidget);

      await tester.tap(find.byKey(const Key('cameraSettings.name')));
      await frames(tester);
      await tester.enterText(
        find.byKey(const Key('camera.nameField')),
        'Porch',
      );
      await tester.tap(find.byKey(const Key('camera.nameSave')));
      await frames(tester, 12);
      expect(row('name', 'Porch'), findsOneWidget);

      await tester.tap(find.byKey(const Key('cameraSettings.groups')));
      await frames(tester);
      await tester.tap(
        find.byKey(const Key('groups.pick.${DemoHub.indoorsGroupId}')),
      );
      await tester.pump();
      await tester.tap(find.byKey(const Key('groups.done')));
      await frames(tester, 12);
      expect(find.text('2 groups'), findsOneWidget);
      // Owners remove it, at the end of the page.
      await tester.scrollUntilVisible(
        find.byKey(const Key('cameraSettings.remove')),
        300,
        scrollable: find.byType(Scrollable).first,
      );
      expect(find.byKey(const Key('cameraSettings.remove')), findsOneWidget);
    });

    testWidgets('needs a hub: why, the two kinds of hub, pair', (tester) async {
      final went = <String>[];
      Widget body({required bool canBeHome}) => themedApp(
        Scaffold(
          body: NeedsHubBody(
            feature: HubOnly.cloudRecording,
            canBeHome: canBeHome,
            onGo: went.add,
          ),
        ),
      );
      await tester.pumpWidget(body(canBeHome: true));
      expect(find.byKey(const Key('needsHub.why')), findsOneWidget);
      await tester.tap(find.byKey(const Key('needsHub.thisPhone')));
      await tester.tap(find.byKey(const Key('needsHub.pair')));
      expect(went, ['/settings/hub', '/hub-setup']);

      await tester.pumpWidget(body(canBeHome: false));
      expect(find.byKey(const Key('needsHub.thisPhone')), findsNothing);
      expect(find.text('An old Android phone'), findsOneWidget);
    });

    testWidgets("recording without a hub: the camera's own card first", (
      tester,
    ) async {
      final went = <String>[];
      Widget body(HubOnly feature, {String? cardPath}) => themedApp(
        Scaffold(
          body: NeedsHubBody(
            feature: feature,
            canBeHome: false,
            cardPath: cardPath,
            onGo: went.add,
          ),
        ),
      );
      final recording = SettingsPaths.cameraSection('c1', 'recording');
      await tester.pumpWidget(
        body(HubOnly.cloudRecording, cardPath: recording),
      );
      expect(find.text('24/7 or on events, no hub needed'), findsOneWidget);
      await tester.tap(find.byKey(const Key('needsHub.card')));
      await tester.pumpWidget(body(HubOnly.clipStorage, cardPath: recording));
      await tester.tap(find.byKey(const Key('needsHub.card')));
      expect(went, [recording, recording]);
      // Home & Away isn't recording: no card there.
      await tester.pumpWidget(body(HubOnly.homeAway, cardPath: recording));
      expect(find.byKey(const Key('needsHub.card')), findsNothing);
      expect(find.byKey(const Key('needsHub.computer')), findsOneWidget);
    });
  });
}
