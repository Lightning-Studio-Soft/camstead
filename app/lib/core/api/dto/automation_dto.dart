import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:equatable/equatable.dart';

/// Automations: "when this, do that" (ADR 0038, contracts/hub-api.md →
/// "Automations"). Every type round-trips its fixture in
/// contracts/fixtures/automations/ (test/contracts/automation_fixtures_test.dart).

/// A step's `camera`: the camera that saw it (detections only).
const triggerCamera = 'trigger';

/// A step's `camera`: every camera that can do it.
const allCameras = 'all';

/// The hub's limits (it checks them too).
abstract final class AutomationLimits {
  static const maxSteps = 10;
  static const maxName = 60;
  static const defaultCooldown = 60;
  static const minCooldown = 10;
  // ---- automations v2 (2026-10-17, ADR 0042)
  /// Triggers in a combined trigger.
  static const maxTriggers = 5;

  /// Conditions on cameras in one rule.
  static const maxCameraConditions = 5;

  /// A combined trigger's window, and a condition's "lately" (seconds).
  static const maxWithin = 3600;
}

/// What sets a rule off.
sealed class AutomationTrigger extends Equatable {
  const AutomationTrigger();

  factory AutomationTrigger.fromJson(Json j) => switch (j['kind']) {
    'detection' => DetectionTrigger(
      detections: asStrings(j['detections']),
      cameras: asStrings(j['cameras']),
    ),
    'mode' => ModeTrigger(HubMode.fromWire(j['mode'])),
    'combined' => CombinedTrigger.fromJson(j),
    _ => UnknownTrigger(j),
  };

  Json toJson();

  /// The triggers it waits for: itself, or a combined trigger's own.
  List<AutomationTrigger> get leaves => [this];

  /// One of [leaves] is a detection (steps may act on "the camera that saw
  /// it").
  bool get hasDetection => leaves.any((t) => t is DetectionTrigger);

  /// The modes its [leaves] wait for.
  Iterable<HubMode> get modes =>
      leaves.whereType<ModeTrigger>().map((t) => t.mode);
}

/// How a combined trigger's triggers go together (ADR 0042).
enum TriggerMatch {
  /// Any one of them sets the rule off.
  any,

  /// Each of them, within the window.
  all;

  static TriggerMatch fromWire(Object? v) => v == 'any' ? any : all;
}

/// Several detections and mode changes together (ADR 0042): any one of
/// them, or all of them within [withinSeconds] (in the order listed with
/// [inOrder]).
final class CombinedTrigger extends AutomationTrigger {
  const CombinedTrigger({
    required this.triggers,
    this.match = TriggerMatch.all,
    this.withinSeconds,
    this.inOrder = false,
  });

  factory CombinedTrigger.fromJson(Json j) => CombinedTrigger(
    match: TriggerMatch.fromWire(j['match']),
    withinSeconds: (j['withinSeconds'] as num?)?.toInt(),
    inOrder: j['inOrder'] as bool? ?? false,
    triggers: asJsonList(j['triggers'])
        .map(AutomationTrigger.fromJson)
        .toList(),
  );

  final TriggerMatch match;

  /// `all` only: the first to the last within this long.
  final int? withinSeconds;

  /// `all` only: in the order listed.
  final bool inOrder;
  final List<AutomationTrigger> triggers;

  @override
  List<AutomationTrigger> get leaves => triggers;

  CombinedTrigger copyWith({
    TriggerMatch? match,
    int? withinSeconds,
    bool clearWithin = false,
    bool? inOrder,
    List<AutomationTrigger>? triggers,
  }) => CombinedTrigger(
    match: match ?? this.match,
    withinSeconds: clearWithin ? null : (withinSeconds ?? this.withinSeconds),
    inOrder: inOrder ?? this.inOrder,
    triggers: triggers ?? this.triggers,
  );

