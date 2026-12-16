import 'package:camstead/core/push/alert_permission.dart';
import 'package:equatable/equatable.dart';

/// One step of the setup guide (2026-12-04: three steps, no tips, no
/// celebration). Each is ticked from the real state ([GuideFacts]), never
/// by tapping it.
enum GuideStep {
  /// The home has a camera.
  camera,

  /// This phone allows alerts and the home is in Away.
  alerts,

  /// The hub can be reached away from home (a helper is set).
  away,

  /// Phone only: a hub that stays home (this phone made the home's hub, or
  /// another hub paired).
  hubOn,

  /// A computer: a phone paired, which gets the alerts.
  phoneAlerts,
}

/// Who sees which steps.
enum GuideSetup {
  /// An owner or admin on a phone with a hub.
  owner,

  /// Anyone else: alerts and away only.
  member,

  /// The hub is this phone ("Phone only").
  phoneOnly,

  /// A computer (often the hub itself).
  desktop,
}

List<GuideStep> guideSteps(GuideSetup setup) => switch (setup) {
  GuideSetup.owner => const [
    GuideStep.camera,
    GuideStep.alerts,
    GuideStep.away,
  ],
  GuideSetup.member => const [GuideStep.alerts, GuideStep.away],
  GuideSetup.phoneOnly => const [
    GuideStep.camera,
    GuideStep.alerts,
    GuideStep.hubOn,
  ],
  GuideSetup.desktop => const [
    GuideStep.camera,
    GuideStep.phoneAlerts,
    GuideStep.away,
  ],
};

/// What the guide reads to tick its steps.
class GuideFacts extends Equatable {
  const GuideFacts({
    this.cameras = 0,
    this.away = false,
    this.alertsAtHome = false,
    this.controls = true,
    this.access = AlertAccess.off,
    this.awayReady = false,
    this.hubKept = false,
    this.phones = 0,
  });

  final int cameras;

  /// The home is in Away.
  final bool away;

  /// A camera alerts this phone with the home at Home too (a doorbell).
  final bool alertsAtHome;

  /// This device may switch Home/Away; a viewer's alerts only need the
  /// phone's permission.
  final bool controls;
  final AlertAccess access;
  final bool awayReady;
  final bool hubKept;

  /// Other phones paired with the hub (a computer's step 2).
  final int phones;

  bool get alertsOn =>
      access != AlertAccess.off && (away || alertsAtHome || !controls);

  bool done(GuideStep step) => switch (step) {
    GuideStep.camera => cameras > 0,
    GuideStep.alerts => alertsOn,
    GuideStep.away => awayReady,
    GuideStep.hubOn => hubKept,
    GuideStep.phoneAlerts => phones > 0,
  };

  GuideFacts copyWith({
    int? cameras,
    bool? away,
    bool? alertsAtHome,
    bool? controls,
    AlertAccess? access,
    bool? awayReady,
    bool? hubKept,
    int? phones,
  }) => GuideFacts(
    cameras: cameras ?? this.cameras,
    away: away ?? this.away,
    alertsAtHome: alertsAtHome ?? this.alertsAtHome,
    controls: controls ?? this.controls,
    access: access ?? this.access,
    awayReady: awayReady ?? this.awayReady,
    hubKept: hubKept ?? this.hubKept,
    phones: phones ?? this.phones,
  );

  @override
  List<Object?> get props => [
    cameras,
    away,
    alertsAtHome,
    controls,
    access,
    awayReady,
    hubKept,
    phones,
  ];
}
