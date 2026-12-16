import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/pairing/presentation/screens/pair_screen.dart';
import 'package:camstead/features/pairing/presentation/screens/welcome_screen.dart';
import 'package:go_router/go_router.dart';

List<RouteBase> pairingRoutes() => [
  GoRoute(
    path: AppRoutes.welcome,
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) =>
        csPage(key: state.pageKey, child: const WelcomeScreen()),
  ),
  GoRoute(
    path: AppRoutes.pair,
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: PairScreen(link: state.uri.queryParameters['link']),
    ),
  ),
];
