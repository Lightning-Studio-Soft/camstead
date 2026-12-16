import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/siren/presentation/screens/siren_settings_screen.dart';
import 'package:go_router/go_router.dart';

/// Camera settings → Siren (root navigator).
abstract final class SirenPaths {
  static String settings(String cameraId) =>
      '/camera/${Uri.encodeComponent(cameraId)}/siren';
}

List<RouteBase> sirenRoutes() => [
  GoRoute(
    path: '/camera/:id/siren',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: SirenSettingsScreen(cameraId: state.pathParameters['id']!),
    ),
  ),
];
