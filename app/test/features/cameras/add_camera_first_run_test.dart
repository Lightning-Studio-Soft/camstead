import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_phone_hub.dart';
import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

PairedHub _phoneHub() => PairedHub(
  id: 'phone-hub',
  name: 'This phone',
  addresses: const [],
  fingerprint: fakeB64,
  publicKey: fakeB64,
  deviceId: 'd1',
  role: HubRole.owner,
  pairedAt: testNow,
);

/// Right after "Phone only" (Welcome), the first Add camera: back before
/// anything is added undoes that setup and shows Welcome again, so "Pair
/// hub" is still a choice; otherwise back goes to the cameras as before.
void main() {
  late FakePhoneHub phone;
  late HubSessions sessions;
  late AddCameraCubit cubit;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
    sessions = GetIt.I<HubSessions>();
    phone = FakePhoneHub()..hubId = 'phone-hub';
    GetIt.I
      ..unregister<PhoneHub>()
      ..registerSingleton<PhoneHub>(phone);
    await sessions.addPaired(_phoneHub(), 'token');
    cubit = AddCameraCubit(fakeHub());
    await cubit.discover();
  });
  tearDown(() async {
    await cubit.close();
    await GetIt.I.reset();
  });

  Future<GoRouter> open(WidgetTester tester, {required bool firstRun}) async {
    final router = GoRouter(
      initialLocation: '/cameras',
      routes: [
        GoRoute(path: '/welcome', builder: (_, _) => const Text('welcome')),
        GoRoute(path: '/cameras', builder: (_, _) => const Text('cameras')),
        GoRoute(
          path: '/camera/:id/tune',
          builder: (_, s) => Text('tune ${s.pathParameters['id']}'),
        ),
        GoRoute(
          path: '/add-camera',
          builder: (_, _) => BlocProvider.value(
            value: cubit,
            child: AddCameraView(firstRun: firstRun),
          ),
        ),
      ],
    );
    await tester.pumpWidget(themedRouterApp(router));
    await tester.pumpAndSettle();
    router.push('/add-camera').ignore();
    await tester.pumpAndSettle();
    expect(cubit.state.step, AddStep.choose);
    return router;
  }

  testWidgets('back before a camera is added returns to Welcome', (
    tester,
  ) async {
    await open(tester, firstRun: true);
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(find.text('welcome'), findsOneWidget);
    expect(phone.calls, contains('erase'));
    expect(sessions.hasHub, isFalse);
  });

  testWidgets('the app bar back does the same', (tester) async {
    await open(tester, firstRun: true);
    await tester.tap(find.byType(BackButton));
    await tester.pumpAndSettle();
    expect(find.text('welcome'), findsOneWidget);
    expect(phone.calls, contains('erase'));
  });

  testWidgets('once a camera is added, back keeps it and the phone hub', (
    tester,
  ) async {
    await open(tester, firstRun: true);
    cubit.manual('192.168.1.60');
    await cubit.submit(username: 'admin', password: 'pw');
    await tester.pumpAndSettle();
    expect(cubit.state.step, AddStep.done);
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(find.text('cameras'), findsOneWidget);
    expect(phone.calls, isNot(contains('erase')));
    expect(sessions.hasHub, isTrue);
  });

  testWidgets('"Tune camera" opens the guide, and back is still done', (
    tester,
  ) async {
    await open(tester, firstRun: false);
    cubit.manual('192.168.1.60');
    await cubit.submit(username: 'admin', password: 'pw');
    await tester.pumpAndSettle();
    expect(cubit.state.step, AddStep.done);
    final tune = find.byKey(const Key('add.tune'));
    await tester.ensureVisible(tune);
    await tester.tap(tune);
    await tester.pumpAndSettle();
    expect(find.text('tune ${cubit.state.camera!.id}'), findsOneWidget);
    // Optional: the last page is as it was, and finishes.
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(tune, findsOneWidget);
    await tester.tap(find.byKey(const Key('add.done')));
    await tester.pumpAndSettle();
    expect(find.text('cameras'), findsOneWidget);
  });

  testWidgets('back from a later Add camera goes to the cameras', (
    tester,
  ) async {
    await open(tester, firstRun: false);
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(find.text('cameras'), findsOneWidget);
    expect(phone.calls, isNot(contains('erase')));
    expect(sessions.hasHub, isTrue);
  });
}
