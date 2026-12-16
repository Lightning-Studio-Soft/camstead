import 'dart:async';
import 'dart:convert';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:clock/clock.dart';
import 'package:flutter/widgets.dart' show AppLifecycleListener;

/// Tells the account's hubs that its plan changed. A hub asks the cloud
/// what it may record every 6 hours without a plan, so a plan bought while
/// it's already linked would record nothing until then.
///
/// The one place for it: whatever changed the plan (the App Store, Play,
/// Stripe, a restore, a grant, the website), it shows in
/// [PlansCubit]'s entitlements. Each hub this device owns is asked to ask
/// (`POST /v1/cloud-recording/refresh`) when they give a hub something else
/// than it was last told, and what it was told is kept, so a hub that
/// can't be reached is told when it next is, after a restart too.
class HubPlanSync {
  HubPlanSync({
    required HubSessions sessions,
    required PlansCubit plans,
    required AccountCubit account,
    required LocalPrefs prefs,
    required Clock clock,
  }) : _sessions = sessions,
       _plans = plans,
       _account = account,
       _prefs = prefs,
       _clock = clock;

  final HubSessions _sessions;
  final PlansCubit _plans;
  final AccountCubit _account;
  final LocalPrefs _prefs;
  final Clock _clock;

  /// Back in front, the plan is read again at most this often.
  static const rereadEvery = Duration(minutes: 1);

  StreamSubscription<PlansState>? _plan;
  StreamSubscription<HubUpdate>? _link;
  AppLifecycleListener? _lifecycle;
  HubRepository? _active;
  DateTime? _reread;
  var _disposed = false;

  /// What each hub was last told, by hub id.
  final Map<String, String> _told = {};

  /// Hubs being told now; true when something came up meanwhile.
  final Map<String, bool> _telling = {};

  void start() {
    if (_plan != null) return;
    _told.addAll(_load());
    _plan = _plans.stream.listen((_) => _check());
    _sessions.addListener(_onSessions);
    // A plan bought on the website or another phone.
    _lifecycle = AppLifecycleListener(onResume: _resumed);
    _onSessions();
  }

  void _resumed() {
    final now = _clock.now();
    if (_reread case final at? when now.difference(at) < rereadEvery) {
      _check();
      return;
    }
    _reread = now;
    // Also tells a hub that couldn't be reached last time.
    unawaited(_plans.reread().whenComplete(_check));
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

  /// What the account's plan gives a hub now; null while it isn't known.
  String? get _terms {
    final id = _account.state.account?.id;
    final s = _plans.state;
    final e = s.entitlements;
    if (id == null || e == null || s.entitlementsFailed) return null;
    return '$id ${e.hubTerms}';
  }

  void _check() {
    if (_disposed) return;
    final terms = _terms;
    if (terms == null) return;
    for (final h in _sessions.hubs) {
      if (h.role != HubRole.owner || _told[h.id] == terms) continue;
      if (_telling.containsKey(h.id)) {
        _telling[h.id] = true;
      } else {
        unawaited(_tell(h.id));
      }
    }
  }

  Future<void> _tell(String hubId) async {
    do {
      _telling[hubId] = false;
      final terms = _terms;
      if (terms == null || _told[hubId] == terms) break;
      if (await _ask(hubId) && !_disposed) {
        _told[hubId] = terms;
        await _save();
        // The plan may have changed again while the hub asked.
        _telling[hubId] = true;
      }
    } while (!_disposed && (_telling[hubId] ?? false));
    _telling.remove(hubId);
  }

  /// True once the hub asked the cloud (or never will for this device).
  Future<bool> _ask(String hubId) async {
    try {
      final r = await _sessions.withHub(
        hubId,
        (hub) => hub.refreshCloudRecording(),
      );
      return switch (r) {
        Ok() => true,
        // Not this phone's to ask, or a hub from before cloud recording.
        Err(
          failure: AppFailure(
            kind: FailureKind.forbidden || FailureKind.notFound,
          ),
        ) =>
          true,
        Err(:final failure) => () {
          Log.i('plans', 'the hub will hear of the plan later: $failure');
          return false;
        }(),
        null => false,
      };
    } on Object catch (e) {
      Log.w('plans', 'telling the hub about the plan failed', e);
      return false;
    }
  }

  Map<String, String> _load() {
    final raw = _prefs.getString(LocalPrefs.kPlanTold);
    if (raw == null) return const {};
    try {
      return (jsonDecode(raw) as Map).cast<String, String>();
    } on Object {
      return const {};
    }
  }

  Future<void> _save() {
    final paired = {for (final h in _sessions.hubs) h.id};
    _told.removeWhere((id, _) => !paired.contains(id));
    return _prefs.setString(LocalPrefs.kPlanTold, jsonEncode(_told));
  }

  Future<void> dispose() async {
    _disposed = true;
    _sessions.removeListener(_onSessions);
    _lifecycle?.dispose();
    await _link?.cancel();
    await _plan?.cancel();
  }
}
