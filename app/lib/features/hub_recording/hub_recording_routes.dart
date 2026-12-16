import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/hub_recording/presentation/screens/hub_recording_screen.dart';
import 'package:go_router/go_router.dart';

/// Recording to the hub (root navigator, over the tab bar).
abstract final class HubRecordingPaths {
  /// A camera's recording to the hub (`extra`: the camera's name).
  static String camera(String id) =>
      '/camera/${Uri.encodeComponent(id)}/hub-recording';
}

List<RouteBase> hubRecordingRoutes() => [
  GoRoute(
    path: '/camera/:id/hub-recording',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: HubRecordingScreen(
        cameraId: state.pathParameters['id']!,
        cameraName: state.extra is String ? state.extra! as String : null,
      ),
    ),
  ),
];
