import 'package:camstead/core/api/dto/automation_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';

/// The common rules, ready to adjust (Settings → Automations → Add).
enum AutomationTemplate {
  /// A person at night: the floodlight of the camera that saw it, and an
  /// alert.
  personAtNight,

  /// Everyone left: every camera wakes up from privacy mode.
  everyoneLeft,

  /// Someone is home: every camera goes to privacy mode.
  someoneHome,

  /// A doorbell press: a clip from that camera, and an alert.
  doorbell,

  // ---- automations v2 (2026-10-17, ADR 0042)

  /// A person on one camera, then another, within 30 s: an alert and a
  /// clip from the camera that saw them last.
  someoneWalksUp,

  /// Motion anywhere while a camera is offline: an alert and a clip, so
  /// another camera covers for it.
  coverCamera,

  /// A person outside while an indoor camera is in privacy mode: an alert.
  insidePrivate,

  /// Nothing yet.
  blank,
}

/// Every night, 22:00 to 06:00, in [timeZone].
GuestHours nightHours(String timeZone) => GuestHours(
  days: Weekday.values,
  start: '22:00',
  end: '06:00',
  timeZone: timeZone,
);

/// [template] as a request named [name], its hours in [timeZone] (the
/// phone's); templates that name cameras pick from [cameras].
AutomationRequest templateRequest(
  AutomationTemplate template, {
  required String name,
  required String timeZone,
  List<Camera> cameras = const [],
}) => switch (template) {
  AutomationTemplate.personAtNight => AutomationRequest(
    name: name,
    trigger: const DetectionTrigger(detections: [Detection.person]),
    conditions: AutomationConditions(hours: nightHours(timeZone)),
    actions: const [
      AutomationStep(LightAction(camera: triggerCamera)),
      AutomationStep(PushAction()),
    ],
  ),
  AutomationTemplate.everyoneLeft => AutomationRequest(
    name: name,
    trigger: const ModeTrigger(HubMode.away),
    actions: const [
      AutomationStep(PrivacyAction(camera: allCameras, on: false)),
    ],
  ),
  AutomationTemplate.someoneHome => AutomationRequest(
    name: name,
    trigger: const ModeTrigger(HubMode.home),
    actions: const [
      AutomationStep(PrivacyAction(camera: allCameras, on: true)),
    ],
  ),
  AutomationTemplate.doorbell => AutomationRequest(
    name: name,
    trigger: const DetectionTrigger(detections: [Detection.visitor]),
    actions: const [
      AutomationStep(RecordAction(camera: triggerCamera)),
      AutomationStep(PushAction()),
    ],
  ),
  AutomationTemplate.someoneWalksUp => _walksUp(name, cameras),
  AutomationTemplate.coverCamera => _cover(name, cameras),
  AutomationTemplate.insidePrivate => _insidePrivate(name, cameras),
  AutomationTemplate.blank => AutomationRequest(
    name: name,
    trigger: const DetectionTrigger(detections: [Detection.person]),
  ),
};

/// The cameras that see [kind], most likely first.
List<Camera> _seeing(List<Camera> cameras, String kind) => [
  for (final c in cameras)
    if (c.capabilities.detections.contains(kind)) c,
];

/// A person on the first camera, then the second, within 30 s.
AutomationRequest _walksUp(String name, List<Camera> cameras) {
  final seeing = _seeing(cameras, Detection.person);
  DetectionTrigger on(Camera? c) =>
      DetectionTrigger(detections: const [Detection.person], cameras: [?c?.id]);
  return AutomationRequest(
    name: name,
    trigger: CombinedTrigger(
      triggers: [on(seeing.firstOrNull), on(seeing.skip(1).firstOrNull)],
      withinSeconds: 30,
      inOrder: true,
    ),
    cooldownSeconds: 120,
    actions: const [
      AutomationStep(PushAction()),
      AutomationStep(RecordAction(camera: triggerCamera)),
    ],
  );
}

/// Motion on any camera while one of them (the first that can be offline:
/// any) is offline.
AutomationRequest _cover(String name, List<Camera> cameras) {
  final watched = cameras.firstOrNull;
  return AutomationRequest(
    name: name,
    trigger: const DetectionTrigger(
      detections: [Detection.motion, Detection.person],
    ),
    conditions: AutomationConditions(
      cameras: [
        if (watched != null)
          CameraCondition(camera: watched.id, state: CameraIs.offline.name),
      ],
    ),
    actions: const [
      AutomationStep(PushAction()),
      AutomationStep(RecordAction(camera: triggerCamera)),
    ],
  );
}

/// A person on another camera while the first camera with privacy mode is
/// private (inside).
AutomationRequest _insidePrivate(String name, List<Camera> cameras) {
  final inside = cameras.where((c) => c.capabilities.privacy).firstOrNull;
  final outside = [
    for (final c in _seeing(cameras, Detection.person))
      if (c.id != inside?.id) c.id,
  ];
  return AutomationRequest(
    name: name,
    trigger: DetectionTrigger(
      detections: const [Detection.person],
      cameras: outside,
    ),
    conditions: AutomationConditions(
      cameras: [
        if (inside != null)
          CameraCondition(camera: inside.id, state: CameraIs.privacyOn.name),
      ],
    ),
    actions: const [AutomationStep(PushAction())],
  );
}

/// A new step of [kind] (`push`, `light`…) with sensible values: the camera
/// that saw it for a detection rule, else the first camera that can, or
/// every camera.
StepAction newAction(
  String kind, {
  required bool detection,
  required List<Camera> cameras,
}) {
  String pick(bool Function(CameraCapabilities c) can, {bool all = false}) {
    if (detection) return triggerCamera;
    if (all) return allCameras;
    return cameras.where((c) => can(c.capabilities)).firstOrNull?.id ??
        cameras.firstOrNull?.id ??
        allCameras;
  }

  return switch (kind) {
    'email' => const EmailAction(),
    'record' => RecordAction(camera: pick((_) => true)),
    'light' => LightAction(camera: pick((c) => c.light)),
    'preset' => PresetAction(
      camera: pick((c) => c.ptz?.presets ?? false),
      preset: 0,
    ),
    'privacyOn' => PrivacyAction(
      camera: pick((c) => c.privacy, all: true),
      on: true,
    ),
    'privacyOff' => PrivacyAction(
      camera: pick((c) => c.privacy, all: true),
      on: false,
    ),
    'mode' => const ModeAction(HubMode.away),
    'webhook' => const WebhookAction(url: ''),
    'mqtt' => const MqttAction(),
    'siren' => SirenAction(camera: pick((c) => c.siren)),
    _ => const PushAction(),
  };
}

/// What the builder offers, in order. `privacyOn` and `privacyOff` are one
/// action on the wire.
const stepKinds = [
  'push',
  'email',
  'record',
  'light',
  'preset',
  'privacyOff',
  'privacyOn',
  'mode',
  'webhook',
  'mqtt',
  'siren',
];

/// Why a draft can't be saved yet.
enum DraftProblem { name, detection, steps, condition }

DraftProblem? draftProblem(AutomationRequest r) {
  if (r.name.trim().isEmpty) return DraftProblem.name;
  for (final t in r.trigger.leaves) {
    if (t case DetectionTrigger(:final detections) when detections.isEmpty) {
      return DraftProblem.detection;
    }
  }
  for (final c in r.conditions.cameras) {
    if ((c.kind?.needsDetections ?? false) && c.detections.isEmpty) {
      return DraftProblem.condition;
    }
  }
  if (r.actions.isEmpty) return DraftProblem.steps;
  return null;
}
