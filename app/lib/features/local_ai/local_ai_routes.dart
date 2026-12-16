import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/local_ai/local_ai_paths.dart';
import 'package:camstead/features/local_ai/presentation/screens/camera_ai_screen.dart';
import 'package:camstead/features/local_ai/presentation/screens/local_ai_screen.dart';
import 'package:go_router/go_router.dart';

/// Settings → AI on this hub (ADR 0113).
List<RouteBase> localAiRoutes() => [
  GoRoute(
    path: LocalAiPaths.settings,
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) =>
        csPage(key: state.pageKey, child: const LocalAiScreen()),
  ),
  GoRoute(
    path: '/camera/:id/hub-ai',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: CameraAiScreen(cameraId: state.pathParameters['id']!),
    ),
  ),
];
