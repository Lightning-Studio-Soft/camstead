import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/account/presentation/screens/account_screen.dart';
import 'package:camstead/features/account/presentation/screens/email_sign_in_screen.dart';
import 'package:go_router/go_router.dart';

/// Account routes (root navigator, over the tab bar).
abstract final class AccountPaths {
  /// Settings → Account: sign in, or the signed-in account.
  static const account = '/settings/account';

  /// Sign in with an email code. Pops true once signed in.
  static const email = '/settings/account/email';
}

List<RouteBase> accountRoutes() => [
  GoRoute(
    path: AccountPaths.account,
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) =>
        csPage(key: state.pageKey, child: const AccountScreen()),
  ),
  GoRoute(
    path: AccountPaths.email,
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) =>
        csPage(key: state.pageKey, child: const EmailSignInScreen()),
  ),
];
