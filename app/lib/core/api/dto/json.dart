/// Small JSON helpers shared by the hub DTOs.
typedef Json = Map<String, dynamic>;

Json asJson(Object? v) => (v! as Map).cast<String, dynamic>();

List<Json> asJsonList(Object? v) =>
    ((v as List?) ?? const []).map(asJson).toList();

List<String> asStrings(Object? v) =>
    (v as List?)?.cast<String>() ?? const <String>[];

DateTime parseTime(Object? v) => DateTime.parse(v! as String).toUtc();

DateTime? parseTimeOrNull(Object? v) => v is String ? parseTime(v) : null;

/// RFC 3339 UTC with milliseconds, as the hub writes it
/// (`2026-10-04T20:15:12.345Z`).
String formatTime(DateTime t) => DateTime.fromMillisecondsSinceEpoch(
  t.millisecondsSinceEpoch,
  isUtc: true,
).toIso8601String();

String? formatTimeOrNull(DateTime? t) => t == null ? null : formatTime(t);

int asInt(Object? v, [int fallback = 0]) => (v as num?)?.toInt() ?? fallback;
