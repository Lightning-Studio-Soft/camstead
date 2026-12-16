import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/camera_wifi/presentation/screens/camera_wifi_screen.dart';
import 'package:go_router/go_router.dart';

/// Camera settings → Network → Wi-Fi (root navigator; ADR 0045).
abstract final class CameraWifiPaths {
  static String wifi(String cameraId) =>
      '/camera/${Uri.encodeComponent(cameraId)}/wifi';
}

List<RouteBase> cameraWifiRoutes() => [
  GoRoute(
    path: '/camera/:id/wifi',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: CameraWifiScreen(cameraId: state.pathParameters['id']!),
    ),
  ),
];
