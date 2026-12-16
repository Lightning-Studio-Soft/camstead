import 'dart:async';

import 'package:camstead/core/desktop/desktop_shell.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/logging/log.dart';

/// What the tray or menu-bar item's menu does while this computer is the
/// hub (ADR 0109): Open brings the window back, Pair a phone opens the
/// hub's QR (its hub the active one first), Quit stops the hub cleanly
/// (recordings close their segments) and quits.
class DesktopHubTray {
  DesktopHubTray({
    required DesktopShell shell,
    required PhoneHub phone,
    required HubSessions sessions,
    required this.pairRoute,
    required this.open,
  }) : _shell = shell,
       _phone = phone,
       _sessions = sessions;

  final DesktopShell _shell;
  final PhoneHub _phone;
  final HubSessions _sessions;

  /// Pair a phone's page.
  final String pairRoute;

  /// Goes to a route (the app's router).
  final void Function(String location) open;

  /// This launch was at login while it's the hub: the window stays
  /// hidden.
  bool startedHidden = false;

  StreamSubscription<TrayAction>? _sub;
  var _quitting = false;

  void start() => _sub ??= _shell.actions.listen((a) => unawaited(handle(a)));

  Future<void> handle(TrayAction action) async {
    switch (action) {
      case TrayAction.open:
        await _shell.showWindow();
      case TrayAction.pairPhone:
        await _shell.showWindow();
        final id = _phone.hubId;
        if (id == null) return;
        if (_sessions.activeHub?.id != id || _sessions.isDemo) {
          await _sessions.switchTo(id);
        }
        open(pairRoute);
      case TrayAction.quit:
        if (_quitting) return;
        _quitting = true;
        try {
          await _phone.stop();
        } on Object catch (e) {
          Log.w('desktop-hub', 'the hub did not stop cleanly', e);
        }
        await _shell.quit();
    }
  }

  Future<void> dispose() async {
    await _sub?.cancel();
    _sub = null;
  }
}
