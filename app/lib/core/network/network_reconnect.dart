import 'dart:async';

import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/network/network_watch.dart';

/// When the phone's network settles on something new, or the app comes
/// back to the front (ADR 0048):
/// - the hub inside the app tries every camera that isn't online now,
///   instead of at the end of its backoff (it shows them as connecting);
/// - the active hub's link checks itself: at home, that the hub still
///   answers; away, whether home answers again (a working remote session
///   stays until it does).
/// Back in front, the active hub's link is hurried at once too, before the
/// network settles (ADR 0125): the session through the helper died while
/// the phone slept, or the phone left home.
/// With no network at all there's nothing to try.
class NetworkReconnect {
  NetworkReconnect({
    required NetworkWatch watch,
    required PhoneHub phone,
    required HubSessions sessions,
  }) : _watch = watch,
       _phone = phone,
       _sessions = sessions;

  final NetworkWatch _watch;
  final PhoneHub _phone;
  final HubSessions _sessions;
  StreamSubscription<NetworkChange>? _sub;
  StreamSubscription<void>? _returns;

  void start() {
    _sub ??= _watch.changes.listen((c) => unawaited(_changed(c)));
    _returns ??= _watch.returns.listen((_) {
      if (_sessions.isDemo) return;
      _sessions.active?.hurry(helperAfter: HubRepository.homeHeadStart);
    });
  }

  Future<void> _changed(NetworkChange change) async {
    if (!change.reconnects) return;
    if (_phone.available && _phone.hubId != null) {
      // Back in front: iOS may have closed its port meanwhile.
      if (change.resumed) await _phone.revive();
      await _phone.networkChanged();
    }
    if (!_sessions.isDemo) _sessions.active?.networkChanged();
  }

  Future<void> dispose() async {
    await _sub?.cancel();
    await _returns?.cancel();
  }
}