  @override
  Json toJson() => {
    'kind': 'combined',
    'match': match.name,
    if (withinSeconds != null) 'withinSeconds': withinSeconds,
    if (inOrder) 'inOrder': true,
    'triggers': triggers.map((t) => t.toJson()).toList(),
  };

  @override
  List<Object?> get props => [match, withinSeconds, inOrder, triggers];
}

/// What a [CameraCondition] asks of its camera.
enum CameraIs {
  privacyOn,
  privacyOff,

  /// Reachable (privacy mode counts).
  online,

  /// Not reachable.
  offline,

  /// One of the detections is going on, or was lately.
  seen,

  /// None of them.
  notSeen;

  bool get needsDetections => this == seen || this == notSeen;

  static CameraIs? fromWire(Object? v) =>
      values.where((s) => s.name == v).firstOrNull;
}

/// Only while another camera is so (ADR 0042): its privacy mode, whether
/// it answers, or what it saw lately. [state] is kept as it came, so a
/// newer hub's state survives a save.
class CameraCondition extends Equatable {
  const CameraCondition({
    required this.camera,
    required this.state,
    this.detections = const [],
    this.withinSeconds,
  });

  factory CameraCondition.fromJson(Json j) => CameraCondition(
    camera: j['camera'] as String,
    state: j['state'] as String,
    detections: asStrings(j['detections']),
    withinSeconds: (j['withinSeconds'] as num?)?.toInt(),
  );

  final String camera;

  /// The wire state (`CameraIs.name`).
  final String state;

  /// `seen` / `notSeen`: which detections.
  final List<String> detections;

  /// `seen` / `notSeen`: going on now, or within this long.
  final int? withinSeconds;

  /// Null for a state this app doesn't know.
  CameraIs? get kind => CameraIs.fromWire(state);

  CameraCondition copyWith({
    String? camera,
    CameraIs? kind,
    List<String>? detections,
    int? withinSeconds,
  }) {
    final next = kind ?? this.kind;
    final seen = next?.needsDetections ?? false;
    return CameraCondition(
      camera: camera ?? this.camera,
      state: next?.name ?? state,
      detections: seen ? (detections ?? this.detections) : const [],
      withinSeconds: seen ? (withinSeconds ?? this.withinSeconds ?? 60) : null,
    );
  }

  Json toJson() => {
    'camera': camera,
    'state': state,
    if (detections.isNotEmpty) 'detections': detections,
    if (withinSeconds != null) 'withinSeconds': withinSeconds,
  };

  @override
  List<Object?> get props => [camera, state, detections, withinSeconds];
}

/// A detection starts on one of [cameras] (none: any camera).
final class DetectionTrigger extends AutomationTrigger {
  const DetectionTrigger({required this.detections, this.cameras = const []});

  final List<String> detections;
  final List<String> cameras;

  DetectionTrigger copyWith({
    List<String>? detections,
    List<String>? cameras,
  }) => DetectionTrigger(
    detections: detections ?? this.detections,
    cameras: cameras ?? this.cameras,
  );

  @override
  Json toJson() => {
    'kind': 'detection',
    'detections': detections,
    'cameras': cameras,
  };

  @override
  List<Object?> get props => [detections, cameras];
}

/// The hub switches to [mode] (someone arrives, everyone left…).
final class ModeTrigger extends AutomationTrigger {
  const ModeTrigger(this.mode);
  final HubMode mode;

  @override
  Json toJson() => {'kind': 'mode', 'mode': mode.name};

  @override
  List<Object?> get props => [mode];
}

/// From a newer hub: kept as it came.
final class UnknownTrigger extends AutomationTrigger {
  const UnknownTrigger(this.raw);
  final Json raw;

  @override
  Json toJson() => raw;

  @override
  List<Object?> get props => [raw];
}

/// Only then: in [mode], within [hours], while [cameras] are so.
class AutomationConditions extends Equatable {
  const AutomationConditions({this.mode, this.hours, this.cameras = const []});

