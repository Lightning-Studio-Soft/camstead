import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_ivideon.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/cloud_sign_in_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:camstead/features/cameras/presentation/widgets/cloud_sign_in.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

/// A demo hub that keeps what it was asked.
class _Recording extends FakeHubRepository {
  _Recording() : super(clock: testClock, bundle: DiskBundle());
  final requests = <AddCameraRequest>[];

  @override
  Future<Result<Camera>> addCamera(AddCameraRequest request) {
    requests.add(request);
    return super.addCamera(request);
  }
}

/// Ivideon through its cloud (ADR 0101): the account's email and password,
/// no code, the account's cameras as channels, its one line about RTSP,
/// and the password again after a revoke.
void main() {
  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
  });
  tearDown(GetIt.I.reset);

  Future<AddCameraCubit> atIvideon(_Recording hub) async {
    final c = AddCameraCubit(hub);
    await c.discover();
    await c.other();
    c.chooseBrand(
      c.state.catalog!.names.firstWhere((n) => n.name == 'Ivideon'),
    );
    return c;
  }

  test('the preset signs in with the email and password', () async {
    final c = await atIvideon(_Recording());
    addTearDown(c.close);
    expect(c.state.step, AddStep.signIn);
    expect((c.state.preset!.signIn, c.state.cloudMaker), (true, 'ivideon'));
    expect(cloudMakerName('ivideon'), 'Ivideon');
  });

  test('a wrong password stays on the form; the right one lists the '
      'cameras, each added with its channel', () async {
    final hub = _Recording();
    final c = await atIvideon(hub);
    addTearDown(c.close);
    await c.submitSignIn(email: DemoIvideon.email, password: '');
    expect(c.state.failure?.code, 'no_password');
    expect(hub.requests, isEmpty);
    await c.submitSignIn(email: DemoIvideon.email, password: DemoIvideon.wrong);
    expect(
      (c.state.step, c.state.failure?.code),
      (AddStep.signIn, 'camera_auth_failed'),
    );
    await c.submitSignIn(email: DemoIvideon.email, password: 'Fake-pass-1');
    expect(hub.requests.last.toJson(), {
      'host': '',
      'username': DemoIvideon.email,
      'password': 'Fake-pass-1',
      'preset': 'ivideon',
    });
    expect(c.state.step, AddStep.channels);
    expect(c.state.device!.channels.map((x) => x.name), [
      'Shop floor',
      'Back room',
    ]);
    await c.addChannels();
    expect(c.state.added.map((a) => (a.id, a.brand, a.cloudVideo)), [
      (DemoIvideon.shopId, 'ivideon', CloudVideo.ask),
      (DemoIvideon.backId, 'ivideon', CloudVideo.ask),
    ]);
    expect(c.state.added.first.capabilities.audio, isTrue);
    expect(c.state.added.last.capabilities.audio, isFalse);
  });

  testWidgets('the form says RTSP cameras work without Ivideon', (
    tester,
  ) async {
    final c = await tester.runAsync(() => atIvideon(_Recording()));
    addTearDown(c!.close);
    await tester.pumpWidget(
      themedApp(
        BlocProvider<AddCameraCubit>.value(
          value: c,
          child: const AddCameraView(),
        ),
      ),
    );
    await tester.pumpAndSettle();
    final l = lookupAppLocalizations(const Locale('en'));
    expect(find.text(l.cloudVideoSignInTitle('Ivideon')), findsOneWidget);
    expect(find.text(l.ivideonRtspNote), findsOneWidget);
    expect(find.byKey(const Key('add.signInPassword')), findsOneWidget);
    expect(cloudSignInNote(l, 'ivideon'), l.ivideonRtspNote);
  });

  test('sign in again with the password: every camera of the account comes '
      'back', () async {
    final hub = _Recording();
    final c = await atIvideon(hub);
    addTearDown(c.close);
    await c.submitSignIn(email: DemoIvideon.email, password: 'Fake-pass-1');
    await c.addChannels();
    hub.revokeCloudAccount('ivideon');
    final s = CloudSignInCubit(hub: hub, cameraId: DemoIvideon.shopId);
    addTearDown(s.close);
    await s.submitPassword(DemoIvideon.wrong);
    expect(
      (s.state.step, s.state.failure?.code),
      (CloudSignInStep.password, 'camera_auth_failed'),
    );
    await s.submitPassword('Fake-pass-1');
    expect(s.state.step, CloudSignInStep.done);
    final after = (await hub.cameras()).valueOrNull!.where(
      (x) => x.brand == 'ivideon',
    );
    expect(after.every((x) => x.status == CameraStatus.online), isTrue);
  });
}
