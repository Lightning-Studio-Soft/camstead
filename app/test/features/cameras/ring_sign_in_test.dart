import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/theme/builtin_palettes.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_settings_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/cloud_sign_in_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:camstead/features/cameras/presentation/screens/camera_settings_screen.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_picture.dart';
import 'package:camstead/l10n/app_localizations_en.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

/// A demo hub that keeps what it was asked to add.
class _Recording extends FakeHubRepository {
  _Recording() : super(clock: testClock, bundle: DiskBundle());
  final requests = <AddCameraRequest>[];
  final passwords = <(String, String?)>[];

  @override
  Future<Result<Camera>> addCamera(AddCameraRequest request) {
    requests.add(request);
    return super.addCamera(request);
  }

  @override
  Future<Result<Camera>> setCameraPassword(
    String id,
    String password, {
    String? cloudPassword,
    String? makerCode,
    OAuthSignIn? oauth,
    MakerApiKey? makerKey,
  }) {
    passwords.add((password, makerCode));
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

/// [_Recording], with the hub unable to reach the camera.
class _Offline extends _Recording {
  @override
  Future<Result<Camera>> addCamera(AddCameraRequest request) async {
    requests.add(request);
    return const Err(
      AppFailure(FailureKind.cameraOffline, code: 'camera_offline'),
    );
  }
}

/// Ring through its cloud (ADR 0061): signing in from Add camera (email,
/// password, then Ring's code), the account's cameras as channels, the
/// settings switch, and signing in again after Ring revoked it.
void main() {
  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
  });
  tearDown(GetIt.I.reset);

  Future<AddCameraCubit> atRing(_Recording hub) async {
    final c = AddCameraCubit(hub);
    await c.discover();
    await c.other();
    c.chooseBrand(c.state.catalog!.names.firstWhere((n) => n.name == 'Ring'));
    return c;
  }

  group('Add camera, Ring', () {
    test('the Ring preset asks to sign in, not for an address', () async {
      final c = await atRing(_Recording());
      addTearDown(c.close);
      expect(c.state.step, AddStep.signIn);
      expect(c.state.preset!.signIn, isTrue);
      expect(c.state.cloudMaker, 'ring');
    });

    test('sign in, the code Ring texted, then the account to choose from, '
        'each camera added with its channel and no code', () async {
      final hub = _Recording();
      final c = await atRing(hub);
      addTearDown(c.close);
      await c.submitSignIn(email: ' owner@example.com ', password: 'pw-1');
      expect(c.state.step, AddStep.code);
      expect(c.state.codeSentTo, '***00');
      expect(hub.requests.single.toJson(), {
        'host': '',
        'username': 'owner@example.com',
        'password': 'pw-1',
        'preset': 'ring',
      });
      await c.submitCode(' 123456 ');
      expect(hub.requests.last.makerCode, '123456');
      expect(c.state.step, AddStep.channels);
      expect(c.state.device!.kind, DeviceKind.account);
      expect(c.state.device!.name, 'Ring');
      expect(c.state.selected, {0, 1});
      // Nothing secret in the state.
      expect(c.state.toString(), isNot(contains('pw-1')));
      await c.addChannels();
      expect(c.state.step, AddStep.done);
      expect(c.state.added.map((a) => a.cloudVideo), [
        CloudVideo.ask,
        CloudVideo.ask,
      ]);
      final channels = hub.requests.skip(2).map((r) => r.toJson()).toList();
      expect(channels, [
        {
          'host': '',
          'username': 'owner@example.com',
          'password': 'pw-1',
          'brand': 'ring',
          'channel': 0,
        },
        {
          'host': '',
          'username': 'owner@example.com',
          'password': 'pw-1',
          'brand': 'ring',
          'channel': 1,
        },
      ]);
    });

    test('a code Ring refuses stays on the code step, saying so', () async {
      final c = await atRing(_Recording());
      addTearDown(c.close);
      await c.submitSignIn(email: 'owner@example.com', password: 'pw-1');
      await c.submitCode('000000');
      expect(c.state.step, AddStep.code);
      expect(c.state.failure?.code, 'maker_code_wrong');
      await c.submitCode('424242');
      expect(c.state.step, AddStep.channels);
    });

    test('a wrong password stays on the sign-in, saying so', () async {
      final hub = _Recording();
      final c = await atRing(hub);
      addTearDown(c.close);
      await c.submitSignIn(email: 'owner@example.com', password: 'wrong');
      expect(c.state.step, AddStep.signIn);
      expect(c.state.failure?.code, 'camera_auth_failed');
    });

    test('an empty email or password asks nothing of the hub', () async {
      final hub = _Recording();
      final c = await atRing(hub);
      addTearDown(c.close);
      await c.submitSignIn(email: ' ', password: 'pw');
      expect(c.state.failure, AddCameraCubit.noEmail);
      await c.submitSignIn(email: 'owner@example.com', password: '');
      expect(c.state.failure, AddCameraCubit.noPassword);
      expect(hub.requests, isEmpty);
    });

    test('Back: code to sign-in, sign-in to the brands', () async {
      final c = await atRing(_Recording());
      addTearDown(c.close);
      await c.submitSignIn(email: 'owner@example.com', password: 'pw-1');
      c.back();
      expect(c.state.step, AddStep.signIn);
      c.back();
      expect(c.state.step, AddStep.brands);
    });
  });

