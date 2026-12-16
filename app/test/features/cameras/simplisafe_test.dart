import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_simplisafe.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/cloud_sign_in_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:camstead/features/cameras/presentation/widgets/oauth_sign_in.dart';
import 'package:camstead/features/live/presentation/widgets/cloud_video.dart';
import 'package:camstead/l10n/l10n.dart';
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

/// SimpliSafe through its cloud (ADR 0068): the account's email alone,
/// SimpliSafe's own sign-in page (shared to a computer) and the address it
/// ended on pasted back, the account's cameras as channels, the first
/// view's line about the plan, and the page again after a revoke.
void main() {
  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
  });
  tearDown(GetIt.I.reset);

  Future<AddCameraCubit> atSimplisafe(_Recording hub) async {
    final c = AddCameraCubit(hub);
    await c.discover();
    await c.other();
    c.chooseBrand(
      c.state.catalog!.names.firstWhere((n) => n.name == 'SimpliSafe'),
    );
    return c;
  }

  group('Add camera, SimpliSafe', () {
    test('the preset asks for the email alone', () async {
      final c = await atSimplisafe(_Recording());
      addTearDown(c.close);
      expect(c.state.step, AddStep.signIn);
      expect(
        (c.state.preset!.consent, c.state.cloudMaker),
        (true, 'simplisafe'),
      );
      expect(cloudMakerName('simplisafe'), 'SimpliSafe');
      expect(cloudMakerConsent('simplisafe'), isTrue);
    });

    test("SimpliSafe's page, the address pasted, then the cameras, each "
        'added with its channel and no code', () async {
      final hub = _Recording();
      final c = await atSimplisafe(hub);
      addTearDown(c.close);
      await c.submitSignIn(email: ' ', password: '');
      expect(c.state.failure?.code, 'no_email');
      expect(hub.requests, isEmpty, reason: 'nothing sent');
      await c.submitSignIn(email: ' ${DemoSimplisafe.email} ', password: '');
      expect(c.state.step, AddStep.consent);
      expect(c.state.consentUrl, DemoSimplisafe.consentUrl);
      expect(hub.requests.single.toJson(), {
        'host': '',
        'username': DemoSimplisafe.email,
        'password': '',
        'preset': 'simplisafe',
      });
      // Back goes to the email, and forward again.
      c.back();
      expect(c.state.step, AddStep.signIn);
      await c.submitSignIn(email: DemoSimplisafe.email, password: '');
      await c.submitConsent(DemoSimplisafe.wrongCode);
      expect(
        (c.state.step, c.state.failure?.code),
        (AddStep.consent, 'maker_code_wrong'),
      );
      await c.submitConsent(DemoSimplisafe.consentBack);
      expect(hub.requests.last.oauth!.code, DemoSimplisafe.consentBack);
      expect(c.state.step, AddStep.channels);
      expect(c.state.device!.name, 'SimpliSafe');
      expect(c.state.device!.channels.length, 3);
      await c.addChannels();
      expect(c.state.step, AddStep.done);
      expect(
        c.state.added.map((a) => (a.brand, a.cloudVideo)),
        List.filled(3, ('simplisafe', CloudVideo.ask)),
      );
      for (final r in hub.requests.skip(4)) {
        expect(r.brand, 'simplisafe');
        expect(r.password, isEmpty);
        expect(r.oauth?.code, isNull, reason: 'the code was once');
      }
    });

    testWidgets('the email alone, its one line; the page is shared or '
        'copied, not opened here; Paste fills the address', (tester) async {
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        (call) async => call.method == 'Clipboard.getData'
            ? {'text': ' ${DemoSimplisafe.consentBack} '}
            : null,
      );
      addTearDown(
        () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
          SystemChannels.platform,
          null,
        ),
      );
      final hub = _Recording();
      final c = await atSimplisafe(hub);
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
      final l = lookupAppLocalizations(const Locale('en'));
      expect(find.byKey(const Key('add.signInEmail')), findsOneWidget);
      expect(find.byKey(const Key('add.signInPassword')), findsNothing);
      expect(find.text(l.simplisafePasswordOnPage('SimpliSafe')), findsOne);
      await tester.enterText(
        find.byKey(const Key('add.signInEmail')),
        DemoSimplisafe.email,
      );
      await tester.tap(find.byKey(const Key('add.signInSubmit')));
      await tester.pumpAndSettle(const Duration(seconds: 1));
      expect(find.text(l.simplisafeConsentTitle), findsOneWidget);
      expect(find.byKey(const Key('add.consentOpen')), findsNothing);
      await tester.tap(find.byKey(const Key('add.consentShare')));
      await tester.pump();
      final sharer = GetIt.I<Sharer>() as RecordingSharer;
      expect(sharer.shared, [DemoSimplisafe.consentUrl]);
      await tester.tap(find.byKey(const Key('add.consentPaste')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('add.consentSubmit')));
      await tester.pumpAndSettle(const Duration(seconds: 1));
      expect(hub.requests.last.oauth!.code, DemoSimplisafe.consentBack);
      expect(c.state.step, AddStep.channels);
    });

    testWidgets("the first view's question says no plan is needed", (
      tester,
    ) async {
      await tester.pumpWidget(
        themedApp(const Scaffold(body: CloudVideoAsk(maker: 'simplisafe'))),
      );
      await tester.pumpAndSettle();
      final l = lookupAppLocalizations(const Locale('en'));
      expect(find.text(l.cloudVideoLine('SimpliSafe')), findsOneWidget);
      expect(find.text(l.simplisafePlanNote), findsOneWidget);
    });
  });

  group('Sign in to SimpliSafe again', () {
    test('its page, then the address: every camera of the account comes '
        'back', () async {
      final hub = _Recording();
      final c = await atSimplisafe(hub);
      addTearDown(c.close);
      await c.submitSignIn(email: DemoSimplisafe.email, password: '');
      await c.submitConsent(DemoSimplisafe.consentBack);
      await c.addChannels();
      hub.revokeSimplisafe();
      final cams = (await hub.cameras()).valueOrNull!.where(
        (x) => x.brand == 'simplisafe',
      );
      expect(cams.every((x) => x.status == CameraStatus.authFailed), isTrue);
      final s = CloudSignInCubit(hub: hub, cameraId: DemoSimplisafe.doorId);
      addTearDown(s.close);
      await s.startConsent();
      expect(s.state.step, CloudSignInStep.consent);
      expect(s.state.consentUrl, DemoSimplisafe.consentUrl);
      expect(hub.passwords.single, ('', const OAuthSignIn()));
      await s.submitConsent(DemoSimplisafe.wrongCode);
      expect(s.state.failure?.code, 'maker_code_wrong');
      await s.submitConsent(DemoSimplisafe.consentBack);
      expect(s.state.step, CloudSignInStep.done);
      final after = (await hub.cameras()).valueOrNull!.where(
        (x) => x.brand == 'simplisafe',
      );
      expect(after.every((x) => x.status == CameraStatus.online), isTrue);
    });
  });
}
