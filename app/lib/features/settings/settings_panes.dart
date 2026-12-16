import 'package:camstead/features/account/account_routes.dart';
import 'package:camstead/features/account/presentation/screens/account_screen.dart';
import 'package:camstead/features/alerts/alerts_paths.dart';
import 'package:camstead/features/alerts/presentation/screens/alerts_screen.dart';
import 'package:camstead/features/automations/automations_routes.dart';
import 'package:camstead/features/automations/presentation/screens/automations_screen.dart';
import 'package:camstead/features/cloud_ai/cloud_ai_routes.dart';
import 'package:camstead/features/cloud_ai/presentation/screens/cloud_ai_screen.dart';
import 'package:camstead/features/cloud_recording/cloud_recording_routes.dart';
import 'package:camstead/features/cloud_recording/presentation/screens/cloud_recording_screen.dart';
import 'package:camstead/features/email/email_paths.dart';
import 'package:camstead/features/email/presentation/screens/hub_email_screen.dart';
import 'package:camstead/features/local_ai/local_ai_paths.dart';
import 'package:camstead/features/local_ai/presentation/screens/local_ai_screen.dart';
import 'package:camstead/features/lock/lock_routes.dart';
import 'package:camstead/features/lock/presentation/screens/app_lock_screen.dart';
import 'package:camstead/features/settings/presentation/screens/about_screen.dart';
import 'package:camstead/features/settings/presentation/screens/appearance_screen.dart';
import 'package:camstead/features/settings/presentation/screens/cameras_settings_screen.dart';
import 'package:camstead/features/settings/presentation/screens/clip_storage_screen.dart';
import 'package:camstead/features/settings/presentation/screens/home_away_screen.dart';
import 'package:camstead/features/settings/presentation/screens/hub_settings_screen.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:flutter/widgets.dart';

/// The Settings rows' first-level pages that open beside the list on a
/// wide window (ADR 0108), by the path their route has. Anything deeper,
/// and a row not here (Plus, Pair a hub), opens full-window as on a phone.
final Map<String, Widget Function()> settingsPanes = {
  AccountPaths.account: () => const AccountScreen(),
  SettingsPaths.appearance: () => const AppearanceScreen(),
  LockPaths.settings: () => const AppLockScreen(),
  SettingsPaths.hub: () => const HubSettingsScreen(),
  AlertsPaths.alerts: () => const AlertsScreen(),
  EmailPaths.hub: () => const HubEmailScreen(),
  SettingsPaths.homeAway: () => const HomeAwayScreen(),
  AutomationsPaths.list: () => const AutomationsScreen(),
  SettingsPaths.storage: () => const ClipStorageScreen(),
  LocalAiPaths.settings: () => const LocalAiScreen(),
  CloudRecordingPaths.overview: () => const CloudRecordingScreen(),
  CloudAiPaths.settings: () => const CloudAiScreen(),
  SettingsPaths.cameras: () => const CamerasSettingsScreen(),
  SettingsPaths.about: () => const AboutScreen(),
};
