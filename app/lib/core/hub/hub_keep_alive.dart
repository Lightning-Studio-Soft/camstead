import 'package:camstead/core/desktop/desktop_shell.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter/services.dart';

/// What keeps the hub running reports ([HubKeepAlive.status]).
class KeepAliveStatus extends Equatable {
  const KeepAliveStatus({
    this.running = false,
    this.batteryUnrestricted = false,
    this.loginItem,
    this.tray = true,
    this.keepAwake = false,
    this.incoming,
  });

  factory KeepAliveStatus.fromMap(Map<Object?, Object?> m) => KeepAliveStatus(
    running: m['running'] == true,
    batteryUnrestricted: m['batteryUnrestricted'] == true,
  );

  /// The service is up (its notification shows) and holds the hub; on a
  /// computer, the app keeps running when its window closes.
  final bool running;

  /// Android won't put the app to sleep to save battery (always true on a
  /// computer).
  final bool batteryUnrestricted;

  /// A computer: whether the app opens at login. Null on phones.
  final LoginItemState? loginItem;

  /// A computer: the tray or menu-bar item shows (false: GNOME without
  /// the AppIndicator extension). True on phones, which have none to miss.
  final bool tray;

  /// A computer: it doesn't sleep while it's the hub.
  final bool keepAwake;

  /// Windows: phones at home may reach it through the firewall (the
  /// hub's rules were added). Null elsewhere.
  final bool? incoming;

  @override
  List<Object?> get props => [
    running,
    batteryUnrestricted,
    loginItem,
    tray,
    keepAwake,
    incoming,
  ];
}

/// When this device is the hub of the home ("Use as hub", ADR 0018), what
/// keeps the hub running with the app's window gone and after a restart:
/// Android's foreground service (`android/…/hub/HubService.kt`, started
/// from the same config the app uses), or a computer's tray and login
/// item ([DesktopHubKeepAlive], ADR 0109).
abstract interface class HubKeepAlive {
  /// This platform can keep the hub running (Android, computers).
  bool get available;

  /// Starts it (or gives it a new config); Android remembers [config] for
  /// reboots.
  Future<void> start(String config);

  /// Stops it and forgets the config. The hub itself keeps running while
  /// the app does.
  Future<void> stop();

  Future<KeepAliveStatus> status();

  /// Android's battery settings, where the owner lets Camstead run
  /// unrestricted; a computer's login items page.
  Future<void> openBatterySettings();

  /// A computer: keeps it awake while it's the hub, or lets it sleep.
  /// False when it can't be held here.
  Future<bool> setKeepAwake({required bool on});

  /// A computer: opens the app at login while it's the hub, or not.
  Future<LoginItemState?> setOpenAtLogin({required bool on});

  /// A computer: lets phones at home reach it through the firewall
  /// (Windows asks for an administrator once). True when they can, or when
  /// there's nothing to do here.
  Future<bool> allowIncoming();
}

class AndroidHubKeepAlive implements HubKeepAlive {
  static const _channel = MethodChannel('camstead/hub_keep_alive');

  @override
  bool get available => PlatformCaps.current.hubKeepAliveService;

  @override
  Future<void> start(String config) =>
      _channel.invokeMethod<void>('start', config);

  @override
  Future<void> stop() => _channel.invokeMethod<void>('stop');

  @override
  Future<KeepAliveStatus> status() async => KeepAliveStatus.fromMap(
    await _channel.invokeMethod<Map<Object?, Object?>>('status') ?? const {},
  );

  @override
  Future<void> openBatterySettings() =>
      _channel.invokeMethod<void>('openBatterySettings');

  @override
  Future<bool> setKeepAwake({required bool on}) async => false;

  @override
  Future<LoginItemState?> setOpenAtLogin({required bool on}) async => null;

  @override
  Future<bool> allowIncoming() async => true;
}

