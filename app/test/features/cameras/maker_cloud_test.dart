import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

/// Cameras whose keys come from their maker's cloud (ADR 0060): the brand's
/// form asks for the maker's account and the owner's opt-in, off until
/// switched on; nothing is sent while it's off; the maker's code when it
/// sends one.

/// A demo hub that keeps what it was asked to add.
class _Recording extends FakeHubRepository {
  _Recording(this.requests) : super(clock: testClock, bundle: DiskBundle());
  final List<AddCameraRequest> requests;

  @override
  Future<Result<Camera>> addCamera(AddCameraRequest request) {
    requests.add(request);
    return super.addCamera(request);
  }
}

Future<AddCameraCubit> _xiaomi(List<AddCameraRequest> requests) async {
  final c = AddCameraCubit(_Recording(requests));
  addTearDown(c.close);
  await c.other();
  final brand = c.state.catalog!.names.firstWhere((n) => n.name == 'Xiaomi');
  c.chooseBrand(brand);
  if (c.state.step == AddStep.lines) {
    c.choosePreset(c.state.catalog!.preset('xiaomi')!);
  }
  return c;
}

void main() {
  group('the cubit', () {
    test(
      'a maker-cloud line opens its brand form, not the login step',
      () async {
        final c = await _xiaomi([]);
        expect(c.state.step, AddStep.preset);
        expect(c.state.preset!.makerCloud, 'Xiaomi');
      },
    );

    test('nothing is sent until the opt-in is on', () async {
      final requests = <AddCameraRequest>[];
      final c = await _xiaomi(requests);
      await c.submitPreset(
        address: '192.168.1.40',
        username: 'someone@example.com',
        password: 'pw',
      );
      expect(c.state.failure?.code, 'maker_cloud_off');
      expect(requests, isEmpty);
      await c.submitPreset(
        address: '192.168.1.40',
        username: 'someone@example.com',
        password: '',
        makerCloud: true,
      );
      expect(c.state.failure?.code, 'no_account');
      expect(requests, isEmpty);
      await c.submitPreset(
        address: '192.168.1.40',
        username: 'someone@example.com',
        password: 'pw',
        makerCloud: true,
      );
      expect(c.state.step, AddStep.done);
      final r = requests.single;
      expect(
        (r.preset, r.host, r.username, r.makerCloud, r.makerCode),
        ('xiaomi', '192.168.1.40', 'someone@example.com', true, null),
      );
      expect(c.state.camera!.brand, 'xiaomi');
    });

    test("the maker's code goes with the same login", () async {
      final requests = <AddCameraRequest>[];
      final c = await _xiaomi(requests);
      await c.submitPreset(
        address: '192.168.1.41',
        username: FakeHubRepository.makerCodeAccount,
        password: 'pw',
        makerCloud: true,
      );
      expect(c.state.step, AddStep.preset);
      expect(c.state.failure?.code, 'maker_code_needed');
      expect(
        c.state.failure?.detail,
        const MakerCodeNeeded(sentTo: 'c***@example.com'),
      );
      expect(c.presetInput?.makerCloud, isTrue);
      expect(c.makerCodeRefused, isFalse);
      // An empty code: still the code step, nothing sent.
      await c.submitMakerCode(' ');
      expect(c.state.failure?.code, 'no_code');
      expect(c.state.failure?.detail, isA<MakerCodeNeeded>());
      expect(requests, hasLength(1));
      // A wrong code: asked again, and said so.
      await c.submitMakerCode('000000');
      expect(c.state.failure?.code, 'maker_code_needed');
      expect(c.makerCodeRefused, isTrue);
      await c.submitMakerCode(FakeHubRepository.makerCode);
      expect(c.state.step, AddStep.done);
      expect(requests, hasLength(3));
      expect(
        (
          requests.last.password,
          requests.last.makerCode,
          requests.last.makerCloud,
        ),
        ('pw', FakeHubRepository.makerCode, true),
      );
    });
  });

  group('the form', () {
    setUp(
      () => TestWidgetsFlutterBinding.instance.platformDispatcher.views.first
        ..physicalSize = const Size(1170, 2532)
        ..devicePixelRatio = 3,
    );
    tearDown(
      () => TestWidgetsFlutterBinding.instance.platformDispatcher.views.first
          .reset(),
    );

    testWidgets('the account, the switch off, and the code', (tester) async {
      final requests = <AddCameraRequest>[];
      final c = AddCameraCubit(_Recording(requests));
      addTearDown(c.close);
      await tester.pumpWidget(
        themedApp(BlocProvider.value(value: c, child: const AddCameraView())),
      );
      await tester.runAsync(c.other);
      await tester.pumpAndSettle();
      c.chooseBrand(
        c.state.catalog!.names.firstWhere((n) => n.name == 'Xiaomi'),
      );
      await tester.pumpAndSettle();
      if (c.state.step == AddStep.lines) {
        await tester.tap(find.byKey(const Key('add.line.xiaomi')));
        await tester.pumpAndSettle();
      }
      expect(
        find.text('Set it up in Mi Home first, on this network'),
        findsOneWidget,
      );
      expect(find.text('Xiaomi account'), findsOneWidget);
      expect(find.text('Account password'), findsOneWidget);
      expect(find.text("Uses Xiaomi's servers to connect"), findsOneWidget);
      expect(find.text('Video and sound stay at home'), findsOneWidget);
      final toggle = find.descendant(
        of: find.byKey(const Key('add.makerCloud')),
        matching: find.byType(Switch),
      );
      expect(
        tester.widget<Switch>(toggle).value,
        isFalse,
        reason: 'off by default',
      );
      await tester.enterText(
        find.byKey(const Key('add.presetAddress')),
        '192.168.1.41',
      );
      await tester.enterText(
        find.byKey(const Key('add.presetUser')),
        FakeHubRepository.makerCodeAccount,
      );
      await tester.enterText(find.byKey(const Key('add.presetPassword')), 'pw');
      await tester.ensureVisible(find.byKey(const Key('add.presetSubmit')));
      await tester.tap(find.byKey(const Key('add.presetSubmit')));
      await tester.pumpAndSettle();
      expect(find.text('Turn this on to add it'), findsOneWidget);
      expect(requests, isEmpty);
      await tester.ensureVisible(find.byKey(const Key('add.makerCloud')));
      await tester.tap(find.byKey(const Key('add.makerCloud')));
      await tester.pumpAndSettle();
      expect(tester.widget<Switch>(toggle).value, isTrue);
      expect(find.text('Turn this on to add it'), findsNothing);
      await tester.ensureVisible(find.byKey(const Key('add.presetSubmit')));
      await tester.tap(find.byKey(const Key('add.presetSubmit')));
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 50)),
      );
      await tester.pumpAndSettle();
      expect(requests.single.makerCloud, isTrue);
      // The maker sent a code: only that field now.
      expect(find.text('Enter the code'), findsOneWidget);
      expect(find.text('Xiaomi sent it to c***@example.com'), findsOneWidget);
      expect(find.byKey(const Key('add.presetPassword')), findsNothing);
      await tester.enterText(find.byKey(const Key('add.makerCode')), '000000');
      await tester.tap(find.byKey(const Key('add.makerCodeSubmit')));
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 50)),
      );
      await tester.pumpAndSettle();
      expect(find.text("That code didn't work"), findsOneWidget);
      await tester.enterText(
        find.byKey(const Key('add.makerCode')),
        FakeHubRepository.makerCode,
      );
      await tester.tap(find.byKey(const Key('add.makerCodeSubmit')));
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 50)),
      );
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('add.done')), findsOneWidget);
    });
  });
}
