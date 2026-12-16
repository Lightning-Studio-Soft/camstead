import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/hub_setup/hub_setup_paths.dart';
import 'package:camstead/features/hub_setup/presentation/screens/hub_setup_computer_screen.dart';
import 'package:camstead/features/hub_setup/presentation/screens/hub_setup_screen.dart';
import 'package:go_router/go_router.dart';

List<RouteBase> hubSetupRoutes() => [
  GoRoute(
    path: HubSetupPaths.root,
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: HubSetupScreen(
        away: state.uri.queryParameters['away'] == '1',
        fromPair: HubSetupPaths.isFromPair(state.uri),
      ),
    ),
  ),
  GoRoute(
    path: HubSetupPaths.computer,
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) =>
        csPage(key: state.pageKey, child: const HubSetupComputerScreen()),
  ),
];
