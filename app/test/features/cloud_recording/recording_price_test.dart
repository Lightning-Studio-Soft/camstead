import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/features/cloud_recording/domain/recording_price.dart';
import 'package:flutter_test/flutter_test.dart';

/// contracts/fixtures/recording/prices.json: computed by the cloud's Rust
/// `quote`. The app's price must match every one, to the picodollar.
void main() {
  final vectors = asJson(
    jsonDecode(
      File('../contracts/fixtures/recording/prices.json').readAsStringSync(),
    ),
  );

  group('price vectors', () {
    for (final v in asJsonList(vectors['cameras'])) {
      test(v['name'] as String, () {
        final streams = asJsonList(v['streams'])
            .map(StreamPlan.fromJson)
            .toList();
        final usage = CameraUsage.fromJson(asJson(v['usage']));
        expect(
          recordingQuote(streams, usage),
          Quote.fromJson(asJson(v['expect'])),
        );
      });
    }
  });

  test('tier vectors', () {
    final totals = asJsonList(vectors['totals']);
    expect(totals, isNotEmpty);
    for (final t in totals) {
      expect(
        tierFor(asInt(t['totalCents'])),
        t['tierCents'] == null ? null : asInt(t['tierCents']),
        reason: '${t['totalCents']}',
      );
    }
  });

  const usage = CameraUsage(
    mainBps: 3000000,
    subBps: 1000000,
    eventsPerDay: 50,
    eventSecondsPerDay: 1250,
    awayPermille: 500,
  );

  StreamPlan plan(StreamKind s, RecordWhat w, int days, [RecordSchedule? sc]) =>
      StreamPlan(stream: s, record: w, retentionDays: days, schedule: sc);

  test('small plans cost the minimum', () {
    final q = recordingQuote([
      plan(StreamKind.sub, RecordWhat.events, 7),
    ], usage);
    expect(q.priceCents, minCents);
    expect(q.storedBytes, 125000 * 1250 * 7);
  });

  test('more days, streams or hours never cost less', () {
    final a = recordingQuote([
      plan(StreamKind.sub, RecordWhat.continuous, 7),
    ], usage);
    final b = recordingQuote([
      plan(StreamKind.sub, RecordWhat.continuous, 30),
    ], usage);
    final c = recordingQuote([
      plan(StreamKind.sub, RecordWhat.continuous, 30),
      plan(StreamKind.main, RecordWhat.events, 30),
    ], usage);
    expect(a.priceCents < b.priceCents, isTrue);
    expect(b.priceCents < c.priceCents, isTrue);
  });

  test('schedule coverage counts each minute once, across midnight', () {
    const weekdays = [
      Weekday.mon,
      Weekday.tue,
      Weekday.wed,
      Weekday.thu,
      Weekday.fri,
    ];
    expect(
      coveredMinutes(const [
        ScheduleWindow(days: weekdays, start: '09:00', end: '17:00'),
      ]),
      5 * 480,
    );
    expect(
      coveredMinutes(const [
        ScheduleWindow(days: weekdays, start: '09:00', end: '17:00'),
        ScheduleWindow(days: [Weekday.mon], start: '12:00', end: '18:00'),
      ]),
      5 * 480 + 60,
    );
    // Sunday night runs into Monday morning of the same week.
    expect(
      coveredMinutes(const [
        ScheduleWindow(days: [Weekday.sun], start: '22:00', end: '06:00'),
      ]),
      480,
    );
    // The same start and end is the whole day.
    expect(
      coveredMinutes(const [
        ScheduleWindow(days: Weekday.values, start: '07:00', end: '07:00'),
      ]),
      weekMinutes,
    );
    // Times that aren't HH:MM count for nothing.
    expect(
      coveredMinutes(const [
        ScheduleWindow(days: [Weekday.mon], start: '9:00', end: '17:00'),
      ]),
      0,
    );
  });

  test('mode schedules use the share of time in Away', () {
    const mostlyAway = CameraUsage(
      mainBps: 3000000,
      subBps: 1000000,
      eventsPerDay: 50,
      eventSecondsPerDay: 1250,
      awayPermille: 900,
    );
    expect(
      secondsPerDay(
        plan(
          StreamKind.sub,
          RecordWhat.schedule,
          7,
          const ModeSchedule(HubMode.away),
        ),
        mostlyAway,
      ),
      77760,
    );
    expect(
      secondsPerDay(
        plan(
          StreamKind.sub,
          RecordWhat.schedule,
          7,
          const ModeSchedule(HubMode.home),
        ),
        mostlyAway,
      ),
      8640,
    );
  });

  test('products and tiers', () {
    expect(recordingProductId(599), 'recording.tier.599');
    expect(tierCents('recording.tier.599'), 599);
    expect(tierCents('recording.tier.600'), isNull, reason: 'not a tier');
    expect(tierCents('plus.monthly'), isNull);
    expect(tierFor(258), 299, reason: 'two minimum cameras');
    expect(tierFor(10000), isNull);
  });

  test('the fields a plan depends on', () {
    expect(usageFieldsFor([plan(StreamKind.main, RecordWhat.continuous, 7)]), {
      UsageField.mainBps,
    });
    expect(usageFieldsFor([plan(StreamKind.sub, RecordWhat.events, 7)]), {
      UsageField.subBps,
      UsageField.eventsPerDay,
      UsageField.eventSecondsPerDay,
    });
    expect(
      usageFieldsFor([
        plan(
          StreamKind.sub,
          RecordWhat.schedule,
          7,
          const ModeSchedule(HubMode.away),
        ),
      ]),
      {UsageField.subBps, UsageField.awayPermille},
    );
  });
}
