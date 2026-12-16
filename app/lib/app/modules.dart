import 'package:camstead/features/account/account_module.dart';
import 'package:camstead/features/alerts/alerts_module.dart';
import 'package:camstead/features/automations/automations_module.dart';
import 'package:camstead/features/cameras/cameras_module.dart';
import 'package:camstead/features/cloud_ai/cloud_ai_module.dart';
import 'package:camstead/features/cloud_recording/cloud_recording_module.dart';
import 'package:camstead/features/doorbell/doorbell_module.dart';
import 'package:camstead/features/events/events_module.dart';
import 'package:camstead/features/history/history_module.dart';
import 'package:camstead/features/homes/homes_module.dart';
import 'package:camstead/features/hub_recording/hub_recording_module.dart';
import 'package:camstead/features/hub_setup/hub_setup_module.dart';
import 'package:camstead/features/live/live_module.dart';
import 'package:camstead/features/lock/lock_module.dart';
import 'package:camstead/features/onboarding/onboarding_module.dart';
import 'package:camstead/features/pairing/pairing_module.dart';
import 'package:camstead/features/plans/plans_module.dart';
import 'package:camstead/features/recordings/recordings_module.dart';
import 'package:camstead/features/settings/settings_module.dart';
import 'package:camstead/features/sharing/sharing_module.dart';
import 'package:get_it/get_it.dart';

/// Registers every feature after core. Features only register lazy
/// singletons and factories, so the order doesn't matter.
void registerFeatureModules(GetIt getIt) {
  registerPairing(getIt);
  registerCameras(getIt);
  registerLive(getIt);
  registerEvents(getIt);
  registerHistory(getIt);
  registerRecordings(getIt);
  registerAlertsModule(getIt);
  registerSettings(getIt);
  registerSharing(getIt);
  registerLock(getIt);
  registerAccount(getIt);
  registerPlans(getIt);
  registerDoorbell(getIt);
  registerHomes(getIt);
  // Set up a hub, and Email me (ADR 0103).
  registerHubSetup(getIt);
  registerOnboarding(getIt);
  registerCloudRecording(getIt);
  registerCloudAi(getIt);
  registerHubRecording(getIt);
  // Automations and time lapse (ADR 0038, 0039).
  registerAutomations(getIt);
}