  factory AutomationConditions.fromJson(Json? j) => j == null
      ? const AutomationConditions()
      : AutomationConditions(
          mode: j['mode'] == null ? null : HubMode.fromWire(j['mode']),
          hours: j['hours'] == null
              ? null
              : GuestHours.fromJson(asJson(j['hours'])),
          cameras: asJsonList(j['cameras'])
              .map(CameraCondition.fromJson)
              .toList(),
        );

  final HubMode? mode;
  final GuestHours? hours;

  /// Conditions on other cameras (ADR 0042), all of them.
  final List<CameraCondition> cameras;

  bool get isEmpty => mode == null && hours == null && cameras.isEmpty;

  AutomationConditions copyWith({
    HubMode? mode,
    bool clearMode = false,
    GuestHours? hours,
    bool clearHours = false,
    List<CameraCondition>? cameras,
  }) => AutomationConditions(
    mode: clearMode ? null : (mode ?? this.mode),
    hours: clearHours ? null : (hours ?? this.hours),
    cameras: cameras ?? this.cameras,
  );

  Json toJson() => {
    if (mode != null) 'mode': mode!.name,
    if (hours != null) 'hours': hours!.toJson(),
    if (cameras.isNotEmpty) 'cameras': cameras.map((c) => c.toJson()).toList(),
  };

  @override
  List<Object?> get props => [mode, hours, cameras];
}

/// What a step does. [camera] (where there is one): a camera id,
/// [triggerCamera] or [allCameras].
sealed class StepAction extends Equatable {
  const StepAction();

  factory StepAction.fromJson(Json j) => switch (j['action']) {
    'push' => const PushAction(),
    'email' => const EmailAction(),
    'record' => RecordAction(
      camera: j['camera'] as String,
      seconds: asInt(j['seconds']),
    ),
    'light' => LightAction(
      camera: j['camera'] as String,
      seconds: asInt(j['seconds']),
      brightness: (j['brightness'] as num?)?.toInt(),
    ),
    'preset' => PresetAction(
      camera: j['camera'] as String,
      preset: asInt(j['preset']),
    ),
    'privacy' => PrivacyAction(
      camera: j['camera'] as String,
      on: j['on'] as bool? ?? false,
    ),
    'mode' => ModeAction(HubMode.fromWire(j['mode'])),
    'webhook' => WebhookAction(
      url: j['url'] as String,
      header: j['header'] as String?,
      secret: j['secret'] as String?,
      hasSecret: j['hasSecret'] as bool? ?? false,
    ),
    'mqtt' => const MqttAction(),
    'siren' => SirenAction(
      camera: j['camera'] as String,
      seconds: asInt(j['seconds']),
    ),
    _ => UnknownAction(Map.of(j)..remove('delaySeconds')),
  };

  /// The action's name on the wire (`StepResult.action`).
  String get kind;

  /// The camera it acts on, if any.
  String? get camera => null;

  Json toJson();
}

final class PushAction extends StepAction {
  const PushAction();
  @override
  String get kind => 'push';
  @override
  Json toJson() => {'action': kind};
  @override
  List<Object?> get props => const [];
}

final class EmailAction extends StepAction {
  const EmailAction();
  @override
  String get kind => 'email';
  @override
  Json toJson() => {'action': kind};
  @override
  List<Object?> get props => const [];
}

final class MqttAction extends StepAction {
  const MqttAction();
  @override
  String get kind => 'mqtt';
  @override
  Json toJson() => {'action': kind};
  @override
  List<Object?> get props => const [];
}

/// A clip on [camera] for [seconds] (5–120).
final class RecordAction extends StepAction {
  const RecordAction({required this.camera, this.seconds = 30});
  @override
  final String camera;
  final int seconds;
  @override
  String get kind => 'record';
  @override
  Json toJson() => {'action': kind, 'camera': camera, 'seconds': seconds};
  @override
  List<Object?> get props => [camera, seconds];
}

