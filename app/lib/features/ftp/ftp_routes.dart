import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/email/presentation/screens/week_editor_screen.dart';
import 'package:camstead/features/ftp/ftp_paths.dart';
import 'package:camstead/features/ftp/presentation/screens/camera_ftp_screen.dart';
import 'package:go_router/go_router.dart';

/// A camera's FTP upload and its week editor.
List<RouteBase> ftpRoutes() => [
  GoRoute(
    path: '/camera/:id/ftp',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: CameraFtpScreen(cameraId: state.pathParameters['id']!),
    ),
  ),
  GoRoute(
    path: '/camera/:id/ftp/week/:trigger',
    parentNavigatorKey: rootNavigatorKey,
    redirect: (context, state) => state.extra is WeekEditorArgs
        ? null
        : FtpPaths.camera(state.pathParameters['id']!),
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: WeekEditorScreen(args: state.extra! as WeekEditorArgs),
    ),
  ),
];
