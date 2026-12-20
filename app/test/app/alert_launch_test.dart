import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/design/cs_list_detail.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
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
import 'package:camstead/features/cameras/presentation/screens/cameras_screen.dart';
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

  late FakeHubRepository opened;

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
    Size size = const Size(1170, 2532),
    double ratio = 3,
  }) async {
    addTearDown(PlatformCaps.debugOverride(const PlatformCaps(AppOs.ios)));
    // Its timer runs on the real clock here: a busy machine would reach it.
    final limit = launchLimit;
    launchLimit = const Duration(minutes: 5);
    addTearDown(() => launchLimit = limit);
    tester.view
      ..physicalSize = size
      ..devicePixelRatio = ratio;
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
        }) => opened = fakeHub(),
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
    // Home and the helper at once, as for a ring (ADR 0125).
    expect(opened.hurried, contains(Duration.zero));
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

  testWidgets('a ring tapped in full screen: Talk and Dismiss over the video', (
    tester,
  ) async {
    await start(tester);
    await settle(tester);
    final service = GetIt.I<PushService>();
    Future<void> tap([String? action]) async {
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
    }

    await tap();
    BlocProvider.of<LiveCubit>(tester.element(find.byType(CameraView)))
        .dismissRing();
    await settle(tester);
    await tester.tap(find.byKey(const Key('live.fullscreen')).hitTestable());
    await settle(tester);
    expect(find.bySemanticsLabel('Exit full screen'), findsWidgets);
    expect(find.byKey(const Key('live.ringBar')), findsNothing);
    // The ring's tap, in full screen: the same page, the bar over the video.
    await tap();
    expect(_top(), '/camera/$_camera?ring=1', reason: 'no second page');
    expect(find.byType(CameraView), findsOneWidget);
    expect(find.byKey(const Key('live.ringBar')), findsOneWidget);
    expect(find.bySemanticsLabel('Exit full screen'), findsWidgets);
    // Answer from the alert: talking at once, full screen stays.
    await tap(RingAlerts.answer);
    expect(find.byKey(const Key('live.ringBar')), findsNothing);
    expect(find.bySemanticsLabel('Exit full screen'), findsWidgets);
    // Rung again, then Dismiss: the bar goes, the video stays full screen on
    // the same page (the person was watching this camera before the ring).
    BlocProvider.of<LiveCubit>(tester.element(find.byType(CameraView)))
        .dismissRing();
    await tap();
    expect(find.byKey(const Key('live.ringBar')), findsOneWidget);
    await tester.tap(find.byKey(const Key('live.ringDismiss')));
    await settle(tester);
    expect(find.byKey(const Key('live.ringBar')), findsNothing);
    expect(find.byType(CameraView), findsOneWidget);
    expect(find.bySemanticsLabel('Exit full screen'), findsWidgets);
    expect(_top(), '/camera/$_camera?ring=1');
    // The camera and its page are still there: Back goes Home.
    await backToHome(tester);
    await close(tester);
  });

  /// A ring tapped while App lock is on waits for the unlock, then reaches
  /// the page open under it: the lock turns tickers off until the frame
  /// after unlocking, so nothing may read them then (2026-12-17).
  group('App lock over an open camera page', () {
    Future<void> lockedRing(
      WidgetTester tester, {
      required String first,
      required bool alertOpened,
    }) async {
      await start(tester);
      await settle(tester);
      final service = GetIt.I<PushService>();
      Future<void> tap() async {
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
      }

      final lock = GetIt.I<AppLockCubit>();
      if (alertOpened) {
        await tap();
        BlocProvider.of<LiveCubit>(tester.element(find.byType(CameraView)))
            .dismissRing();
        await settle(tester);
        expect(find.byKey(const Key('live.ringBar')), findsNothing);
      } else {
        unawaited(GetIt.I<GoRouter>().push<void>('/camera/$_camera'));
        await settle(tester);
      }
      expect(_top(), first);
      lock.emit(lock.state.copyWith(locked: true));
      await settle(tester);
      await tap();
      expect(_top(), first, reason: 'waits for the unlock');
      lock.emit(lock.state.copyWith(locked: false));
      await settle(tester);
      expect(_top(), first, reason: 'no second page');
      expect(find.byType(CameraView, skipOffstage: false), findsOneWidget);
      expect(find.byKey(const Key('live.ringBar')), findsOneWidget);
      await close(tester);
    }

    testWidgets(
      'the page opened by hand: the ring after unlock reaches it',
      (tester) =>
          lockedRing(tester, first: '/camera/$_camera', alertOpened: false),
    );

    testWidgets(
      'the page the alert opened: the next ring reaches it',
      (tester) => lockedRing(
        tester,
        first: '/camera/$_camera?ring=1',
        alertOpened: true,
      ),
    );
  });

  testWidgets('a ring while Back closes the page opens the page again', (
    tester,
  ) async {
    await start(tester);
    await settle(tester);
    final service = GetIt.I<PushService>();
    unawaited(GetIt.I<GoRouter>().push<void>('/camera/$_camera'));
    await settle(tester);
    GetIt.I<GoRouter>().pop();
    // Mid-animation: the page is going, and must not take the ring.
    await tester.pump(const Duration(milliseconds: 100));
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
    expect(find.byKey(const Key('live.ringBar')), findsOneWidget);
    await backToHome(tester);
    await close(tester);
  });

  group('a wide window (ADR 0108): the camera beside the list', () {
    const wide = Size(1600, 1000);

    /// The cameras' list with [id] open beside it, then a ring tap.
    Future<Future<PushOpen> Function([String? action])> wideWith(
      WidgetTester tester, {
      required String id,
    }) async {
      await start(tester, size: wide, ratio: 1);
      await settle(tester);
      expect(_top(), '/cameras');
      BlocProvider.of<CsSelection<String>>(
        tester.element(find.byType(CamerasView)),
      ).select(id);
      await settle(tester);
      final service = GetIt.I<PushService>();
      Future<PushOpen> ring([String? action]) async {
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

      return ring;
    }

    LiveCubit shown(WidgetTester tester) =>
        BlocProvider.of<LiveCubit>(tester.element(find.byType(CameraView)));

    testWidgets('a ring for the camera in the pane: the pane, no second page', (
      tester,
    ) async {
      final tap = await wideWith(tester, id: '$_camera');
      expect(find.byType(CameraView), findsOneWidget);
      await tap();
      expect(_top(), '/cameras', reason: 'no second page');
      expect(find.byType(CameraView), findsOneWidget, reason: 'one session');
      expect(find.byKey(const Key('live.ringBar')), findsOneWidget);
      // Dismissed, then rung again: the bar is back; Answer talks.
      shown(tester).dismissRing();
      await settle(tester);
      expect(find.byKey(const Key('live.ringBar')), findsNothing);
      await tap();
      expect(find.byKey(const Key('live.ringBar')), findsOneWidget);
      await tap(RingAlerts.answer);
      expect(find.byKey(const Key('live.ringBar')), findsNothing);
      expect(_top(), '/cameras');
      expect(find.byType(CameraView), findsOneWidget);
      await close(tester);
    });

    testWidgets(
      'a ring tapped with the pane in full screen: Talk and Dismiss',
      (tester) async {
        final tap = await wideWith(tester, id: '$_camera');
        await tester.tap(
          find.byKey(const Key('live.fullscreen')).hitTestable(),
        );
        await settle(tester);
        expect(find.bySemanticsLabel('Exit full screen'), findsWidgets);
        expect(find.byKey(const Key('live.ringBar')), findsNothing);
        await tap();
        expect(_top(), '/cameras', reason: 'no second page');
        expect(find.byType(CameraView), findsOneWidget, reason: 'one session');
        expect(shown(tester).state.ringing, isTrue);
        // One bar, the full screen's, over the video.
        expect(find.byKey(const Key('live.ringBar')), findsOneWidget);
        await tester.tap(find.byKey(const Key('live.ringDismiss')));
        await settle(tester);
        // The ring gone, the pane still in full screen over the list.
        expect(find.byKey(const Key('live.ringBar')), findsNothing);
        expect(find.bySemanticsLabel('Exit full screen'), findsWidgets);
        expect(shown(tester).state.ringing, isFalse);
        expect(_top(), '/cameras');
        expect(find.byType(CameraView), findsOneWidget);
        await close(tester);
      },
    );

    testWidgets("a ring for another camera than the pane's: its own page", (
      tester,
    ) async {
      final tap = await wideWith(tester, id: DemoHub.doorId);
      await tap();
      expect(_top(), '/camera/$_camera?ring=1');
      expect(shown(tester).state.cameraId, '$_camera');
      expect(find.byKey(const Key('live.ringBar')), findsOneWidget);
      await backToHome(tester);
      await close(tester);
    });

    testWidgets('the pane covered by a page: the page on top takes the ring', (
      tester,
    ) async {
      final tap = await wideWith(tester, id: '$_camera');
      // The camera's page by hand, over the list, whose pane shows it too.
      unawaited(GetIt.I<GoRouter>().push<void>('/camera/$_camera'));
      await settle(tester);
      expect(_top(), '/camera/$_camera');
      // The pane beside the list is built again under it (another camera
      // and back here), after the page: its page is the newest of the camera.
      final selection = BlocProvider.of<CsSelection<String>>(
        tester.element(find.byType(CamerasView, skipOffstage: false)),
      )..select(DemoHub.doorId);
      await settle(tester);
      selection.select('$_camera');
      await settle(tester);
      expect(_top(), '/camera/$_camera');
      await tap();
      expect(_top(), '/camera/$_camera', reason: 'no second page');
      expect(shown(tester).state.ringing, isTrue, reason: 'the page on top');
      expect(find.byKey(const Key('live.ringBar')), findsOneWidget);
      GetIt.I<GoRouter>().pop();
      await settle(tester);
      expect(_top(), '/cameras');
      await close(tester);
    });
  });
}

String _top() => GetIt.I<GoRouter>().state.uri.toString();