/// The floodlight on for [seconds], then off.
final class LightAction extends StepAction {
  const LightAction({required this.camera, this.seconds = 60, this.brightness});
  @override
  final String camera;
  final int seconds;
  final int? brightness;
  @override
  String get kind => 'light';
  @override
  Json toJson() => {
    'action': kind,
    'camera': camera,
    'seconds': seconds,
    if (brightness != null) 'brightness': brightness,
  };
  @override
  List<Object?> get props => [camera, seconds, brightness];
}

/// Turn to a saved PTZ preset.
final class PresetAction extends StepAction {
  const PresetAction({required this.camera, required this.preset});
  @override
  final String camera;
  final int preset;
  @override
  String get kind => 'preset';
  @override
  Json toJson() => {'action': kind, 'camera': camera, 'preset': preset};
  @override
  List<Object?> get props => [camera, preset];
}

/// Privacy mode [on] or off.
final class PrivacyAction extends StepAction {
  const PrivacyAction({required this.camera, required this.on});
  @override
  final String camera;
  final bool on;
  @override
  String get kind => 'privacy';
  @override
  Json toJson() => {'action': kind, 'camera': camera, 'on': on};
  @override
  List<Object?> get props => [camera, on];
}

/// Switch the hub to [mode].
final class ModeAction extends StepAction {
  const ModeAction(this.mode);
  final HubMode mode;
  @override
  String get kind => 'mode';
  @override
  Json toJson() => {'action': kind, 'mode': mode.name};
  @override
  List<Object?> get props => [mode];
}

/// POST the run to [url]. [secret] is write-only: sent to save, never shown
/// back ([hasSecret] instead); null keeps the saved one for the same address
/// and header, `''` clears it.
final class WebhookAction extends StepAction {
  const WebhookAction({
    required this.url,
    this.header,
    this.secret,
    this.hasSecret = false,
  });
  final String url;
  final String? header;
  final String? secret;
  final bool hasSecret;
  @override
  String get kind => 'webhook';

  WebhookAction copyWith({
    String? url,
    String? header,
    bool clearHeader = false,
    String? secret,
    bool clearSecret = false,
  }) => WebhookAction(
    url: url ?? this.url,
    header: clearHeader ? null : (header ?? this.header),
    secret: clearSecret ? null : (secret ?? this.secret),
    hasSecret: hasSecret,
  );

  @override
  Json toJson() => {
    'action': kind,
    'url': url,
    if (header != null) 'header': header,
    if (secret != null) 'secret': secret,
    if (hasSecret) 'hasSecret': true,
  };

  @override
  List<Object?> get props => [url, header, secret, hasSecret];
}

/// Sound the siren for [seconds]. Loud: a test run never sounds it.
final class SirenAction extends StepAction {
  const SirenAction({required this.camera, this.seconds = 10});
  @override
  final String camera;
  final int seconds;
  @override
  String get kind => 'siren';
  @override
  Json toJson() => {'action': kind, 'camera': camera, 'seconds': seconds};
  @override
  List<Object?> get props => [camera, seconds];
}

/// From a newer hub: kept as it came.
final class UnknownAction extends StepAction {
  const UnknownAction(this.raw);
  final Json raw;
  @override
  String get kind => raw['action'] as String? ?? 'unknown';
  @override
  Json toJson() => raw;
  @override
  List<Object?> get props => [raw];
}

/// One thing a rule does, after waiting [delaySeconds].
class AutomationStep extends Equatable {
  const AutomationStep(this.action, {this.delaySeconds = 0});

  factory AutomationStep.fromJson(Json j) => AutomationStep(
    StepAction.fromJson(j),
    delaySeconds: asInt(j['delaySeconds']),
  );

  final StepAction action;
  final int delaySeconds;

  AutomationStep copyWith({StepAction? action, int? delaySeconds}) =>
      AutomationStep(
        action ?? this.action,
        delaySeconds: delaySeconds ?? this.delaySeconds,
      );

  Json toJson() => {
    ...action.toJson(),
    if (delaySeconds > 0) 'delaySeconds': delaySeconds,
  };

  @override
  List<Object?> get props => [action, delaySeconds];
}

