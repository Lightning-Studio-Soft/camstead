import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/sound_alerts/presentation/screens/sound_alerts_screen.dart';
import 'package:go_router/go_router.dart';

/// Camera settings → Sound alerts (root navigator, ADR 0117).
abstract final class SoundAlertsPaths {
  static String settings(String cameraId) =>
      '/camera/${Uri.encodeComponent(cameraId)}/sound-alerts';
}

List<RouteBase> soundAlertsRoutes() => [
  GoRoute(
    path: '/camera/:id/sound-alerts',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: SoundAlertsScreen(cameraId: state.pathParameters['id']!),
    ),
  ),
];
