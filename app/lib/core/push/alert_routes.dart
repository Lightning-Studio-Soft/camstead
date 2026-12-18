import 'dart:async';

import 'package:camstead/core/logging/log.dart';
import 'package:go_router/go_router.dart';

/// Hands a ring tapped for [cameraId] to that camera's open page ([talk]:
/// the alert's Answer). False when no page took it.
typedef RingToPage = bool Function(String cameraId, {required bool talk});

/// Opens the screen an alert names (a tap on a notification) without
/// stacking them (2026-12-10). While the screen the last alert opened is
/// still on top, the next alert's screen replaces it, so Back goes to where
/// the person was before the first alert. The screen on top already opens
/// nothing new. A screen the person went on to from an alert's is theirs:
/// the next alert opens over it.
///
/// A ring tapped while that camera's own page is on top (opened by the
/// alert before, or by hand) doesn't open a second page: the open page is
/// told, so its Talk and Dismiss come back, or it talks for Answer
/// (2026-12-17).
class AlertRoutes {
  AlertRoutes(this._router, {RingToPage? ringToPage})
    : _ringToPage = ringToPage;

  /// Read at each tap: the app's router.
  final GoRouter Function() _router;

  /// The open camera pages, told of a ring tapped for their camera.
  final RingToPage? _ringToPage;

  /// Where the last alert went, while it may still be on top.
  String? _opened;

  void open(String location, {Object? extra}) {
    final router = _router();
    final top = router.state.uri.toString();
    final ring = _ring(Uri.parse(location));
    if (ring != null && _cameraOf(router.state.uri) == ring.cameraId) {
      if (_ringToPage?.call(ring.cameraId, talk: ring.talk) ?? false) {
        Log.i('push', 'that camera is on top already: the ring went to it');
        // The page the last alert opened stays that alert's.
        if (top == location) _opened = location;
        return;
      }
    }
    final replace = _opened != null && top == _opened;
    _opened = location;
    if (top == location) {
      Log.i('push', 'that screen is on top already: nothing new opened');
      return;
    }
    // Both complete only when the screen closes.
    unawaited(
      replace
          ? router.pushReplacement<void>(location, extra: extra)
          : router.push<void>(location, extra: extra),
    );
  }

  /// A camera's live page (`/camera/<id>`, whatever its query): its id.
  static String? _cameraOf(Uri uri) {
    final s = uri.pathSegments;
    return s.length == 2 && s[0] == 'camera' ? s[1] : null;
  }

  /// A ring's location (`?ring=1`, `?answer=1`): its camera, and whether it
  /// answers.
  static ({String cameraId, bool talk})? _ring(Uri uri) {
    final id = _cameraOf(uri);
    final q = uri.queryParameters;
    if (id == null || !(q.containsKey('ring') || q.containsKey('answer'))) {
      return null;
    }
    return (cameraId: id, talk: q.containsKey('answer'));
  }
}
