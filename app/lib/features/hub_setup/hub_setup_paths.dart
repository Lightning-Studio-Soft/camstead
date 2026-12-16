import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/router/routes.dart';

/// Set up a hub (ADR 0103), over the tab bar. It opens with no hub paired
/// (from Welcome), so the router lets it through like Welcome and Pair.
abstract final class HubSetupPaths {
  /// The ways to a hub: a computer, this phone (Android), Pair hub.
  static const root = '/hub-setup';

  /// From Phone only away from home: this phone is with its owner, so it
  /// isn't offered as the hub.
  static const away = '/hub-setup?away=1';

  /// The hub page's link: Email me, Copy, Share.
  static const computer = '/hub-setup/computer';

  /// From Pair's "No hub yet?": Scan code goes back to that Pair rather
  /// than opening a second one (and a second scanner).
  static const fromPair = '/hub-setup?from=pair';

  /// The query that marks [fromPair].
  static bool isFromPair(Uri uri) => uri.queryParameters['from'] == 'pair';

  /// Where "Pair hub" goes: Pair when a real hub is already paired (this
  /// adds another), else this guide first (2026-12-05). Demo mode
  /// and Phone only have no hub at home yet.
  static String pairOrGuide(HubSessions sessions) =>
      sessions.hasHub && !sessions.isDemo && !phoneOnlyActive()
      ? AppRoutes.pair
      : root;
}
