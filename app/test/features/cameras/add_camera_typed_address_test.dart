import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

/// "Or type its address" (v1 Linux QA, 2026-12-04): a typed port reaches
/// the hub, and a failed try keeps what was typed.
void main() {
  group('a typed address', () {
    for (final (typed, host) in [
      ('192.168.1.50', '192.168.1.50'),
      (' 192.168.1.50:2020 ', '192.168.1.50:2020'),
      ('127.0.0.1:18465', '127.0.0.1:18465'),
      ('cam.local', 'cam.local'),
      ('[fe80::1]:8000', '[fe80::1]:8000'),
      ('fe80::1', 'fe80::1'),
    ]) {
      test('"$typed" asks the hub for $host', () async {
        final cubit = AddCameraCubit(fakeHub());
        expect(cubit.manual(typed), isTrue);
        expect(cubit.state.host, host);
        expect(cubit.state.step, AddStep.credentials);
        await cubit.close();
      });
    }
  });

  group('the password step after a failed try', () {
    late AddCameraCubit cubit;
    setUp(() async {
      SharedPreferences.setMockInitialValues({});
      await registerScreenDeps(prefs: await LocalPrefs.open());
      cubit = AddCameraCubit(fakeHub());
      // Done searching the network: no spinner left to settle.
      await cubit.discover();
    });
    tearDown(() async {
      await cubit.close();
      await GetIt.I.reset();
    });

    // One rule on every add-camera form (2026-12-05): everything stays; the
    // password only when the camera didn't refuse it.
    for (final (why, offline, password, kept) in [
      ('a refused login: all but the password', false, 'wrong', ''),
      ('offline: the password too', true, 'secret', 'secret'),
    ]) {
      testWidgets(why, (tester) async {
        if (offline) {
          await cubit.close();
          cubit = AddCameraCubit(_Offline());
          await cubit.discover();
        }
        final router = GoRouter(
          initialLocation: '/add-camera',
          routes: [
            GoRoute(
              path: '/add-camera',
              builder: (_, _) => BlocProvider.value(
                value: cubit,
                child: const AddCameraView(),
              ),
            ),
          ],
        );
        await tester.pumpWidget(themedRouterApp(router));
        await tester.pumpAndSettle();
        cubit.manual('192.168.1.77:8000');
        await tester.pumpAndSettle();
        await tester.enterText(find.byKey(const Key('add.username')), 'viewer');
        await tester.enterText(find.byKey(const Key('add.password')), password);
        await tester.enterText(find.byKey(const Key('add.name')), 'Porch');
        await cubit.submit(
          username: 'viewer',
          password: password,
          name: 'Porch',
        );
        await tester.pumpAndSettle();
        expect(cubit.state.step, AddStep.credentials);
        expect(cubit.state.failure, isNotNull);

        String text(String key) => tester
            .widget<TextField>(
              find.descendant(
                of: find.byKey(Key(key)),
                matching: find.byType(TextField),
                matchRoot: true,
              ),
            )
            .controller!
            .text;
        expect(text('add.username'), 'viewer');
        expect(text('add.password'), kept);
        expect(text('add.name'), 'Porch');
        expect(find.textContaining('192.168.1.77:8000'), findsOneWidget);
      });
    }
  });
}

/// A hub that can't reach the camera it's asked to add.
class _Offline extends FakeHubRepository {
  _Offline() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<Camera>> addCamera(AddCameraRequest request) async =>
      const Err(AppFailure(FailureKind.cameraOffline, code: 'camera_offline'));
}