/// `POST /v1/automations`, `PUT /v1/automations/{id}`.
class AutomationRequest extends Equatable {
  const AutomationRequest({
    required this.name,
    required this.trigger,
    this.enabled = true,
    this.conditions = const AutomationConditions(),
    this.cooldownSeconds = AutomationLimits.defaultCooldown,
    this.actions = const [],
  });

  factory AutomationRequest.fromJson(Json j) => AutomationRequest(
    name: j['name'] as String,
    enabled: j['enabled'] as bool? ?? true,
    trigger: AutomationTrigger.fromJson(asJson(j['trigger'])),
    conditions: AutomationConditions.fromJson(
      j['conditions'] == null ? null : asJson(j['conditions']),
    ),
    cooldownSeconds: asInt(
      j['cooldownSeconds'],
      AutomationLimits.defaultCooldown,
    ),
    actions: asJsonList(j['actions']).map(AutomationStep.fromJson).toList(),
  );

  final String name;
  final bool enabled;
  final AutomationTrigger trigger;
  final AutomationConditions conditions;
  final int cooldownSeconds;
  final List<AutomationStep> actions;

  /// A detection sets it off (one of a combined trigger's counts).
  bool get isDetection => trigger.hasDetection;

  AutomationRequest copyWith({
    String? name,
    bool? enabled,
    AutomationTrigger? trigger,
    AutomationConditions? conditions,
    int? cooldownSeconds,
    List<AutomationStep>? actions,
  }) => AutomationRequest(
    name: name ?? this.name,
    enabled: enabled ?? this.enabled,
    trigger: trigger ?? this.trigger,
    conditions: conditions ?? this.conditions,
    cooldownSeconds: cooldownSeconds ?? this.cooldownSeconds,
    actions: actions ?? this.actions,
  );

  Json toJson() => {
    'name': name,
    'enabled': enabled,
    'trigger': trigger.toJson(),
    if (!conditions.isEmpty) 'conditions': conditions.toJson(),
    'cooldownSeconds': cooldownSeconds,
    'actions': actions.map((s) => s.toJson()).toList(),
  };

  @override
  List<Object?> get props => [
    name,
    enabled,
    trigger,
    conditions,
    cooldownSeconds,
    actions,
  ];
}

/// `PATCH /v1/automations/{id}`.
class AutomationPatch extends Equatable {
  const AutomationPatch({required this.enabled});

  factory AutomationPatch.fromJson(Json j) =>
      AutomationPatch(enabled: j['enabled'] as bool);

  final bool enabled;

  Json toJson() => {'enabled': enabled};

  @override
  List<Object?> get props => [enabled];
}

/// A rule as the hub shows it (webhook secrets as `hasSecret`).
class Automation extends Equatable {
  const Automation({
    required this.id,
    required this.name,
    required this.enabled,
    required this.trigger,
    required this.cooldownSeconds,
    required this.actions,
    required this.createdAt,
    this.conditions = const AutomationConditions(),
    this.lastRun,
  });

  factory Automation.fromJson(Json j) => Automation(
    id: j['id'] as String,
    name: j['name'] as String,
    enabled: j['enabled'] as bool? ?? true,
    trigger: AutomationTrigger.fromJson(asJson(j['trigger'])),
    conditions: AutomationConditions.fromJson(
      j['conditions'] == null ? null : asJson(j['conditions']),
    ),
    cooldownSeconds: asInt(
      j['cooldownSeconds'],
      AutomationLimits.defaultCooldown,
    ),
    actions: asJsonList(j['actions']).map(AutomationStep.fromJson).toList(),
    lastRun: j['lastRun'] == null
        ? null
        : AutomationRun.fromJson(asJson(j['lastRun'])),
    createdAt: parseTime(j['createdAt']),
  );

  final String id;
  final String name;
  final bool enabled;
  final AutomationTrigger trigger;
  final AutomationConditions conditions;
  final int cooldownSeconds;
  final List<AutomationStep> actions;

