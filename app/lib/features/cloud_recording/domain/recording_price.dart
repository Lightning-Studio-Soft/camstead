import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:equatable/equatable.dart';

/// The cloud recording price (contracts/recording.md → The price), the same
/// integer arithmetic as the cloud's `camstead_domain::recording::quote`:
/// every vector in `contracts/fixtures/recording/prices.json` matches.
/// Picodollars (10⁻¹² $), a 30-day month, Cloudflare R2 Standard.

/// Price points of the one "Cloud recording" subscription group, in cents.
const tiersCents = [
  129,
  149,
  199,
  249,
  299,
  349,
  399,
  449,
  499,
  599,
  699,
  799,
  899,
  999,
  1199,
  1499,
  1999,
  2499,
  2999,
  3499,
  3999,
  4499,
  4999,
  5999,
  6999,
  7999,
  8999,
  9999,
];

/// The cheapest camera.
const minCents = 129;

const _productPrefix = 'recording.tier.';

/// `recording.tier.<cents>`.
String recordingProductId(int cents) => '$_productPrefix$cents';

/// The cents of a tier product, or null for anything else.
int? tierCents(String? product) {
  if (product == null || !product.startsWith(_productPrefix)) return null;
  final cents = int.tryParse(product.substring(_productPrefix.length));
  return cents != null && tiersCents.contains(cents) ? cents : null;
}

/// The first tier at or above [totalCents]; null above the top one.
int? tierFor(int totalCents) =>
    tiersCents.where((t) => t >= totalCents).firstOrNull;

/// What storage costs, in picodollars.
class CostModel {
  const CostModel({
    required this.storagePicoPerByteMonth,
    required this.writePico,
    required this.readPico,
    required this.egressPicoPerByte,
    required this.fixedPicoPerCamera,
  });

  /// Cloudflare R2 Standard (checked 2026-10-12): $0.015 per GB-month,
  /// $4.50 per million writes, $0.36 per million reads, no egress fee.
  static const r2 = CostModel(
    storagePicoPerByteMonth: 15,
    writePico: 4500000,
    readPico: 360000,
    egressPicoPerByte: 0,
    fixedPicoPerCamera: 10000000000,
  );

  final int storagePicoPerByteMonth;
  final int writePico;
  final int readPico;
  final int egressPicoPerByte;

  /// Requests, sweeps and listings per camera.
  final int fixedPicoPerCamera;
}

const _daysPerMonth = 30;
const _daySeconds = 86400;
const _segmentSeconds = 60;
const _picoPerCent = 10000000000;

/// A camera's price and what's behind it.
class Quote extends Equatable {
  const Quote({
    required this.priceCents,
    required this.costPico,
    required this.storedBytes,
    required this.uploadedBytes,
  });

  factory Quote.fromJson(Json j) => Quote(
    priceCents: asInt(j['priceCents']),
    costPico: asInt(j['costPico']),
    storedBytes: asInt(j['storedBytes']),
    uploadedBytes: asInt(j['uploadedBytes']),
  );

  final int priceCents;
  final int costPico;

  /// Kept in the bucket once retention is reached.
  final int storedBytes;

  /// Uploaded in a month.
  final int uploadedBytes;

  @override
  List<Object?> get props => [priceCents, costPico, storedBytes, uploadedBytes];
}

int _divCeil(int a, int b) => (a + b - 1) ~/ b;

/// `HH:MM` as minutes of the day, or null.
int? _minuteOfDay(String hm) {
  final m = RegExp(r'^(\d{2}):(\d{2})$').firstMatch(hm);
  if (m == null) return null;
  final h = int.parse(m.group(1)!);
  final min = int.parse(m.group(2)!);
  if (h > 23 || min > 59) return null;
  return h * 60 + min;
}

const int weekMinutes = 7 * 1440;

/// Minutes of the week (Monday 00:00 = 0) the windows cover, each counted
/// once.
int coveredMinutes(List<ScheduleWindow> rules) {
  final week = List<bool>.filled(weekMinutes, false);
  for (final w in rules) {
    final start = _minuteOfDay(w.start);
    final end = _minuteOfDay(w.end);
    if (start == null || end == null) continue;
    final len = end > start ? end - start : 1440 - start + end;
    for (final day in w.days) {
      final base = day.index * 1440 + start;
      for (var i = 0; i < len; i++) {
        week[(base + i) % weekMinutes] = true;
      }
    }
  }
  return week.where((m) => m).length;
}

/// Seconds a stream records a day.
int secondsPerDay(StreamPlan plan, CameraUsage usage) => switch (plan.record) {
  RecordWhat.continuous => _daySeconds,
  RecordWhat.events => usage.eventSecondsPerDay.clamp(0, _daySeconds),
  RecordWhat.schedule => switch (plan.schedule) {
    HoursSchedule(:final rules) => coveredMinutes(rules) * 60 ~/ 7,
    ModeSchedule(:final mode) => () {
      final away = usage.awayPermille.clamp(0, 1000);
      final share = mode == HubMode.away ? away : 1000 - away;
      return _daySeconds * share ~/ 1000;
    }(),
    null => 0,
  },
};

/// The price of one camera's plan (contracts/recording.md → The price).
Quote recordingQuote(
  List<StreamPlan> streams,
  CameraUsage usage, {
  CostModel model = CostModel.r2,
}) {
  var cost = 0;
  var stored = 0;
  var uploaded = 0;
  for (final plan in streams) {
    final bps = usage.bps(plan.stream);
    final seconds = secondsPerDay(plan, usage);
    final objects = plan.record == RecordWhat.events
        ? usage.eventsPerDay
        : _divCeil(seconds, _segmentSeconds);
    final bytesPerDay = bps * seconds ~/ 8;
    final s = bytesPerDay * plan.retentionDays;
    final u = bytesPerDay * _daysPerMonth;
    final writes = objects * _daysPerMonth;
    final reads = writes ~/ 10;
    final egress = u ~/ 10;
    cost +=
        s * model.storagePicoPerByteMonth +
        writes * model.writePico +
        reads * model.readPico +
        egress * model.egressPicoPerByte;
    stored += s;
    uploaded += u;
  }
  cost += model.fixedPicoPerCamera;
  final cents = _divCeil(cost * 200, 85 * _picoPerCent);
  return Quote(
    priceCents: cents < minCents ? minCents : cents,
    costPico: cost,
    storedBytes: stored,
    uploadedBytes: uploaded,
  );
}

/// The [CameraUsage] fields a plan's price depends on.
Set<UsageField> usageFieldsFor(List<StreamPlan> streams) => {
  for (final p in streams) ...[
    if (p.stream == StreamKind.main) UsageField.mainBps else UsageField.subBps,
    if (p.record == RecordWhat.events) ...[
      UsageField.eventsPerDay,
      UsageField.eventSecondsPerDay,
    ],
    if (p.schedule is ModeSchedule) UsageField.awayPermille,
  ],
};
