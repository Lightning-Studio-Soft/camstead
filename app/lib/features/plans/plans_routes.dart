import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/plans/presentation/screens/plus_screen.dart';
import 'package:camstead/features/plans/presentation/widgets/cloud_plans.dart';
import 'package:go_router/go_router.dart';

/// Plan routes (root navigator, over the tab bar).
abstract final class PlansPaths {
  /// Settings → Plus: the plan, buying and restoring.
  static const String plus = AppRoutes.plus;
}

List<RouteBase> plansRoutes() => [
  GoRoute(
    path: PlansPaths.plus,
    parentNavigatorKey: rootNavigatorKey,
    // `extra`: the plan tab to open on (a limit's "higher plan").
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: PlusScreen(
        initial: switch (state.extra) {
          final PlanTab tab => tab,
          _ => null,
        },
      ),
    ),
  ),
];
