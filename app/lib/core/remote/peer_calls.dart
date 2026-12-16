import 'dart:async';

import 'package:camstead/core/logging/log.dart';

/// A call [PeerCalls] skipped because its connection closed first.
class PeerClosed implements Exception {
  const PeerClosed();

  @override
  String toString() => 'PeerClosed';
}

/// One WebRTC peer connection's native calls, one at a time, in order.
///
/// flutter_webrtc on Android looks a track up by id by listing the
/// connection's transceivers, and listing them disposes the previous list.
/// While `setRemoteDescription` runs, `onAddTrack` lists them on the
/// plugin's signaling thread, once per received track. A lookup from Dart
/// in between (the first track's `setSrcObject` or `enabled`) disposed a
/// transceiver twice, and libwebrtc aborted the app (2026-10-18: 19 live
/// views in 45 on a translated 32-bit ARM emulator, 17 in 45 on an
/// x86_64 one; docs/qa/2026-10-18-webrtc-race).
///
/// Calls made through [run] never overlap: the lookups a track event
/// queues while `setRemoteDescription` runs wait for it, and by then every
/// `onAddTrack` has returned. [close] skips the calls that haven't started,
/// waits for the one in flight, and runs the teardown once.
class PeerCalls {
  /// For calls that reach every connection of the app. On Android,
  /// getUserMedia names its new track after an id no connection uses,
  /// listing each one's transceivers, so it must not overlap another
  /// connection's `setRemoteDescription`; both go through [app] too. It
  /// never closes.
  static final app = PeerCalls();

  Future<void> _tail = Future<void>.value();
  Future<void>? _closing;

  /// Whether [close] was called.
  bool get closed => _closing != null;

  /// Runs [call] once the calls before it are done. Throws [PeerClosed],
  /// without calling it, when [close] came first. A call must not [run]
  /// another on the same queue: it would wait for itself.
  Future<T> run<T>(Future<T> Function() call) {
    if (closed) return Future<T>.error(const PeerClosed());
    final result = Completer<T>();
    _tail = _tail.then((_) async {
      if (closed) {
        result.completeError(const PeerClosed());
        return;
      }
      try {
        result.complete(await call());
      } on Object catch (e, st) {
        result.completeError(e, st);
      }
    });
    return result.future;
  }

  /// [run] for calls nobody waits for: a skipped call is dropped, a failed
  /// one logged.
  void fire(String what, Future<void> Function() call) => unawaited(
    run(call).then<void>(
      (_) {},
      onError: (Object e) {
        if (e is! PeerClosed) Log.d('webrtc', '$what: $e');
      },
    ),
  );

  /// Skips the calls not started yet, waits for the one in flight, then
  /// runs [teardown]. Only the first [close] runs its teardown; the later
  /// ones wait for it. A call the plugin never answers holds the teardown
  /// for [wait] at most, so leaving or Retry can't hang on it.
  Future<void> close(
    Future<void> Function() teardown, {
    Duration wait = const Duration(seconds: 5),
  }) => _closing ??= _tail
      .timeout(
        wait,
        onTimeout: () => Log.w('webrtc', 'a call is still running; closing'),
      )
      .then((_) => teardown());
}
