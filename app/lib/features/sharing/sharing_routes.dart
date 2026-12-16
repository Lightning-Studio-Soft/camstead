import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/sharing/presentation/screens/group_edit_screen.dart';
import 'package:camstead/features/sharing/presentation/screens/groups_screen.dart';
import 'package:camstead/features/sharing/presentation/screens/invite_screen.dart';
import 'package:camstead/features/sharing/presentation/screens/pair_requests_screen.dart';
import 'package:camstead/features/sharing/presentation/screens/person_screen.dart';
import 'package:camstead/features/sharing/sharing_paths.dart';
import 'package:go_router/go_router.dart';

/// People, invites and camera groups, over the tab bar.
List<RouteBase> sharingRoutes() => [
  GoRoute(
    path: SharingPaths.invite,
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: InviteScreen(
        cameraId: state.uri.queryParameters[SharingPaths.cameraQuery],
      ),
    ),
  ),
  GoRoute(
    path: SharingPaths.requests,
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) =>
        csPage(key: state.pageKey, child: const PairRequestsScreen()),
  ),
  GoRoute(
    path: '${SharingPaths.people}/:id',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: PersonScreen(deviceId: state.pathParameters['id']!),
    ),
  ),
  GoRoute(
    path: SharingPaths.groups,
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) =>
        csPage(key: state.pageKey, child: const GroupsScreen()),
  ),
  // Before `:id`, so "new" isn't taken for an id.
  GoRoute(
    path: SharingPaths.newGroup,
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) =>
        csPage(key: state.pageKey, child: const GroupEditScreen()),
  ),
  GoRoute(
    path: '${SharingPaths.groups}/:id',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: GroupEditScreen(groupId: state.pathParameters['id']),
    ),
  ),
];
