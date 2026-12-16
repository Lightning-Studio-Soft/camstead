import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/features/pairing/data/pairing_repository.dart';
import 'package:clock/clock.dart';

/// Checks a waiting access request (ADR 0107) once a minute while the pair
/// screen isn't open: an approval pairs this phone (the hub shows up), a
/// denial or expiry forgets the request. The pair screen checks more often
/// itself, and pauses this meanwhile.
class PendingPairWatcher {
  PendingPairWatcher(
    this._flow, {
    Clock clock = const Clock(),
    this.every = const Duration(minutes: 1),
  }) : _clock = clock;

  final PairFlow _flow;
  final Clock _clock;
  final Duration every;
  Timer? _timer;
  var _paused = false;
  var _busy = false;

  /// At launch: true when a request is waiting (the pair screen opens
  /// first when no hub is paired yet).
  Future<bool> start() async {
    final waiting = await _flow.pending() != null;
    if (waiting) watch();
    return waiting;
  }

  /// Check once a minute from now (the pair screen closed while waiting).
  void watch() {
    _paused = false;
    _timer ??= Timer.periodic(every, (_) => unawaited(check()));
  }

  /// The pair screen waits on it.
  void pause() {
    _paused = true;
    stop();
  }

  void stop() {
    _timer?.cancel();
    _timer = null;
  }

  /// One check: approved pairs, denied or expired forgets.
  Future<void> check() async {
    if (_paused || _busy) return;
    _busy = true;
    try {
      final pending = await _flow.pending();
      if (pending == null) return stop();
      // The hub stopped waiting, whether or not it can say so.
      if (!_clock.now().isBefore(pending.expiresAt)) {
        await _flow.forget();
        return stop();
      }
      switch (await _flow.status(pending)) {
        case Ok(value: final s) when s.state == PairRequestState.approved:
          await _flow.complete(pending, s);
          stop();
        case Ok(value: final s) when s.state.closed:
          Log.i('pairing', 'request ${s.state.name}');
          await _flow.forget();
          stop();
        case Err(:final failure) when failure.kind == FailureKind.notFound:
          await _flow.forget();
          stop();
        case Ok() || Err():
          break;
      }
    } finally {
      _busy = false;
    }
  }
}
