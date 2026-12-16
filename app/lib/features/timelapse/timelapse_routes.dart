import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/timelapse/presentation/screens/timelapse_screen.dart';
import 'package:go_router/go_router.dart';

/// Camera settings → Time lapse (root navigator).
abstract final class TimelapsePaths {
  /// `extra`: the camera's name.
  static String camera(String id) =>
      '/camera/${Uri.encodeComponent(id)}/timelapse';
}

List<RouteBase> timelapseRoutes() => [
  GoRoute(
    path: '/camera/:id/timelapse',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: TimelapseScreen(
        cameraId: state.pathParameters['id']!,
        cameraName: state.extra is String ? state.extra! as String : null,
      ),
    ),
  ),
];
