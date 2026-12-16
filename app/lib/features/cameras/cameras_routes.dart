import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:camstead/features/cameras/presentation/screens/camera_settings_screen.dart';
import 'package:camstead/features/cameras/presentation/screens/cameras_screen.dart';
import 'package:camstead/features/cameras/presentation/screens/new_camera_screen.dart';
import 'package:flutter/widgets.dart';
import 'package:go_router/go_router.dart';

/// The Cameras tab root.
List<RouteBase> camerasTabRoutes() => [
  GoRoute(
    path: AppRoutes.cameras,
    pageBuilder: (context, state) =>
        const NoTransitionPage(child: CamerasScreen()),
  ),
];

/// Full-screen camera routes.
List<RouteBase> camerasRoutes() => [
  GoRoute(
    path: AppRoutes.addCamera,
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: AddCameraScreen(
        key: const ValueKey('addCamera'),
        firstRun: state.uri.queryParameters['first'] == '1',
        pick: state.extra is AddCameraPick
            ? state.extra! as AddCameraPick
            : null,
      ),
    ),
  ),
  GoRoute(
    path: AppRoutes.newCamera,
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: const NewCameraScreen(key: ValueKey('newCamera')),
    ),
  ),
  GoRoute(
    path: '/camera/:id/settings',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: CameraSettingsScreen(
        cameraId: state.pathParameters['id']!,
        camera: state.extra is Camera ? state.extra! as Camera : null,
      ),
    ),
  ),
];
