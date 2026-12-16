import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/clip_export_dto.dart';
import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/delivery_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/api/dto/manual_recording_dto.dart';
import 'package:camstead/core/api/dto/timeline_dto.dart';
import 'package:flutter_test/flutter_test.dart';

import 'hub_fixtures_test.dart' show normalize;

/// contracts/fixtures/clips (2026-10-17): sound in the hub's video, longer
/// manual recordings, exports of continuous video and the card's week
/// round-trip unchanged; `camstead-core` asserts the same files from Rust.
final Map<String, Json Function(Json)> clipsRoundTrips = {
  'ManualRecording': (j) => ManualRecording.fromJson(j).toJson(),
  'WsMessage': (j) => WsMessage.fromJson(j).toJson(),
  'ExportRequest': (j) => ExportRequest.fromJson(j).toJson(),
  'Export': (j) => VideoExport.fromJson(j).toJson(),
  'SdSchedule': (j) => SdSchedule.fromJson(j).toJson(),
  'SdSchedulePatch': (j) => SdSchedulePatch.fromJson(j).toJson(),
  'LocalRecording': (j) => LocalRecording.fromJson(j).toJson(),
};

Json _read(String name) => asJson(
  jsonDecode(File('../contracts/fixtures/clips/$name').readAsStringSync()),
);

void main() {
  final manifest = _read('manifest.json');

  test('every clips fixture is listed and has a Dart model', () {
    final files = Directory('../contracts/fixtures/clips')
        .listSync()
        .map((f) => f.uri.pathSegments.last)
        .where((n) => n.endsWith('.json') && n != 'manifest.json');
    expect(files.where((f) => !manifest.containsKey(f)), isEmpty);
    expect(
      manifest.values.where((t) => !clipsRoundTrips.containsKey(t)),
      isEmpty,
    );
  });

  for (final MapEntry(key: file, value: type as String) in manifest.entries) {
    test('$file ($type) round-trips', () {
      final json = _read(file);
      expect(normalize(clipsRoundTrips[type]!(json)), normalize(json));
    });
  }

  test('a long manual recording keeps sound; an older hub said neither', () {
    final r = ManualRecording.fromJson(_read('manual_recording_long.json'));
    expect(r.limitSeconds, 1800);
    expect(r.limitBytes, 2147483648);
    expect(r.withSound, isTrue);
    expect(r.capturing, isTrue);
    final old = ManualRecording.fromJson(
      asJson(
        jsonDecode(
          File('../contracts/fixtures/hub/manual_recording_idle.json')
              .readAsStringSync(),
        ),
      ),
    );
    expect(old.limitBytes, isNull);
    expect(old.withSound, isFalse);
    expect(old.toJson().containsKey('limitBytes'), isFalse);
  });

  test('a recording that stopped by itself says why', () {
    final m = WsMessage.fromJson(_read('ws_recording_stopped.json'));
    expect(m, isA<WsRecordingStopped>());
    final stopped = m as WsRecordingStopped;
    expect(
      RecordingStopReason.fromWire(stopped.reason),
      RecordingStopReason.timeLimit,
    );
    final disk = WsMessage.fromJson(
      _read('ws_recording_stopped_disk.json'),
    ) as WsRecordingStopped;
    expect(
      RecordingStopReason.fromWire(disk.reason),
      RecordingStopReason.diskFull,
    );
    expect(RecordingStopReason.fromWire('future'), isNull);
  });

  test('an export goes from preparing to ready, or fails with a code', () {
    final preparing = VideoExport.fromJson(_read('export_preparing.json'));
    expect(preparing.state, ExportState.preparing);
    expect(preparing.startedAt, isNull);
    final ready = VideoExport.fromJson(_read('export.json'));
    expect(ready.ready, isTrue);
    expect(ready.audio, isTrue);
    expect(ready.durationMs, 182000);
    final failed = VideoExport.fromJson(_read('export_failed.json'));
    expect((failed.state, failed.error), (ExportState.failed, 'disk_full'));
    final any = ExportRequest.fromJson(_read('export_request_any_stream.json'));
    expect(any.stream, isNull);
    expect(any.to.difference(any.from), maxExportSpan);
    expect(
      ExportRequest.fromJson(_read('export_request.json')).stream,
      StreamKind.sub,
    );
  });

  test("the card's week is one 168-hour week per trigger", () {
    final s = SdSchedule.fromJson(_read('sd_schedule.json'));
    expect(s.schedule.map((w) => w.trigger), [
      Trigger.motion,
      Trigger.person,
      Trigger.pet,
      Trigger.timer,
    ]);
    expect(s.schedule.every((w) => w.hours.length == weekHours), isTrue);
    expect(s.weekOf(Trigger.motion)!.always, isTrue);
    expect(s.weekOf(Trigger.pet)!.never, isTrue);
    final patch = SdSchedulePatch.fromJson(_read('sd_schedule_patch.json'));
    expect(patch.revision, s.revision);
    expect(s.applied(patch.schedule).weekOf(Trigger.timer)!.never, isTrue);
    expect(s.streams, [StreamKind.main, StreamKind.sub]);
  });

  test('sound in the hub video: off by choice, and older hubs', () {
    final r = LocalRecording.fromJson(_read('local_recording_audio_off.json'));
    expect(r.plan.audio, isFalse);
    expect(r.audio, const LocalAudio(available: true));
    // A plan saved before the field reads as on.
    final old = LocalRecordingPlan.fromJson(const {
      'record': 'continuous',
      'stream': 'sub',
      'retentionDays': 7,
      'schedule': null,
    });
    expect(old.audio, isTrue);
    // An older hub says nothing about sound.
    final before = LocalRecording.fromJson(const {
      'plan': {'record': 'events', 'stream': 'sub', 'retentionDays': 7},
      'status': <String, Object?>{},
    });
    expect(before.audio, isNull);
    expect(before.toJson().containsKey('audio'), isFalse);
  });
}
