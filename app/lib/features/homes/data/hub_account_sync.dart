import 'dart:async';

import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/homes/domain/homes_repository.dart';
import 'package:clock/clock.dart';
import 'package:flutter/widgets.dart' show AppLifecycleListener;

/// Tells each paired hub whose phone this is (contracts/homes.md §1a,
/// ADR 0126), so the person comes back on a new phone by signing in. By
/// itself, for anyone signed in, whatever their role: the hub hears it once,
/// with a member ticket only it can use.
///
/// A hub is asked again after [recheck]: its owner may have linked it (or
/// another account) since. One that couldn't be reached, after [retry].
class HubAccountSync {
  HubAccountSync({
    required HubSessions sessions,
    required AccountCubit account,
    required HomesRepository homes,
    required Clock clock,
  }) : _sessions = sessions,
       _account = account,
       _homes = homes,
       _clock = clock;

  final HubSessions _sessions;
  final AccountCubit _account;
  final HomesRepository _homes;
  final Clock _clock;

  static const recheck = Duration(hours: 1);
  static const retry = Duration(minutes: 1);

  StreamSubscription<AccountState>? _signedIn;
  StreamSubscription<HubUpdate>? _link;
  AppLifecycleListener? _lifecycle;
  HubRepository? _active;
  var _disposed = false;

  /// When each hub is asked next, for which account, by hub id.
  final Map<String, ({String account, DateTime at})> _next = {};
  final Set<String> _asking = {};

  void start() {
    if (_signedIn != null) return;
    _signedIn = _account.stream.listen((_) => _check());
    _sessions.addListener(_onSessions);
    _lifecycle = AppLifecycleListener(onResume: _check);
    _onSessions();
  }

  void _onSessions() {
    final active = _sessions.isDemo ? null : _sessions.active;
    if (!identical(active, _active)) {
      unawaited(_link?.cancel());
      _active = active;
      _link = active?.updates.listen((u) {
        if (u is LinkChanged && u.link == HubLink.online) _check();
      });
    }
    _check();
  }

  void _check() {
    final account = _account.state.account?.id;
    if (_disposed || account == null) return;
    final now = _clock.now();
    for (final h in _sessions.hubs) {
      final next = _next[h.id];
      if (next != null && next.account == account && now.isBefore(next.at)) {
        continue;
      }
      if (_asking.add(h.id)) unawaited(_tell(h.id, account));
    }
  }

  Future<void> _tell(String hubId, String account) async {
    var done = false;
    try {
      done =
          await _sessions.withHub(hubId, (hub) => _give(hub, account)) ?? false;
    } on Object catch (e) {
      Log.w('homes', 'telling the hub whose phone this is failed', e);
    }
    _asking.remove(hubId);
    if (_disposed) return;
    _next[hubId] = (
      account: account,
      at: _clock.now().add(done ? recheck : retry),
    );
    // Signed in to another account meanwhile.
    if (_account.state.account?.id != account) _check();
  }

  /// True when there's nothing left to tell this hub.
  Future<bool> _give(HubRepository hub, String account) async {
    switch (await hub.myAccount()) {
      case Ok(:final value) when !value.linked || value.accountId == account:
        return true;
      case Ok():
        break;
      // A hub from before ADR 0126.
      case Err(:final failure) when failure.kind == FailureKind.notFound:
        return true;
      case Err():
        return false;
    }
    switch (await _homes.memberTicket(hub.hubId)) {
      case Ok(:final value):
        final given = await hub.giveMyAccount(value.ticket);
        if (given case Err(:final failure)) {
          Log.i('homes', 'the hub will hear whose phone this is: $failure');
        }
        return given.isOk;
      case Err(:final failure):
        // A guest account, or a cloud from before ADR 0126: not now.
        return failure.kind == FailureKind.forbidden ||
            failure.kind == FailureKind.notFound;
    }
  }

  Future<void> dispose() async {
    _disposed = true;
    _sessions.removeListener(_onSessions);
    _lifecycle?.dispose();
    await _link?.cancel();
    await _signedIn?.cancel();
  }
}