/// A computer as the hub of the home (ADR 0109): while it is, closing the
/// window hides it, a tray (Windows, Linux) or menu-bar (macOS) item opens
/// it, pairs a phone or quits, and the app opens hidden at login, so the
/// hub inside it runs again after a restart. Optionally the computer
/// doesn't sleep.
class DesktopHubKeepAlive implements HubKeepAlive {
  DesktopHubKeepAlive({
    required DesktopShell shell,
    required LocalPrefs prefs,
    required TrayMenu Function() menu,
    required this.tcpPort,
    required this.udpPort,
    this.firewall = false,
  }) : _shell = shell,
       _prefs = prefs,
       _menu = menu;

  final DesktopShell _shell;
  final LocalPrefs _prefs;
  final TrayMenu Function() _menu;

  /// The hub's ports, for the firewall.
  final int tcpPort;
  final int udpPort;

  /// Windows: the app adds the firewall's rules ([allowIncoming]).
  final bool firewall;

  var _running = false;
  var _tray = false;
  var _awake = false;

  @override
  bool get available => true;

  bool get _openAtLogin => _prefs.getBool(LocalPrefs.kHubOpenAtLogin) ?? true;
  bool get _keepAwake => _prefs.getBool(LocalPrefs.kHubKeepAwake) ?? false;

  /// Each start in home mode, also hidden at login: the tray, the window
  /// that hides, the login item (unless the owner turned it off), and
  /// keep awake when it's on.
  @override
  Future<void> start(String config) async {
    _running = true;
    await _shell.setKeepRunning(on: true);
    _tray = await _shell.setTray(_menu());
    if (!_tray) Log.w('desktop-hub', 'no tray on this desktop');
    if (_openAtLogin && await _shell.openAtLogin() == LoginItemState.off) {
      await _shell.setOpenAtLogin(on: true);
    }
    if (_keepAwake && !_awake) _awake = await _shell.setKeepAwake(on: true);
  }

  /// This computer only again: the window quits the app, no tray, no
  /// login item, sleep as usual.
  @override
  Future<void> stop() async {
    _running = false;
    await _shell.setKeepRunning(on: false);
    await _shell.setTray(null);
    _tray = false;
    await _shell.setOpenAtLogin(on: false);
    if (_awake) await _shell.setKeepAwake(on: false);
    _awake = false;
  }

  @override
  Future<KeepAliveStatus> status() async => KeepAliveStatus(
    running: _running,
    batteryUnrestricted: true,
    loginItem: await _shell.openAtLogin(),
    tray: _tray,
    keepAwake: _keepAwake && _awake,
    incoming: firewall
        ? (_prefs.getBool(LocalPrefs.kHubFirewall) ?? false)
        : null,
  );

  @override
  Future<void> openBatterySettings() => _shell.openLoginItemSettings();

  @override
  Future<bool> setKeepAwake({required bool on}) async {
    await _prefs.setBool(LocalPrefs.kHubKeepAwake, value: on);
    if (!_running) return false;
    if (on == _awake) return _awake;
    final held = await _shell.setKeepAwake(on: on);
    _awake = on && held;
    return on && held;
  }

  @override
  Future<LoginItemState?> setOpenAtLogin({required bool on}) async {
    await _prefs.setBool(LocalPrefs.kHubOpenAtLogin, value: on);
    return await _shell.setOpenAtLogin(on: on && _running);
  }

  @override
  Future<bool> allowIncoming() async {
    if (_prefs.getBool(LocalPrefs.kHubFirewall) ?? false) return true;
    final ok = await _shell.allowIncoming(tcpPort: tcpPort, udpPort: udpPort);
    if (ok) await _prefs.setBool(LocalPrefs.kHubFirewall, value: true);
    return ok;
  }
}

/// iOS and tests: nothing keeps the hub running.
class NoHubKeepAlive implements HubKeepAlive {
  const NoHubKeepAlive();

  @override
  bool get available => false;

  @override
  Future<void> start(String config) async {}

  @override
  Future<void> stop() async {}

  @override
  Future<KeepAliveStatus> status() async => const KeepAliveStatus();

  @override
  Future<void> openBatterySettings() async {}

  @override
  Future<bool> setKeepAwake({required bool on}) async => false;

  @override
  Future<LoginItemState?> setOpenAtLogin({required bool on}) async => null;

  @override
  Future<bool> allowIncoming() async => true;
}
