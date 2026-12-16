import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/route_args.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/events/presentation/screens/event_detail_screen.dart';
import 'package:flutter/widgets.dart';
import 'package:go_router/go_router.dart';

/// Event detail (root navigator). It needs the event in `extra`
/// ([EventRouteArgs]); without one (a stale link) it goes to History.
List<RouteBase> eventsRoutes() => [
  GoRoute(
    path: '/event/:id',
    parentNavigatorKey: rootNavigatorKey,
    redirect: (context, state) =>
        state.extra is EventRouteArgs ? null : AppRoutes.history,
    pageBuilder: (context, state) {
      final args = state.extra! as EventRouteArgs;
      return csPage(
        key: state.pageKey,
        child: EventDetailScreen(key: ValueKey(args.event.id), args: args),
      );
    },
  ),
];
