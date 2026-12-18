import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/push/alert_actions.dart';
import 'package:camstead/core/push/alert_launch.dart';
import 'package:camstead/core/push/push_cipher.dart';
import 'package:camstead/core/push/push_delivery.dart';
import 'package:camstead/core/push/push_service.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:camstead/features/lock/domain/lock_secret.dart';
import 'package:camstead/features/lock/domain/lock_settings.dart';
import 'package:camstead/features/lock/presentation/cubit/app_lock_cubit.dart';
import 'package:camstead/features/lock/presentation/screens/lock_screen.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

import '../core/hub/real_hub_repository_test.dart' show home;
import '../features/lock/lock_fakes.dart';
import '../helpers/fakes.dart';
import '../helpers/test_app.dart';

Map<String, dynamic> _fixture(String name) => (jsonDecode(
  File('../contracts/fixtures/push/$name.json').readAsStringSync(),
) as Map).cast<String, dynamic>();

final Map<String, dynamic> _ring = _fixture('ring');
final Map<String, dynamic> _alert = _fixture('event');
final Object? _camera =
    ((_ring['plaintext'] as Map)['event'] as Map)['cameraId'];
final Object? _event = ((_alert['plaintext'] as Map)['event'] as Map)['id'];
final Object? _alertCamera =
    ((_alert['plaintext'] as Map)['event'] as Map)['cameraId'];

const _env = Env(
  name: 'test',
  devMenu: true,
  demoLiveEvents: false,
  pushEnabled: true,
  firebaseIos: FirebaseIos(
    apiKey: 'k',
    appId: 'a',
    senderId: 's',
    projectId: 'p',
  ),
);

final _other = PairedHub(
  id: 'other-hub',
  name: 'Cabin',
  addresses: home.addresses,
  fingerprint: home.fingerprint,
  publicKey: home.publicKey,
  deviceId: 'd2',
  role: home.role,
  pairedAt: home.pairedAt,
);

