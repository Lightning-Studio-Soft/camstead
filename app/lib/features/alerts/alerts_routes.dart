import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/alerts/alerts_paths.dart';
import 'package:camstead/features/alerts/presentation/screens/alerts_screen.dart';
import 'package:camstead/features/alerts/presentation/screens/camera_alerts_screen.dart';
import 'package:go_router/go_router.dart';

/// Alerts pages, over the tab bar.
List<RouteBase> alertsRoutes() => [
  GoRoute(
    path: AlertsPaths.alerts,
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) =>
        csPage(key: state.pageKey, child: const AlertsScreen()),
  ),
  GoRoute(
    path: '${AlertsPaths.alerts}/:id',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: CameraAlertsScreen(cameraId: state.pathParameters['id']!),
    ),
  ),
];
