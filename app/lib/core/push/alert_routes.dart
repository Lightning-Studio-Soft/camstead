import 'dart:async';

import 'package:camstead/core/logging/log.dart';
import 'package:go_router/go_router.dart';

/// Opens the screen an alert names (a tap on a notification) without
/// stacking them (2026-12-10). While the screen the last alert opened is
/// still on top, the next alert's screen replaces it, so Back goes to where
/// the person was before the first alert. The screen on top already opens
/// nothing new. A screen the person went on to from an alert's is theirs:
/// the next alert opens over it.
class AlertRoutes {
  AlertRoutes(this._router);

  /// Read at each tap: the app's router.
  final GoRouter Function() _router;

  /// Where the last alert went, while it may still be on top.
  String? _opened;

  void open(String location, {Object? extra}) {
    final router = _router();
    final top = router.state.uri.toString();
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
}
