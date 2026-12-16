import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/recordings/presentation/screens/recordings_screen.dart';
import 'package:go_router/go_router.dart';

/// A camera's SD card recordings (`extra`: the camera's name).
List<RouteBase> recordingsRoutes() => [
  GoRoute(
    path: '/camera/:id/recordings',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: RecordingsScreen(
        cameraId: state.pathParameters['id']!,
        cameraName: state.extra is String ? state.extra! as String : null,
      ),
    ),
  ),
];
