import 'package:camstead/core/design/gallery/component_gallery.dart';
import 'package:camstead/core/design/side_strip/side_strip.dart';
import 'package:camstead/core/desktop/keyring.dart';
import 'package:camstead/core/dev/dev_menu_screen.dart';
import 'package:camstead/core/dev/theme_debug_screen.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/router/shell_scaffold.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/account/account_routes.dart';
import 'package:camstead/features/admin/admin_routes.dart';
import 'package:camstead/features/alerts/alerts_routes.dart';
import 'package:camstead/features/automations/automations_routes.dart';
import 'package:camstead/features/camera_rules/camera_rules_routes.dart';
import 'package:camstead/features/camera_wifi/camera_wifi_routes.dart';
import 'package:camstead/features/cameras/cameras_routes.dart';
// ---- media and storage (2026-10-17)
import 'package:camstead/features/card/card_routes.dart';
import 'package:camstead/features/cloud_ai/cloud_ai_routes.dart';
import 'package:camstead/features/cloud_recording/cloud_recording_routes.dart';
import 'package:camstead/features/detection/detection_routes.dart';
import 'package:camstead/features/email/email_routes.dart';
import 'package:camstead/features/events/events_routes.dart';
import 'package:camstead/features/ftp/ftp_routes.dart';
import 'package:camstead/features/history/history_routes.dart';
import 'package:camstead/features/homes/homes_routes.dart';
import 'package:camstead/features/hub_recording/hub_recording_routes.dart';
import 'package:camstead/features/hub_setup/hub_setup_paths.dart';
import 'package:camstead/features/hub_setup/hub_setup_routes.dart';
import 'package:camstead/features/light/light_routes.dart';
import 'package:camstead/features/live/live_routes.dart';
import 'package:camstead/features/local_ai/local_ai_routes.dart';
import 'package:camstead/features/lock/lock_routes.dart';
import 'package:camstead/features/pairing/pairing_routes.dart';
import 'package:camstead/features/plans/plans_routes.dart';
import 'package:camstead/features/ptz/ptz_routes.dart';
import 'package:camstead/features/recordings/recordings_routes.dart';
import 'package:camstead/features/sd_card/sd_card_routes.dart';
import 'package:camstead/features/settings/settings_routes.dart';
import 'package:camstead/features/sharing/sharing_routes.dart';
import 'package:camstead/features/siren/siren_routes.dart';
import 'package:camstead/features/sound_alerts/sound_alerts_routes.dart';
// ---- media and storage (2026-10-17)
import 'package:camstead/features/sounds/sounds_routes.dart';
import 'package:camstead/features/timelapse/timelapse_routes.dart';
import 'package:flutter/widgets.dart';
import 'package:go_router/go_router.dart';

/// The one place features' routes are assembled.
GoRouter buildRouter({
  required HubSessions sessions,
  required Env env,
  String? initialLocation,
  KeyringStatus? keyring,
  Future<void> Function()? onKeyringBack,
}) => GoRouter(
  navigatorKey: rootNavigatorKey,
  observers: [SideStripObserver()],
  initialLocation:
      initialLocation ??
      (sessions.hasHub ? AppRoutes.cameras : AppRoutes.welcome),
  refreshListenable: Listenable.merge([sessions, ?keyring]),
  redirect: (context, state) {
    final loc = state.matchedLocation;
    // Linux without a keyring (ADR 0109): nothing works until it answers.
    if (keyring != null && !keyring.ok) {
      return loc == AppRoutes.keyring ? null : AppRoutes.keyring;
    }
    if (loc == AppRoutes.keyring) {
      return sessions.hasHub ? AppRoutes.cameras : AppRoutes.welcome;
    }
    final open =
        loc.startsWith(AppRoutes.welcome) ||
        loc.startsWith(AppRoutes.pair) ||
        // Set up a hub opens from Welcome, before any hub (ADR 0103).
        loc.startsWith(HubSetupPaths.root) ||
        loc.startsWith(AppRoutes.devMenu);
    if (!sessions.hasHub && !open) return AppRoutes.welcome;
    if (sessions.hasHub && loc.startsWith(AppRoutes.welcome)) {
      return AppRoutes.cameras;
    }
    return null;
  },
  routes: [
    StatefulShellRoute(
      builder: (context, state, shell) => shell,
      navigatorContainerBuilder: (context, shell, children) => ShellScaffold(
        shell: shell,
        body: FadeThroughBranches(
          index: shell.currentIndex,
          children: children,
        ),
      ),
      branches: [
        StatefulShellBranch(
          observers: [SideStripObserver()],
          routes: camerasTabRoutes(),
        ),
        StatefulShellBranch(
          observers: [SideStripObserver()],
          routes: historyTabRoutes(),
        ),
        StatefulShellBranch(
          observers: [SideStripObserver()],
          routes: settingsTabRoutes(),
        ),
      ],
    ),
    ...pairingRoutes(),
    ...camerasRoutes(),
    ...liveRoutes(),
    ...recordingsRoutes(),
    ...eventsRoutes(),
    ...historyRoutes(),
    ...alertsRoutes(),
    ...settingsRoutes(),
    ...sharingRoutes(),
    ...lockRoutes(),
    ...accountRoutes(),
    ...plansRoutes(),
    ...homesRoutes(),
    ...hubSetupRoutes(),
    ...cloudRecordingRoutes(),
    ...cloudAiRoutes(),
    ...detectionRoutes(),
    // PTZ, siren and light settings (2026-10-17).
    ...ptzRoutes(),
    ...sirenRoutes(),
    ...soundAlertsRoutes(),
    ...lightRoutes(),
    ...hubRecordingRoutes(),
    // Email alerts and FTP uploads.
    ...emailRoutes(),
    // The hub's free local AI (ADR 0113).
    ...localAiRoutes(),
    ...ftpRoutes(),
    // Automations and time lapse (ADR 0038, 0039).
    ...automationsRoutes(),
    ...timelapseRoutes(),
    // Camera administration and network (2026-10-17, ADR 0041).
    ...adminRoutes(),
    // The card's recording week (2026-10-17).
    ...sdCardRoutes(),
    // The camera's own rules (2026-10-17, ADR 0042).
    ...cameraRulesRoutes(),
    // The camera's Wi-Fi (ADR 0045).
    ...cameraWifiRoutes(),
    // ---- media and storage (2026-10-17): the camera's card, its sounds.
    ...cardRoutes(),
    ...soundsRoutes(),
    if (keyring != null)
      GoRoute(
        path: AppRoutes.keyring,
        parentNavigatorKey: rootNavigatorKey,
        pageBuilder: (context, state) => csPage(
          key: state.pageKey,
          child: KeyringScreen(onBack: onKeyringBack ?? sessions.load),
        ),
      ),
    if (env.devMenu) ...[
      GoRoute(
        path: AppRoutes.devMenu,
        parentNavigatorKey: rootNavigatorKey,
        pageBuilder: (context, state) =>
            csPage(key: state.pageKey, child: const DevMenuScreen()),
      ),
      GoRoute(
        path: AppRoutes.devGallery,
        parentNavigatorKey: rootNavigatorKey,
        pageBuilder: (context, state) =>
            csPage(key: state.pageKey, child: const ComponentGalleryScreen()),
      ),
      GoRoute(
        path: AppRoutes.devThemes,
        parentNavigatorKey: rootNavigatorKey,
        pageBuilder: (context, state) =>
            csPage(key: state.pageKey, child: const ThemeDebugScreen()),
      ),
    ],
  ],
);
