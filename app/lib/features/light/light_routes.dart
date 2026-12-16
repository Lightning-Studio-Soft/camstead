import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/light/presentation/screens/light_settings_screen.dart';
import 'package:go_router/go_router.dart';

/// Camera settings → Floodlight (root navigator).
abstract final class LightPaths {
  static String settings(String cameraId) =>
      '/camera/${Uri.encodeComponent(cameraId)}/light';
}

List<RouteBase> lightRoutes() => [
  GoRoute(
    path: '/camera/:id/light',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: LightSettingsScreen(cameraId: state.pathParameters['id']!),
    ),
  ),
];
