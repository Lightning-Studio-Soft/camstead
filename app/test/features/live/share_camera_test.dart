import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/features/hub_setup/hub_setup_paths.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:camstead/features/sharing/presentation/cubit/invite_cubit.dart';
import 'package:camstead/features/sharing/sharing_routes.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/camera_settings_fixtures.dart';
import '../../helpers/fake_live.dart';
import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

/// Records the invites sent.
class _SpyHub extends FakeHubRepository {
  _SpyHub() : super(clock: testClock, bundle: DiskBundle());

  final invites = <InviteRequest>[];

  @override
  Future<Result<PairingCode>> createInvite(InviteRequest request) {
    invites.add(request);
    return super.createInvite(request);
  }
}

Future<void> _frames(WidgetTester t, [int n = 10]) async {
  for (var i = 0; i < n; i++) {
    await t.pump(const Duration(milliseconds: 100));
  }
}

/// "Should also be able to share camera no?" (2026-12-05): the
/// camera page's Share row opens the invite at that camera alone, for those
/// who may invite (ADR 0009, 0042); in Phone only it says a hub is needed.
void main() {
  late _SpyHub spy;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
    spy = _SpyHub();
    // The invite screen's cubit, on the spy (the route's camera passed on).
    GetIt.I.registerFactoryParam<InviteCubit, HubRepository, String?>(
      (_, cameraId) => InviteCubit(spy, clock: testClock, cameraId: cameraId),
    );
  });
  tearDown(GetIt.I.reset);

  void tall(WidgetTester tester) {
    tester.view.physicalSize = const Size(390, 2400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
  }

  Future<void> open(WidgetTester tester, FakeHubRepository hub) async {
    final router = GoRouter(
      navigatorKey: rootNavigatorKey,
      routes: [
        GoRoute(
          path: '/',
          builder: (_, _) => BlocProvider(
            create: (_) => _started(
              LiveCubit(
                hub: hub,
                engine: FakeLiveEngine(),
                sharer: RecordingSharer(),
                clock: testClock,
                cameraId: DemoHub.livingId,
                camera: DemoHub.cameras(testNow)
                    .firstWhere((c) => c.id == DemoHub.livingId),
              ),
            ),
            child: CameraView(hub: hub),
          ),
        ),
        GoRoute(
          path: HubSetupPaths.root,
          builder: (_, _) => const Scaffold(body: Text('hub setup')),
        ),
        ...sharingRoutes(),
      ],
    );
    addTearDown(router.dispose);
    await tester.pumpWidget(themedRouterApp(router));
    await _frames(tester, 20);
  }

  Future<void> close(WidgetTester tester) async {
    await tester.pumpWidget(const SizedBox());
    await _frames(tester, 60);
  }

  final share = find.byKey(const Key('live.share'));

  testWidgets('an owner shares this camera with a viewer', (tester) async {
    tall(tester);
    await GetIt.I<HubSessions>().startDemo();
    await open(tester, fakeHub());
    expect(share, findsOneWidget);
    expect(find.text('Invite someone to this camera'), findsOneWidget);

    await tester.ensureVisible(share);
    await tester.tap(share);
    await _frames(tester, 20);
    // The invite, at this camera alone: Create link is ready at once.
    expect(find.byKey(const Key('invite.create')), findsOneWidget);
    expect(
      find.descendant(
        of: find.byKey(const Key('access.chooseCameras')),
        matching: find.text('Living Room'),
      ),
      findsOneWidget,
    );
    await tester.tap(find.byKey(const Key('invite.create')));
    await _frames(tester, 20);

    final sent = spy.invites.single;
    expect(sent.role, HubRole.viewer);
    expect(sent.scope, const Scope(all: false, cameras: [DemoHub.livingId]));
    await close(tester);
  });

  testWidgets('an admin may share it too', (tester) async {
    tall(tester);
    await open(tester, fakeHub(role: HubRole.admin));
    expect(share, findsOneWidget);
    await close(tester);
  });

  for (final role in [HubRole.member, HubRole.viewer, HubRole.guest]) {
    testWidgets('a ${role.name} sees no Share', (tester) async {
      tall(tester);
      await open(tester, fakeHub(role: role));
      expect(share, findsNothing);
      await close(tester);
    });
  }

  testWidgets('Phone only: needs a hub, and opens Set up a hub', (
    tester,
  ) async {
    tall(tester);
    await registerPhoneOnly();
    await open(tester, fakeHub());
    expect(share, findsOneWidget);
    expect(
      find.descendant(of: share, matching: find.text('Needs a hub at home')),
      findsOneWidget,
    );
    await tester.ensureVisible(share);
    await tester.tap(share);
    await _frames(tester, 20);
    expect(find.text('hub setup'), findsOneWidget);
    expect(spy.invites, isEmpty);
    await close(tester);
  });
}

LiveCubit _started(LiveCubit c) {
  unawaited(c.start());
  return c;
}