  group('Camera settings, Ring', () {
    test('the switch turns video through Ring on and off', () async {
      final hub = fakeHub()..addRingCamera();
      final c = CameraSettingsCubit(hub, DemoHub.ringDoorId);
      addTearDown(c.close);
      await c.load();
      expect(c.state.camera!.cloudVideo, CloudVideo.ask);
      expect(await c.setCloudVideo(on: true), isNull);
      expect(c.state.camera!.cloudVideo, CloudVideo.on);
      expect(await c.setCloudVideo(on: false), isNull);
      expect(c.state.camera!.cloudVideo, CloudVideo.off);
      expect(hub.cloudVideoRequests, [
        (DemoHub.ringDoorId, true),
        (DemoHub.ringDoorId, false),
      ]);
    });

    test('a refused switch comes back', () async {
      final hub = fakeHub(role: HubRole.member)..addRingCamera();
      final c = CameraSettingsCubit(hub, DemoHub.ringDoorId);
      addTearDown(c.close);
      await c.load();
      final failure = await c.setCloudVideo(on: true);
      expect(failure?.kind, FailureKind.forbidden);
      expect(c.state.camera!.cloudVideo, CloudVideo.ask);
      expect(c.state.cloudBusy, isFalse);
    });

    testWidgets('owners see the switch with its one line; members do not', (
      tester,
    ) async {
      for (final role in [HubRole.owner, HubRole.member]) {
        final hub = fakeHub(role: role)..addRingCamera();
        final cubit = CameraSettingsCubit(hub, DemoHub.ringDoorId);
        await cubit.load();
        await tester.pumpWidget(
          themedApp(
            KeyedSubtree(
              key: ValueKey(role),
              child: BlocProvider.value(
                value: cubit,
                child: const CameraSettingsView(),
              ),
            ),
          ),
        );
        await tester.pumpAndSettle();
        final row = find.byKey(const Key('cameraSettings.cloudVideo'));
        if (role == HubRole.owner) {
          expect(row, findsOneWidget);
          expect(find.text('Video through Ring'), findsOneWidget);
          expect(
            find.text("Live video goes through Ring's servers"),
            findsOneWidget,
          );
          // Below the camera's picture at the top of the page.
          await tester.ensureVisible(row);
          await tester.pumpAndSettle();
          await tester.tap(row);
          await tester.pumpAndSettle();
          expect(hub.cloudVideoRequests, [(DemoHub.ringDoorId, true)]);
        } else {
          expect(row, findsNothing);
        }
        await cubit.close();
      }
    });
  });

