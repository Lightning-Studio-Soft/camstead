import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/camera_rules/presentation/screens/camera_rules_screen.dart';
import 'package:go_router/go_router.dart';

/// Camera settings → Camera's own rules (root navigator; ADR 0042).
abstract final class CameraRulesPaths {
  static String rules(String cameraId) =>
      '/camera/${Uri.encodeComponent(cameraId)}/camera-rules';
}

List<RouteBase> cameraRulesRoutes() => [
  GoRoute(
    path: '/camera/:id/camera-rules',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: CameraRulesScreen(cameraId: state.pathParameters['id']!),
    ),
  ),
];
