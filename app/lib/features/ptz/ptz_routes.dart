import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/ptz/presentation/screens/ptz_settings_screen.dart';
import 'package:go_router/go_router.dart';

/// Camera settings → Pan and tilt (root navigator).
abstract final class PtzPaths {
  static String settings(String cameraId) =>
      '/camera/${Uri.encodeComponent(cameraId)}/ptz';
}

List<RouteBase> ptzRoutes() => [
  GoRoute(
    path: '/camera/:id/ptz',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: PtzSettingsScreen(cameraId: state.pathParameters['id']!),
    ),
  ),
];
