import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_nest.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/links/links.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/cloud_sign_in_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:camstead/features/cameras/presentation/widgets/oauth_sign_in.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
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
  final passwords = <(String, OAuthSignIn?)>[];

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
    passwords.add((password, oauth));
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

const _project = '0f1e2d3c-demo-4000-8000-00000000c0de';
const _client = '100000000001-demo.apps.googleusercontent.com';
const _sub = 'projects/demo-cloud/subscriptions/camstead';

/// Google Nest through Google's SDM API (ADR 0064): the owner's own
/// project and OAuth client, Google's consent page in the browser and the
/// address pasted back, the shared devices as channels, and the consent
/// again after Google's access was removed.
void main() {
  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
  });
  tearDown(GetIt.I.reset);

  Future<AddCameraCubit> atNest(_Recording hub) async {
    final c = AddCameraCubit(hub);
    await c.discover();
    await c.other();
    c.chooseBrand(
      c.state.catalog!.names.firstWhere((n) => n.name == 'Google Nest'),
    );
    return c;
  }

  group('Add camera, Google Nest', () {
    test("the preset asks for the owner's project and client", () async {
      final c = await atNest(_Recording());
      addTearDown(c.close);
      expect(c.state.step, AddStep.oauth);
      expect((c.state.preset!.oauth, c.state.cloudMaker), (true, 'nest'));
    });

    test('a field left empty or a subscription not fully named', () async {
      final hub = _Recording();
      final c = await atNest(hub);
      addTearDown(c.close);
      Future<String?> tried({
        String project = _project,
        String client = _client,
        String secret = 's3cret',
        String sub = _sub,
      }) async {
        await c.submitOAuth(
          project: project,
          clientId: client,
          secret: secret,
          subscription: sub,
        );
        return c.state.failure?.code;
      }

      expect(await tried(project: ' '), 'no_project');
      expect(await tried(client: ''), 'no_client');
      expect(await tried(secret: ''), 'no_secret');
      expect(await tried(sub: 'camstead'), 'bad_subscription');
      expect(hub.requests, isEmpty, reason: 'nothing sent');
    });

    test("Google's page, the address pasted, then the shared devices, "
        'each added with its channel, the client and no code', () async {
      final hub = _Recording();
      final c = await atNest(hub);
      addTearDown(c.close);
      await c.submitOAuth(
        project: ' $_project ',
        clientId: _client,
        secret: 's3cret',
        subscription: _sub,
      );
      expect(c.state.step, AddStep.consent);
      expect(c.state.consentUrl, DemoNest.consentUrl);
      expect(hub.requests.single.toJson(), {
        'host': '',
        'username': _project,
        'password': 's3cret',
        'preset': 'nest',
        'oauth': {'clientId': _client, 'subscription': _sub},
      });
      // Nothing secret in the state.
      expect(c.state.toString(), isNot(contains('s3cret')));
      // Back goes to the form, and forward again.
      c.back();
      expect(c.state.step, AddStep.oauth);
      await c.submitOAuth(
        project: _project,
        clientId: _client,
        secret: 's3cret',
        subscription: _sub,
      );
      await c.submitConsent(DemoNest.consentBack);
      expect(hub.requests.last.oauth!.code, DemoNest.consentBack);
      expect(c.state.step, AddStep.channels);
      expect(c.state.device!.kind, DeviceKind.account);
      expect(c.state.device!.name, 'Google Nest');
      await c.addChannels();
      expect(c.state.step, AddStep.done);
      expect(c.state.added.map((a) => (a.brand, a.cloudVideo)), [
        ('nest', CloudVideo.ask),
        ('nest', CloudVideo.ask),
      ]);
      for (final r in hub.requests.skip(3)) {
        expect(r.brand, 'nest');
        expect(r.oauth!.code, isNull, reason: 'the code was once');
        expect(r.oauth!.clientId, _client);
      }
    });

    test('an address Google refuses stays on the consent, saying so; '
        'nothing pasted is refused here', () async {
      final c = await atNest(_Recording());
      addTearDown(c.close);
      await c.submitOAuth(
        project: _project,
        clientId: _client,
        secret: 's3cret',
        subscription: '',
      );
      await c.submitConsent('  ');
      expect(
        (c.state.step, c.state.failure?.code),
        (AddStep.consent, 'no_address'),
      );
      await c.submitConsent(DemoNest.wrongCode);
      expect(c.state.step, AddStep.consent);
      expect(c.state.failure?.code, 'maker_code_wrong');
      await c.submitConsent('4/0Ademo-code-alone');
      expect(c.state.step, AddStep.channels);
    });

    test('a client Google refuses goes back to the form', () async {
      final c = await atNest(_Recording());
      addTearDown(c.close);
      await c.submitOAuth(
        project: _project,
        clientId: _client,
        secret: 'wrong',
        subscription: _sub,
      );
      expect(c.state.step, AddStep.oauth);
      expect(c.state.failure?.code, 'camera_auth_failed');
    });

    testWidgets('Open Google opens the page in the browser; Paste fills '
        'the address', (tester) async {
      final opened = <Uri>[];
      final before = Links.externalOpener;
      Links.externalOpener = (uri) async {
        opened.add(uri);
        return true;
      };
      addTearDown(() => Links.externalOpener = before);
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        (call) async => call.method == 'Clipboard.getData'
            ? {'text': ' ${DemoNest.consentBack} '}
            : null,
      );
      addTearDown(
        () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
          SystemChannels.platform,
          null,
        ),
      );
      final hub = _Recording();
      final c = await atNest(hub);
      addTearDown(c.close);
      await c.submitOAuth(
        project: _project,
        clientId: _client,
        secret: 's3cret',
        subscription: _sub,
      );
      await tester.pumpWidget(
        themedApp(
          BlocProvider<AddCameraCubit>.value(
            value: c,
            child: const AddCameraView(),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('add.consentTitle')), findsOneWidget);
      await tester.tap(find.byKey(const Key('add.consentOpen')));
      expect(opened.single.host, 'nestservices.google.com');
      await tester.tap(find.byKey(const Key('add.consentPaste')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('add.consentSubmit')));
      await tester.pumpAndSettle(const Duration(seconds: 1));
      expect(hub.requests.last.oauth!.code, DemoNest.consentBack);
      expect(c.state.step, AddStep.channels);
    });
  });

  group('Sign in to Google again', () {
    test('the consent page, then the address: every camera of the '
        'account comes back', () async {
      final hub = _Recording();
      final c = await atNest(hub);
      addTearDown(c.close);
      await c.submitOAuth(
        project: _project,
        clientId: _client,
        secret: 's3cret',
        subscription: _sub,
      );
      await c.submitConsent(DemoNest.consentBack);
      await c.addChannels();
      hub.revokeNest();
      final cams = (await hub.cameras()).valueOrNull!.where(
        (x) => x.brand == 'nest',
      );
      expect(cams.every((x) => x.status == CameraStatus.authFailed), isTrue);
      expect(cloudMakerConsent('nest'), isTrue);
      final s = CloudSignInCubit(hub: hub, cameraId: DemoNest.doorId);
      addTearDown(s.close);
      await s.startConsent();
      expect(s.state.step, CloudSignInStep.consent);
      expect(s.state.consentUrl, DemoNest.consentUrl);
      expect(hub.passwords.single, ('', const OAuthSignIn()));
      await s.submitConsent(DemoNest.wrongCode);
      expect(s.state.failure?.code, 'maker_code_wrong');
      await s.submitConsent(DemoNest.consentBack);
      expect(s.state.step, CloudSignInStep.done);
      final after = (await hub.cameras()).valueOrNull!.where(
        (x) => x.brand == 'nest',
      );
      expect(after.every((x) => x.status == CameraStatus.online), isTrue);
    });
  });
}
