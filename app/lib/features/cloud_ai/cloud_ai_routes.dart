import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/cloud_ai/presentation/screens/ask_screen.dart';
import 'package:camstead/features/cloud_ai/presentation/screens/cloud_ai_screen.dart';
import 'package:go_router/go_router.dart';

/// Cloud AI routes (root navigator, over the tab bar).
abstract final class CloudAiPaths {
  /// Settings → Cloud AI: the home's switch, or what Cloud AI adds.
  static const settings = '/settings/cloud-ai';

  /// Ask (`extra`: the questions left today, when known).
  static const ask = '/ask';
}

List<RouteBase> cloudAiRoutes() => [
  GoRoute(
    path: CloudAiPaths.settings,
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) =>
        csPage(key: state.pageKey, child: const CloudAiScreen()),
  ),
  GoRoute(
    path: CloudAiPaths.ask,
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: AskScreen(
        questionsLeft: state.extra is int ? state.extra! as int : null,
      ),
    ),
  ),
];
