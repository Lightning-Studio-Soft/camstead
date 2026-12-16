import 'package:camstead/core/desktop/desktop_shell.dart';
import 'package:camstead/core/di/core_module.dart';
import 'package:camstead/core/hub/hub_keep_alive.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_desktop_shell.dart';

const _menu = TrayMenu(
  tooltip: 'Camstead hub',
  open: 'Open Camstead',
  pairPhone: 'Pair a phone',
  quit: 'Quit Camstead',
);

/// A computer as the hub (ADR 0109): what keeps the hub running when the
/// window closes and after a restart.
void main() {
  late LocalPrefs prefs;
  late FakeDesktopShell shell;

  DesktopHubKeepAlive keepAlive({bool firewall = false}) => DesktopHubKeepAlive(
    shell: shell,
    prefs: prefs,
    menu: () => _menu,
    tcpPort: 8443,
    udpPort: 8555,
    firewall: firewall,
  );

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    prefs = await LocalPrefs.open();
    shell = FakeDesktopShell();
  });

  test(
    'home mode: the window hides, the tray shows, it opens at login',
    () async {
      final k = keepAlive();
      expect(k.available, isTrue);
      await k.start('{}');
      expect(shell.keepRunning, isTrue);
      expect(shell.tray, _menu);
      expect(shell.login, LoginItemState.on);
      expect(
        shell.calls,
        isNot(contains('awake:true')),
        reason: 'off by default',
      );
      final s = await k.status();
      expect(
        s,
        const KeepAliveStatus(
          running: true,
          batteryUnrestricted: true,
          loginItem: LoginItemState.on,
          tray: true,
        ),
      );
    },
  );

  test(
    'every start puts back what was undone, not what the owner turned off',
    () async {
      final k = keepAlive();
      await k.start('{}');
      // Turned off in Settings → Hub: the next start (at login) leaves it.
      await k.setOpenAtLogin(on: false);
      expect(shell.login, LoginItemState.off);
      await k.start('{}');
      expect(shell.login, LoginItemState.off);
      await k.setOpenAtLogin(on: true);
      expect(shell.login, LoginItemState.on);
      // Approval pending (a Mac's Login Items): left as it is.
      shell.login = LoginItemState.needsApproval;
      await k.start('{}');
      expect(shell.calls.where((c) => c == 'login:true'), hasLength(2));
    },
  );

  test('a desktop with no tray says so; the window still hides', () async {
    shell.trayShows = false;
    final k = keepAlive();
    await k.start('{}');
    expect(shell.keepRunning, isTrue);
    expect((await k.status()).tray, isFalse);
  });

  test('keep awake: held only while it is the hub, and remembered', () async {
    final k = keepAlive();
    expect(await k.setKeepAwake(on: true), isFalse, reason: 'not the hub yet');
    expect(prefs.getBool(LocalPrefs.kHubKeepAwake), isTrue);
    await k.start('{}');
    expect(shell.awake, isTrue, reason: 'the start holds it');
    expect((await k.status()).keepAwake, isTrue);
    expect(await k.setKeepAwake(on: false), isFalse);
    expect(shell.awake, isFalse);
    // A computer that can't hold it shows the switch off.
    shell.holdsAwake = false;
    expect(await k.setKeepAwake(on: true), isFalse);
    expect((await k.status()).keepAwake, isFalse);
  });

  test(
    'this computer only again: no tray, no login item, sleep as usual',
    () async {
      await prefs.setBool(LocalPrefs.kHubKeepAwake, value: true);
      final k = keepAlive();
      await k.start('{}');
      shell.calls.clear();
      await k.stop();
      expect(shell.calls, [
        'keepRunning:false',
        'tray:off',
        'login:false',
        'awake:false',
      ]);
      expect((await k.status()).running, isFalse);
    },
  );

  test(
    'Windows: the firewall is asked once, and asked again after a no',
    () async {
      final k = keepAlive(firewall: true);
      shell.allows = false;
      expect(await k.allowIncoming(), isFalse);
      expect((await k.status()).incoming, isFalse);
      shell.allows = true;
      expect(await k.allowIncoming(), isTrue);
      expect(await k.allowIncoming(), isTrue);
      expect(shell.calls.where((c) => c.startsWith('incoming')), [
        'incoming:8443/8555',
        'incoming:8443/8555',
      ], reason: 'not again once allowed');
      expect((await k.status()).incoming, isTrue);
      // Elsewhere nothing is asked here.
      expect((await keepAlive().status()).incoming, isNull);
    },
  );

  test('the tray menu speaks the app strings', () {
    final m = trayMenu();
    expect(m.toMap(), {
      'tooltip': 'Camstead hub',
      'open': 'Open Camstead',
      'pair': 'Pair a phone',
      'quit': 'Quit Camstead',
    });
  });

  test('phones keep their own: Android a service, iOS nothing', () async {
    const none = NoHubKeepAlive();
    expect(none.available, isFalse);
    expect(await none.setOpenAtLogin(on: true), isNull);
    expect(await none.allowIncoming(), isTrue);
    final android = AndroidHubKeepAlive();
    expect(await android.setKeepAwake(on: true), isFalse);
    // Off in host tests whatever the OS (no plugin there).
    addTearDown(
      PlatformCaps.debugOverride(
        const PlatformCaps(AppOs.android, native: false),
      ),
    );
    expect(android.available, isFalse);
  });
}
