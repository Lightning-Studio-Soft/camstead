import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/cloud_recording/presentation/screens/cloud_clips_screen.dart';
import 'package:camstead/features/cloud_recording/presentation/screens/cloud_recording_screen.dart';
import 'package:camstead/features/cloud_recording/presentation/screens/plan_builder_screen.dart';
import 'package:go_router/go_router.dart';

/// Cloud recording routes (root navigator, over the tab bar).
abstract final class CloudRecordingPaths {
  /// Settings → Cloud recording: every camera's plan.
  static const overview = '/settings/cloud-recording';

  /// The plan builder for one camera.
  static String camera(String id) =>
      '$overview/camera/${Uri.encodeComponent(id)}';

  /// A camera's cloud clips (`extra`: the camera's name).
  static String clips(String cameraId) =>
      '/camera/${Uri.encodeComponent(cameraId)}/cloud-clips';
}

List<RouteBase> cloudRecordingRoutes() => [
  GoRoute(
    path: CloudRecordingPaths.overview,
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) =>
        csPage(key: state.pageKey, child: const CloudRecordingScreen()),
  ),
  GoRoute(
    path: '${CloudRecordingPaths.overview}/camera/:id',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: PlanBuilderScreen(cameraId: state.pathParameters['id']!),
    ),
  ),
  GoRoute(
    path: '/camera/:id/cloud-clips',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: CloudClipsScreen(
        cameraId: state.pathParameters['id']!,
        cameraName: state.extra is String ? state.extra! as String : null,
      ),
    ),
  ),
];
