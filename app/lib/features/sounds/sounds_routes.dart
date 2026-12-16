import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/sounds/presentation/screens/sounds_screen.dart';
import 'package:go_router/go_router.dart';

/// Camera settings → Controls → Sounds (root navigator).
abstract final class SoundsPaths {
  static String sounds(String cameraId) =>
      '/camera/${Uri.encodeComponent(cameraId)}/sounds';
}

List<RouteBase> soundsRoutes() => [
  GoRoute(
    path: '/camera/:id/sounds',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: SoundsScreen(cameraId: state.pathParameters['id']!),
    ),
  ),
];
