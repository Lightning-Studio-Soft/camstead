import 'dart:async';

import 'package:camstead/core/alerts/camera_alerts.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/features/alerts/alerts_module.dart';
import 'package:camstead/features/alerts/alerts_paths.dart';
import 'package:camstead/features/cloud_recording/cloud_recording_module.dart';
import 'package:camstead/features/cloud_recording/domain/recording_plans.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:camstead/features/live/presentation/widgets/camera_tiles.dart';
import 'package:camstead/features/sharing/sharing_paths.dart';
import 'package:camstead/l10n/app_localizations_en.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_live.dart';
import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';
import '../cloud_recording/bundle_and_link_test.dart' show covers, storage;
import 'camera_tiles_test.dart' show frames;

/// The camera page's quick settings (2026-12-15): Cloud
/// recording and Alerts beside the hub's Recording, each with its state and
/// a short sheet, and an "All settings" row.
void main() {
  late FakeHubRepository hub;
  late DemoRecording demo;
  late FakeAlertPermission permission;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
    GetIt.I.registerSingleton<LocalTimeZone>(
      const LocalTimeZone('Europe/Paris'),
    );
    GetIt.I.registerSingleton<AlertPermission>(
      permission = FakeAlertPermission(access: AlertAccess.on),
    );
    registerAlertsModule(GetIt.I);
    registerCloudRecording(GetIt.I);
    demo = GetIt.I<DemoRecording>();
    hub = fakeHub();
  });
  tearDown(GetIt.I.reset);

  Future<void> seedAlerts(FakeHubRepository h, {bool on = true}) async {
    await h.setNotificationSettings(
      NotificationSettings(
        cameras: {
          for (final c in DemoHub.cameras(testNow))
            c.id: on
                ? AlertKinds.defaults(c.capabilities.detections)
                : CameraAlerts(
                    home: {for (final k in c.capabilities.detections) k: false},
                    away: {for (final k in c.capabilities.detections) k: false},
                  ),
        },
      ),
    );
  }

  Widget screen(String id, FakeHubRepository h) => themedApp(
    BlocProvider(
      create: (_) => LiveCubit(
        hub: h,
        engine: FakeLiveEngine(),
        sharer: RecordingSharer(),
        clock: testClock,
        cameraId: id,
        camera: DemoHub.cameras(testNow).firstWhere((c) => c.id == id),
      )..start().ignore(),
      child: CameraView(hub: h),
    ),
  );

  void phone(WidgetTester tester, {double scale = 1}) {
    tester.view.physicalSize = const Size(390, 1600);
    tester.view.devicePixelRatio = 1;
    tester.platformDispatcher.textScaleFactorTestValue = scale;
    addTearDown(tester.view.reset);
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
  }

  Future<void> open(
    WidgetTester tester,
    String id, {
    FakeHubRepository? on,
    double scale = 1,
  }) async {
    phone(tester, scale: scale);
    await tester.pumpWidget(screen(id, on ?? hub));
    await frames(tester, 20);
  }

  Future<void> close(WidgetTester tester) async {
    await tester.pumpWidget(const SizedBox());
    await frames(tester, 60);
  }

  Finder tile(String name) => find.byKey(Key('live.tile.$name'));
  Finder inTile(String name, String text) =>
      find.descendant(of: tile(name), matching: find.text(text));

  Future<void> tapTile(WidgetTester tester, String name) async {
    await tester.ensureVisible(tile(name));
    await tester.tap(tile(name));
    await frames(tester);
  }

  group('the tiles', () {
    testWidgets('an owner sees six, each with its state', (tester) async {
      await seedAlerts(hub);
      await open(tester, DemoHub.livingId);
      for (final k in ['detection', 'siren', 'recording', 'cloud', 'alerts']) {
        expect(tile(k), findsOneWidget, reason: k);
      }
      expect(tile('controls'), findsOneWidget);
      // Its own plan records it.
      expect(inTile('cloud', 'On'), findsOneWidget);
      expect(inTile('alerts', 'On'), findsOneWidget);
      // The hub's, so it can't be mistaken for the cloud's.
      expect(find.text('Hub recording'), findsOneWidget);
      expect(find.text('Cloud recording'), findsOneWidget);
      await close(tester);
    });

    testWidgets('six tiles at large text fit and scroll, none cut', (
      tester,
    ) async {
      await seedAlerts(hub);
      await open(tester, DemoHub.livingId, scale: 2);
      expect(tester.takeException(), isNull);
      for (final k in ['detection', 'siren', 'recording', 'cloud', 'alerts']) {
        expect(tile(k), findsOneWidget, reason: k);
      }
      await close(tester);
    });

    testWidgets('no plan says Off; no answer says nothing, never a spinner', (
      tester,
    ) async {
      await seedAlerts(hub);
      await open(tester, DemoHub.yardId);
      expect(inTile('cloud', 'Off'), findsOneWidget);
      await close(tester);

      demo.cloud.offline = true;
      await open(tester, DemoHub.livingId);
      final texts = find.descendant(
        of: tile('cloud'),
        matching: find.byType(Text),
      );
      // Only its label.
      expect(
        [for (final t in tester.widgetList<Text>(texts)) t.data],
        ['Cloud recording', ''],
      );
      expect(
        find.descendant(
          of: tile('cloud'),
          matching: find.byType(CircularProgressIndicator),
        ),
        findsNothing,
      );
      await close(tester);
    });

    testWidgets('a bundle that records it says On, left out says so', (
      tester,
    ) async {
      demo.cloud
        ..bundle = storage
        ..covered = [covers(DemoHub.yardId, state: CoveredState.off)];
      await open(tester, DemoHub.yardId);
      expect(inTile('cloud', 'Left out'), findsOneWidget);
      await close(tester);
    });

    testWidgets('an admin has no cloud tile, a viewer only Alerts', (
      tester,
    ) async {
      final admin = fakeHub(role: HubRole.admin);
      await seedAlerts(admin);
      await open(tester, DemoHub.livingId, on: admin);
      expect(tile('cloud'), findsNothing);
      expect(tile('detection'), findsOneWidget);
      expect(tile('alerts'), findsOneWidget);
      await close(tester);

      final viewer = fakeHub(role: HubRole.viewer);
      await seedAlerts(viewer);
      await open(tester, DemoHub.livingId, on: viewer);
      expect(tile('alerts'), findsOneWidget);
      for (final k in ['detection', 'siren', 'recording', 'cloud']) {
        expect(tile(k), findsNothing, reason: k);
      }
      expect(find.byKey(const Key('live.allSettings')), findsNothing);
      await close(tester);
    });

    testWidgets('the gear and the bell stay, and All settings joins Share', (
      tester,
    ) async {
      await open(tester, DemoHub.livingId);
      expect(find.byKey(const Key('live.settings')), findsOneWidget);
      expect(find.byKey(const Key('live.alerts')), findsOneWidget);
      final all = find.byKey(const Key('live.allSettings'));
      expect(all, findsOneWidget);
      expect(find.text('All settings'), findsOneWidget);
      // In the group with Share.
      final group = find.ancestor(
        of: find.byKey(const Key('live.share')),
        matching: find.byType(Column),
      );
      expect(find.descendant(of: group.first, matching: all), findsOneWidget);
      await close(tester);
    });
  });

  group('the sheets', () {
    testWidgets("Recording: the hub's mode and the way to its page", (
      tester,
    ) async {
      await open(tester, DemoHub.livingId);
      await tapTile(tester, 'recording');
      expect(find.byKey(const Key('live.sheet.recording')), findsOneWidget);
      expect(find.text('24/7'), findsWidgets);
      expect(find.byKey(const Key('live.sheet.more')), findsOneWidget);
      await close(tester);
    });

    testWidgets('Cloud, no plan: one line and the way to the plans', (
      tester,
    ) async {
      await open(tester, DemoHub.yardId);
      await tapTile(tester, 'cloud');
      expect(find.byKey(const Key('live.cloud.none')), findsOneWidget);
      expect(find.text('Choose a plan'), findsOneWidget);
      expect(find.byKey(const Key('live.cloud.cover')), findsNothing);
      await close(tester);
    });

    testWidgets('Cloud, own plan: the plan and the way to change it', (
      tester,
    ) async {
      await open(tester, DemoHub.livingId);
      await tapTile(tester, 'cloud');
      expect(find.byKey(const Key('live.cloud.plan')), findsOneWidget);
      expect(find.textContaining(r'$1.29'), findsOneWidget);
      expect(find.text('Change plan'), findsOneWidget);
      await close(tester);
    });

    testWidgets('the sheets at large text: nothing overflows', (tester) async {
      demo.cloud
        ..bundle = storage
        ..covered = [covers(DemoHub.livingId)];
      await seedAlerts(hub);
      for (final k in ['cloud', 'alerts', 'recording']) {
        await open(tester, DemoHub.livingId, scale: 2);
        await tapTile(tester, k);
        expect(tester.takeException(), isNull, reason: k);
        expect(find.byKey(const Key('live.sheet.more')), findsOneWidget);
        await close(tester);
      }
    });

    testWidgets('Cloud, bundle: the switch leaves the camera out and in', (
      tester,
    ) async {
      demo.cloud
        ..bundle = storage
        ..covered = [covers(DemoHub.yardId)];
      await open(tester, DemoHub.yardId);
      expect(inTile('cloud', 'On'), findsOneWidget);
      await tapTile(tester, 'cloud');
      expect(find.text('Event clips kept 30 days'), findsOneWidget);
      await tester.tap(find.byKey(const Key('live.cloud.cover')));
      await frames(tester);
      expect(demo.cloud.covered.single.state, CoveredState.off);
      expect(demo.cloud.saved, isEmpty);
      // The tile behind the sheet reads it too.
      await tester.tapAt(const Offset(10, 10));
      await frames(tester);
      expect(inTile('cloud', 'Left out'), findsOneWidget);
      await close(tester);
    });

    testWidgets('Cloud, not answering: why, and the way to the page', (
      tester,
    ) async {
      demo.cloud.offline = true;
      await open(tester, DemoHub.livingId);
      await tapTile(tester, 'cloud');
      expect(find.byKey(const Key('live.cloud.failure')), findsOneWidget);
      expect(find.byKey(const Key('live.sheet.more')), findsOneWidget);
      expect(find.byKey(const Key('live.cloud.cover')), findsNothing);
      await close(tester);
    });

    testWidgets('Alerts: off, on, snooze and end it', (tester) async {
      await seedAlerts(hub);
      await open(tester, DemoHub.livingId);
      await tapTile(tester, 'alerts');
      final on = find.byKey(const Key('live.alerts.on'));
      expect(
        tester
            .widget<Switch>(
              find.descendant(of: on, matching: find.byType(Switch)),
            )
            .value,
        isTrue,
      );
      // Snooze an hour.
      await tester.tap(find.byKey(const Key('alerts.snooze.hour')));
      await frames(tester);
      expect(find.byKey(const Key('alerts.snoozed')), findsOneWidget);
      await tester.tap(find.byKey(const Key('alerts.snooze.end')));
      await frames(tester);
      expect(find.byKey(const Key('alerts.snooze')), findsOneWidget);
      // Off for this phone.
      await tester.tap(on);
      await frames(tester);
      await tester.tapAt(const Offset(10, 10));
      await frames(tester);
      expect(inTile('alerts', 'Off'), findsOneWidget);
      await close(tester);
    });

    testWidgets('Alerts: a snooze shows on the tile until when', (
      tester,
    ) async {
      await seedAlerts(hub);
      await open(tester, DemoHub.livingId);
      await tapTile(tester, 'alerts');
      await tester.tap(find.byKey(const Key('alerts.snooze.hour')));
      await frames(tester);
      await tester.tapAt(const Offset(10, 10));
      await frames(tester);
      expect(
        find.descendant(
          of: tile('alerts'),
          matching: find.textContaining('Until '),
        ),
        findsOneWidget,
      );
      await close(tester);
    });
  });

  group('what is true for this phone', () {
    testWidgets('no permission to alert: the tile says Off, and so does the '
        'sheet, whose first row is the way to fix it', (tester) async {
      permission.access = AlertAccess.off;
      await seedAlerts(hub);
      await open(tester, DemoHub.livingId);
      // The camera's own picks are on, and say nothing of that.
      expect(inTile('alerts', 'Off'), findsOneWidget);
      expect(inTile('alerts', 'On'), findsNothing);
      await tapTile(tester, 'alerts');
      expect(find.byKey(const Key('alerts.phone')), findsOneWidget);
      // Allowed from there (or the phone's settings): the tile follows.
      permission.access = AlertAccess.on;
      await tester.tapAt(const Offset(10, 10));
      await frames(tester);
      expect(inTile('alerts', 'On'), findsOneWidget);
      await close(tester);
    });

    testWidgets('a computer has nothing to allow, and says what the camera '
        'says', (tester) async {
      permission.access = AlertAccess.notNeeded;
      await seedAlerts(hub);
      await open(tester, DemoHub.livingId);
      expect(inTile('alerts', 'On'), findsOneWidget);
      await close(tester);
    });

    testWidgets('the demo has a normal home: the Front Door records, and '
        'the sheet says for how long', (tester) async {
      await seedAlerts(hub);
      await open(tester, DemoHub.doorId);
      expect(inTile('cloud', 'On'), findsOneWidget);
      await tapTile(tester, 'cloud');
      expect(find.byKey(const Key('live.cloud.plan')), findsOneWidget);
      expect(find.text('Clips kept 30 days'), findsOneWidget);
      await close(tester);
    });
  });

  group('the way back', () {
    /// The camera page with the app's pages over it.
    Future<GoRouter> pages(WidgetTester tester) async {
      phone(tester);
      const id = DemoHub.livingId;
      Widget page(BuildContext _, GoRouterState _) => const Text('PAGE');
      final router = GoRouter(
        routes: [
          GoRoute(
            path: '/',
            builder: (_, _) => BlocProvider(
              create: (_) => LiveCubit(
                hub: hub,
                engine: FakeLiveEngine(),
                sharer: RecordingSharer(),
                clock: testClock,
                cameraId: id,
                camera: DemoHub.cameras(testNow).firstWhere((c) => c.id == id),
              )..start().ignore(),
              child: CameraView(hub: hub),
            ),
          ),
          GoRoute(path: AlertsPaths.camera(id), builder: page),
          GoRoute(path: AppRoutes.cameraSettings(id), builder: page),
          GoRoute(
            path: Uri.parse(SharingPaths.inviteCamera(id)).path,
            builder: page,
          ),
        ],
      );
      addTearDown(router.dispose);
      await tester.pumpWidget(themedRouterApp(router));
      await frames(tester, 20);
      return router;
    }

    for (final way in [
      'live.alerts',
      'live.settings',
      'live.allSettings',
      'live.share',
    ]) {
      testWidgets('from $way the tiles are read again', (tester) async {
        await seedAlerts(hub);
        final router = await pages(tester);
        expect(inTile('alerts', 'On'), findsOneWidget);
        expect(inTile('cloud', 'On'), findsOneWidget);
        await tester.ensureVisible(find.byKey(Key(way)));
        await tester.tap(find.byKey(Key(way)));
        await frames(tester, 20);
        expect(find.text('PAGE'), findsOneWidget);
        // Nothing in this app says so: the phone's permission and the
        // account's plans have to be asked again.
        permission.access = AlertAccess.off;
        demo.cloud.offline = true;
        router.pop();
        await frames(tester, 60);
        expect(inTile('alerts', 'Off'), findsOneWidget);
        expect(inTile('cloud', 'On'), findsNothing);
        await close(tester);
      });
    }

    testWidgets("from the phone's own settings: allowed now, so On", (
      tester,
    ) async {
      permission.access = AlertAccess.off;
      await seedAlerts(hub);
      await open(tester, DemoHub.livingId);
      expect(inTile('alerts', 'Off'), findsOneWidget);
      final app = tester.binding;
      [
        AppLifecycleState.inactive,
        AppLifecycleState.hidden,
        AppLifecycleState.paused,
      ].forEach(app.handleAppLifecycleStateChanged);
      permission.access = AlertAccess.on;
      [
        AppLifecycleState.hidden,
        AppLifecycleState.inactive,
        AppLifecycleState.resumed,
      ].forEach(app.handleAppLifecycleStateChanged);
      await frames(tester);
      expect(inTile('alerts', 'On'), findsOneWidget);
      await close(tester);
    });
  });

  group('the switch is true', () {
    testWidgets('a save that fails goes back and says why', (tester) async {
      final failing = _Refusing();
      await seedAlerts(failing);
      await open(tester, DemoHub.livingId, on: failing);
      await tapTile(tester, 'alerts');
      failing.refuse = true;
      await tester.tap(find.byKey(const Key('live.alerts.on')));
      await frames(tester);
      expect(find.text(AppLocalizationsEn().errorOffline), findsOneWidget);
      await tester.tapAt(const Offset(10, 10));
      await frames(tester);
      expect(inTile('alerts', 'On'), findsOneWidget);
      await close(tester);
    });

    testWidgets('snoozed, then off: Off, and no snooze to end', (tester) async {
      await seedAlerts(hub);
      await open(tester, DemoHub.livingId);
      await tapTile(tester, 'alerts');
      await tester.tap(find.byKey(const Key('alerts.snooze.hour')));
      await frames(tester);
      await tester.tap(find.byKey(const Key('live.alerts.on')));
      await frames(tester);
      expect(find.byKey(const Key('alerts.snoozed')), findsNothing);
      await tester.tapAt(const Offset(10, 10));
      await frames(tester);
      expect(inTile('alerts', 'Off'), findsOneWidget);
      await close(tester);
    });

    testWidgets("an older hub whose lists can't say it in one tap: no "
        'switch, the way to the page', (tester) async {
      final kinds = DemoHub.cameras(testNow)
          .firstWhere((c) => c.id == DemoHub.livingId)
          .capabilities
          .detections;
      hub.legacyAlerts = NotificationSettings(
        cameraMutedKinds: {DemoHub.livingId: kinds},
      );
      await open(tester, DemoHub.livingId);
      expect(inTile('alerts', 'Off'), findsOneWidget);
      await tapTile(tester, 'alerts');
      expect(find.byKey(const Key('live.alerts.on')), findsNothing);
      expect(find.byKey(const Key('live.alerts.off')), findsOneWidget);
      expect(find.byKey(const Key('live.sheet.more')), findsOneWidget);
      await close(tester);
    });
  });

  group('the grid', () {
    test('as many as fit, over the fewest rows', () {
      int c(int n, double w, {bool big = false}) => tileColumns(n, w, big: big);
      expect([for (var n = 1; n <= 6; n++) c(n, 350)], [1, 2, 3, 2, 3, 3]);
      // A narrow window: two a row, then one.
      expect([for (var n = 1; n <= 6; n++) c(n, 300)], [1, 2, 2, 2, 2, 2]);
      expect([for (var n = 1; n <= 6; n++) c(n, 200)], [1, 1, 1, 1, 1, 1]);
      // Large text on a phone: one a row; beside the video, more.
      expect(
        [for (var n = 1; n <= 6; n++) c(n, 350, big: true)],
        [1, 1, 1, 1, 1, 1],
      );
      expect(
        [for (var n = 1; n <= 6; n++) c(n, 500, big: true)],
        [1, 2, 2, 2, 2, 2],
      );
      expect(
        [for (var n = 1; n <= 6; n++) c(n, 700, big: true)],
        [1, 2, 3, 2, 3, 3],
      );
    });
  });
}

/// The demo hub, refusing to save what alerts this phone.
class _Refusing extends FakeHubRepository {
  _Refusing() : super(clock: testClock, bundle: DiskBundle());

  bool refuse = false;

  @override
  Future<Result<NotificationSettings>> setNotificationSettings(
    NotificationSettings settings,
  ) async => refuse
      ? const Err(AppFailure(FailureKind.offline))
      : await super.setNotificationSettings(settings);
}
