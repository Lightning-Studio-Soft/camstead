import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/automation_dto.dart';
import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/api/dto/timelapse_dto.dart';
import 'package:flutter_test/flutter_test.dart';

import 'hub_fixtures_test.dart' show normalize;

/// contracts/fixtures/automations (ADR 0038) and contracts/fixtures/timelapse
/// (ADR 0039) round-trip unchanged; `camstead-core` asserts the same files
/// from Rust (tests/automation_fixtures.rs).
final Map<String, Json Function(Json)> automationRoundTrips = {
  'Automation': (j) => Automation.fromJson(j).toJson(),
  'AutomationList': (j) => AutomationList.fromJson(j).toJson(),
  'AutomationRequest': (j) => AutomationRequest.fromJson(j).toJson(),
  'AutomationPatch': (j) => AutomationPatch.fromJson(j).toJson(),
  'AutomationRun': (j) => AutomationRun.fromJson(j).toJson(),
  'Payload': (j) => AutomationPayload.fromJson(j).toJson(),
};

final Map<String, Json Function(Json)> timelapseRoundTrips = {
  'Timelapse': (j) => Timelapse.fromJson(j).toJson(),
  'TimelapseSettings': (j) => TimelapseSettings.fromJson(j).toJson(),
  'Clip': (j) => HubClip.fromJson(j).toJson(),
};

Json _read(String dir, String name) => asJson(
  jsonDecode(File('../contracts/fixtures/$dir/$name').readAsStringSync()),
);

void _roundTrips(String dir, Map<String, Json Function(Json)> models) {
  final manifest = _read(dir, 'manifest.json');

  test('every $dir fixture is listed and has a Dart model', () {
    final files = Directory('../contracts/fixtures/$dir')
        .listSync()
        .map((f) => f.uri.pathSegments.last)
        .where((n) => n.endsWith('.json') && n != 'manifest.json');
    expect(files.where((f) => !manifest.containsKey(f)), isEmpty);
    expect(manifest.values.where((t) => !models.containsKey(t)), isEmpty);
  });

  for (final MapEntry(key: file, value: type as String) in manifest.entries) {
    test('$dir/$file ($type) round-trips', () {
      final json = _read(dir, file);
      expect(normalize(models[type]!(json)), normalize(json));
    });
  }
}

void main() {
  _roundTrips('automations', automationRoundTrips);
  _roundTrips('timelapse', timelapseRoundTrips);

  test('a shown rule has no secret, only hasSecret', () {
    final a = Automation.fromJson(_read('automations', 'automation.json'));
    final hook = a.actions.map((s) => s.action).whereType<WebhookAction>();
    expect(hook.single.secret, isNull);
    expect(hook.single.hasSecret, isTrue);
    // Sending it back keeps the saved secret: none in the request.
    final sent = jsonEncode(a.toRequest().toJson());
    expect(sent, isNot(contains('"secret"')));
  });

  test('a request writes its secret, and a minimal one takes the defaults', () {
    final r = AutomationRequest.fromJson(
      _read('automations', 'automation_request.json'),
    );
    final hook = r.actions.map((s) => s.action).whereType<WebhookAction>();
    expect(hook.single.secret, 'Bearer 7f3a9c');
    expect(r.actions.last.delaySeconds, 5);
    expect(r.conditions.mode, HubMode.away);
    final minimal = AutomationRequest.fromJson(const {
      'name': 'x',
      'trigger': {'kind': 'mode', 'mode': 'away'},
      'actions': [
        {'action': 'push'},
      ],
    });
    expect(minimal.enabled, isTrue);
    expect(minimal.cooldownSeconds, AutomationLimits.defaultCooldown);
    expect(minimal.conditions.isEmpty, isTrue);
  });

  test('every action, cause and outcome reads as its own type', () {
    final list = AutomationList.fromJson(
      _read('automations', 'automation_list.json'),
    );
    final rules = [
      ...list.automations,
      Automation.fromJson(_read('automations', 'automation.json')),
      Automation.fromJson(_read('automations', 'automation_mode.json')),
    ];
    final kinds = {
      for (final r in rules)
        for (final s in r.actions) s.action.runtimeType,
    };
    expect(kinds, {
      LightAction,
      PushAction,
      RecordAction,
      WebhookAction,
      PresetAction,
      PrivacyAction,
      MqttAction,
      EmailAction,
      SirenAction,
      ModeAction,
    });
    expect(rules.first.trigger, const ModeTrigger(HubMode.away));
    expect(
      (rules.first.lastRun!.cause as ModeCause).changedBy,
      'Everyone left',
    );
    final test = AutomationRun.fromJson(
      _read('automations', 'automation_run_test.json'),
    );
    expect(test.cause, const TestCause());
    expect(test.results.first.outcome, StepOutcome.skipped);
    expect(test.results.first.reason, StepReason.test);
    final payload = AutomationPayload.fromJson(
      _read('automations', 'payload.json'),
    );
    expect(payload.cause, isA<DetectionCause>());
  });

  test('an unknown action, trigger or cause from a newer hub is kept', () {
    const step = {'action': 'teleport', 'where': 'moon', 'delaySeconds': 3};
    final s = AutomationStep.fromJson(step);
    expect(s.action, isA<UnknownAction>());
    expect(s.toJson(), step);
    const trigger = {'kind': 'sunset'};
    expect(AutomationTrigger.fromJson(trigger).toJson(), trigger);
    const cause = {'kind': 'sunset', 'at': 'dusk'};
    expect(RunCause.fromJson(cause).toJson(), cause);
  });

  test('time lapses: the clip is marked, settings count frames', () {
    final clip = HubClip.fromJson(_read('timelapse', 'clip_timelapse.json'));
    expect((clip.timelapse, clip.kept, clip.continuous), (true, true, false));
    final plain = HubClip.fromJson(_read('hub', 'clip.json'));
    expect(plain.timelapse, isFalse);
    expect(plain.toJson().containsKey('timelapse'), isFalse);
    final t = Timelapse.fromJson(_read('timelapse', 'timelapse.json'));
    expect(t.running!.frames, 42);
    expect(t.canHd, isFalse, reason: 'a single-stream camera');
    final daily = TimelapseSettings.fromJson(
      _read('timelapse', 'timelapse_settings_daily.json'),
    );
    expect(daily.daily!.start, '06:00');
    expect(daily.stream, StreamKind.main);
    // 12 hours at one a minute: 720 frames, 30 s at 24 fps.
    expect(daily.frames, 720);
    expect(daily.playback, const Duration(seconds: 30));
  });
}
