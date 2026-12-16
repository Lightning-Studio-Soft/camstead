import 'dart:async';

import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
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
import 'package:camstead/features/sharing/presentation/widgets/role_labels.dart';
import 'package:camstead/l10n/app_localizations.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_live.dart';
import '../../helpers/fake_video.dart';
import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

const _sam = '0192a8f0-0000-7000-8000-00000000dd02';
const _walker = '0192a8f0-0000-7000-8000-00000000dd04';

Future<void> _frames(WidgetTester t, [int n = 10]) async {
  for (var i = 0; i < n; i++) {
    await t.pump(const Duration(milliseconds: 100));
  }
}

/// A limited phone whose permissions the owner changes while it runs (the
/// hub says so with an `access` message).
class _LimitedHub extends FakeHubRepository {
  _LimitedHub(this.mine)
    : super(clock: testClock, bundle: DiskBundle(), role: HubRole.viewer);

  DevicePermissions mine;

  @override
  DevicePermissions get permissions => mine;

  void change(DevicePermissions next) {
    mine = next;
    push(
      AccessChanged(
        DemoHub.devices(testNow).first
            .copyWith(role: HubRole.viewer, permissions: next),
      ),
    );
  }
}

/// Share device v2 (ADR 0042): who has access and what they watch, live
/// view or history only, a guest for 24 hours, revoking at once; and what a
/// limited phone shows itself.
void main() {
  final l = lookupAppLocalizations(const Locale('en'));

  group('AccessDraft', () {
    final now = DateTime.utc(2026, 10, 17, 9);

    test('live view and history: never both off, ignored for admins', () {
      const viewer = AccessDraft(role: HubRole.viewer);
      final liveOnly = viewer.withPermissions(
        const DevicePermissions(history: false),
      );
      expect(liveOnly.permissions.history, isFalse);
      expect(
        liveOnly.withPermissions(
          DevicePermissions.full.copyWith(live: false, history: false),
        ),
        liveOnly,
        reason: 'one stays on',
      );
      const none = AccessDraft(
        role: HubRole.viewer,
        permissions: DevicePermissions(live: false, history: false),
      );
      expect(none.problem(now), AccessProblem.noPermissions);
      final admin = liveOnly.withRole(HubRole.admin, now);
      expect(admin.pickPermissions, isFalse);
      expect(admin.effectivePermissions, DevicePermissions.full);
      expect(admin.problem(now), isNull);
    });

    test('a guest for a day, a week, or until a date', () {
      final guest = const AccessDraft(role: HubRole.viewer)
          .withRole(HubRole.guest, now);
      expect(guest.lasts, GuestLasts.day);
      expect(guest.guest!.until, DateTime.utc(2026, 10, 18, 9));
      final week = guest.withLasts(GuestLasts.week, now);
      expect(week.guest!.until, DateTime.utc(2026, 10, 24, 9));
      expect(week.lasts, GuestLasts.week);
      final date = week.withEnd(DateTime(2026, 10, 30));
      expect(date.lasts, GuestLasts.date);
      expect(date.guest!.until, DateTime(2026, 10, 30, 23, 59).toUtc());
      // Picking "a date" without a date keeps the end.
      expect(week.withLasts(GuestLasts.date, now).guest, week.guest);
    });

    test('labels: live or history only; who watches what', () {
      expect(permissionsLabel(l, DevicePermissions.full), isNull);
      expect(
        permissionsLabel(l, const DevicePermissions(history: false)),
        'Live only',
      );
      expect(
        permissionsLabel(l, const DevicePermissions(live: false)),
        'History only',
      );
      final walker = DemoHub.devices(testNow)
          .firstWhere((d) => d.id == _walker);
      expect(watchingLabel(walker, DemoHub.cameras(testNow)), 'Backyard');
      expect(watchingLabel(DemoHub.devices(testNow).first, const []), isNull);
    });
  });

  group('PersonCubit', () {
    test('the dog walker: live only, watching the backyard', () async {
      final hub = fakeHub();
      final c = PersonCubit(hub, _walker, clock: testClock);
      addTearDown(c.close);
      await c.load();
      final d = c.state.device!;
      expect(d.permissions, const DevicePermissions(history: false));
      expect(d.watching, [DemoHub.yardId]);
      expect(c.state.draft!.permissions.history, isFalse);
      // History back on: only that is sent.
      c.edit(c.state.draft!.withPermissions(DevicePermissions.full));
      await c.save();
      final (id, patch) = hub.devicePatches.single;
      expect(id, _walker);
      expect(patch.permissions, DevicePermissions.full);
      expect(patch.role, isNull);
      expect(c.state.device!.permissions.isFull, isTrue);
    });

    blocTest<PersonCubit, PersonState>(
      "a member's live view off: the patch says so and its video stops",
      build: () => PersonCubit(fakeHub(), _sam, clock: testClock),
      act: (c) async {
        await c.load();
        c.edit(
          c.state.draft!.withPermissions(const DevicePermissions(live: false)),
        );
        await c.save();
      },
      verify: (c) {
        expect(c.state.effect, PersonEffect.saved);
        expect(
          c.state.device!.permissions,
          const DevicePermissions(live: false),
        );
        expect(c.state.device!.watching, isEmpty);
        expect(c.dirty, isFalse);
      },
    );

    test('unchanged permissions are left out; admins get none', () async {
      final hub = fakeHub();
      final c = PersonCubit(hub, _sam, clock: testClock);
      addTearDown(c.close);
      await c.load();
      c.edit(c.state.draft!.toggleCamera(DemoHub.doorId));
      await c.save();
      expect(hub.devicePatches.last.$2.permissions, isNull);
      c.edit(c.state.draft!.withRole(HubRole.admin, testNow));
      await c.save();
      expect(hub.devicePatches.last.$2.permissions, isNull);
      expect(hub.devicePatches.last.$2.scope, isNull);
    });

    test('revoking removes the phone at once', () async {
      final hub = fakeHub();
      final c = PersonCubit(hub, _walker, clock: testClock);
      addTearDown(c.close);
      await c.load();
      await c.remove();
      expect(c.state.effect, PersonEffect.removed);
      final left = (await hub.devices()).valueOrNull!.map((d) => d.id);
      expect(left, isNot(contains(_walker)));
    });
  });

  group('InviteCubit', () {
    test('a guest for 24 hours, live view only', () async {
      final hub = fakeHub();
      final c = InviteCubit(hub, clock: testClock);
      addTearDown(c.close);
      await c.load();
      c
        ..edit(c.state.draft.withRole(HubRole.guest, testNow))
        ..edit(
          c.state.draft.withPermissions(
            const DevicePermissions(history: false),
          ),
        );
      await c.create();
      final sent = hub.inviteRequests.single;
      expect(sent.role, HubRole.guest);
      expect(sent.guest!.until, testNow.add(const Duration(hours: 24)));
      expect(sent.permissions, const DevicePermissions(history: false));
      expect(sent.toJson()['permissions'], {'live': true, 'history': false});
      expect(c.state.invite, isNotNull);
    });

    test('full permissions stay out of the request; admins too', () async {
      final hub = fakeHub();
      final c = InviteCubit(hub, clock: testClock);
      addTearDown(c.close);
      await c.load();
      await c.create();
      expect(
        hub.inviteRequests.last.toJson().containsKey('permissions'),
        isFalse,
      );
      c.edit(
        c.state.draft
            .withPermissions(const DevicePermissions(live: false))
            .withRole(HubRole.admin, testNow),
      );
      await c.create();
      expect(hub.inviteRequests.last.permissions, DevicePermissions.full);
    });
  });

  group('a limited phone', () {
    late FakeLiveEngine engine;
    setUp(() => engine = FakeLiveEngine());

    LiveCubit live(HubRepository hub) => LiveCubit(
      hub: hub,
      engine: engine,
      sharer: RecordingSharer(),
      clock: testClock,
      cameraId: DemoHub.doorId,
    );

    test('with live view off: no video, no picture, says so', () async {
      final hub = _LimitedHub(const DevicePermissions(live: false));
      final c = live(hub);
      addTearDown(c.close);
      await c.start();
      await Future<void>.delayed(Duration.zero);
      expect(engine.opened, isEmpty);
      expect(c.state.phase, LivePhase.failed);
      expect(c.state.failure?.code, LiveCubit.liveOffCode);
      expect(c.state.placeholder, isNull);
      // Turned back on: it connects at once.
      hub.change(DevicePermissions.full);
      await Future<void>.delayed(Duration.zero);
      expect(engine.opened, hasLength(1));
      // Off again while watching: the video ends.
      hub.change(const DevicePermissions(live: false));
      await Future<void>.delayed(Duration.zero);
      expect(c.state.view, isNull);
      expect(c.state.failure?.code, LiveCubit.liveOffCode);
    });

    test('with history off: History asks for nothing', () async {
      final hub = _LimitedHub(const DevicePermissions(history: false));
      final c = HistoryCubit(hub);
      addTearDown(c.close);
      await c.start();
      expect(c.state.status, HistoryStatus.failed);
      expect(c.state.failure?.code, HistoryCubit.historyOffCode);
      expect(c.state.items, isEmpty);
      hub.change(DevicePermissions.full);
      await Future<void>.delayed(const Duration(milliseconds: 50));
      expect(c.state.status, HistoryStatus.ready);
      expect(c.state.items, isNotEmpty);
    });

    test('the demo hub refuses like the hub', () async {
      final hub = FakeHubRepository(
        clock: testClock,
        bundle: DiskBundle(),
        role: HubRole.viewer,
        permissions: const DevicePermissions(live: false),
      );
      expect(
        (await hub.snapshot(DemoHub.doorId)).failureOrNull?.code,
        'live_off',
      );
      expect((await hub.events()).isOk, isTrue);
      final noHistory = FakeHubRepository(
        clock: testClock,
        bundle: DiskBundle(),
        role: HubRole.viewer,
        permissions: const DevicePermissions(history: false),
      );
      expect((await noHistory.clips()).failureOrNull?.code, 'history_off');
      expect((await noHistory.events()).failureOrNull?.code, 'history_off');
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

    testWidgets("change a member's cameras and live view, then revoke", (
      tester,
    ) async {
      tall(tester);
      final hub = fakeHub();
      final c = PersonCubit(hub, _sam, clock: testClock);
      addTearDown(c.close);
      // Over a home page, so removing them can go back.
      final router = GoRouter(
        initialLocation: '/person',
        routes: [
          GoRoute(
            path: '/',
            builder: (_, _) => const Scaffold(body: Text('home')),
            routes: [
              GoRoute(
                path: 'person',
                builder: (_, _) =>
                    BlocProvider.value(value: c, child: const PersonView()),
              ),
            ],
          ),
        ],
      );
      addTearDown(router.dispose);
      await tester.pumpWidget(themedRouterApp(router));
      await c.load();
      await _frames(tester);
      expect(find.byKey(const Key('person.lastSeen')), findsOneWidget);
      expect(find.byKey(const Key('person.paired')), findsOneWidget);
      expect(find.byKey(const Key('person.watching')), findsNothing);
      expect(find.text('Can see'), findsOneWidget);
      // A viewer of some cameras, without live view.
      await tester.tap(find.byKey(const Key('access.role.viewer')));
      await _frames(tester);
      await tester.tap(find.byKey(const Key('access.all')));
      await _frames(tester);
      await tester.tap(
        find.byKey(const Key('access.camera.${DemoHub.yardId}')),
      );
      // Each tap edits the draft the screen last built: let it rebuild.
      await tester.pump();
      await tester.tap(find.byKey(const Key('access.live')));
      await _frames(tester);
      expect(find.byKey(const Key('access.permissionsNote')), findsOneWidget);
      // History can't go off too: one stays on.
      final history = tester.widget<Switch>(
        find.descendant(
          of: find.byKey(const Key('access.history')),
          matching: find.byType(Switch),
        ),
      );
      expect(history.onChanged, isNull);
      expect(c.state.draft!.role, HubRole.viewer);
      expect(c.state.draft!.permissions, const DevicePermissions(live: false));
      expect(c.canSave, isTrue);
      await tester.ensureVisible(find.byKey(const Key('person.save')));
      await tester.pump();
      await tester.tap(find.byKey(const Key('person.save')));
      await _frames(tester);
      final patch = hub.devicePatches.single.$2;
      expect(patch.role, HubRole.viewer);
      expect(patch.scope, const Scope(all: false, cameras: [DemoHub.yardId]));
      expect(patch.permissions, const DevicePermissions(live: false));
      expect(find.text('Access saved'), findsOneWidget);

      // Revoke: confirmed, and gone.
      await tester.tap(find.byKey(const Key('person.remove')));
      await _frames(tester);
      await tester.tap(find.byKey(const Key('person.confirmRemove')));
      await _frames(tester);
      expect(
        (await hub.devices()).valueOrNull!.map((d) => d.id),
        isNot(contains(_sam)),
      );
      expect(find.text('home'), findsOneWidget, reason: 'back from them');
    });

    testWidgets('the dog walker: watching now, live only', (tester) async {
      tall(tester);
      final c = PersonCubit(fakeHub(), _walker, clock: testClock);
      addTearDown(c.close);
      await tester.pumpWidget(
        themedApp(BlocProvider.value(value: c, child: const PersonView())),
      );
      await c.load();
      await _frames(tester);
      expect(
        find.descendant(
          of: find.byKey(const Key('person.watching')),
          matching: find.text('Backyard'),
        ),
        findsOneWidget,
      );
      expect(find.byKey(const Key('access.lasts')), findsOneWidget);
    });

    testWidgets('invite a guest for a week, history only', (tester) async {
      tall(tester);
      final hub = fakeHub();
      final c = InviteCubit(hub, clock: testClock);
      addTearDown(c.close);
      await tester.pumpWidget(
        themedApp(BlocProvider.value(value: c, child: const InviteView())),
      );
      await c.load();
      await _frames(tester);
      await tester.tap(find.byKey(const Key('access.role.guest')));
      await _frames(tester);
      expect(find.text('24 hours'), findsOneWidget);
      await tester.tap(find.byKey(const Key('access.lasts.week')));
      await _frames(tester);
      // What they can see is behind "Choose cameras" (finding 27).
      expect(find.byKey(const Key('access.live')), findsNothing);
      await tester.tap(find.byKey(const Key('access.chooseCameras')));
      await _frames(tester);
      await tester.tap(find.byKey(const Key('access.live')));
      await _frames(tester);
      await tester.tap(find.byKey(const Key('invite.camerasDone')));
      await _frames(tester);
      await tester.tap(find.byKey(const Key('invite.create')));
      await _frames(tester);
      final sent = hub.inviteRequests.single;
      expect(sent.guest!.until, testNow.add(const Duration(days: 7)));
      expect(sent.permissions, const DevicePermissions(live: false));
      expect(find.text('Scan it, or send the link'), findsOneWidget);
    });

    testWidgets('live view off says so, without Retry', (tester) async {
      final hub = _LimitedHub(const DevicePermissions(live: false));
      await tester.pumpWidget(
        themedApp(
          BlocProvider(
            create: (_) {
              final c = LiveCubit(
                hub: hub,
                engine: FakeLiveEngine(),
                sharer: RecordingSharer(),
                clock: testClock,
                cameraId: DemoHub.doorId,
                camera: DemoHub.cameras(testNow)
                    .firstWhere((x) => x.id == DemoHub.doorId),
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
      expect(find.byKey(const Key('live.liveOff')), findsOneWidget);
      expect(find.byKey(const Key('live.retry')), findsNothing);
    });

    testWidgets('history off: one quiet empty state', (tester) async {
      tester.view
        ..physicalSize = const Size(1170, 2532)
        ..devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      FakeVideoPlatform.install();
      final hub = _LimitedHub(const DevicePermissions(history: false));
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
      expect(find.byKey(const Key('history.off')), findsOneWidget);
      expect(find.text('History is off'), findsOneWidget);
    });
  });
}
