import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/email/presentation/screens/week_editor_screen.dart';
import 'package:camstead/features/sd_card/presentation/screens/sd_schedule_screen.dart';
import 'package:go_router/go_router.dart';

/// The camera's card (root navigator): its recording week (2026-10-17).
abstract final class SdCardPaths {
  /// Camera settings → Recording → Card schedule.
  static String schedule(String cameraId) =>
      '/camera/${Uri.encodeComponent(cameraId)}/sd-schedule';

  /// One trigger's week; opened with `WeekEditorArgs`.
  static String week(String cameraId, String trigger) =>
      '${schedule(cameraId)}/week/${Uri.encodeComponent(trigger)}';
}

List<RouteBase> sdCardRoutes() => [
  GoRoute(
    path: '/camera/:id/sd-schedule',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: SdScheduleScreen(cameraId: state.pathParameters['id']!),
    ),
  ),
  GoRoute(
    path: '/camera/:id/sd-schedule/week/:trigger',
    parentNavigatorKey: rootNavigatorKey,
    // The editor works on what the schedule page loaded.
    redirect: (context, state) => state.extra is WeekEditorArgs
        ? null
        : SdCardPaths.schedule(state.pathParameters['id']!),
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: WeekEditorScreen(args: state.extra! as WeekEditorArgs),
    ),
  ),
];
