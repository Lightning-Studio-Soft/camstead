import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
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

/// Milestone XProtect in Add camera (ADR 0098): a server's form with the
/// XProtect user and its Windows hint, a wrong password refused, its
/// cameras as channels (the disabled one off), added by a basic user or a
/// Windows user, each with the xprotect brand.
void main() {
  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
  });
  tearDown(GetIt.I.reset);

  Future<AddCameraCubit> at(_Recording hub) async {
    final c = AddCameraCubit(hub);
    await c.discover();
    await c.other();
    c.chooseBrand(
      c.state.catalog!.names.firstWhere((n) => n.name == 'Milestone'),
    );
    return c;
  }

  test('its login, then its cameras as channels', () async {
    final hub = _Recording();
    final c = await at(hub);
    addTearDown(c.close);
    expect(c.state.step, AddStep.preset);
    expect(c.state.preset!.driver, 'xprotect');
    await c.submitPreset(
      address: '192.168.1.20',
      username: 'viewer',
      password: 'wrong',
    );
    expect(c.state.failure?.code, 'camera_auth_failed');
    await c.submitPreset(
      address: '192.168.1.20',
      username: 'viewer',
      password: 'demo-xprotect',
    );
    expect(c.state.step, AddStep.channels);
    expect(c.state.device!.channels.map((x) => (x.name, x.online)), [
      ('Back yard', false),
      ('Driveway', true),
      ('Front door', true),
    ]);
    await c.addChannels();
    expect(c.state.added.map((a) => (a.name, a.brand, a.model)), [
      ('Driveway', 'xprotect', 'Hanwha XNO-6080R'),
      ('Front door', 'xprotect', 'AXIS P3245-LVE'),
    ]);
    // The channels' adds carry the brand and the login.
    final last = hub.requests.last;
    expect(
      (last.brand, last.username, last.host),
      ('xprotect', 'viewer', '192.168.1.20'),
    );
  });

  test(r'a Windows user as DOMAIN\name', () async {
    final hub = _Recording();
    final c = await at(hub);
    addTearDown(c.close);
    await c.submitPreset(
      address: 'vms.corp.example',
      username: r'CORP\anna',
      password: 'demo-windows',
    );
    expect(c.state.step, AddStep.channels);
    expect(hub.requests.last.username, r'CORP\anna');
  });

  testWidgets("XProtect's form is a server's, with its user's hint", (
    tester,
  ) async {
    final c = await at(_Recording());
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
    expect(find.text('Server address'), findsOneWidget);
    expect(find.text('XProtect user'), findsOneWidget);
    expect(find.text(r'A Windows user as DOMAIN\name'), findsOneWidget);
    expect(find.text('An XProtect basic or Windows user'), findsOneWidget);
    expect(find.byKey(const Key('add.presetPassword')), findsOneWidget);
  });
}
