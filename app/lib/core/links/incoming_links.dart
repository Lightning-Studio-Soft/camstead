import 'dart:async';

import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:go_router/go_router.dart';

/// camstead:// links opened while the app runs or that start it (app_links;
/// on a computer a second launch hands its link over, ADR 0109; on a phone
/// they come from the camera app that scanned a hub's QR code). A pairing
/// link opens the pair screen, which asks before pairing with it; `camstead://plans` (from
/// mycamstead.com/plus after Stripe Checkout, ADR 0110) opens Settings →
/// Plus; anything else is ignored. Every link taken is also on [taken],
/// for a screen already open (Plus refreshes the plan).
class IncomingLinks {
  IncomingLinks({required Stream<Uri> links, required this.open})
    : _links = links;

  final Stream<Uri> _links;

  /// Goes to a route (the app's router: [openRoute]).
  final void Function(String location) open;
  StreamSubscription<Uri>? _sub;
  final _taken = StreamController<Uri>.broadcast();

  /// Each link a route was opened for, after it opened.
  Stream<Uri> get taken => _taken.stream;

  /// The route a link opens, or null for one the app doesn't take.
  static String? routeFor(Uri uri) {
    if (uri.scheme != 'camstead') return null;
    if (uri.host == 'pair') return AppRoutes.pairWith(uri.toString());
    if (uri.host == 'plans') return AppRoutes.plus;
    return null;
  }

  void start() {
    _sub ??= _links.listen((uri) {
      final route = routeFor(uri);
      if (route == null) {
        Log.i('links', 'ignored a ${uri.scheme}://${uri.host} link');
        return;
      }
      Log.i('links', 'opening a camstead://${uri.host} link');
      open(route);
      _taken.add(uri);
    }, onError: (Object e) => Log.w('links', 'link stream failed', e));
  }

  Future<void> dispose() async {
    await _sub?.cancel();
    _sub = null;
    await _taken.close();
  }
}

/// Pushes [location], unless it's the page on top already (a second
/// `camstead://plans` while Plus shows).
void openRoute(GoRouter router, String location) {
  if (router.state.uri.toString() == location) return;
  unawaited(router.push<void>(location));
}
