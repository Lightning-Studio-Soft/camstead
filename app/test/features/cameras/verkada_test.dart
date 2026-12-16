import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_verkada.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/cloud_sign_in_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_picture.dart';
import 'package:camstead/features/cameras/presentation/widgets/verkada_sign_in.dart';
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

const _key = 'demo-verkada-api-key-not-real';

/// Verkada (ADR 0073): Add camera's form for the organization's id and API
/// key (no code), the organization's cameras as channels, video through
/// Verkada's cloud asked at the first view, and a new key given for one
/// camera bringing back them all.
void main() {
  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
  });
  tearDown(GetIt.I.reset);

  final l = AppLocalizationsEn();

  Future<AddCameraCubit> atVerkada(_Recording hub) async {
    final c = AddCameraCubit(hub);
    await c.discover();
    await c.other();
    c.chooseBrand(
      c.state.catalog!.names.firstWhere((n) => n.name == 'Verkada'),
    );
    if (c.state.step == AddStep.lines) {
      c.choosePreset(c.state.catalogBrand!.presets.single);
    }
    return c;
  }

  test("Verkada's words: its name, the key's errors, the first view's "
      'line', () {
    expect(cloudMakerName('verkada'), 'Verkada');
    expect(cloudMakerApiKey('verkada'), isTrue);
    expect(cloudMakerApiKey('tuya'), isFalse);
    expect(
      verkadaSignInError(l, DemoVerkada.authFailed),
      'Verkada refused this key',
    );
    expect(
      verkadaSignInError(l, DemoVerkada.notInAccount),
      'This key reaches no cameras',
    );
    expect(cloudVideoNote(l, 'verkada'), "Needs the key's Streaming access");
    expect(verkadaKeyHelper(l), 'Kept on your hub, sent only to Verkada');
  });

  test("Verkada's line: a sign-in by the organization's key", () async {
    final c = await atVerkada(_Recording());
    addTearDown(c.close);
    expect(c.state.step, AddStep.signIn);
    expect(c.state.cloudMaker, 'verkada');
    expect(c.state.preset!.signIn, isTrue);
    expect(c.state.preset!.makerCloud, isNull);
  });

  test('empty fields send nothing; a refused key says so', () async {
    final hub = _Recording();
    final c = await atVerkada(hub);
    addTearDown(c.close);
    await c.submitSignIn(email: ' ', password: _key);
    expect(c.state.failure?.code, 'no_email');
    await c.submitSignIn(email: DemoVerkada.orgId, password: '');
    expect(c.state.failure?.code, 'no_password');
    expect(hub.requests, isEmpty);
    await c.submitSignIn(
      email: DemoVerkada.orgId,
      password: DemoVerkada.wrongKey,
    );
    expect(c.state.failure?.code, 'camera_auth_failed');
    expect(c.state.step, AddStep.signIn);
    await c.submitSignIn(email: DemoVerkada.emptyOrg, password: _key);
    expect(c.state.failure?.code, 'not_in_account');
  });

  test("the key, then the organization's cameras, each asked at its first "
      'view', () async {
    final hub = _Recording();
    final c = await atVerkada(hub);
    addTearDown(c.close);
    await c.submitSignIn(email: DemoVerkada.orgId, password: _key);
    expect(hub.requests.single.toJson(), {
      'host': '',
      'username': DemoVerkada.orgId,
      'password': _key,
      'preset': 'verkada',
    });
    expect(c.state.step, AddStep.channels);
    expect(c.state.device!.name, 'Verkada');
    expect(c.state.device!.channels.map((ch) => ch.name), [
      'Lobby',
      'Loading Dock',
      'Front Desk',
    ]);
    expect(c.state.toString(), isNot(contains(_key)));
    await c.addChannels();
    expect(c.state.step, AddStep.done);
    expect(c.state.added.map((a) => a.id), [
      DemoVerkada.lobbyId,
      DemoVerkada.dockId,
      DemoVerkada.deskId,
    ]);
    expect(c.state.added.map((a) => a.cloudVideo).toSet(), {CloudVideo.ask});
    expect(c.state.added.map((a) => a.signInMaker).toSet(), {'verkada'});
    for (final r in hub.requests.skip(1)) {
      expect((r.brand, r.makerCode, r.makerCloud), ('verkada', null, false));
    }
  });

  testWidgets('the form: its two fields, and Connect', (tester) async {
    final hub = _Recording();
    final c = await atVerkada(hub);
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
    expect(find.text('Your Verkada organization'), findsOneWidget);
    expect(find.text('Give it Cameras and Streaming access'), findsOneWidget);
    await tester.tap(find.byKey(const Key('add.verkadaSubmit')));
    await tester.pumpAndSettle();
    expect(find.text('Enter the Organization ID'), findsOneWidget);
    await tester.enterText(
      find.byKey(const Key('add.verkadaOrgId')),
      DemoVerkada.orgId,
    );
    await tester.enterText(find.byKey(const Key('add.verkadaKey')), _key);
    await tester.tap(find.byKey(const Key('add.verkadaSubmit')));
    await tester.pumpAndSettle(const Duration(seconds: 1));
    expect(hub.requests.single.username, DemoVerkada.orgId);
    expect(c.state.step, AddStep.channels);
  });

  test('a new key for one camera, and every camera of the organization '
      'comes back', () async {
    final hub = _Recording();
    final c = await atVerkada(hub);
    addTearDown(c.close);
    await c.submitSignIn(email: DemoVerkada.orgId, password: _key);
    await c.addChannels();
    hub.revokeVerkada();
    Future<bool> all(CameraStatus status) async => (await hub.cameras())
        .valueOrNull!
        .where((x) => x.brand == 'verkada')
        .every((x) => x.status == status);
    expect(await all(CameraStatus.authFailed), isTrue);
    final lobby = (await hub.cameras()).valueOrNull!.firstWhere(
      (x) => x.id == DemoVerkada.lobbyId,
    );
    expect(authFailedLabel(l, lobby), 'Sign in to Verkada again');
    final s = CloudSignInCubit(hub: hub, cameraId: DemoVerkada.lobbyId);
    addTearDown(s.close);
    await s.submitPassword(DemoVerkada.wrongKey);
    expect(s.state.failure?.code, 'camera_auth_failed');
    await s.submitPassword('a-new-demo-key');
    expect(s.state.step, CloudSignInStep.done);
    expect(hub.passwords.last, ('a-new-demo-key', null));
    expect(await all(CameraStatus.online), isTrue);
  });
}
