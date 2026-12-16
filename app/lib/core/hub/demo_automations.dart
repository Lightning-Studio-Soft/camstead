import 'package:camstead/core/api/dto/automation_dto.dart';
import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/timelapse_dto.dart';
import 'package:camstead/core/hub/demo_hub.dart';

/// Demo automations and time lapses (ADR 0038, 0039), as the hub would show
/// them: a floodlight at night, privacy after everyone left, and a doorbell
/// rule that's switched off and whose webhook timed out last time.
abstract final class DemoAutomations {
  static const personId = '0192a8f0-0000-7000-8000-0000000000a1';
  static const leftId = '0192a8f0-0000-7000-8000-0000000000a2';
  static const doorbellId = '0192a8f0-0000-7000-8000-0000000000a3';

  /// Every night, 22:00 to 06:00, in the demo hub's zone.
  static const nights = GuestHours(
    days: Weekday.values,
    start: '22:00',
    end: '06:00',
    timeZone: 'Europe/Lisbon',
  );

  static List<Automation> rules(DateTime now) => [
    Automation(
      id: personId,
      name: 'Person at night',
      enabled: true,
      trigger: const DetectionTrigger(detections: [Detection.person]),
      conditions: const AutomationConditions(hours: nights),
      cooldownSeconds: 60,
      actions: const [
        AutomationStep(LightAction(camera: triggerCamera, seconds: 60)),
        AutomationStep(PushAction()),
      ],
      lastRun: AutomationRun(
        at: now.subtract(const Duration(hours: 7, minutes: 12)),
        cause: const DetectionCause(
          cameraId: DemoHub.yardId,
          cameraName: 'Backyard',
          detection: Detection.person,
        ),
        ok: true,
        results: const [
          StepResult(action: 'light', outcome: StepOutcome.ok),
          StepResult(action: 'push', outcome: StepOutcome.ok),
        ],
      ),
      createdAt: now.subtract(const Duration(days: 12)),
    ),
    Automation(
      id: leftId,
      name: 'Everyone left',
      enabled: true,
      trigger: const ModeTrigger(HubMode.away),
      cooldownSeconds: 60,
      actions: const [
        AutomationStep(PrivacyAction(camera: allCameras, on: false)),
      ],
      lastRun: AutomationRun(
        at: now.subtract(const Duration(hours: 5)),
        cause: const ModeCause(HubMode.away, changedBy: 'Everyone left'),
        ok: true,
        results: const [StepResult(action: 'privacy', outcome: StepOutcome.ok)],
      ),
      createdAt: now.subtract(const Duration(days: 10)),
    ),
    Automation(
      id: doorbellId,
      name: 'Doorbell',
      enabled: false,
      trigger: const DetectionTrigger(
        detections: [Detection.visitor],
        cameras: [DemoHub.doorId],
      ),
      cooldownSeconds: 30,
      actions: const [
        AutomationStep(RecordAction(camera: DemoHub.livingId)),
        AutomationStep(
          WebhookAction(
            url: 'http://homeassistant.local:8123/api/webhook/doorbell',
            header: 'X-Camstead-Secret',
            hasSecret: true,
          ),
        ),
        AutomationStep(PushAction()),
      ],
      lastRun: AutomationRun(
        at: now.subtract(const Duration(days: 1, hours: 2)),
        cause: const DetectionCause(
          cameraId: DemoHub.doorId,
          cameraName: 'Front Door',
          detection: Detection.visitor,
        ),
        ok: false,
        results: const [
          StepResult(action: 'record', outcome: StepOutcome.ok),
          StepResult(
            action: 'webhook',
            outcome: StepOutcome.failed,
            reason: StepReason.timeout,
          ),
          StepResult(
            action: 'push',
            outcome: StepOutcome.skipped,
            reason: StepReason.alreadySent,
          ),
        ],
      ),
      createdAt: now.subtract(const Duration(days: 3)),
    ),
  ];

  /// What a test run answers: every step ok, the siren never sounded.
  static AutomationRun testRun(AutomationRequest rule, DateTime now) =>
      AutomationRun(
        at: now,
        cause: const TestCause(),
        ok: true,
        results: [
          for (final s in rule.actions)
            switch (s.action) {
              SirenAction() => const StepResult(
                action: 'siren',
                outcome: StepOutcome.skipped,
                reason: StepReason.test,
              ),
              MqttAction() => const StepResult(
                action: 'mqtt',
                outcome: StepOutcome.skipped,
                reason: StepReason.mqttOff,
              ),
              final a => StepResult(action: a.kind, outcome: StepOutcome.ok),
            },
        ],
      );

  /// The living room is taking one now (it serves one stream at a time);
  /// the backyard's runs every morning.
  static Timelapse timelapse(Camera camera, DateTime now) {
    final streams = [for (final s in camera.streams) StreamKind.fromWire(s.id)];
    return switch (camera.id) {
      DemoHub.livingId => Timelapse(
        settings: const TimelapseSettings(),
        running: TimelapseRun(
          clipId: '0192a8f0-0000-7000-8000-0000000000f7',
          startedAt: now.subtract(const Duration(minutes: 20)),
          endsAt: now.add(const Duration(minutes: 40)),
          frames: 120,
          capturing: true,
        ),
        singleStream: true,
        streams: streams,
      ),
      DemoHub.yardId => Timelapse(
        settings: const TimelapseSettings(
          intervalSeconds: 60,
          spanMinutes: 720,
          fps: 24,
          stream: StreamKind.main,
          daily: DailyStart(start: '06:00', timeZone: 'Europe/Lisbon'),
        ),
        streams: streams,
      ),
      _ => Timelapse(streams: streams, available: !camera.capabilities.battery),
    };
  }
}