  /// The last time it ran (a test run too); null before.
  final AutomationRun? lastRun;
  final DateTime createdAt;

  /// What `PUT` sends back to change it: webhook secrets are left out, so
  /// the hub keeps them.
  AutomationRequest toRequest() => AutomationRequest(
    name: name,
    enabled: enabled,
    trigger: trigger,
    conditions: conditions,
    cooldownSeconds: cooldownSeconds,
    actions: actions,
  );

  Automation copyWith({bool? enabled, AutomationRun? lastRun}) => Automation(
    id: id,
    name: name,
    enabled: enabled ?? this.enabled,
    trigger: trigger,
    conditions: conditions,
    cooldownSeconds: cooldownSeconds,
    actions: actions,
    lastRun: lastRun ?? this.lastRun,
    createdAt: createdAt,
  );

  Json toJson() => {
    'id': id,
    'name': name,
    'enabled': enabled,
    'trigger': trigger.toJson(),
    if (!conditions.isEmpty) 'conditions': conditions.toJson(),
    'cooldownSeconds': cooldownSeconds,
    'actions': actions.map((s) => s.toJson()).toList(),
    'lastRun': lastRun?.toJson(),
    'createdAt': formatTime(createdAt),
  };

  @override
  List<Object?> get props => [
    id,
    name,
    enabled,
    trigger,
    conditions,
    cooldownSeconds,
    actions,
    lastRun,
    createdAt,
  ];
}

/// `GET /v1/automations`.
class AutomationList extends Equatable {
  const AutomationList({
    this.automations = const [],
    this.mqtt = false,
    this.email = false,
  });

  factory AutomationList.fromJson(Json j) => AutomationList(
    automations: asJsonList(j['automations']).map(Automation.fromJson).toList(),
    mqtt: j['mqtt'] as bool? ?? false,
    email: j['email'] as bool? ?? false,
  );

  final List<Automation> automations;

  /// The MQTT bridge is on.
  final bool mqtt;

  /// The hub's email can send.
  final bool email;

  AutomationList copyWith({List<Automation>? automations}) => AutomationList(
    automations: automations ?? this.automations,
    mqtt: mqtt,
    email: email,
  );

  Json toJson() => {
    'automations': automations.map((a) => a.toJson()).toList(),
    'mqtt': mqtt,
    'email': email,
  };

  @override
  List<Object?> get props => [automations, mqtt, email];
}

/// What set a run off.
sealed class RunCause extends Equatable {
  const RunCause();

  factory RunCause.fromJson(Json j) => switch (j['kind']) {
    'detection' => DetectionCause(
      cameraId: j['cameraId'] as String,
      cameraName: j['cameraName'] as String? ?? '',
      detection: j['detection'] as String,
      eventId: j['eventId'] as String?,
    ),
    'mode' => ModeCause(
      HubMode.fromWire(j['mode']),
      changedBy: j['changedBy'] as String?,
    ),
    'test' => const TestCause(),
    _ => UnknownCause(j),
  };

  Json toJson();
}

final class DetectionCause extends RunCause {
  const DetectionCause({
    required this.cameraId,
    required this.cameraName,
    required this.detection,
    this.eventId,
  });
  final String cameraId;
  final String cameraName;
  final String detection;
  final String? eventId;

  @override
  Json toJson() => {
    'kind': 'detection',
    'cameraId': cameraId,
    'cameraName': cameraName,
    'detection': detection,
    if (eventId != null) 'eventId': eventId,
  };

  @override
  List<Object?> get props => [cameraId, cameraName, detection, eventId];
}

final class ModeCause extends RunCause {
  const ModeCause(this.mode, {this.changedBy});
  final HubMode mode;
  final String? changedBy;

  @override
  Json toJson() => {
    'kind': 'mode',
    'mode': mode.name,
    if (changedBy != null) 'changedBy': changedBy,
  };

  @override
  List<Object?> get props => [mode, changedBy];
}

