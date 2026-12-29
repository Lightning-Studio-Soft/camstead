import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:camstead/features/pairing/data/pairing_repository.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

import '../helpers/fake_phone_hub.dart';
import '../helpers/fakes.dart';
import '../helpers/test_app.dart';

PairedHub _paired(String id) => PairedHub(
  id: id,
  name: 'Home',
  addresses: const [],
  fingerprint: fakeB64,
  publicKey: fakeB64,
  deviceId: 'd1',
  role: HubRole.owner,
  pairedAt: testNow,
);

class _Pairing implements PairingRepository {
  @override
  Future<Result<PairedHub>> pair(PairLink link) async {
    final hub = _paired('phone-hub');
    await GetIt.I<HubSessions>().addPaired(hub, 'token');
    return Ok(hub);
  }

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

/// Another home in the whole app (ADR 0018 §5): the new home takes over
/// under the open sheet, and Back before a camera is added undoes it.
void main() {
  tearDown(resetTestApp);

  testWidgets('Phone only beside a hub: added, undone, added, switched', (
    tester,
  ) async {
    tester.view
      ..physicalSize = const Size(1170, 4200)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    final phone = FakePhoneHub(canBeHome: false);
    final app = await tester.runAsync(() async {
      final app = await buildTestApp(
        openHub: (
          hub,
          token, {
          required onAddressChanged,
          required onUnauthorized,
          required onReachChanged,
        }) => fakeHub(),
      );
      GetIt.I
        ..unregister<PhoneHub>()
        ..registerSingleton<PhoneHub>(phone)
        ..unregister<PairingRepository>()
        ..registerSingleton<PairingRepository>(_Pairing());
      await GetIt.I<HubSessions>().addPaired(_paired('home-hub'), 'token');
      return app;
    });
    final sessions = GetIt.I<HubSessions>();
    await tester.pumpWidget(app!);
    GetIt.I<GoRouter>().go(AppRoutes.settings);
    await settle(tester);

    Future<void> tap(String key) async {
      await tester.tap(find.byKey(Key(key)));
      await settle(tester);
    }

    Future<void> addCabin() async {
      await tap('settings.pair');
      await tap('addHome.phoneOnly');
      await tester.enterText(find.byKey(const Key('addHome.name')), 'Cabin');
      await tester.pump();
      await tap('addHome.add');
      expect(sessions.activeHub?.name, 'Cabin');
      expect(find.byType(AddCameraView), findsOneWidget);
      expect(find.byKey(const Key('addHome.name')), findsNothing);
    }

    await addCabin();
    await tester.binding.handlePopRoute();
    await settle(tester);
    expect(find.byType(AddCameraView), findsNothing);
    expect(sessions.hubs.single.id, 'home-hub', reason: 'undone');
    expect(phone.calls.last, 'erase');
    expect(find.byKey(const Key('cameras.hubName')), findsOneWidget);

    GetIt.I<GoRouter>().go(AppRoutes.settings);
    await settle(tester);
    await addCabin();
    GetIt.I<GoRouter>().go(AppRoutes.cameras);
    await settle(tester);
    await tap('cameras.hubName');
    expect(find.text('Phone only'), findsOneWidget);
    await tap('hub.home-hub');
    expect(sessions.activeHub?.id, 'home-hub');
    expect(sessions.hubs, hasLength(2));
    await closeTestApp(tester);
  });
}
