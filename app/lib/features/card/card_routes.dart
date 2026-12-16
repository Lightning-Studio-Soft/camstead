import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/card/presentation/screens/card_screen.dart';
import 'package:go_router/go_router.dart';

/// Camera settings → Recording → SD card (root navigator): the card, what
/// the camera records to it and when, in one page.
abstract final class CardPaths {
  static String card(String cameraId) =>
      '/camera/${Uri.encodeComponent(cameraId)}/card';
}

List<RouteBase> cardRoutes() => [
  GoRoute(
    path: '/camera/:id/card',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: CardScreen(cameraId: state.pathParameters['id']!),
    ),
  ),
];
