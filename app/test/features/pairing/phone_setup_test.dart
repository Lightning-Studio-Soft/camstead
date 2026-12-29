import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:camstead/features/pairing/presentation/cubit/phone_setup_cubit.dart';
import 'package:camstead/features/pairing/presentation/screens/welcome_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_phone_hub.dart';
import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

const String _b64 = fakeB64;

PairedHub _paired(String id) => PairedHub(
  id: id,
  name: 'Home',
  addresses: const [],
  fingerprint: _b64,
  publicKey: _b64,
  deviceId: 'd1',
  role: HubRole.owner,
  pairedAt: testNow,
);

void main() {
  late FakePhoneHub phone;
  late HubSessions sessions;
  late List<PairLink> paired;
  late List<String> renamed;
  Result<PairedHub> pairResult = Ok(_paired('phone-hub'));

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
    sessions = GetIt.I<HubSessions>();
    phone = FakePhoneHub();
    paired = [];
    renamed = [];
    pairResult = Ok(_paired('phone-hub'));
  });
  tearDown(GetIt.I.reset);

  PhoneSetupCubit build() => PhoneSetupCubit(
    phoneHub: phone,
    sessions: sessions,
    pair: (link) async {
      paired.add(link);
      if (pairResult case Ok(:final value)) {
        await sessions.addPaired(value, 'token');
      }
      return pairResult;
    },
    rename: (name) async => renamed.add('$name on ${sessions.activeHub?.id}'),
  );

  group('PhoneSetupCubit', () {
    blocTest<PhoneSetupCubit, PhoneSetupState>(
      'starts the hub in the app and pairs with it as owner',
      build: build,
      act: (c) => c.setUp(),
      expect: () => [
        const PhoneSetupState(status: PhoneSetupStatus.working),
        const PhoneSetupState(status: PhoneSetupStatus.done),
      ],
      verify: (_) {
        expect(phone.calls, ['start', 'pairLink']);
        expect(paired.single.addresses.single.toString(), '127.0.0.1:47443');
        expect(sessions.activeHub?.id, 'phone-hub');
      },
    );

    blocTest<PhoneSetupCubit, PhoneSetupState>(
      'a name for the new home, once it is paired',
      build: build,
      act: (c) => c.setUp(name: 'Cabin'),
      skip: 1,
      expect: () => [const PhoneSetupState(status: PhoneSetupStatus.done)],
      verify: (_) => expect(renamed, ['Cabin on phone-hub']),
    );

    blocTest<PhoneSetupCubit, PhoneSetupState>(
      'no name given, or no pairing: nothing is renamed',
      setUp: () =>
          pairResult = const Err(AppFailure(FailureKind.pairingCodeInvalid)),
      build: build,
      act: (c) async {
        await c.setUp(name: 'Cabin');
        pairResult = Ok(_paired('phone-hub'));
        await c.setUp();
      },
      verify: (c) {
        expect(c.state.status, PhoneSetupStatus.done);
        expect(renamed, isEmpty);
      },
    );

    blocTest<PhoneSetupCubit, PhoneSetupState>(
      'set up before: it shows the phone hub again, no new pairing',
      setUp: () => sessions.addPaired(_paired('phone-hub'), 'token'),
      build: build,
      act: (c) => c.setUp(),
      skip: 1,
      expect: () => [const PhoneSetupState(status: PhoneSetupStatus.done)],
      verify: (_) {
        expect(phone.calls, ['start']);
        expect(paired, isEmpty);
      },
    );

    blocTest<PhoneSetupCubit, PhoneSetupState>(
      'a hub that kept its cameras but lost this phone: owner again',
      setUp: () => phone.devices = 1,
      build: build,
      act: (c) => c.setUp(),
      skip: 1,
      expect: () => [const PhoneSetupState(status: PhoneSetupStatus.done)],
      verify: (_) => expect(phone.calls, ['start', 'unpairAll', 'pairLink']),
    );

    blocTest<PhoneSetupCubit, PhoneSetupState>(
      'the hub not starting is a failure, not a crash',
      setUp: () => phone.startError = StateError('port 47443 is taken'),
      build: build,
      act: (c) => c.setUp(),
      skip: 1,
      verify: (c) {
        expect(c.state.status, PhoneSetupStatus.failed);
        expect(c.state.failure?.message, contains('47443'));
        expect(paired, isEmpty);
      },
    );

    blocTest<PhoneSetupCubit, PhoneSetupState>(
      'a pairing failure says so',
      setUp: () =>
          pairResult = const Err(AppFailure(FailureKind.pairingCodeInvalid)),
      build: build,
      act: (c) => c.setUp(),
      skip: 1,
      expect: () => [
        const PhoneSetupState(
          status: PhoneSetupStatus.failed,
          failure: AppFailure(FailureKind.pairingCodeInvalid),
        ),
      ],
    );
  });

  group('Welcome', () {
    Future<void> pump(WidgetTester tester) async {
      tester.view
        ..physicalSize = const Size(1170, 2532)
        ..devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        themedApp(
          BlocProvider(create: (_) => build(), child: const WelcomeView()),
        ),
      );
      for (var i = 0; i < 10; i++) {
        await tester.pump(const Duration(milliseconds: 100));
      }
    }

    testWidgets('one Get started; Pair is the "I have a hub" link', (
      tester,
    ) async {
      await pump(tester);
      // No hub in this build: Get started opens Set up a hub.
      expect(find.byKey(const Key('welcome.start')), findsOneWidget);
      expect(find.text('Get started'), findsOneWidget);
      expect(
        tester.widget<Text>(find.byKey(const Key('welcome.startHelper'))).data,
        'Starts with a hub at home',
      );
      expect(find.text('I have a hub'), findsOneWidget);
      expect(find.byKey(const Key('welcome.pair')), findsOneWidget);
      expect(find.byKey(const Key('welcome.phoneOnly')), findsNothing);
      expect(find.byKey(const Key('welcome.setUpHub')), findsNothing);
    });

    testWidgets('Get started runs this phone; a failure says so and stays', (
      tester,
    ) async {
      GetIt.I
        ..unregister<PhoneHub>()
        ..registerSingleton<PhoneHub>(phone);
      phone.startError = StateError('no network');
      await pump(tester);
      expect(
        tester.widget<Text>(find.byKey(const Key('welcome.startHelper'))).data,
        'No hub? This phone runs your cameras.',
      );
      await tester.ensureVisible(find.byKey(const Key('welcome.start')));
      await tester.tap(find.byKey(const Key('welcome.start')));
      for (var i = 0; i < 10; i++) {
        await tester.pump(const Duration(milliseconds: 100));
      }
      expect(phone.calls, isNotEmpty, reason: 'this phone, not hub setup');
      expect(find.text("Couldn't start on this phone"), findsOneWidget);
      expect(find.byType(CsToastHost), findsNothing);
      expect(find.byKey(const Key('welcome.start')), findsOneWidget);
    });

    testWidgets("a phone that can't run the hub: one line says why", (
      tester,
    ) async {
      phone.unsupported = true;
      GetIt.I
        ..unregister<PhoneHub>()
        ..registerSingleton<PhoneHub>(phone);
      await pump(tester);
      final button = find.byKey(const Key('welcome.start'));
      await tester.ensureVisible(button);
      // It opens Set up a hub instead (hub_setup_screens_test.dart).
      expect(tester.widget<CsButton>(button).onPressed, isNotNull);
      expect(
        tester.widget<Text>(find.byKey(const Key('welcome.startHelper'))).data,
        "This phone can't run the hub",
      );
      expect(phone.calls, isEmpty, reason: 'nothing calls into the library');
      expect(find.byKey(const Key('welcome.pair')), findsOneWidget);
    });
  });
}