/// The Test button.
final class TestCause extends RunCause {
  const TestCause();
  @override
  Json toJson() => {'kind': 'test'};
  @override
  List<Object?> get props => const [];
}

final class UnknownCause extends RunCause {
  const UnknownCause(this.raw);
  final Json raw;
  @override
  Json toJson() => raw;
  @override
  List<Object?> get props => [raw];
}

enum StepOutcome {
  ok,
  failed,

  /// Not tried: see the reason.
  skipped;

  static StepOutcome fromWire(Object? v) =>
      values.firstWhere((o) => o.name == v, orElse: () => failed);
}

/// Why a step failed or was skipped (`StepResult.reason`); unknown ones are
/// worded generically.
abstract final class StepReason {
  static const cameraOffline = 'camera_offline';
  static const unsupported = 'unsupported';
  static const privacy = 'privacy';
  static const notSetUp = 'not_set_up';
  static const mqttOff = 'mqtt_off';
  static const needsHub = 'needs_hub';
  static const alreadySent = 'already_sent';
  static const test = 'test';
  static const nobody = 'nobody';
  static const rate = 'rate';
  static const refused = 'refused';
  static const timeout = 'timeout';
  static const diskFull = 'disk_full';
  static const unchanged = 'unchanged';
  static const failed = 'failed';
}

/// One step's result in a run.
class StepResult extends Equatable {
  const StepResult({required this.action, required this.outcome, this.reason});

  factory StepResult.fromJson(Json j) => StepResult(
    action: j['action'] as String,
    outcome: StepOutcome.fromWire(j['outcome']),
    reason: j['reason'] as String?,
  );

  final String action;
  final StepOutcome outcome;
  final String? reason;

  Json toJson() => {
    'action': action,
    'outcome': outcome.name,
    if (reason != null) 'reason': reason,
  };

  @override
  List<Object?> get props => [action, outcome, reason];
}

/// A rule's run: when, why, how each step went. [ok]: no step failed.
class AutomationRun extends Equatable {
  const AutomationRun({
    required this.at,
    required this.cause,
    required this.ok,
    this.results = const [],
  });

  factory AutomationRun.fromJson(Json j) => AutomationRun(
    at: parseTime(j['at']),
    cause: RunCause.fromJson(asJson(j['cause'])),
    ok: j['ok'] as bool? ?? false,
    results: asJsonList(j['results']).map(StepResult.fromJson).toList(),
  );

  final DateTime at;
  final RunCause cause;
  final bool ok;
  final List<StepResult> results;

  Json toJson() => {
    'at': formatTime(at),
    'cause': cause.toJson(),
    'ok': ok,
    'results': results.map((r) => r.toJson()).toList(),
  };

  @override
  List<Object?> get props => [at, cause, ok, results];
}

/// What a webhook receives and MQTT publishes for a run.
class AutomationPayload extends Equatable {
  const AutomationPayload({
    required this.v,
    required this.hubId,
    required this.hubName,
    required this.automationId,
    required this.automationName,
    required this.at,
    required this.cause,
  });

  factory AutomationPayload.fromJson(Json j) {
    final a = asJson(j['automation']);
    return AutomationPayload(
      v: asInt(j['v'], 1),
      hubId: j['hubId'] as String,
      hubName: j['hubName'] as String,
      automationId: a['id'] as String,
      automationName: a['name'] as String,
      at: parseTime(j['at']),
      cause: RunCause.fromJson(asJson(j['cause'])),
    );
  }

  final int v;
  final String hubId;
  final String hubName;
  final String automationId;
  final String automationName;
  final DateTime at;
  final RunCause cause;

  Json toJson() => {
    'v': v,
    'hubId': hubId,
    'hubName': hubName,
    'automation': {'id': automationId, 'name': automationName},
    'at': formatTime(at),
    'cause': cause.toJson(),
  };

  @override
  List<Object?> get props => [
    v,
    hubId,
    hubName,
    automationId,
    automationName,
    at,
    cause,
  ];
}
