import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/route_args.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:camstead/features/live/presentation/screens/live_grid_screen.dart';
import 'package:flutter/widgets.dart';
import 'package:go_router/go_router.dart';

List<RouteBase> liveRoutes() => [
  GoRoute(
    path: '/camera/:id',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) {
      final id = state.pathParameters['id']!;
      final args = state.extra is CameraViewArgs
          ? state.extra! as CameraViewArgs
          : null;
      return csZoomPage(
        key: state.pageKey,
        child: CameraViewScreen(
          key: ValueKey(id),
          cameraId: id,
          camera: args?.camera,
          placeholder: args?.snapshot,
          answer: state.uri.queryParameters['answer'] == '1',
          ring: state.uri.queryParameters['ring'] == '1',
        ),
      );
    },
  ),
  GoRoute(
    path: AppRoutes.liveGrid,
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: LiveGridScreen(
        key: const ValueKey('liveGrid'),
        pictures: state.extra is LiveGridRouteArgs
            ? (state.extra! as LiveGridRouteArgs).pictures
            : const {},
      ),
    ),
  ),
];
