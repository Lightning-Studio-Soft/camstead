import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_more_sources.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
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

  @override
  Future<Result<Camera>> addCamera(AddCameraRequest request) {
    requests.add(request);
    return super.addCamera(request);
  }
}

/// go2rtc's sources in Add camera (ADR 0091 to 0094): a GoPro and a
/// Creality printer with no login, a Flussonic server's streams as
/// channels in a server's words, a Roborock account signed in with its
/// code and the camera's pattern in place of a password, video on the
/// home network.
void main() {
  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
  });
  tearDown(GetIt.I.reset);

  Future<AddCameraCubit> at(_Recording hub, String brand) async {
    final c = AddCameraCubit(hub);
    await c.discover();
    await c.other();
    c.chooseBrand(c.state.catalog!.names.firstWhere((n) => n.name == brand));
    return c;
  }

  test('a GoPro and a Creality printer: the address alone, no login '
      'sent', () async {
    final hub = _Recording();
    for (final (brand, host, model) in [
      ('GoPro', '172.24.106.51:8080', 'HERO12 Black'),
      ('Creality', '192.168.1.60', 'Creality K2'),
    ]) {
      final c = await at(hub, brand);
      addTearDown(c.close);
      expect(c.state.step, AddStep.preset);
      expect(c.state.preset!.noLogin, isTrue);
      await c.submitPreset(address: host, username: '', password: '');
      expect(c.state.step, AddStep.done, reason: brand);
      expect(c.state.camera!.model, model);
      final r = hub.requests.last;
      expect((r.username, r.password, r.preset), ('', '', brand.toLowerCase()));
    }
  });

  test('Flussonic: its login, then its streams as channels', () async {
    final hub = _Recording();
    final c = await at(hub, 'Flussonic');
    addTearDown(c.close);
    await c.submitPreset(
      address: '192.168.1.8',
      username: 'flussonic',
      password: 'wrong',
    );
    expect(c.state.failure?.code, 'camera_auth_failed');
    await c.submitPreset(
      address: '192.168.1.8',
      username: 'flussonic',
      password: 'demo-flussonic',
    );
    expect(c.state.step, AddStep.channels);
    expect(c.state.device!.channels.map((x) => (x.name, x.online)), [
      ('Front door', true),
      ('Garage', true),
      ('Back yard', false),
    ]);
    await c.addChannels();
    expect(c.state.added.map((a) => (a.name, a.brand)), [
      ('Front door', 'flussonic'),
      ('Garage', 'flussonic'),
    ]);
  });

  test("Roborock: the opt-in, the emailed code, the account's vacuums; "
      'no password, the pattern carried', () async {
    final hub = _Recording();
    final c = await at(hub, 'Roborock');
    addTearDown(c.close);
    expect(c.state.step, AddStep.signIn);
    expect(c.state.preset!.makerCloud, 'Roborock');
    await c.submitSignIn(email: 'you@example.com', password: '');
    expect(c.state.failure?.code, 'maker_cloud_off');
    expect(hub.requests, isEmpty, reason: 'nothing sent without the opt-in');
    await c.submitSignIn(
      email: 'you@example.com',
      password: '1235',
      makerCloud: true,
    );
    expect(c.state.step, AddStep.code);
    await c.submitCode('000000');
    expect(c.state.failure?.code, 'maker_code_wrong');
    await c.submitCode('246810');
    expect(c.state.step, AddStep.channels);
    expect(c.state.device!.kind, DeviceKind.account);
    expect(c.state.device!.channels.map((x) => x.name), [
      'Downstairs',
      'Kitchen',
      'Upstairs',
    ]);
    c.toggle(1);
    await c.addChannels();
    expect(c.state.added.map((a) => (a.name, a.brand, a.host)), [
      ('Downstairs', 'roborock', DemoMoreSources.roborockHost),
      ('Upstairs', 'roborock', DemoMoreSources.roborockHost),
    ]);
    for (final r in hub.requests.skip(3)) {
      expect((r.password, r.makerCloud), ('1235', true));
    }
    expect(c.state.toString(), isNot(contains('1235')));
  });

  test("signing in again: Roborock's sheet, no pattern needed, then its "
      'code; the next vacuum needs no code', () async {
    final hub = _Recording();
    final c = await at(hub, 'Roborock');
    addTearDown(c.close);
    await c.submitSignIn(
      email: 'you@example.com',
      password: '',
      makerCloud: true,
    );
    await c.submitCode('246810');
    c.toggle(1);
    await c.addChannels();
    hub.revokeRoborock();
    final vacuums = (await hub.cameras()).valueOrNull!
        .where((x) => x.brand == 'roborock')
        .toList();
    expect(vacuums, hasLength(2));
    expect(vacuums.every((x) => x.status == CameraStatus.authFailed), isTrue);
    expect(vacuums.first.signInMaker, 'roborock');
    expect(
      authFailedLabel(AppLocalizationsEn(), vacuums.first),
      'Sign in to Roborock again',
    );
    final s = CloudSignInCubit(hub: hub, cameraId: vacuums.first.id);
    addTearDown(s.close);
    await s.submitPassword('9876', optional: true);
    expect(s.state.failure?.code, 'camera_auth_failed');
    await s.submitPassword('', optional: true);
    expect(s.state.step, CloudSignInStep.code);
    await s.submitCode('246810');
    expect(s.state.step, CloudSignInStep.done);
    Future<List<CameraStatus>> statuses() async => [
      for (final x in (await hub.cameras()).valueOrNull!)
        if (x.brand == 'roborock') x.status,
    ];
    expect(await statuses(), [CameraStatus.online, CameraStatus.authFailed]);
    // The hub keeps the sign-in a while: the other vacuum, no code.
    final t = CloudSignInCubit(hub: hub, cameraId: vacuums.last.id);
    addTearDown(t.close);
    await t.submitPassword('', optional: true);
    expect(t.state.step, CloudSignInStep.done);
    expect(await statuses(), [CameraStatus.online, CameraStatus.online]);
  });

  testWidgets("Roborock's sign-in again asks for the pattern", (tester) async {
    await tester.pumpWidget(
      themedApp(
        Scaffold(
          body: BlocProvider(
            create: (_) => CloudSignInCubit(hub: _Recording(), cameraId: 'x'),
            child: BlocBuilder<CloudSignInCubit, CloudSignInState>(
              builder: (_, s) => CloudSignInBody(state: s, maker: 'roborock'),
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('Camera pattern'), findsOneWidget);
    expect(find.text('Its digits, if you drew one'), findsOneWidget);
    expect(find.text('Password'), findsNothing);
  });

  Future<AddCameraCubit> form(WidgetTester tester, String brand) async {
    final c = await at(_Recording(), brand);
    await tester.pumpWidget(
      themedApp(
        BlocProvider<AddCameraCubit>.value(
          value: c,
          child: const AddCameraView(),
        ),
      ),
    );
    await tester.pumpAndSettle();
    return c;
  }

  testWidgets("a GoPro's form has no login fields", (tester) async {
    final c = await form(tester, 'GoPro');
    addTearDown(c.close);
    expect(find.text('No login needed'), findsOneWidget);
    expect(find.byKey(const Key('add.presetUser')), findsNothing);
    expect(find.byKey(const Key('add.presetPassword')), findsNothing);
    expect(find.text('Plug it into the hub by USB'), findsOneWidget);
  });

  testWidgets("Flussonic's form is a server's", (tester) async {
    final c = await form(tester, 'Flussonic');
    addTearDown(c.close);
    expect(find.text('Server address'), findsOneWidget);
    expect(find.text('Server user'), findsOneWidget);
  });

  testWidgets("Roborock's sign-in: the pattern, no password, the opt-in", (
    tester,
  ) async {
    final c = await form(tester, 'Roborock');
    addTearDown(c.close);
    expect(find.text('Camera pattern'), findsOneWidget);
    expect(find.text('Its digits, if you drew one'), findsOneWidget);
    expect(find.text('Password'), findsNothing);
    expect(find.text('Video stays on your home network'), findsOneWidget);
    expect(find.byKey(const Key('add.makerCloud')), findsOneWidget);
    await tester.enterText(
      find.byKey(const Key('add.signInEmail')),
      'you@example.com',
    );
    await tester.tap(find.byKey(const Key('add.makerCloud')));
    await tester.pumpAndSettle();
    await tester.ensureVisible(find.byKey(const Key('add.signInSubmit')));
    await tester.tap(find.byKey(const Key('add.signInSubmit')));
    await tester.pumpAndSettle(const Duration(seconds: 7));
    expect(c.state.step, AddStep.code);
  });
}
