import 'package:camstead/core/api/dto/admin_dto.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:intl/intl.dart' as intl;

/// Words for camera administration (copy rules: short, one line).

/// `UTC−05:00` (a real minus sign), `UTC` for zero.
String offsetLabel(int minutes) {
  if (minutes == 0) return 'UTC';
  final sign = minutes < 0 ? '−' : '+';
  final m = minutes.abs();
  String two(int n) => n.toString().padLeft(2, '0');
  return 'UTC$sign${two(m ~/ 60)}:${two(m % 60)}';
}

/// "3 min", "2 h 5 min", "40 s".
String spanLabel(int seconds) {
  final s = seconds.abs();
  if (s < 60) return '$s s';
  final m = s ~/ 60;
  if (m < 60) return '$m min';
  final h = m ~/ 60;
  final rest = m % 60;
  return rest == 0 ? '$h h' : '$h h $rest min';
}

/// "On time", "3 min fast", "2 h slow".
String driftLabel(AppLocalizations l, int? seconds) {
  final s = seconds ?? 0;
  if (s.abs() <= 60) return l.adminClockRight;
  return s > 0
      ? l.adminClockFast(spanLabel(s))
      : l.adminClockSlow(spanLabel(s));
}

/// The camera's clock (`2026-10-17T17:34:10`) as it shows it.
String clockLabel(String local, CameraHourFormat? hours) {
  final t = DateTime.tryParse(local);
  if (t == null) return local;
  return intl.DateFormat(hours == CameraHourFormat.h12 ? 'h:mm a' : 'HH:mm')
      .format(t);
}

/// "Mar 2nd Sun 02:00".
String momentLabel(AppLocalizations l, DstMoment m) {
  final month = intl.DateFormat.MMM().format(DateTime(2026, m.month));
  // 2026-11-01 is a Sunday: weekday 0.
  final day = intl.DateFormat.E().format(DateTime(2026, 11, 1 + m.weekday));
  String two(int n) => n.toString().padLeft(2, '0');
  return '$month ${l.adminRuleWeek('${m.week}')} $day '
      '${two(m.hour)}:${two(m.minute)}';
}

/// How a date order looks: "17/10/2026".
String dateExample(CameraDateFormat f) => switch (f) {
  CameraDateFormat.dmy => '17/10/2026',
  CameraDateFormat.mdy => '10/17/2026',
  CameraDateFormat.ymd => '2026/10/17',
};

String levelLabel(AppLocalizations l, UserLevel level) => switch (level) {
  UserLevel.admin => l.adminLevelAdmin,
  UserLevel.guest => l.adminLevelGuest,
};

/// Protocol names stay as they are.
String serviceLabel(ServiceKind kind) => switch (kind) {
  ServiceKind.http => 'HTTP',
  ServiceKind.https => 'HTTPS',
  ServiceKind.rtsp => 'RTSP',
  ServiceKind.rtmp => 'RTMP',
  ServiceKind.onvif => 'ONVIF',
  ServiceKind.media => 'Reolink',
};

/// The offsets the camera takes that zones use: half hours, and Nepal's,
/// Eucla's and the Chathams' quarters.
List<int> offsetChoices(Bounds range) => [
  for (var m = range.min; m <= range.max; m += 15)
    if (m % 30 == 0 || const {345, 525, 765}.contains(m)) m,
];
