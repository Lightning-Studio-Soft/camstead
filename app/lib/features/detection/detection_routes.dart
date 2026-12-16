import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/detection/detection_paths.dart';
import 'package:camstead/features/detection/presentation/screens/detection_screen.dart';
import 'package:camstead/features/detection/presentation/screens/privacy_masks_screen.dart';
import 'package:camstead/features/detection/presentation/screens/tune_screen.dart';
import 'package:camstead/features/detection/presentation/screens/zone_editor_screen.dart';
import 'package:go_router/go_router.dart';

/// A camera's detection settings, its zone editor and its privacy masks;
/// the hub's own motion zone and privacy zones (ADR 0112).
List<RouteBase> detectionRoutes() => [
  GoRoute(
    path: '/camera/:id/detection',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: DetectionScreen(cameraId: state.pathParameters['id']!),
    ),
  ),
  GoRoute(
    path: '/camera/:id/detection/zone/:kind',
    parentNavigatorKey: rootNavigatorKey,
    // The editor works on what the detection page loaded: a stale link
    // goes back there.
    redirect: (context, state) => state.extra is ZoneEditorArgs
        ? null
        : DetectionPaths.detection(state.pathParameters['id']!),
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: ZoneEditorScreen(args: state.extra! as ZoneEditorArgs),
    ),
  ),
  GoRoute(
    path: '/camera/:id/tune',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: TuneScreen(cameraId: state.pathParameters['id']!),
    ),
  ),
  GoRoute(
    path: '/camera/:id/privacy-masks',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: PrivacyMasksScreen(cameraId: state.pathParameters['id']!),
    ),
  ),
  GoRoute(
    path: '/camera/:id/hub-motion',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: DetectionScreen(
        cameraId: state.pathParameters['id']!,
        onHub: true,
      ),
    ),
  ),
  GoRoute(
    path: '/camera/:id/hub-privacy',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: PrivacyMasksScreen(
        cameraId: state.pathParameters['id']!,
        onHub: true,
      ),
    ),
  ),
];
