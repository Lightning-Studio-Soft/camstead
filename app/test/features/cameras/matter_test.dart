import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:camstead/features/pairing/presentation/widgets/scanner_view.dart';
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

  @override
  Future<Result<Camera>> addCamera(AddCameraRequest request) {
    requests.add(request);
    return super.addCamera(request);
  }
}

/// Matter cameras (ADR 0063): the catalog's Matter entry asks for the
/// setup code its other app shares (typed or scanned), with the address
/// optional; the code reaches the hub as `matterCode` and nowhere else.
void main() {
  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
  });
  tearDown(GetIt.I.reset);

  Future<AddCameraCubit> atMatter(_Recording hub) async {
    final c = AddCameraCubit(hub);
    await c.discover();
    await c.other();
    c.chooseBrand(c.state.catalog!.names.firstWhere((n) => n.name == 'Matter'));
    return c;
  }

  group('setup codes', () {
    test('the manual code, its long form and the QR text', () {
      expect(AddCameraCubit.setupCodeText('3497-011-2332'), '34970112332');
      expect(AddCameraCubit.setupCodeText(' 3497 0112 332 '), '34970112332');
      expect(
        AddCameraCubit.setupCodeText('7497 0112 3326 5521 3270 4'),
        '749701123326552132704',
      );
      expect(
        AddCameraCubit.setupCodeText('mt:-24J0AFN00KA064IJ3P0'),
        'MT:-24J0AFN00KA064IJ3P0',
      );
      for (final bad in ['', '1234', '3497011233', 'MT:', 'MT:a b', 'code']) {
        expect(AddCameraCubit.setupCodeText(bad), isNull, reason: bad);
      }
    });
  });

  group('Add camera, Matter', () {
    test('the Matter preset asks for its setup code', () async {
      final c = await atMatter(_Recording());
      addTearDown(c.close);
      expect(c.state.step, AddStep.setupCode);
      expect(c.state.preset!.setupCode, isTrue);
    });

    test(
      'the code without an address: the hub finds it; kept nowhere',
      () async {
        final hub = _Recording();
        final c = await atMatter(hub);
        addTearDown(c.close);
        await c.submitSetupCode(code: '3497-011-2332');
        expect(c.state.step, AddStep.done);
        expect(c.state.camera!.brand, 'matter');
        expect(c.state.camera!.host, DemoHub.matterHost);
        final r = hub.requests.single;
        expect(r.preset, 'matter');
        expect((r.host, r.username, r.password), ('', '', ''));
        expect(r.matterCode, '34970112332');
        expect(r.toJson()['matterCode'], '34970112332');
        expect(r.toString(), isNot(contains('34970112332')));
        expect(c.state.toString(), isNot(contains('34970112332')));
      },
    );

    test('a refused code and a malformed one stay on the step', () async {
      final hub = _Recording();
      final c = await atMatter(hub);
      addTearDown(c.close);
      await c.submitSetupCode(code: '1234');
      expect(c.state.step, AddStep.setupCode);
      expect(c.state.failure, AddCameraCubit.badSetupCode);
      expect(hub.requests, isEmpty);
      await c.submitSetupCode(code: '00000000000', address: '192.168.1.81');
      expect(c.state.step, AddStep.setupCode);
      expect(c.state.failure!.code, 'camera_auth_failed');
      await c.submitSetupCode(code: '34970112332', address: 'not an address');
      expect(c.state.failure!.code, 'bad_address');
      c.back();
      expect(c.state.step, AddStep.brands);
    });
  });

  testWidgets('a scanned QR code adds the camera at once', (tester) async {
    String? scannedWith;
    GetIt.I.allowReassignment = true;
    GetIt.I.registerSingleton<ScannerBuilder>(
      (context, onCode) => TextButton(
        key: const Key('fakeScanner'),
        onPressed: () => onCode(scannedWith ?? ''),
        child: const Text('scan'),
      ),
    );
    final hub = _Recording();
    final c = await atMatter(hub);
    await tester.pumpWidget(
      themedApp(BlocProvider.value(value: c, child: const AddCameraView())),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('add.matterTitle')), findsOneWidget);
    expect(find.byKey(const Key('add.matterSetup')), findsOneWidget);
    await tester.tap(find.byKey(const Key('add.matterScanButton')));
    await tester.pumpAndSettle();
    scannedWith = 'MT:-24J0AFN00KA064IJ3P0';
    await tester.tap(find.byKey(const Key('fakeScanner')));
    await tester.pumpAndSettle();
    expect(hub.requests.single.matterCode, 'MT:-24J0AFN00KA064IJ3P0');
    expect(c.state.step, AddStep.done);
    await c.close();
  });
}
