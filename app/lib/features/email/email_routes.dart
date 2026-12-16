import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/email/email_paths.dart';
import 'package:camstead/features/email/presentation/screens/camera_email_screen.dart';
import 'package:camstead/features/email/presentation/screens/hub_email_screen.dart';
import 'package:camstead/features/email/presentation/screens/week_editor_screen.dart';
import 'package:go_router/go_router.dart';

/// A camera's email alerts, their week editor, and Settings → Email.
List<RouteBase> emailRoutes() => [
  GoRoute(
    path: '/camera/:id/email',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: CameraEmailScreen(
        cameraId: state.pathParameters['id']!,
        camera: state.extra is Camera ? state.extra! as Camera : null,
      ),
    ),
  ),
  GoRoute(
    path: '/camera/:id/email/week/:trigger',
    parentNavigatorKey: rootNavigatorKey,
    // The editor works on what the email page loaded: a stale link goes
    // back there.
    redirect: (context, state) => state.extra is WeekEditorArgs
        ? null
        : EmailPaths.camera(state.pathParameters['id']!),
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: WeekEditorScreen(args: state.extra! as WeekEditorArgs),
    ),
  ),
  GoRoute(
    path: EmailPaths.hub,
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) =>
        csPage(key: state.pageKey, child: const HubEmailScreen()),
  ),
];
