import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/automations/presentation/cubit/automation_edit_cubit.dart';
import 'package:camstead/features/automations/presentation/screens/automation_edit_screen.dart';
import 'package:camstead/features/automations/presentation/screens/automations_screen.dart';
import 'package:go_router/go_router.dart';

/// Settings → Automations (root navigator, over the tab bar).
abstract final class AutomationsPaths {
  static const list = '/settings/automations';

  /// The builder; opened with [AutomationEditArgs] as `extra`.
  static const edit = '$list/edit';
}

List<RouteBase> automationsRoutes() => [
  GoRoute(
    path: AutomationsPaths.list,
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) =>
        csPage(key: state.pageKey, child: const AutomationsScreen()),
  ),
  GoRoute(
    path: AutomationsPaths.edit,
    parentNavigatorKey: rootNavigatorKey,
    // The builder works on what the list loaded: a stale link goes back.
    redirect: (context, state) =>
        state.extra is AutomationEditArgs ? null : AutomationsPaths.list,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: AutomationEditScreen(args: state.extra! as AutomationEditArgs),
    ),
  ),
];
