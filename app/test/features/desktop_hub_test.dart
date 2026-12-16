import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/desktop/desktop_hub_tray.dart';
import 'package:camstead/core/desktop/desktop_shell.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_keep_alive.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/local_hub_probe.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/hub/phone_hub_key.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:camstead/features/pairing/presentation/cubit/phone_setup_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/pair_phone_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/use_as_hub_cubit.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/fake_desktop_shell.dart';
import '../helpers/fake_phone_hub.dart';
import '../helpers/fakes.dart';
import 'settings/use_as_hub_test.dart' show FakeKeepAlive, NudgedHub, chosen;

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

/// The desktop app as the hub (ADR 0109).
void main() {
  group('its data folder: never the standalone hub', () {
    test('each OS', () {
      expect(
        desktopHubDir(AppOs.macos, {'HOME': '/Users/me'}),
        '/Users/me/Library/Application Support/com.mycamstead.app/hub',
      );
      expect(
        desktopHubDir(AppOs.windows, {
          'LOCALAPPDATA': r'C:\Users\me\AppData\Local',
        }),
        r'C:\Users\me\AppData\Local\Camstead App\hub',
      );
      expect(
        desktopHubDir(AppOs.linux, {
          'HOME': '/home/me',
          'XDG_DATA_HOME': '/data',
        }),
        '/data/camstead/hub',
      );
      expect(
        desktopHubDir(AppOs.linux, {'HOME': '/home/me', 'XDG_DATA_HOME': ''}),
        '/home/me/.local/share/camstead/hub',
      );
      // Without the variable it needs: the app's support folder instead.
      expect(desktopHubDir(AppOs.windows, const {}), isNull);
      expect(desktopHubDir(AppOs.android, {'HOME': '/x'}), isNull);
    });

    test("a hub's ports on a computer, its own on a phone", () async {
      SharedPreferences.setMockInitialValues({});
      final prefs = await LocalPrefs.open();
      NativePhoneHub hub(PhoneHubPorts ports) => NativePhoneHub(
        prefs: prefs,
        key: PhoneHubKey(vault: MemoryHubKeyVault()),
        ports: ports,
      );
      expect(hub(PhoneHubPorts.computer).apiPort, 8443);
      expect(hub(PhoneHubPorts.computer).udpPort, 8555);
      expect(hub(PhoneHubPorts.phone).apiPort, 47443);
    });

    test('Linux without a keyring: off, and it says why', () async {
      SharedPreferences.setMockInitialValues({});
      var keyring = false;
      final hub = NativePhoneHub(
        prefs: await LocalPrefs.open(),
        key: PhoneHubKey(vault: MemoryHubKeyVault()),
        keyring: () => keyring,
      );
      expect(hub.needsKeyring, isTrue);
      expect(hub.available, isFalse);
      expect(hub.unsupported, isTrue);
      await expectLater(hub.start(), throwsA(isA<Object>()));
      keyring = true;
      expect(hub.needsKeyring, isFalse);
    });
  });

  group('a hub already running on this computer', () {
    LocalHubProbe probe(Object? Function() answer) => LocalHubProbe(
      fetch: (uri) async {
        expect(uri.toString(), 'https://127.0.0.1:8443/v1/hub');
        return answer();
      },
    );

    test('a Camstead hub answers: found, by name', () async {
      final found = await probe(
        () => {'id': 'h1', 'name': 'Basement', 'publicKey': fakeB64},
      ).find();
      expect(found, const LocalHub(id: 'h1', name: 'Basement'));
    });

    test("this app's own hub, something else, or nothing: none", () async {
      final hub = {'id': 'mine', 'name': 'Home', 'publicKey': fakeB64};
      expect(await probe(() => hub).find(except: 'mine'), isNull);
      expect(await probe(() => {'status': 'ok'}).find(), isNull);
      expect(await probe(() => 'hello').find(), isNull);
      expect(
        await probe(() => throw const SocketExceptionStandIn()).find(),
        isNull,
      );
      expect(
        await probe(() => {'id': 'h2', 'publicKey': fakeB64}).find(),
        const LocalHub(id: 'h2', name: 'Home'),
      );
    });

    test('nothing listening on the port: none, quickly', () async {
      // A port nothing listens on.
      final none = LocalHubProbe(port: 1);
      expect(await none.find(), isNull);
    });
  });

  group('This computer on Welcome', () {
    late FakePhoneHub phone;
    late HubSessions sessions;
    late List<PairLink> paired;
    late List<String> asked;
    LocalHub? found;

    setUp(() async {
      SharedPreferences.setMockInitialValues({});
      await registerScreenDeps(prefs: await LocalPrefs.open());
      sessions = GetIt.I<HubSessions>();
      phone = FakePhoneHub();
      paired = [];
      asked = [];
      found = null;
    });
    tearDown(GetIt.I.reset);

    PhoneSetupCubit build() => PhoneSetupCubit(
      phoneHub: phone,
      sessions: sessions,
      home: true,
      findLocal: () async {
        asked.add('find');
        return found;
      },
      allowIncoming: () async {
        asked.add('incoming');
        return true;
      },
      pair: (link) async {
        paired.add(link);
        await sessions.addPaired(_paired('phone-hub'), 'token');
        return Ok(_paired('phone-hub'));
      },
    );

    blocTest<PhoneSetupCubit, PhoneSetupState>(
      "sets up like Phone only, then the home's hub, then the firewall",
      build: build,
      act: (c) => c.setUp(),
      expect: () => [
        const PhoneSetupState(status: PhoneSetupStatus.working),
        const PhoneSetupState(status: PhoneSetupStatus.done),
      ],
      verify: (_) {
        expect(phone.calls, ['start', 'pairLink', 'home:true']);
        expect(asked, ['find', 'incoming']);
        expect(phone.home, isTrue);
        // Paired over loopback, before it opens to the home network.
        expect(paired.single.addresses.single.host, '127.0.0.1');
      },
    );

    blocTest<PhoneSetupCubit, PhoneSetupState>(
      'another hub runs here: pair with it, start nothing',
      setUp: () => found = const LocalHub(id: 'other', name: 'Basement'),
      build: build,
      act: (c) => c.setUp(),
      skip: 1,
      expect: () => [
        const PhoneSetupState(
          status: PhoneSetupStatus.found,
          found: LocalHub(id: 'other', name: 'Basement'),
        ),
      ],
      verify: (_) {
        expect(phone.calls, isEmpty);
        expect(paired, isEmpty);
      },
    );

    blocTest<PhoneSetupCubit, PhoneSetupState>(
      'its own hub set up before: no look for another, home again',
      setUp: () async {
        phone.hubId = 'phone-hub';
        await sessions.addPaired(_paired('phone-hub'), 'token');
      },
      build: build,
      act: (c) => c.setUp(),
      skip: 1,
      expect: () => [const PhoneSetupState(status: PhoneSetupStatus.done)],
      verify: (_) {
        expect(asked, ['incoming']);
        expect(phone.calls, ['start', 'home:true']);
      },
    );

    test(
      'the cubit for this device: home and the look on a computer only',
      () async {
        await GetIt.I.unregister<PhoneHub>();
        GetIt.I
          ..registerSingleton<PhoneHub>(phone)
          ..registerSingleton<LocalHubProbe>(
            LocalHubProbe(fetch: (_) async => null),
          )
          ..registerSingleton<HubKeepAlive>(FakeKeepAlive());
        expect(
          thisDeviceSetup(
            caps: const PlatformCaps(AppOs.linux, native: false),
            pair: (_) async => throw UnimplementedError(),
          ).home,
          isTrue,
        );
        expect(
          thisDeviceSetup(
            caps: const PlatformCaps(AppOs.android, native: false),
            pair: (_) async => throw UnimplementedError(),
          ).home,
          isFalse,
        );
        phone.canBeHome = false;
        expect(
          thisDeviceSetup(
            caps: const PlatformCaps(AppOs.windows, native: false),
            pair: (_) async => throw UnimplementedError(),
          ).home,
          isFalse,
          reason: 'no hub library: nothing to keep running',
        );
      },
    );
  });

  group('the tray', () {
    late FakeDesktopShell shell;
    late FakePhoneHub phone;
    late HubSessions sessions;
    late List<String> opened;
    late DesktopHubTray tray;

    setUp(() async {
      SharedPreferences.setMockInitialValues({});
      await registerScreenDeps(prefs: await LocalPrefs.open());
      sessions = GetIt.I<HubSessions>();
      await sessions.addPaired(_paired('other'), 'token');
      await sessions.addPaired(_paired('phone-hub'), 'token');
      await sessions.switchTo('other');
      shell = FakeDesktopShell();
      phone = FakePhoneHub(home: true)..hubId = 'phone-hub';
      opened = [];
      tray = DesktopHubTray(
        shell: shell,
        phone: phone,
        sessions: sessions,
        pairRoute: '/settings/hub/pair-phone',
        open: opened.add,
      )..start();
    });
    tearDown(() async {
      await tray.dispose();
      await GetIt.I.reset();
    });

    test('Open brings the window back', () async {
      shell.tap(TrayAction.open);
      await pumpEventQueue();
      expect(shell.calls, ['show']);
      expect(opened, isEmpty);
    });

    test("Pair a phone: this computer's hub, then its QR", () async {
      shell.tap(TrayAction.pairPhone);
      await pumpEventQueue();
      expect(shell.calls, ['show']);
      expect(sessions.activeHub?.id, 'phone-hub');
      expect(opened, ['/settings/hub/pair-phone']);
    });

    test('Quit stops the hub cleanly first, once', () async {
      shell
        ..tap(TrayAction.quit)
        ..tap(TrayAction.quit);
      await pumpEventQueue();
      expect(phone.calls, ['stop']);
      expect(shell.calls, ['quit']);
    });
  });

  group('Settings → Hub on a computer', () {
    late FakePhoneHub phone;
    late FakeKeepAlive keepAlive;
    late NudgedHub hub;

    setUp(() {
      phone = FakePhoneHub(home: true)..hubId = 'phone-hub';
      keepAlive = FakeKeepAlive()
        ..current = const KeepAliveStatus(
          running: true,
          batteryUnrestricted: true,
          loginItem: LoginItemState.on,
          tray: true,
          incoming: true,
        );
      hub = NudgedHub(chosen);
    });

    UseAsHubCubit build() =>
        UseAsHubCubit(phone: phone, keepAlive: keepAlive, hub: hub);

    blocTest<UseAsHubCubit, UseAsHubState>(
      'its status: login item, tray, firewall',
      build: build,
      act: (c) => c.load(),
      verify: (c) {
        expect(c.state.on, isTrue);
        expect(c.state.loginItem, LoginItemState.on);
        expect(c.state.tray, isTrue);
        expect(c.state.incoming, isTrue);
        expect(c.state.keepAwake, isFalse);
      },
    );

    blocTest<UseAsHubCubit, UseAsHubState>(
      'turning it on asks the firewall',
      setUp: () => phone.home = false,
      build: build,
      act: (c) => c.turnOn(),
      verify: (c) {
        expect(keepAlive.asked, ['incoming']);
        expect(c.state.incoming, isTrue);
        expect(c.state.effect, UseAsHubEffect.on);
      },
    );

    blocTest<UseAsHubCubit, UseAsHubState>(
      'keep awake shows what the computer holds',
      setUp: () => keepAlive.holdsAwake = false,
      build: build,
      act: (c) => c.setKeepAwake(on: true),
      expect: () => [
        const UseAsHubState(on: true, keepAwake: true),
        const UseAsHubState(on: true),
      ],
      verify: (_) => expect(keepAlive.asked, ['awake:true']),
    );

    blocTest<UseAsHubCubit, UseAsHubState>(
      'open at login: on and off; needing approval opens the system page',
      build: build,
      act: (c) async {
        await c.load();
        await c.toggleOpenAtLogin();
        await c.toggleOpenAtLogin();
        keepAlive.current = const KeepAliveStatus(
          running: true,
          loginItem: LoginItemState.needsApproval,
        );
        await c.refreshBattery();
        await c.toggleOpenAtLogin();
      },
      verify: (c) {
        expect(keepAlive.asked, ['login:false', 'login:true']);
        expect(keepAlive.batterySettings, 1);
        expect(c.state.loginItem, LoginItemState.needsApproval);
      },
    );
  });

  group('Pair a phone', () {
    late FakePhoneHub phone;
    late _RequestsHub hub;

    setUp(() {
      phone = FakePhoneHub(home: true)..hubId = 'phone-hub';
      hub = _RequestsHub();
    });

    blocTest<PairPhoneCubit, PairPhoneState>(
      'a QR for 10 minutes, and the asks as they come',
      build: () => PairPhoneCubit(phone: phone, hub: hub, clock: testClock),
      act: (c) async {
        await c.load();
        hub.push(PairRequestArrived(_request('r2')));
        await pumpEventQueue();
        hub.push(const PairRequestClosed('r1', PairRequestState.approved));
        await pumpEventQueue();
      },
      verify: (c) {
        expect(phone.calls, ['pairLink']);
        expect(c.state.link, phoneLink);
        expect(c.state.expiresAt, testNow.add(const Duration(minutes: 10)));
        expect([for (final r in c.state.requests) r.id], ['r2']);
      },
    );

    blocTest<PairPhoneCubit, PairPhoneState>(
      'no link: says so',
      setUp: () => phone.startError = StateError('not running'),
      build: () => PairPhoneCubit(phone: _NoLink(), hub: hub, clock: testClock),
      act: (c) => c.load(),
      verify: (c) => expect(c.state.failed, isTrue),
    );
  });
}

/// Stands in for a socket error from `HttpClient`.
class SocketExceptionStandIn implements Exception {
  const SocketExceptionStandIn();
}

PairRequestInfo _request(String id) => PairRequestInfo(
  id: id,
  deviceName: 'Pixel',
  platform: 'android',
  requestedAt: testNow,
  expiresAt: testNow.add(const Duration(minutes: 10)),
);

class _NoLink extends FakePhoneHub {
  @override
  Future<String> pairLink() async => throw StateError('not running');
}

/// A hub with one request waiting, whose updates the test sends.
class _RequestsHub extends NudgedHub {
  _RequestsHub() : super(chosen);

  @override
  Future<Result<List<PairRequestInfo>>> pairRequests() async =>
      Ok([_request('r1')]);
}
