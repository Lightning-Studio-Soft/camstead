import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/pairing/presentation/screens/move_cameras_screen.dart';
import 'package:camstead/features/settings/presentation/screens/about_screen.dart';
import 'package:camstead/features/settings/presentation/screens/activity_screen.dart';
import 'package:camstead/features/settings/presentation/screens/appearance_screen.dart';
import 'package:camstead/features/settings/presentation/screens/away_access_screen.dart';
import 'package:camstead/features/settings/presentation/screens/camera_controls_screen.dart';
import 'package:camstead/features/settings/presentation/screens/cameras_settings_screen.dart';
import 'package:camstead/features/settings/presentation/screens/clip_storage_screen.dart';
import 'package:camstead/features/settings/presentation/screens/home_away_screen.dart';
import 'package:camstead/features/settings/presentation/screens/hub_settings_screen.dart';
import 'package:camstead/features/settings/presentation/screens/pair_phone_screen.dart';
import 'package:camstead/features/settings/presentation/screens/settings_screen.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:flutter/widgets.dart';
import 'package:go_router/go_router.dart';

/// The Settings tab root.
List<RouteBase> settingsTabRoutes() => [
  GoRoute(
    path: AppRoutes.settings,
    pageBuilder: (context, state) =>
        const NoTransitionPage(child: SettingsScreen()),
  ),
];

GoRoute _page(String path, Widget Function() build) => GoRoute(
  path: path,
  parentNavigatorKey: rootNavigatorKey,
  pageBuilder: (context, state) => csPage(key: state.pageKey, child: build()),
);

/// Settings pages over the tab bar.
List<RouteBase> settingsRoutes() => [
  GoRoute(
    path: '${SettingsPaths.cameras}/:id/controls',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: CameraControlsScreen(cameraId: state.pathParameters['id']!),
    ),
  ),
  GoRoute(
    path: '${SettingsPaths.cameras}/:id/controls/:section',
    parentNavigatorKey: rootNavigatorKey,
    pageBuilder: (context, state) => csPage(
      key: state.pageKey,
      child: CameraControlsScreen(
        cameraId: state.pathParameters['id']!,
        section: state.pathParameters['section'],
      ),
    ),
  ),
  _page(SettingsPaths.appearance, () => const AppearanceScreen()),
  _page(SettingsPaths.themes, () => const ThemeGalleryScreen()),
  _page(SettingsPaths.hub, () => const HubSettingsScreen()),
  _page(SettingsPaths.pairPhone, () => const PairPhoneScreen()),
  _page(SettingsPaths.moveCameras, () => const MoveCamerasScreen()),
  _page(SettingsPaths.homeAway, () => const HomeAwayScreen()),
  _page(SettingsPaths.storage, () => const ClipStorageScreen()),
  _page(SettingsPaths.activity, () => const ActivityScreen()),
  _page(SettingsPaths.away, () => const AwayAccessScreen()),
  _page(AppRoutes.awaySetup, () => const AwayAccessScreen(setup: true)),
  _page(SettingsPaths.cameras, () => const CamerasSettingsScreen()),
  _page(SettingsPaths.about, () => const AboutScreen()),
];