/// The whole app on an iPhone, closed, then started by an alert: the first
/// frame a person sees is the alert's page, and Back goes Home.
void main() {
  final messenger =
      TestWidgetsFlutterBinding.ensureInitialized().defaultBinaryMessenger;
  tearDown(() {
    messenger.setMockMethodCallHandler(alertActionsChannel, null);
    return resetTestApp();
  });

  /// Starts the app and stops at the first frame sent to the screen.
  /// Returns where the app is then, and how many frames it took.
  Future<(String, int)> start(
    WidgetTester tester, {
    Map<String, dynamic>? push,
    String? action,
    List<PairedHub>? hubs,
    String? active,
    bool locked = false,
    bool late = false,
  }) async {
    addTearDown(PlatformCaps.debugOverride(const PlatformCaps(AppOs.ios)));
    // Its timer runs on the real clock here: a busy machine would reach it.
    final limit = launchLimit;
    launchLimit = const Duration(minutes: 5);
    addTearDown(() => launchLimit = limit);
    tester.view
      ..physicalSize = const Size(1170, 2532)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    var asked = 0;
    messenger.setMockMethodCallHandler(alertActionsChannel, (call) async {
      if (call.method != 'launch' || push == null) return null;
      // What AlertActions.swift does: given once.
      if (++asked != (late ? 2 : 1)) return null;
      return {'v': '1', 'ciphertext': push['ciphertext'], 'action': ?action};
    });
    final secrets = MemorySecretStore();
    final binding = RendererBinding.instance..resetFirstFrameSent();
    final app = await tester.runAsync(() async {
      await secrets.write(PushCipher.seedKey, _ring['deviceSeed'] as String);
      final db = AppDatabase.memory();
      final store = HubStore(dao: db.hubsDao, secrets: secrets);
      for (final h in hubs ?? [home]) {
        await store.save(h, 'token-${h.id}');
      }
      final prefs = <String, Object>{LocalPrefs.kActiveHub: ?active};
      if (locked) {
        final credential = await LockSecrets(hasher: FakeHasher())
            .create(LockMethod.pin, '1234');
        await secrets.write('lock.credential', jsonEncode(credential.toJson()));
        prefs['lock.settings'] = jsonEncode(
          const LockSettings(enabled: true).toJson(),
        );
      }
      return await buildTestApp(
        env: _env,
        prefs: prefs,
        secrets: secrets,
        database: db,
        openHub: (
          hub,
          token, {
          required onAddressChanged,
          required onUnauthorized,
          required onReachChanged,
        }) => fakeHub(),
      );
    });
    await tester.pumpWidget(app!);
    var frames = 1;
    while (!binding.sendFramesToEngine && frames < 60) {
      // The hubs come from the database, outside the fake clock.
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 2)),
      );
      await tester.pump(const Duration(milliseconds: 16));
      frames++;
    }
    return (_top(), frames);
  }

  Future<void> close(WidgetTester tester) async {
    await GetIt.I<PushService>().dispose();
    await closeTestApp(tester);
  }

  Future<void> backToHome(WidgetTester tester) async {
    GetIt.I<GoRouter>().pop();
    await settle(tester);
    expect(_top(), '/cameras');
    expect(find.byKey(const Key('cameras.mode')), findsOneWidget);
  }

  testWidgets('a ring: its camera first, at rest; Back goes Home', (
    tester,
  ) async {
    final (top, frames) = await start(
      tester,
      push: _ring,
      action: RingAlerts.answer,
    );
    expect(top, '/camera/$_camera?answer=1');
    expect(frames, lessThan(10));
    final page = ModalRoute.of(tester.element(find.byType(CameraView)))!;
    expect(page.animation!.value, 1, reason: 'no transition from Home');
    // Home is under it, not drawn.
    expect(find.byKey(const Key('cameras.mode')), findsNothing);
    await settle(tester);
    await backToHome(tester);
    await close(tester);
  });

  testWidgets('a button iOS reports after the first ask: its camera first', (
    tester,
  ) async {
    final (top, _) = await start(
      tester,
      push: _ring,
      action: RingAlerts.answer,
      late: true,
    );
    expect(top, '/camera/$_camera?answer=1');
    expect(find.byKey(const Key('cameras.mode')), findsNothing);
    await settle(tester);
    await backToHome(tester);
    await close(tester);
  });

  testWidgets('an ordinary alert: its event first', (tester) async {
    final (top, _) = await start(tester, push: _alert);
    expect(top, '/event/$_event');
    expect(find.byKey(const Key('cameras.mode')), findsNothing);
    await settle(tester);
    await backToHome(tester);
    await close(tester);
  });

  testWidgets('"Alert settings": that camera\'s alerts first', (tester) async {
    final (top, _) = await start(
      tester,
      push: _alert,
      action: EventAlerts.settings,
    );
    expect(top, contains('$_alertCamera'));
    expect(top, contains('alerts'));
    expect(find.byKey(const Key('cameras.mode')), findsNothing);
    await close(tester);
  });

  testWidgets('someone asks to join: the requests first', (tester) async {
    final (top, _) = await start(tester, push: _fixture('notice_pair_request'));
    expect(top, contains('requests'));
    expect(find.byKey(const Key('cameras.mode')), findsNothing);
    await close(tester);
  });

  testWidgets("another hub's alert: that hub, its camera first", (
    tester,
  ) async {
    final (top, _) = await start(
      tester,
      push: _ring,
      hubs: [_other, home],
      active: _other.id,
    );
    expect(top, '/camera/$_camera?ring=1');
    expect(GetIt.I<HubSessions>().activeHub?.id, home.id);
    await settle(tester);
    await backToHome(tester);
    await close(tester);
  });

  testWidgets('a forgotten hub: Home, without a wait', (tester) async {
    final (top, frames) = await start(tester, push: _ring, hubs: [_other]);
    expect(top, '/cameras');
    expect(frames, lessThan(5));
    await close(tester);
  });

  testWidgets('Snooze opens nothing', (tester) async {
    final (top, frames) = await start(
      tester,
      push: _alert,
      action: EventAlerts.snooze,
    );
    expect(top, '/cameras');
    expect(frames, lessThan(5));
    await close(tester);
  });

  testWidgets('no alert: the very first frame is drawn', (tester) async {
    final (top, frames) = await start(tester);
    expect(top, '/cameras');
    expect(frames, 1);
    await close(tester);
  });

  testWidgets('locked: the lock at once, the camera only after it', (
    tester,
  ) async {
    final (top, frames) = await start(
      tester,
      push: _ring,
      action: RingAlerts.answer,
      locked: true,
    );
    expect(frames, 1);
    expect(top, '/cameras');
    expect(find.byType(LockScreen), findsOneWidget);
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 50)),
    );
    await settle(tester);
    expect(_top(), '/cameras', reason: 'waits for the person');
    expect(find.byType(CameraView), findsNothing);

    // The PIN is checked off the fake clock (the real hasher).
    GetIt.I<AppLockCubit>().emit(
      GetIt.I<AppLockCubit>().state.copyWith(locked: false),
    );
    await settle(tester);
    expect(_top(), '/camera/$_camera?answer=1');
    await settle(tester);
    await backToHome(tester);
    await close(tester);
  });

  testWidgets('the app already open: an alert opens over it, as before', (
    tester,
  ) async {
    await start(tester);
    await settle(tester);
    final service = GetIt.I<PushService>();
    expect(service.launch, isNull);
    final open = PushOpen.parse(
      (await tester.runAsync<String?>(
        () => service.delivery.opened({
          'v': '1',
          'ciphertext': _ring['ciphertext'],
        }),
      ))!,
    )!;
    service.onTap(open);
    await settle(tester);
    expect(_top(), '/camera/$_camera?ring=1');
    // A tap on the ring itself: the door first, Talk and Dismiss over it.
    expect(find.byKey(const Key('live.ringBar')), findsOneWidget);
    await backToHome(tester);
    await close(tester);
  });

  testWidgets('a ring tapped again with its page open: Talk and Dismiss back', (
    tester,
  ) async {
    await start(tester);
    await settle(tester);
    final service = GetIt.I<PushService>();
    Future<PushOpen> tap([String? action]) async {
      final open = PushOpen.parse(
        (await tester.runAsync<String?>(
          () => service.delivery.opened({
            'v': '1',
            'ciphertext': _ring['ciphertext'],
          }),
        ))!,
        action: action,
      )!;
      service.onTap(open);
      await settle(tester);
      return open;
    }

    await tap();
    expect(_top(), '/camera/$_camera?ring=1');
    expect(find.byKey(const Key('live.ringBar')), findsOneWidget);
    // Dismissed: the bar is gone and the page stays.
    BlocProvider.of<LiveCubit>(tester.element(find.byType(CameraView)))
        .dismissRing();
    await settle(tester);
    expect(find.byKey(const Key('live.ringBar')), findsNothing);
    // The same ring tapped again: the same page, the bar back.
    await tap();
    expect(_top(), '/camera/$_camera?ring=1');
    expect(find.byType(CameraView), findsOneWidget);
    expect(find.byKey(const Key('live.ringBar')), findsOneWidget);
    // Answer from the alert, with that page open: it answers.
    await tap(RingAlerts.answer);
    expect(find.byType(CameraView), findsOneWidget);
    expect(find.byKey(const Key('live.ringBar')), findsNothing);
    expect(_top(), '/camera/$_camera?ring=1');
    // One page: Back goes Home.
    await backToHome(tester);
    await close(tester);
  });
}

String _top() => GetIt.I<GoRouter>().state.uri.toString();
