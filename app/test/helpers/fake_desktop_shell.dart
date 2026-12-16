import 'dart:async';

import 'package:camstead/core/desktop/desktop_shell.dart';

/// A computer's tray, login item and window (ADR 0109), without a runner.
class FakeDesktopShell implements DesktopShell {
  FakeDesktopShell({
    this.trayShows = true,
    this.login = LoginItemState.off,
    this.holdsAwake = true,
    this.allows = true,
    this.hidden = false,
  });

  /// This desktop shows a tray (false: GNOME without the extension).
  bool trayShows;
  LoginItemState login;
  bool holdsAwake;
  bool allows;
  bool hidden;

  TrayMenu? tray;
  bool keepRunning = false;
  bool awake = false;
  final calls = <String>[];
  final _actions = StreamController<TrayAction>.broadcast();

  /// A tap in the tray's menu.
  void tap(TrayAction action) => _actions.add(action);

  @override
  Stream<TrayAction> get actions => _actions.stream;

  @override
  Future<bool> setTray(TrayMenu? menu) async {
    calls.add(menu == null ? 'tray:off' : 'tray:on');
    tray = menu;
    return menu != null && trayShows;
  }

  @override
  Future<LoginItemState> setOpenAtLogin({required bool on}) async {
    calls.add('login:$on');
    return login = on ? LoginItemState.on : LoginItemState.off;
  }

  @override
  Future<LoginItemState> openAtLogin() async => login;

  @override
  Future<void> setKeepRunning({required bool on}) async {
    calls.add('keepRunning:$on');
    keepRunning = on;
  }

  @override
  Future<bool> setKeepAwake({required bool on}) async {
    calls.add('awake:$on');
    return awake = on && holdsAwake;
  }

  @override
  Future<bool> launchedHidden() async => hidden;

  @override
  Future<void> showWindow() async => calls.add('show');

  @override
  Future<void> closeWindow() async => calls.add('close');

  @override
  Future<void> quit() async => calls.add('quit');

  @override
  Future<void> openLoginItemSettings() async => calls.add('loginItems');

  @override
  Future<bool> allowIncoming({
    required int tcpPort,
    required int udpPort,
  }) async {
    calls.add('incoming:$tcpPort/$udpPort');
    return allows;
  }
}
