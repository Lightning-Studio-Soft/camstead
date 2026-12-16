import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_vivint.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/cloud_sign_in_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_picture.dart';
import 'package:camstead/features/cameras/presentation/widgets/cloud_sign_in.dart';
import 'package:camstead/l10n/app_localizations_en.dart';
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

const _email = 'owner@example.com';
const _password = 'demo-vivint-password';

/// Vivint (ADR 0072): Add camera's sign-in with Vivint's opt-in (off by
/// default; off, nothing is sent), Vivint's code, the account's cameras
/// as channels with the opt-in on each and no code, their video on the
/// home network (no first-view question), and signing in again with the
/// password and the code.
void main() {
  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
  });
  tearDown(GetIt.I.reset);

  final l = AppLocalizationsEn();

  Future<AddCameraCubit> atVivint(_Recording hub) async {
    final c = AddCameraCubit(hub);
    await c.discover();
    await c.other();
    c.chooseBrand(c.state.catalog!.names.firstWhere((n) => n.name == 'Vivint'));
    if (c.state.step == AddStep.lines) {
      c.choosePreset(c.state.catalogBrand!.presets.single);
    }
    return c;
  }

  test("Vivint's words: its name, the sign-in's line, an authenticator's "
      'code', () {
    expect(cloudMakerName('vivint'), 'Vivint');
    expect(cloudSignInNote(l, 'vivint'), 'Video stays on your home network');
    expect(
      cloudCodeHelper(l, 'vivint', ''),
      'Enter the code from your authenticator app',
    );
    expect(
      cloudCodeHelper(l, 'vivint', 'your phone or email'),
      'Vivint sent a code to your phone or email',
    );
  });

  test("Vivint's line: a sign-in with its opt-in", () async {
    final c = await atVivint(_Recording());
    addTearDown(c.close);
    expect(c.state.step, AddStep.signIn);
    expect(c.state.cloudMaker, 'vivint');
    expect(c.state.preset!.signIn, isTrue);
    expect(c.state.preset!.makerCloud, 'Vivint');
  });

  test('without the opt-in nothing leaves the phone', () async {
    final hub = _Recording();
    final c = await atVivint(hub);
    addTearDown(c.close);
    await c.submitSignIn(email: _email, password: _password);
    expect(c.state.failure?.code, 'maker_cloud_off');
    expect(c.state.step, AddStep.signIn);
    expect(hub.requests, isEmpty);
  });

  test("the opt-in, Vivint's code, then the account's cameras, each with "
      'the opt-in and no code', () async {
    final hub = _Recording();
    final c = await atVivint(hub);
    addTearDown(c.close);
    await c.submitSignIn(email: _email, password: _password, makerCloud: true);
    expect(hub.requests.single.toJson(), {
      'host': '',
      'username': _email,
      'password': _password,
      'preset': 'vivint',
      'makerCloud': true,
    });
    expect(c.state.step, AddStep.code);
    expect(c.state.codeSentTo, 'your phone or email');
    await c.submitCode('000000');
    expect(c.state.failure?.code, 'maker_code_wrong');
    await c.submitCode('246810');
    expect(c.state.step, AddStep.channels);
    expect(c.state.device!.name, 'Vivint');
    expect(c.state.device!.channels.map((ch) => ch.model), [
      'Doorbell Camera Pro Gen 2, Home',
      'Outdoor Camera Pro Gen 2, Home',
      'Outdoor Camera Pro, Cabin',
    ]);
    expect(c.state.toString(), isNot(contains(_password)));
    await c.addChannels();
    expect(c.state.step, AddStep.done);
    expect(c.state.added.map((a) => a.id), [
      DemoVivint.doorId,
      DemoVivint.yardId,
      DemoVivint.garageId,
    ]);
    // Their video is on the home network: nothing to ask at first view.
    expect(c.state.added.map((a) => a.cloudVideo).toSet(), {null});
    expect(c.state.added.map((a) => a.signInMaker).toSet(), {'vivint'});
    for (final r in hub.requests.skip(3)) {
      expect((r.brand, r.makerCloud, r.makerCode), ('vivint', true, null));
    }
  });

  testWidgets('the form: the switch is off until turned on, and says so', (
    tester,
  ) async {
    final hub = _Recording();
    final c = await atVivint(hub);
    addTearDown(c.close);
    await tester.pumpWidget(
      themedApp(
        BlocProvider<AddCameraCubit>.value(
          value: c,
          child: const AddCameraView(),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('Sign in to Vivint'), findsOneWidget);
    expect(find.text('Video stays on your home network'), findsOneWidget);
    expect(find.text("Uses Vivint's servers to connect"), findsOneWidget);
    await tester.enterText(find.byKey(const Key('add.signInEmail')), _email);
    await tester.enterText(
      find.byKey(const Key('add.signInPassword')),
      _password,
    );
    await tester.tap(find.byKey(const Key('add.signInSubmit')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('add.makerCloudOff')), findsOneWidget);
    expect(hub.requests, isEmpty);
    await tester.tap(find.byKey(const Key('add.makerCloud')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('add.makerCloudOff')), findsNothing);
    await tester.tap(find.byKey(const Key('add.signInSubmit')));
    await tester.pumpAndSettle(const Duration(seconds: 1));
    expect(hub.requests.single.makerCloud, isTrue);
    expect(c.state.step, AddStep.code);
    expect(find.text('Vivint sent a code to your phone or email'), findsOne);
  });

  test("signing in again: the password, then Vivint's code, and every "
      'camera of the account comes back', () async {
    final hub = _Recording();
    final c = await atVivint(hub);
    addTearDown(c.close);
    await c.submitSignIn(email: _email, password: _password, makerCloud: true);
    await c.submitCode('246810');
    await c.addChannels();
    hub.revokeVivint();
    Future<bool> all(CameraStatus status) async => (await hub.cameras())
        .valueOrNull!
        .where((x) => x.brand == 'vivint')
        .every((x) => x.status == status);
    expect(await all(CameraStatus.authFailed), isTrue);
    final door = (await hub.cameras()).valueOrNull!.firstWhere(
      (x) => x.id == DemoVivint.doorId,
    );
    expect(authFailedLabel(l, door), 'Sign in to Vivint again');
    final s = CloudSignInCubit(hub: hub, cameraId: DemoVivint.doorId);
    addTearDown(s.close);
    await s.submitPassword(_password);
    expect(s.state.step, CloudSignInStep.code);
    await s.submitCode('246810');
    expect(s.state.step, CloudSignInStep.done);
    expect(hub.passwords.last, (_password, '246810'));
    expect(await all(CameraStatus.online), isTrue);
  });
}
