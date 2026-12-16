import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/api/dto/timeline_dto.dart';
import 'package:flutter_test/flutter_test.dart';

import 'hub_fixtures_test.dart' show normalize;

/// contracts/fixtures/timeline: recording to the hub and the timeline
/// (ADR 0036) round-trip unchanged; `camstead-core` asserts the same files
/// from Rust (tests/fixtures.rs, `the_timeline_fixtures_round_trip`).
final Map<String, Json Function(Json)> timelineRoundTrips = {
  'LocalRecording': (j) => LocalRecording.fromJson(j).toJson(),
  'LocalRecordingPlan': (j) => LocalRecordingPlan.fromJson(j).toJson(),
  'Timeline': (j) => Timeline.fromJson(j).toJson(),
  'SegmentPage': (j) => SegmentPage.fromJson(j).toJson(),
  'Clip': (j) => HubClip.fromJson(j).toJson(),
  'Storage': (j) => Storage.fromJson(j).toJson(),
};

Json _read(String name) => asJson(
  jsonDecode(File('../contracts/fixtures/timeline/$name').readAsStringSync()),
);

void main() {
  final manifest = _read('manifest.json');

  test('every timeline fixture is listed and has a Dart model', () {
    final files = Directory('../contracts/fixtures/timeline')
        .listSync()
        .map((f) => f.uri.pathSegments.last)
        .where((n) => n.endsWith('.json') && n != 'manifest.json');
    expect(files.where((f) => !manifest.containsKey(f)), isEmpty);
    expect(
      manifest.values.where((t) => !timelineRoundTrips.containsKey(t)),
      isEmpty,
    );
  });

  for (final MapEntry(key: file, value: type as String) in manifest.entries) {
    test('$file ($type) round-trips', () {
      final json = _read(file);
      expect(normalize(timelineRoundTrips[type]!(json)), normalize(json));
    });
  }

  test('every kind of item reads as its own type', () {
    final t = Timeline.fromJson(_read('timeline.json'));
    expect(t.items.map((i) => i.runtimeType).toSet(), {
      TimelineContinuous,
      TimelineClip,
      TimelineEvent,
      TimelineSd,
      TimelineCloud,
      TimelineGap,
    });
    final manual = t.items.whereType<TimelineClip>().where((c) => c.manual);
    expect(manual.single.kept, isTrue);
    final gap = t.items.whereType<TimelineGap>().last;
    expect((gap.reason, gap.ongoing), (GapReason.privacy, true));
    expect(t.sources.sd, SourceStatus.ok);
    expect(t.to.difference(t.from), const Duration(hours: 24));
    // A fall-back day has 25 hours.
    final dst = Timeline.fromJson(_read('timeline_hub_only.json'));
    expect(dst.to.difference(dst.from), const Duration(hours: 25));
    expect(dst.sources.cloud, SourceStatus.off);
    expect(dst.items.whereType<TimelineGap>().map((g) => g.reason), [
      GapReason.hubPaused,
      GapReason.diskFull,
    ]);
  });

  test("plans keep the cloud plans' schedules", () {
    final p = LocalRecordingPlan.fromJson(
      _read('local_recording_plan_schedule.json'),
    );
    expect(p.record, LocalRecord.schedule);
    expect(p.stream, StreamKind.main);
    final hours = p.schedule! as HoursSchedule;
    expect(hours.rules.last.allDay, isTrue);
    final away = LocalRecordingPlan.fromJson(
      _read('local_recording_plan_mode.json'),
    );
    expect(away.schedule, const ModeSchedule(HubMode.away));
  });

  test('a waiting camera says since when and why', () {
    final r = LocalRecording.fromJson(_read('local_recording_waiting.json'));
    expect(r.status.recording, isTrue);
    expect(r.status.capturing, isFalse);
    expect(r.status.reason, GapReason.noVideo);
    expect(r.status.waitingSince, DateTime.utc(2026, 10, 17, 3, 12, 40));
    final single = LocalRecording.fromJson(_read('local_recording.json'));
    expect(single.singleStream, isTrue);
    expect(single.streams, [StreamKind.main, StreamKind.sub]);
  });

  test("a segment is continuous; an older hub's clip is not", () {
    final s = HubClip.fromJson(_read('clip_segment.json'));
    expect(s.continuous, isTrue);
    final page = SegmentPage.fromJson(_read('segment_page.json'));
    expect(page.segments.every((c) => c.continuous), isTrue);
    expect(page.segments.last.recording, isTrue);
    final plain = HubClip.fromJson(
      asJson(
        jsonDecode(
          File('../contracts/fixtures/hub/clip.json').readAsStringSync(),
        ),
      ),
    );
    expect(plain.continuous, isFalse);
    expect(plain.toJson().containsKey('continuous'), isFalse);
  });

  test('unknown values from a newer hub read safely', () {
    expect(LocalRecord.fromWire('future'), LocalRecord.events);
    expect(GapReason.fromWire('future'), GapReason.noVideo);
    expect(SourceStatus.fromWire('future'), SourceStatus.unavailable);
  });

  test('merging the card into the day keeps the order', () {
    final t = Timeline.fromJson(_read('timeline.json'));
    final hubOnly = Timeline(
      cameraId: t.cameraId,
      date: t.date,
      timeZone: t.timeZone,
      from: t.from,
      to: t.to,
      items: t.items.where((i) => i is! TimelineSd).toList(),
      sources: const TimelineSources(cloud: SourceStatus.ok),
    );
    final card = Timeline(
      cameraId: t.cameraId,
      date: t.date,
      timeZone: t.timeZone,
      from: t.from,
      to: t.to,
      items: t.items.whereType<TimelineSd>().toList(),
      sources: const TimelineSources(
        hub: SourceStatus.skipped,
        sd: SourceStatus.ok,
      ),
    );
    final merged = hubOnly.merge(card);
    expect(merged.items.first, isA<TimelineSd>());
    expect(merged.items.length, t.items.length);
    expect(merged.sources, t.sources);
  });
}
