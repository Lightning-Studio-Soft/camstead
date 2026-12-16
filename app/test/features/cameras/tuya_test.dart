import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_tuya.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/cloud_sign_in_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:camstead/features/cameras/presentation/widgets/cloud_sign_in.dart';
import 'package:camstead/features/cameras/presentation/widgets/tuya_sign_in.dart';
import 'package:camstead/features/live/presentation/widgets/cloud_video.dart';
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

const String _id = DemoTuya.accessId;
const _secret = 'demo-tuya-secret-0000000000000001';

/// Tuya through its cloud (ADR 0067): Add camera's line for the owner's
/// own cloud project (beside the brand's ONVIF line), its Access ID and
/// Secret, the linked account's cameras as channels with no code, a
/// project Tuya refuses or with no cameras linked, and the new secret
/// after it was reset.
void main() {
  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
  });
  tearDown(GetIt.I.reset);

  final l = AppLocalizationsEn();

  Future<AddCameraCubit> atTuya(_Recording hub) async {
    final c = AddCameraCubit(hub);
    await c.discover();
    await c.other();
    c.chooseBrand(c.state.catalog!.names.firstWhere((n) => n.name == 'Tuya'));
    expect(c.state.step, AddStep.lines);
    c.choosePreset(
      c.state.catalogBrand!.presets.firstWhere((p) => p.id == 'tuya-cloud'),
    );
    return c;
  }

  test('the maker reads as its name, and its first view says what it '
      'uses', () {
    expect(cloudMakerName('tuya'), 'Tuya');
    expect(cloudMakerProjectKeys('tuya'), isTrue);
    expect(cloudMakerProjectKeys('ring'), isFalse);
    expect(cloudVideoNote(l, 'tuya'), "Uses your Tuya project's video service");
    expect(tuyaSecretHelper(l), 'Kept on your hub to sign requests to Tuya');
  });

  test("Tuya's lines: its cloud project and the cameras with ONVIF", () async {
    final c = await atTuya(_Recording());
    addTearDown(c.close);
    final presets = c.state.catalogBrand!.presets.map((p) => p.id).toList();
    expect(presets, containsAll(['tuya', 'tuya-cloud']));
    expect(c.state.step, AddStep.signIn);
    expect(c.state.cloudMaker, 'tuya');
    expect(c.state.preset!.setup, ['Make a Tuya cloud project first']);
  });

  test('a field left empty is said there, and nothing is sent', () async {
    final hub = _Recording();
    final c = await atTuya(hub);
    addTearDown(c.close);
    await c.submitSignIn(email: '  ', password: _secret);
    expect(c.state.failure?.code, 'no_email');
    expect(tuyaSignInError(l, c.state.failure), 'Enter the Access ID');
    await c.submitSignIn(email: _id, password: '');
    expect(tuyaSignInError(l, c.state.failure), 'Enter the Access Secret');
    expect(hub.requests, isEmpty);
  });

  test("the project's keys, then its linked cameras, each added with its "
      'channel and no code', () async {
    final hub = _Recording();
    final c = await atTuya(hub);
    addTearDown(c.close);
    await c.submitSignIn(email: ' $_id ', password: _secret);
    expect(hub.requests.single.toJson(), {
      'host': '',
      'username': _id,
      'password': _secret,
      'preset': 'tuya-cloud',
    });
    expect(c.state.step, AddStep.channels);
    expect(c.state.device!.kind, DeviceKind.account);
    expect(c.state.device!.name, 'Tuya');
    expect(c.state.device!.channels.map((ch) => ch.model), [
      'Smart Camera',
      'Video Doorbell',
    ]);
    expect(c.state.toString(), isNot(contains(_secret)));
    await c.addChannels();
    expect(c.state.step, AddStep.done);
    expect(c.state.added.map((a) => a.id), [
      DemoTuya.cameraId,
      DemoTuya.doorId,
    ]);
    expect(c.state.added.map((a) => a.cloudVideo).toSet(), {CloudVideo.ask});
    expect(c.state.added.map((a) => a.cloudMaker).toSet(), {'tuya'});
    expect(c.state.added.last.capabilities.battery, isTrue);
    for (final r in hub.requests.skip(1)) {
      expect((r.brand, r.makerCode), ('tuya', null));
    }
  });

  test('a refused secret and a project with no cameras stay on the form, '
      'saying so', () async {
    final c = await atTuya(_Recording());
    addTearDown(c.close);
    await c.submitSignIn(email: _id, password: DemoTuya.wrongSecret);
    expect(c.state.step, AddStep.signIn);
    expect(tuyaSignInError(l, c.state.failure), 'Access ID or Secret is wrong');
    await c.submitSignIn(email: DemoTuya.unlinkedId, password: _secret);
    expect(c.state.step, AddStep.signIn);
    expect(c.state.failure?.code, 'not_in_account');
    expect(
      tuyaSignInError(l, c.state.failure),
      'No cameras linked to this project',
    );
  });

  testWidgets('the form sends the Access ID and Secret on Connect', (
    tester,
  ) async {
    final hub = _Recording();
    final c = await atTuya(hub);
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
    expect(find.byKey(const Key('add.tuyaTitle')), findsOneWidget);
    expect(find.text('Your Tuya project'), findsOneWidget);
    expect(
      find.text("Works on your Wi-Fi without the app's cloud"),
      findsOneWidget,
    );
    await tester.tap(find.byKey(const Key('add.tuyaSubmit')));
    await tester.pumpAndSettle();
    expect(find.text('Enter the Access ID'), findsOneWidget);
    await tester.enterText(find.byKey(const Key('add.tuyaAccessId')), _id);
    await tester.enterText(find.byKey(const Key('add.tuyaSecret')), _secret);
    await tester.tap(find.byKey(const Key('add.tuyaSubmit')));
    await tester.pumpAndSettle(const Duration(seconds: 1));
    expect(hub.requests.single.username, _id);
    expect(c.state.step, AddStep.channels);
  });

  group("the project's new Access Secret", () {
    test('a reset secret: every camera of the project waits, then comes '
        'back with the new one, no code', () async {
      final hub = _Recording();
      final c = await atTuya(hub);
      addTearDown(c.close);
      await c.submitSignIn(email: _id, password: _secret);
      await c.addChannels();
      hub.revokeTuya();
      Future<bool> all(CameraStatus status) async => (await hub.cameras())
          .valueOrNull!
          .where((x) => x.brand == 'tuya')
          .every((x) => x.status == status);
      expect(await all(CameraStatus.authFailed), isTrue);
      final s = CloudSignInCubit(hub: hub, cameraId: DemoTuya.doorId);
      addTearDown(s.close);
      await s.submitPassword(DemoTuya.wrongSecret);
      expect(s.state.failure?.code, 'camera_auth_failed');
      expect(
        tuyaSignInError(l, s.state.failure),
        'Access ID or Secret is wrong',
      );
      await s.submitPassword('demo-tuya-secret-0000000000000002');
      expect(s.state.step, CloudSignInStep.done);
      expect(hub.passwords.last, ('demo-tuya-secret-0000000000000002', null));
      expect(await all(CameraStatus.online), isTrue);
    });

    testWidgets('the sheet asks for the Access Secret', (tester) async {
      await tester.pumpWidget(
        themedApp(
          Scaffold(
            body: BlocProvider(
              create: (_) => CloudSignInCubit(
                hub: _Recording(),
                cameraId: DemoTuya.doorId,
              ),
              child: BlocBuilder<CloudSignInCubit, CloudSignInState>(
                builder: (_, s) => CloudSignInBody(state: s, maker: 'tuya'),
              ),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text('Access Secret'), findsOneWidget);
      expect(
        find.text('Kept on your hub to sign requests to Tuya'),
        findsOneWidget,
      );
      expect(find.byKey(const Key('signIn.codeStep')), findsNothing);
    });
  });
}
