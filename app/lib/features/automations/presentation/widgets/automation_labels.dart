import 'package:camstead/core/api/dto/automation_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/ptz_settings_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/l10n/app_localizations.dart';
import 'package:flutter/widgets.dart';

/// A detection's word in the builder: a `visitor` is a doorbell press.
String automationKindLabel(AppLocalizations l, String kind) =>
    kind == Detection.visitor ? l.automationsDoorbell : kindLabel(l, kind);

/// "Person · Porch", "Doorbell · Any camera", "Everyone left".
String whenSummary(
  AppLocalizations l,
  AutomationTrigger trigger,
  List<Camera> cameras,
) => switch (trigger) {
  DetectionTrigger(:final detections, cameras: final ids) => joinDot([
    detections.map((k) => automationKindLabel(l, k)).join(', '),
    if (ids.isEmpty)
      l.automationsAnyCamera
    else
      ids.map((id) => cameraName(l, id, cameras)).join(', '),
  ]),
  ModeTrigger(:final mode) => modeTriggerLabel(l, mode),
  // Several (ADR 0042): "In order within 30 s: Person · Porch; Person · …".
  CombinedTrigger(
    :final match,
    :final withinSeconds,
    :final inOrder,
    :final triggers,
  ) =>
    () {
      final list = triggers.map((t) => whenSummary(l, t, cameras)).join('; ');
      final within = secondsLabel(l, withinSeconds ?? 0);
      return switch ((match, inOrder)) {
        (TriggerMatch.any, _) => l.smartLinkingSummaryAny(list),
        (TriggerMatch.all, true) => l.smartLinkingSummaryInOrder(within, list),
        (TriggerMatch.all, false) => l.smartLinkingSummaryAll(within, list),
      };
    }(),
  UnknownTrigger() => l.automationsActionOther,
};

/// The icon of what sets a rule off.
IconData triggerIcon(AutomationTrigger t) => switch (t) {
  DetectionTrigger() => CsIconsFill.lightning,
  ModeTrigger() => CsIconsFill.shieldCheck,
  CombinedTrigger() => CsIconsFill.treeStructure,
  UnknownTrigger() => CsIconsFill.flowArrow,
};

/// A camera condition's state, as the builder offers it.
String cameraStateLabel(AppLocalizations l, CameraIs? s) => switch (s) {
  CameraIs.privacyOn => l.smartLinkingStatePrivacyOn,
  CameraIs.privacyOff => l.smartLinkingStatePrivacyOff,
  CameraIs.online => l.smartLinkingStateOnline,
  CameraIs.offline => l.smartLinkingStateOffline,
  CameraIs.seen => l.smartLinkingStateSeen,
  CameraIs.notSeen => l.smartLinkingStateNotSeen,
  null => l.smartLinkingStateOther,
};

IconData cameraStateIcon(CameraIs? s) => switch (s) {
  CameraIs.privacyOn => CsIconsFill.eyeSlash,
  CameraIs.privacyOff => CsIconsFill.eye,
  CameraIs.online => CsIconsFill.wifiHigh,
  CameraIs.offline => CsIconsFill.wifiSlash,
  CameraIs.seen => CsIconsFill.scan,
  CameraIs.notSeen => CsIconsFill.scan,
  null => CsIconsFill.flowArrow,
};

/// "Porch offline", "Garden saw Person, Pet · 1 min".
String conditionLabel(
  AppLocalizations l,
  CameraCondition c,
  List<Camera> cameras,
) {
  final camera = cameraName(l, c.camera, cameras);
  final what = c.detections.map((k) => automationKindLabel(l, k)).join(', ');
  final within = secondsLabel(l, c.withinSeconds ?? 0);
  return switch (c.kind) {
    CameraIs.privacyOn => l.smartLinkingCondPrivacyOn(camera),
    CameraIs.privacyOff => l.smartLinkingCondPrivacyOff(camera),
    CameraIs.online => l.smartLinkingCondOnline(camera),
    CameraIs.offline => l.smartLinkingCondOffline(camera),
    CameraIs.seen => l.smartLinkingCondSeen(camera, what, within),
    CameraIs.notSeen => l.smartLinkingCondNotSeen(camera, what, within),
    null => l.smartLinkingCondOther(camera),
  };
}

String modeTriggerLabel(AppLocalizations l, HubMode mode) =>
    mode == HubMode.away ? l.automationsWhenAway : l.automationsWhenHome;

/// A step's camera: its name, "The camera that saw it" or "Every camera".
String cameraName(AppLocalizations l, String id, List<Camera> cameras) =>
    switch (id) {
      triggerCamera => l.automationsCameraTrigger,
      allCameras => l.automationsCameraAll,
      _ => cameras.where((c) => c.id == id).firstOrNull?.name ?? id,
    };

/// The builder's name for a step kind (`stepKinds`).
String stepKindLabel(AppLocalizations l, String kind) => switch (kind) {
  'push' => l.automationsActionPush,
  'email' => l.automationsActionEmail,
  'record' => l.automationsActionRecord,
  'light' => l.automationsActionLight,
  'preset' => l.automationsActionPreset,
  'privacyOn' => l.automationsActionPrivacyOn,
  'privacyOff' => l.automationsActionPrivacyOff,
  'privacy' => l.automationsActionPrivacyOff,
  'mode' => l.automationsActionMode,
  'webhook' => l.automationsActionWebhook,
  'mqtt' => l.automationsActionMqtt,
  'siren' => l.automationsActionSiren,
  _ => l.automationsActionOther,
};

