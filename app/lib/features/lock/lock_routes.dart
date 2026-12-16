import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/lock/presentation/screens/app_lock_screen.dart';
import 'package:camstead/features/lock/presentation/screens/lock_setup_screen.dart';
import 'package:camstead/features/lock/presentation/screens/lock_verify_screen.dart';
import 'package:go_router/go_router.dart';

/// App lock routes (root navigator, over the tab bar).
abstract final class LockPaths {
  /// Settings → App lock.
  static const settings = '/settings/lock';

  /// Choosing a PIN or pattern (`extra`: [LockSetupArgs]). Pops true.
  static const setup = '/settings/lock/setup';

  /// Entering the current PIN or pattern. Pops true when right.
  static const verify = '/settings/lock/verify';
}

List<RouteBase> lockRoutes() => [
  GoRoute(
    path: LockPaths.settings,
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) =>
        csPage(key: state.pageKey, child: const AppLockScreen()),
  ),
  GoRoute(
    path: LockPaths.setup,
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: LockSetupScreen(
        args: switch (state.extra) {
          final LockSetupArgs a => a,
          _ => const LockSetupArgs(),
        },
      ),
    ),
  ),
  GoRoute(
    path: LockPaths.verify,
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) =>
        csPage(key: state.pageKey, child: const LockVerifyScreen()),
  ),
];
