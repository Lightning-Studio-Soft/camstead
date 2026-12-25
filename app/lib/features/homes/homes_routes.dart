import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/account/presentation/screens/email_sign_in_screen.dart';
import 'package:camstead/features/homes/homes_paths.dart';
import 'package:camstead/features/homes/presentation/screens/alert_history_screen.dart';
import 'package:camstead/features/homes/presentation/screens/backup_screen.dart';
import 'package:camstead/features/homes/presentation/screens/first_sign_in_screen.dart';
import 'package:camstead/features/homes/presentation/screens/join_requests_screen.dart';
import 'package:camstead/features/homes/presentation/screens/restore_screen.dart';
import 'package:flutter/widgets.dart';
import 'package:go_router/go_router.dart';

GoRoute _page(String path, Widget Function() build) => GoRoute(
  path: path,
  parentNavigatorKey: rootNavigatorKey,
  pageBuilder: (context, state) => csPage(key: state.pageKey, child: build()),
);

/// Homes pages (contracts/homes.md), over the tab bar.
List<RouteBase> homesRoutes() => [
  _page(HomesPaths.restore, () => const RestoreScreen()),
  _page(HomesPaths.restoreEmail, () => const EmailSignInScreen()),
  GoRoute(
    path: HomesPaths.firstSignIn,
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: FirstSignInScreen(
        paired: state.uri.queryParameters['paired'] == '1',
      ),
    ),
  ),
  _page(HomesPaths.firstSignInEmail, () => const EmailSignInScreen()),
  _page(HomesPaths.requests, () => const JoinRequestsScreen()),
  _page(HomesPaths.backup, () => const BackupScreen()),
  _page(HomesPaths.history, () => const AlertHistoryScreen()),
];
