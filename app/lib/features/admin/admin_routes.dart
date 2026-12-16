import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/admin/presentation/screens/firmware_screen.dart';
import 'package:camstead/features/admin/presentation/screens/hub_time_screen.dart';
import 'package:camstead/features/admin/presentation/screens/network_screen.dart';
import 'package:camstead/features/admin/presentation/screens/restart_screen.dart';
import 'package:camstead/features/admin/presentation/screens/time_screen.dart';
import 'package:camstead/features/admin/presentation/screens/users_screen.dart';
import 'package:go_router/go_router.dart';

/// Camera settings → Advanced: users, time, firmware, network, restart and
/// reset (2026-10-17, ADR 0041; root navigator).
abstract final class AdminPaths {
  static String _base(String cameraId) =>
      '/camera/${Uri.encodeComponent(cameraId)}/admin';

  static String users(String cameraId) => '${_base(cameraId)}/users';
  static String time(String cameraId) => '${_base(cameraId)}/time';
  static String firmware(String cameraId) => '${_base(cameraId)}/firmware';
  static String network(String cameraId) => '${_base(cameraId)}/network';
  static String restart(String cameraId) => '${_base(cameraId)}/restart';

  /// Settings → Hub → Camera time (2026-10-17, ADR 0043).
  static const hubTime = '/settings/hub/time';
}

List<RouteBase> adminRoutes() => [
  for (final (page, build) in [
    ('users', (String id, Object? _) => UsersScreen(cameraId: id)),
    ('time', (String id, Object? _) => TimeScreen(cameraId: id)),
    ('firmware', (String id, Object? _) => FirmwareScreen(cameraId: id)),
    (
      'network',
      (String id, Object? extra) => NetworkScreen(
        cameraId: id,
        capabilities: extra is AdminCapabilities ? extra : null,
      ),
    ),
    (
      'restart',
      (String id, Object? extra) => RestartScreen(
        cameraId: id,
        capabilities: extra is AdminCapabilities ? extra : null,
      ),
    ),
  ])
    GoRoute(
      path: '/camera/:id/admin/$page',
      parentNavigatorKey: rootNavigatorKey,
      pageBuilder: (context, state) => csPage(
        key: state.pageKey,
        child: build(state.pathParameters['id']!, state.extra),
      ),
    ),
  // Camera time from the hub (ADR 0043).
  GoRoute(
    path: AdminPaths.hubTime,
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) =>
        csPage(key: state.pageKey, child: const HubTimeScreen()),
  ),
];
