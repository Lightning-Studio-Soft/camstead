import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/cameras/domain/homekit_setup.dart';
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

/// A demo hub that finds two HomeKit cameras (one still in Apple Home) and
/// keeps what it was asked to add.
class _HomeKitHub extends FakeHubRepository {
  _HomeKitHub() : super(clock: testClock, bundle: DiskBundle());
  final requests = <AddCameraRequest>[];

  static const porch = DiscoveredDevice(
    host: '192.168.1.42',
    brand: 'homekit',
    name: 'Porch Cam',
    model: 'Eve Cam',
    added: false,
    deviceId: '0E:12:A7:C3:55:F0',
    paired: false,
  );
  static const inHome = DiscoveredDevice(
    host: DemoHub.homekitInAppleHomeHost,
    brand: 'homekit',
    name: 'Front Door',
    model: 'Circle View Doorbell',
    added: false,
    deviceId: '7A:21:04:DD:90:1C',
    paired: true,
  );

  @override
  Future<Result<List<DiscoveredDevice>>> discover() async =>
      const Ok([porch, inHome]);

  @override
  Future<Result<Camera>> addCamera(AddCameraRequest request) {
    requests.add(request);
    return super.addCamera(request);
  }
}

/// HomeKit cameras (ADR 0062): the setup code's rules (the fixture the hub
/// reads too), Add camera's setup code step from discovery and from the
/// brand list, a wrong code, a camera still in Apple Home, the label's QR.
void main() {
  group('setup codes', () {
    test('the fixture the hub reads too', () {
      final f = asJson(
        jsonDecode(
          File('../contracts/fixtures/setup/homekit_setup_codes.json')
              .readAsStringSync(),
        ),
      );
      var n = 0;
      for (final c in (f['codes']! as List).cast<Map<String, dynamic>>()) {
        final input = c['input'] as String;
        expect(normalizeSetupCode(input).code, c['code'], reason: input);
        if (c['category'] != null) {
          final p = decodeSetupPayload(input)!;
          expect(
            (p.category, p.flags, p.setupId, p.code),
            (c['category'], c['flags'], c['setupId'], c['code']),
            reason: input,
          );
        }
        n++;
      }
      for (final r in (f['refusals']! as List).cast<Map<String, dynamic>>()) {
        final input = r['input'] as String;
        expect(normalizeSetupCode(input).error?.id, r['error'], reason: input);
        n++;
      }
      expect(n, greaterThanOrEqualTo(8));
    });
  });

  group('Add camera, HomeKit', () {
    setUp(() async {
      SharedPreferences.setMockInitialValues({});
      await registerScreenDeps();
    });
    tearDown(GetIt.I.reset);

    test('a discovered HomeKit camera asks for its setup code, sent with '
        'its id; a wrong one, then the right one from the label', () async {
      final hub = _HomeKitHub();
      final c = AddCameraCubit(hub);
      addTearDown(c.close);
      await c.discover();
      await c.pick(_HomeKitHub.porch);
      await c.tryFactoryLogin();
      expect(c.state.step, AddStep.homekitCode);
      expect(
        (c.state.host, c.state.deviceId, c.state.inAppleHome),
        ('192.168.1.42', '0E:12:A7:C3:55:F0', false),
      );
      expect(hub.requests, isEmpty, reason: 'no factory login for HomeKit');

      // Not a code: refused here, nothing sent.
      await c.submitHomekitCode('1234-5678');
      expect(c.state.failure, AddCameraCubit.badHomekitCode);
      expect(hub.requests, isEmpty);

      // A wrong one: back to the step, the camera's refusal shown.
      await c.submitHomekitCode('222 33 444');
      expect(c.state.step, AddStep.homekitCode);
      expect(c.state.failure?.code, 'camera_auth_failed');
      expect(hub.requests.single.toJson(), {
        'host': '192.168.1.42',
        'username': '0E:12:A7:C3:55:F0',
        'password': '222-33-444',
        'brand': 'homekit',
      });

      // The label's QR payload: the code inside it, added.
      await c.scanHomekitCode('X-HM://00GW95DQA7OSX');
      expect(c.state.step, AddStep.done);
      expect(hub.requests.last.password, DemoHub.homekitCode);
      expect(c.state.camera!.brand, 'homekit');
      expect(c.state.toString(), isNot(contains(DemoHub.homekitCode)));
    });

    test('a camera still in Apple Home says so', () async {
      final c = AddCameraCubit(_HomeKitHub());
      addTearDown(c.close);
      await c.discover();
      await c.pick(_HomeKitHub.inHome);
      expect(c.state.inAppleHome, isTrue);
      await c.submitHomekitCode(DemoHub.homekitCode);
      expect(c.state.step, AddStep.homekitCode);
      expect(c.state.failure?.code, 'already_paired');
    });

    test('from the brand list: HomeKit asks for an address and the code; '
        'Back goes to the brands', () async {
      final hub = _HomeKitHub();
      final c = AddCameraCubit(hub);
      addTearDown(c.close);
      await c.discover();
      await c.other();
      c.chooseBrand(
        c.state.catalog!.names.firstWhere((n) => n.name == 'HomeKit'),
      );
      expect(c.state.step, AddStep.homekitCode);
      expect(c.state.preset!.setupCode, isTrue);
      expect(c.state.host, isNull);
      await c.submitHomekitCode(DemoHub.homekitCode, address: 'not an address');
      expect(c.state.failure?.code, 'bad_address');
      await c.submitHomekitCode(
        DemoHub.homekitCode,
        address: '192.168.1.50',
        name: 'Garden',
      );
      expect(c.state.step, AddStep.done);
      expect(hub.requests.single.toJson(), {
        'host': '192.168.1.50',
        'username': 'homekit',
        'password': DemoHub.homekitCode,
        'name': 'Garden',
        'brand': 'homekit',
      });
      // A maker's HomeKit line asks the same.
      final eve = c.state.catalog!.names.firstWhere((n) => n.name == 'Eve');
      c.chooseBrand(eve);
      expect(c.state.step, AddStep.homekitCode);
      expect(c.state.preset!.id, 'eve-homekit');
    });

    test('Back from the step', () async {
      final c = AddCameraCubit(_HomeKitHub());
      addTearDown(c.close);
      await c.discover();
      await c.pick(_HomeKitHub.porch);
      c.back();
      expect(c.state.step, AddStep.choose);
      await c.other();
      c.chooseBrand(
        c.state.catalog!.names.firstWhere((n) => n.name == 'HomeKit'),
      );
      c.back();
      expect(c.state.step, AddStep.brands);
    });

    testWidgets('the step: a scan pairs, typing pairs, errors in words', (
      tester,
    ) async {
      ValueChanged<String>? scan;
      GetIt.I.registerSingleton<ScannerBuilder>((context, onCode) {
        scan = onCode;
        return const ColoredBox(color: Color(0xFF000000));
      });
      final hub = _HomeKitHub();
      final cubit = AddCameraCubit(hub);
      addTearDown(cubit.close);
      await cubit.discover();
      await tester.pumpWidget(
        themedApp(
          BlocProvider.value(value: cubit, child: const AddCameraView()),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text('HomeKit'), findsOneWidget);
      expect(
        find.textContaining('Remove it from Apple Home first'),
        findsOneWidget,
      );
      await tester.tap(find.byKey(const Key('add.device.192.168.1.42')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('add.homekitTitle')), findsOneWidget);
      expect(find.text('Remove it from Apple Home first'), findsOneWidget);
      final list = find
          .descendant(
            of: find.byType(ListView),
            matching: find.byType(Scrollable),
          )
          .first;
      await tester.scrollUntilVisible(
        find.byKey(const Key('add.setupCode')),
        200,
        scrollable: list,
      );
      // A QR code that isn't a setup code.
      scan!('https://example.com');
      await tester.pumpAndSettle();
      expect(find.text('Not a setup code'), findsOneWidget);
      // A typed wrong code.
      await tester.enterText(
        find.byKey(const Key('add.setupCode')),
        '22233444',
      );
      final submit = find.byKey(const Key('add.setupCodeSubmit'));
      await tester.scrollUntilVisible(submit, 200, scrollable: list);
      await tester.tap(submit);
      await tester.pumpAndSettle();
      expect(find.text('Wrong setup code'), findsOneWidget);
      // The label's QR code.
      scan!('X-HM://00GW95DQA7OSX');
      await tester.pumpAndSettle();
      expect(cubit.state.step, AddStep.done);
      expect(hub.requests.last.password, DemoHub.homekitCode);
    });
  });
}
