import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/route_args.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/history/presentation/screens/clip_player_screen.dart';
import 'package:camstead/features/history/presentation/screens/history_screen.dart';
import 'package:flutter/widgets.dart';
import 'package:go_router/go_router.dart';

/// The History tab root.
List<RouteBase> historyTabRoutes() => [
  GoRoute(
    path: AppRoutes.history,
    pageBuilder: (context, state) {
      // `?camera=` opens it showing one camera (a camera's "See all").
      final camera = state.uri.queryParameters['camera'];
      return NoTransitionPage(
        child: HistoryScreen(
          key: ValueKey('history.$camera'),
          cameraId: camera,
        ),
      );
    },
  ),
];

/// The clip player (root navigator). It needs the clip in `extra`
/// ([ClipRouteArgs]); without one (a stale link) it goes to History.
List<RouteBase> historyRoutes() => [
  GoRoute(
    path: '/clip/:id',
    parentNavigatorKey: rootNavigatorKey,
    redirect: (context, state) =>
        state.extra is ClipRouteArgs ? null : AppRoutes.history,
    pageBuilder: (context, state) {
      final args = state.extra! as ClipRouteArgs;
      return csPage(
        key: state.pageKey,
        child: ClipPlayerScreen(key: ValueKey(args.clip.id), args: args),
      );
    },
  ),
];
