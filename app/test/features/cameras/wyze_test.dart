import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/cloud_sign_in_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:camstead/features/cameras/presentation/widgets/cloud_sign_in.dart';
import 'package:camstead/features/live/presentation/widgets/cloud_video.dart';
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
  final passwords = <(String, String?, MakerApiKey?)>[];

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
    passwords.add((password, makerCode, makerKey));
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

const _key = MakerApiKey(keyId: 'demo-key-id', apiKey: 'demo-api-key-secret');

/// Wyze through its cloud (ADR 0070): its sign-in line beside the RTSP
/// firmware's, the developer key's fields under the password (nothing sent
/// without them), Wyze's code, the account's cameras as channels, the
/// copy that goes with it, and the sign-in again with the key.
void main() {
  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
  });
  tearDown(GetIt.I.reset);

  final l = lookupAppLocalizations(const Locale('en'));

  Future<AddCameraCubit> atWyze(_Recording hub) async {
    final c = AddCameraCubit(hub);
    await c.discover();
    await c.other();
    c.chooseBrand(c.state.catalog!.names.firstWhere((n) => n.name == 'Wyze'));
    return c;
  }

  test("the copy: Wyze's name, the RTSP note, an authenticator's code, the "
      "first view's line", () {
    expect(cloudMakerName('wyze'), 'Wyze');
    expect(cloudMakerNeedsKey('wyze'), isTrue);
    expect(cloudMakerNeedsKey('ring'), isFalse);
    expect(
      cloudSignInNote(l, 'wyze'),
      "Works on your Wi-Fi without the app's cloud",
    );
    expect(cloudCodeHelper(l, 'wyze', ''), l.wyzeCodeFromApp);
    expect(cloudCodeHelper(l, 'wyze', '***89'), 'Wyze sent a code to ***89');
    expect(cloudCodeHelper(l, 'ring', ''), 'Ring sent you a code');
    expect(cloudVideoNote(l, 'wyze'), "Wyze's plans may limit this");
    expect(
      cloudSignInError(l, AddCameraCubit.noKey),
      'Add the key ID and API key',
    );
  });

  test('Wyze has its cloud line first, then the RTSP firmware', () async {
    final c = await atWyze(_Recording());
    addTearDown(c.close);
    expect(c.state.step, AddStep.lines);
    final presets = c.state.catalogBrand!.presets.map((p) => p.id).toList();
    expect(presets.take(2), ['wyze-cloud', 'wyze']);
    c.choosePreset(c.state.catalogBrand!.presets.first);
    expect(c.state.step, AddStep.signIn);
    expect((c.state.cloudMaker, c.state.preset!.makerKey), ('wyze', true));
  });

  test('without the key nothing is sent; with it, the code, then the '
      "account's cameras, each added with its channel and the key", () async {
    final hub = _Recording();
    final c = await atWyze(hub);
    addTearDown(c.close);
    c.choosePreset(c.state.catalogBrand!.presets.first);
    await c.submitSignIn(email: 'owner@example.com', password: 'pw-1');
    expect(c.state.failure?.code, 'no_key');
    await c.submitSignIn(
      email: 'owner@example.com',
      password: 'pw-1',
      key: const MakerApiKey(keyId: ' demo-key-id ', apiKey: ''),
    );
    expect(c.state.failure?.code, 'no_key');
    expect(hub.requests, isEmpty);
    await c.submitSignIn(
      email: 'owner@example.com',
      password: 'pw-1',
      key: const MakerApiKey(
        keyId: ' demo-key-id ',
        apiKey: 'demo-api-key-secret',
      ),
    );
    expect(c.state.step, AddStep.code);
    expect(hub.requests.single.preset, 'wyze-cloud');
    expect(hub.requests.single.makerKey, _key, reason: 'trimmed');
    await c.submitCode('000000');
    expect(c.state.failure?.code, 'maker_code_wrong');
    await c.submitCode('135790');
    expect(c.state.step, AddStep.channels);
    expect(c.state.device!.kind, DeviceKind.account);
    expect(c.state.device!.name, 'Wyze');
    expect(c.state.device!.channels.map((x) => x.model), [
      'Battery Cam Pro',
      'Video Doorbell v2',
      'Cam v3',
    ]);
    expect(c.state.toString(), isNot(contains('demo-api-key-secret')));
    await c.addChannels();
    expect(c.state.step, AddStep.done);
    expect(c.state.added.map((a) => a.id), [
      DemoHub.wyzeYardId,
      DemoHub.wyzeDoorId,
      DemoHub.wyzePorchId,
    ]);
    expect(c.state.added.map((a) => a.cloudMaker).toSet(), {'wyze'});
    expect(c.state.added.map((a) => a.cloudVideo).toSet(), {CloudVideo.ask});
    for (final r in hub.requests.skip(3)) {
      expect(r.brand, 'wyze');
      expect(r.makerKey, _key);
      expect(r.makerCode, isNull, reason: 'the code was once');
    }
  });

  testWidgets('the form: the key fields under the password, its note; '
      'Ring has neither', (tester) async {
    final c = await atWyze(_Recording());
    addTearDown(c.close);
    c.choosePreset(c.state.catalogBrand!.presets.first);
    await tester.pumpWidget(
      themedApp(
        BlocProvider<AddCameraCubit>.value(
          value: c,
          child: const AddCameraView(),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('add.signInPassword')), findsOneWidget);
    expect(find.byKey(const Key('add.makerKeyId')), findsOneWidget);
    expect(find.byKey(const Key('add.makerApiKey')), findsOneWidget);
    expect(find.text(l.wyzeRtspNote), findsOneWidget);
    expect(find.text(l.wyzeApiKeyHelper), findsOneWidget);
    // Submitted without the key: its error under the key's field.
    await tester.enterText(find.byKey(const Key('add.signInEmail')), 'o@e.com');
    await tester.enterText(find.byKey(const Key('add.signInPassword')), 'pw');
    await tester.tap(find.byKey(const Key('add.signInSubmit')));
    await tester.pumpAndSettle();
    expect(find.text(l.wyzeKeyMissing), findsOneWidget);
    await tester.enterText(find.byKey(const Key('add.makerKeyId')), 'id-1');
    await tester.enterText(find.byKey(const Key('add.makerApiKey')), 'key-1');
    await tester.tap(find.byKey(const Key('add.signInSubmit')));
    await tester.pumpAndSettle(const Duration(seconds: 1));
    expect(c.state.step, AddStep.code);

    final ring = AddCameraCubit(_Recording());
    addTearDown(ring.close);
    await ring.discover();
    await ring.other();
    ring.chooseBrand(
      ring.state.catalog!.names.firstWhere((n) => n.name == 'Ring'),
    );
    await tester.pumpWidget(
      themedApp(
        BlocProvider<AddCameraCubit>.value(
          value: ring,
          child: const AddCameraView(),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('add.signInPassword')), findsOneWidget);
    expect(find.byKey(const Key('add.makerKeyId')), findsNothing);
  });

  testWidgets("the first view's question says Wyze's plans may limit it", (
    tester,
  ) async {
    await tester.pumpWidget(
      themedApp(const Scaffold(body: CloudVideoAsk(maker: 'wyze'))),
    );
    await tester.pumpAndSettle();
    expect(find.text(l.cloudVideoLine('Wyze')), findsOneWidget);
    expect(find.text(l.wyzePlanNote), findsOneWidget);
  });

  test('signing in again takes the password and the key, then the code, '
      'with the key again', () async {
    final hub = _Recording();
    final c = await atWyze(hub);
    addTearDown(c.close);
    c.choosePreset(c.state.catalogBrand!.presets.first);
    await c.submitSignIn(email: 'o@e.com', password: 'pw-1', key: _key);
    await c.submitCode('135790');
    await c.addChannels();
    final s = CloudSignInCubit(hub: hub, cameraId: DemoHub.wyzePorchId);
    addTearDown(s.close);
    await s.submitPassword('pw-2', needsKey: true);
    expect(s.state.failure?.code, 'no_key');
    expect(hub.passwords, isEmpty, reason: 'nothing sent without the key');
    await s.submitPassword('pw-2', key: _key, needsKey: true);
    expect(s.state.step, CloudSignInStep.code);
    await s.submitCode('135790');
    expect(s.state.step, CloudSignInStep.done);
    expect(hub.passwords, [('pw-2', null, _key), ('pw-2', '135790', _key)]);
  });

  testWidgets('the sheet to sign in again has the key fields', (tester) async {
    final cubit = CloudSignInCubit(hub: _Recording(), cameraId: 'cam');
    addTearDown(cubit.close);
    await tester.pumpWidget(
      themedApp(
        Scaffold(
          body: BlocProvider.value(
            value: cubit,
            child: const CloudSignInBody(
              state: CloudSignInState(),
              maker: 'wyze',
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('signIn.password')), findsOneWidget);
    expect(find.byKey(const Key('signIn.makerKeyId')), findsOneWidget);
    expect(find.byKey(const Key('signIn.makerApiKey')), findsOneWidget);
  });
}