  group('Ring revoked the sign-in', () {
    test('the camera says to sign in to Ring again', () async {
      final hub = fakeHub()
        ..addRingCamera(cloudVideo: CloudVideo.on)
        ..revokeRing();
      final camera = (await hub.camera(DemoHub.ringDoorId)).valueOrNull!;
      expect(camera.status, CameraStatus.authFailed);
      expect(
        authFailedLabel(AppLocalizationsEn(), camera),
        'Sign in to Ring again',
      );
    });

    test('password, then the code, and the camera is back', () async {
      final hub = _Recording()
        ..addRingCamera(cloudVideo: CloudVideo.on)
        ..revokeRing();
      final c = CloudSignInCubit(hub: hub, cameraId: DemoHub.ringDoorId);
      addTearDown(c.close);
      await c.submitPassword('');
      expect(c.state.failure, CloudSignInCubit.noPassword);
      await c.submitPassword('pw-2');
      expect(c.state.step, CloudSignInStep.code);
      expect(c.state.sentTo, '***00');
      await c.submitCode('000000');
      expect(c.state.step, CloudSignInStep.code);
      expect(c.state.failure?.code, 'maker_code_wrong');
      await c.submitCode('135790');
      expect(c.state.step, CloudSignInStep.done);
      expect(c.state.camera!.status, CameraStatus.online);
      expect(hub.passwords, [
        ('pw-2', null),
        ('pw-2', '000000'),
        ('pw-2', '135790'),
      ]);
      expect(c.state.toString(), isNot(contains('pw-2')));
    });

    test('a wrong password stays on the password', () async {
      final hub = fakeHub()
        ..addRingCamera()
        ..revokeRing();
      final c = CloudSignInCubit(hub: hub, cameraId: DemoHub.ringDoorId);
      addTearDown(c.close);
      await c.submitPassword('wrong');
      expect(c.state.step, CloudSignInStep.password);
      expect(c.state.failure?.code, 'camera_auth_failed');
    });

    testWidgets('the settings offer to sign in again', (tester) async {
      final hub = fakeHub()
        ..addRingCamera(cloudVideo: CloudVideo.on)
        ..revokeRing();
      final cubit = CameraSettingsCubit(hub, DemoHub.ringDoorId);
      addTearDown(cubit.close);
      await cubit.load();
      await tester.pumpWidget(
        themedApp(
          spec: BuiltinPalettes.lagoon,
          BlocProvider.value(value: cubit, child: const CameraSettingsView()),
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('cameraSettings.cloudSignIn')));
      await tester.pumpAndSettle();
      await tester.enterText(find.byKey(const Key('signIn.password')), 'pw');
      await tester.tap(find.byKey(const Key('signIn.submit')));
      await tester.pumpAndSettle();
      expect(find.text('Ring sent a code to ***00'), findsOneWidget);
      await tester.enterText(find.byKey(const Key('signIn.code')), '123456');
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('signIn.codeSubmit')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('cameraSettings.cloudSignIn')), findsNothing);
      // The toast goes by itself.
      await tester.pump(const Duration(seconds: 5));
      await tester.pumpAndSettle();
    });
  });

  testWidgets('the add screen shows the sign-in, then the code step', (
    tester,
  ) async {
    final hub = _Recording();
    final cubit = await atRing(hub);
    await tester.pumpWidget(
      themedApp(BlocProvider.value(value: cubit, child: const AddCameraView())),
    );
    await tester.pumpAndSettle();
    expect(find.text('Sign in to Ring'), findsOneWidget);
    await tester.enterText(
      find.byKey(const Key('add.signInEmail')),
      'owner@example.com',
    );
    await tester.enterText(find.byKey(const Key('add.signInPassword')), 'pw');
    await tester.tap(find.byKey(const Key('add.signInSubmit')));
    await tester.pumpAndSettle();
    expect(find.text("Enter Ring's code"), findsOneWidget);
    expect(find.text('Ring sent a code to ***00'), findsOneWidget);
    // Verify waits for a code.
    final verify = tester.widget<Widget>(
      find.byKey(const Key('add.codeSubmit')),
    );
    expect(verify, isNotNull);
    await tester.enterText(find.byKey(const Key('add.code')), '12ab34');
    await tester.pumpAndSettle();
    expect(
      tester
          .widget<TextField>(find.byKey(const Key('add.code')))
          .controller!
          .text,
      '1234',
      reason: 'digits only',
    );
    await tester.enterText(find.byKey(const Key('add.code')), '000000');
    await tester.tap(find.byKey(const Key('add.codeSubmit')));
    await tester.pumpAndSettle();
    expect(find.text("That code didn't work"), findsOneWidget);
    await tester.enterText(find.byKey(const Key('add.code')), '123456');
    await tester.tap(find.byKey(const Key('add.codeSubmit')));
    await tester.pumpAndSettle();
    expect(find.text('Front Porch'), findsOneWidget);
    expect(find.text('Driveway'), findsOneWidget);
    await cubit.close();
  });

  // The add-camera forms' one rule (2026-12-05), on the maker sign-in:
  // what was typed stays after a failure, the password only when the maker
  // didn't refuse the login.
  Future<void> signIn(
    WidgetTester tester,
    AddCameraCubit cubit,
    String pw,
  ) async {
    await tester.pumpWidget(
      themedApp(BlocProvider.value(value: cubit, child: const AddCameraView())),
    );
    await tester.pumpAndSettle();
    await tester.enterText(
      find.byKey(const Key('add.signInEmail')),
      'owner@example.com',
    );
    await tester.enterText(find.byKey(const Key('add.signInPassword')), pw);
    await tester.tap(find.byKey(const Key('add.signInSubmit')));
    await tester.pumpAndSettle();
  }

  String field(WidgetTester tester, String key) =>
      tester.widget<TextField>(find.byKey(Key(key))).controller!.text;

  testWidgets('Ring refusing the login keeps the email, not the password', (
    tester,
  ) async {
    final cubit = await atRing(_Recording());
    await signIn(tester, cubit, 'wrong');
    expect(cubit.state.step, AddStep.signIn);
    expect(cubit.state.failure?.code, 'camera_auth_failed');
    expect(field(tester, 'add.signInEmail'), 'owner@example.com');
    expect(field(tester, 'add.signInPassword'), '');
    await cubit.close();
  });

  testWidgets('any other failure keeps the password too', (tester) async {
    final cubit = await atRing(_Offline());
    await signIn(tester, cubit, 'pw-1');
    expect(cubit.state.step, AddStep.signIn);
    expect(cubit.state.failure?.code, 'camera_offline');
    expect(field(tester, 'add.signInEmail'), 'owner@example.com');
    expect(field(tester, 'add.signInPassword'), 'pw-1');
    await cubit.close();
  });
}