String stepKindHint(AppLocalizations l, String kind) => switch (kind) {
  'push' => l.automationsActionPushHint,
  'email' => l.automationsActionEmailHint,
  'record' => l.automationsActionRecordHint,
  'light' => l.automationsActionLightHint,
  'preset' => l.automationsActionPresetHint,
  'privacyOn' => l.automationsActionPrivacyOnHint,
  'privacyOff' => l.automationsActionPrivacyOffHint,
  'mode' => l.automationsActionModeHint,
  'webhook' => l.automationsActionWebhookHint,
  'mqtt' => l.automationsActionMqttHint,
  'siren' => l.automationsActionSirenHint,
  _ => '',
};

IconData stepKindIcon(String kind) => switch (kind) {
  'push' => CsIconsFill.bell,
  'email' => CsIconsFill.envelopeSimple,
  'record' => CsIconsFill.record,
  'light' => CsIconsFill.lightbulb,
  'preset' => CsIconsFill.arrowsOutCardinal,
  'privacyOn' || 'privacy' => CsIconsFill.eyeSlash,
  'privacyOff' => CsIconsFill.eye,
  'mode' => CsIconsFill.shieldCheck,
  'webhook' => CsIconsFill.webhooksLogo,
  'mqtt' => CsIconsFill.broadcast,
  'siren' => CsIconsFill.siren,
  _ => CsIconsFill.flowArrow,
};

/// The builder kind of a saved action (privacy splits in two).
String stepKindOf(StepAction a) => switch (a) {
  PrivacyAction(:final on) => on ? 'privacyOn' : 'privacyOff',
  _ => a.kind,
};

/// "12 s", "5 min", "1 h".
String secondsLabel(AppLocalizations l, int seconds) {
  if (seconds < 60 || seconds % 60 != 0) return l.automationsSeconds(seconds);
  return l.automationsMinutes(seconds ~/ 60);
}

/// A step in the list: its title.
String stepTitle(AppLocalizations l, AutomationStep s) => switch (s.action) {
  ModeAction(:final mode) => joinDot([
    l.automationsActionMode,
    if (mode == HubMode.away) l.modeAway else l.modeHome,
  ]),
  final a => stepKindLabel(l, stepKindOf(a)),
};

/// …and one line under it: the camera, how long, the delay.
String stepSubtitle(
  AppLocalizations l,
  AutomationStep s,
  List<Camera> cameras, {
  Map<String, List<PtzPreset>> presets = const {},
}) {
  final a = s.action;
  final camera = a.camera == null ? null : cameraName(l, a.camera!, cameras);
  final detail = switch (a) {
    RecordAction(:final seconds) ||
    LightAction(:final seconds) ||
    SirenAction(:final seconds) => secondsLabel(l, seconds),
    PresetAction(:final camera, :final preset) =>
      presets[camera]?.where((p) => p.id == preset).firstOrNull?.name ??
          l.automationsPresetNumber(preset + 1),
    WebhookAction(:final url) => Uri.tryParse(url)?.host ?? url,
    _ => '',
  };
  return joinDot([
    ?camera,
    detail,
    if (s.delaySeconds > 0) l.automationsAfter(secondsLabel(l, s.delaySeconds)),
  ]);
}

String outcomeLabel(AppLocalizations l, StepOutcome o) => switch (o) {
  StepOutcome.ok => l.automationsOutcomeOk,
  StepOutcome.skipped => l.automationsOutcomeSkipped,
  StepOutcome.failed => l.automationsOutcomeFailed,
};

/// Why a step failed or was skipped; unknown reasons generically.
String reasonLabel(AppLocalizations l, String? reason) => switch (reason) {
  StepReason.cameraOffline => l.automationsReasonCameraOffline,
  StepReason.unsupported => l.automationsReasonUnsupported,
  StepReason.privacy => l.automationsReasonPrivacy,
  StepReason.notSetUp => l.automationsReasonNotSetUp,
  StepReason.mqttOff => l.automationsReasonMqttOff,
  StepReason.needsHub => l.automationsReasonNeedsHub,
  StepReason.alreadySent => l.automationsReasonAlreadySent,
  StepReason.test => l.automationsReasonTest,
  StepReason.nobody => l.automationsReasonNobody,
  StepReason.rate => l.automationsReasonRate,
  StepReason.refused => l.automationsReasonRefused,
  StepReason.timeout => l.automationsReasonTimeout,
  StepReason.diskFull => l.automationsReasonDiskFull,
  StepReason.unchanged => l.automationsReasonUnchanged,
  _ => l.automationsReasonFailed,
};

/// "Ran 11:12 PM", "Failed Oct 3", "Never ran".
String lastRunLabel(
  AppLocalizations l,
  AutomationRun? run,
  DateTime now,
  String locale,
) {
  if (run == null) return l.automationsNeverRan;
  final when = timeAgo(l, run.at, now, locale);
  return run.ok ? l.automationsRanAt(when) : l.automationsFailedAt(when);
}
