import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/cameras/data/camera_cache.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_passwords_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/cameras_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/cameras_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import '../../helpers/golden_support.dart';
import '../../helpers/themed.dart';

Future<void> frames(WidgetTester t, [int n = 10]) async {
  for (var i = 0; i < n; i++) {
    await t.pump(const Duration(milliseconds: 100));
  }
}

/// A demo hub that keeps what each password given again was.
class _AskedHub extends FakeHubRepository {
  _AskedHub(this.asked) : super(clock: testClock, bundle: DiskBundle());
  final List<(String, String?)> asked;

  @override
  Future<Result<Camera>> setCameraPassword(
    String id,
    String password, {
    String? cloudPassword,
    String? makerCode,
    OAuthSignIn? oauth,
    MakerApiKey? makerKey,
  }) {
    asked.add((password, cloudPassword));
    return super.setCameraPassword(
      id,
      password,
      cloudPassword: cloudPassword,
      makerCode: makerCode,
      oauth: oauth,
      makerKey: makerKey,
    );
  }
}

/// The demo hub with two cameras whose passwords it lost (ADR 0044).
FakeHubRepository _lost({HubRole role = HubRole.owner}) =>
    fakeHub(role: role)..losePasswords([DemoHub.doorId, DemoHub.yardId]);

void main() {
  group('CameraPasswordsCubit', () {
    late FakeHubRepository hub;
    late List<Camera> lost;
    setUp(() async {
      hub = _lost();
      lost = (await hub.cameras()).valueOrNull!
          .where((c) => c.needsPassword)
          .toList();
    });

    test('one idle line a camera, as the list was', () {
      final c = CameraPasswordsCubit(hub: hub, cameras: lost);
      expect(c.state.rows.map((r) => r.camera.id), [
        DemoHub.doorId,
        DemoHub.yardId,
      ]);
      expect(
        c.state.rows.every((r) => r.status == PasswordRowStatus.idle),
        isTrue,
      );
      expect(c.state.allSaved, isFalse);
    });

    blocTest<CameraPasswordsCubit, CameraPasswordsState>(
      'a password the camera refuses fails its line only, and can be tried again',
      build: () => CameraPasswordsCubit(hub: hub, cameras: lost),
      act: (c) async {
        await c.save(DemoHub.doorId, 'wrong');
        await c.save(DemoHub.doorId, 'right-one');
      },
      verify: (c) {
        final door = c.state.rows.first;
        expect(door.status, PasswordRowStatus.saved);
        expect(door.camera.needsPassword, isFalse);
        expect(door.camera.status, CameraStatus.online);
        expect(c.state.rows.last.status, PasswordRowStatus.idle);
      },
      expect: () => [
        isA<CameraPasswordsState>().having(
          (s) => s.rows.first.status,
          'saving',
          PasswordRowStatus.saving,
        ),
        isA<CameraPasswordsState>()
            .having(
              (s) => s.rows.first.status,
              'failed',
              PasswordRowStatus.failed,
            )
            .having(
              (s) => s.rows.first.failure?.kind,
              'kind',
              FailureKind.cameraAuthFailed,
            ),
        isA<CameraPasswordsState>().having(
          (s) => s.rows.first.status,
          'saving again',
          PasswordRowStatus.saving,
        ),
        isA<CameraPasswordsState>().having(
          (s) => s.rows.first.status,
          'saved',
          PasswordRowStatus.saved,
        ),
      ],
    );

    blocTest<CameraPasswordsCubit, CameraPasswordsState>(
      'an empty password, an unknown camera and a saved line do nothing',
      build: () => CameraPasswordsCubit(hub: hub, cameras: lost),
      act: (c) async {
        await c.save(DemoHub.doorId, '');
        await c.save('nope', 'pw');
        await c.save(DemoHub.yardId, 'pw');
        await c.save(DemoHub.yardId, 'pw-again');
      },
      expect: () => [
        isA<CameraPasswordsState>(), // yard: saving
        isA<CameraPasswordsState>().having(
          (s) => s.rows.last.status,
          'saved',
          PasswordRowStatus.saved,
        ),
      ],
    );

    test('all saved once every line is', () async {
      final c = CameraPasswordsCubit(hub: hub, cameras: lost);
      await c.save(DemoHub.doorId, 'a');
      await c.save(DemoHub.yardId, 'b');
      expect(c.state.allSaved, isTrue);
      final back = (await hub.cameras()).valueOrNull!;
      expect(back.where((x) => x.wantsPassword), isEmpty);
    });

    test(
      "a Tapo camera's line gives the TP-Link password (ADR 0059)",
      () async {
        final asked = <(String, String?)>[];
        final recording = _AskedHub(asked)..losePasswords([DemoHub.doorId]);
        final door = (await recording.camera(DemoHub.doorId)).valueOrNull!;
        final tapo = Camera(
          id: door.id,
          name: door.name,
          brand: 'tapo',
          host: door.host,
          status: CameraStatus.authFailed,
          capabilities: door.capabilities,
        );
        expect(tapo.takesCloudPassword, isTrue);
        final c = CameraPasswordsCubit(hub: recording, cameras: [tapo]);
        addTearDown(c.close);
        await c.save(tapo.id, 'tp-link-pw');
        expect(asked, [('', 'tp-link-pw')], reason: 'its Camera Account stays');
        expect(c.state.allSaved, isTrue);
      },
    );
  });

  group('CamerasCubit', () {
    test('owners and admins are asked; viewers never', () async {
      for (final (role, asked) in [
        (HubRole.owner, 2),
        (HubRole.admin, 2),
        (HubRole.member, 0),
        (HubRole.viewer, 0),
      ]) {
        final c = CamerasCubit(
          hub: _lost(role: role),
          cache: MemoryCameraCache(),
          clock: testClock,
        );
        await c.refresh();
        expect(c.wantPasswords, hasLength(asked), reason: '$role');
        await c.close();
      }
    });

    test('a camera whose password changed is asked for too', () async {
      final c = CamerasCubit(
        hub: fakeHub(),
        cache: MemoryCameraCache(),
        clock: testClock,
      );
      await c.refresh();
      expect(c.wantPasswords, isEmpty);
      final cam = c.state.cameras.first;
      expect(
        cam.copyWith(status: CameraStatus.authFailed).wantsPassword,
        isTrue,
      );
      expect(cam.copyWith(needsPassword: true).wantsPassword, isTrue);
      await c.close();
    });
  });

  group('the cameras', () {
    late ThemeCubit theme;
    setUpAll(() async {
      SharedPreferences.setMockInitialValues({});
      final prefs = await LocalPrefs.open();
      await registerScreenDeps(prefs: prefs);
      theme = await themeCubit(prefs);
    });
    tearDownAll(GetIt.I.reset);

    testWidgets('ask for the lost passwords, one line a camera', (
      tester,
    ) async {
      tester.view
        ..physicalSize = const Size(1170, 2532)
        ..devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      final hub = _lost();
      final cubit = CamerasCubit(
        hub: hub,
        cache: MemoryCameraCache(),
        clock: testClock,
      );
      addTearDown(cubit.close);
      await tester.pumpWidget(
        themedApp(
          const CamerasView(),
          providers: [
            BlocProvider<ThemeCubit>.value(value: theme),
            BlocProvider<CamerasCubit>.value(value: cubit),
          ],
        ),
      );
      await cubit.refresh();
      await frames(tester);
      expect(find.byKey(const Key('cameras.passwordsNeeded')), findsOneWidget);
      expect(find.text('Passwords needed'), findsOneWidget);

      await tester.tap(find.byKey(const Key('cameras.passwordsNeeded')));
      await frames(tester);
      expect(find.text('Camera passwords'), findsOneWidget);
      final door = find.byKey(const Key('passwords.field.${DemoHub.doorId}'));
      expect(door, findsOneWidget);
      expect(
        find.byKey(const Key('passwords.field.${DemoHub.yardId}')),
        findsOneWidget,
      );
      expect(
        find.byKey(const Key('passwords.field.${DemoHub.livingId}')),
        findsNothing,
      );

      // Wrong: said on its line, nothing else changes.
      await tester.enterText(door, 'wrong');
      await tester.tap(
        find.byKey(const Key('passwords.save.${DemoHub.doorId}')),
      );
      await frames(tester);
      expect(find.text('Wrong camera password'), findsOneWidget);

      await tester.enterText(door, 'front-door-pw');
      await tester.tap(
        find.byKey(const Key('passwords.save.${DemoHub.doorId}')),
      );
      await frames(tester);
      expect(
        find.byKey(const Key('passwords.saved.${DemoHub.doorId}')),
        findsOneWidget,
      );
      // The keyboard's done key saves too.
      await tester.enterText(
        find.byKey(const Key('passwords.field.${DemoHub.yardId}')),
        'backyard-pw',
      );
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await frames(tester);
      expect(
        find.byKey(const Key('passwords.saved.${DemoHub.yardId}')),
        findsOneWidget,
      );

      await tester.tap(find.byKey(const Key('passwords.done')));
      await frames(tester, 12);
      expect(find.text('Camera passwords'), findsNothing);
      expect(find.byKey(const Key('cameras.passwordsNeeded')), findsNothing);
    });

    testWidgets('viewers see no banner', (tester) async {
      final cubit = CamerasCubit(
        hub: _lost(role: HubRole.viewer),
        cache: MemoryCameraCache(),
        clock: testClock,
      );
      addTearDown(cubit.close);
      await tester.pumpWidget(
        themedApp(
          const CamerasView(),
          providers: [
            BlocProvider<ThemeCubit>.value(value: theme),
            BlocProvider<CamerasCubit>.value(value: cubit),
          ],
        ),
      );
      await cubit.refresh();
      await frames(tester);
      expect(find.byKey(const Key('cameras.passwordsNeeded')), findsNothing);
    });
  });
}
