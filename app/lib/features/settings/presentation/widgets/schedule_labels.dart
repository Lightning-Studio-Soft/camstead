import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/l10n/app_localizations.dart';
import 'package:flutter/material.dart';
import 'package:intl/intl.dart';

/// "Mon" in [locale] (2024-01-01 was a Monday).
String weekdayShort(Weekday d, String locale) =>
    DateFormat.E(locale).format(DateTime(2024, 1, 1 + d.index));

/// "Every day", "Weekdays", "Weekends", "Mon to Thu" or "Mon, Wed, Fri".
String daysLabel(AppLocalizations l, List<Weekday> days, String locale) {
  final set = days.toSet();
  final sorted = Weekday.values.where(set.contains).toList();
  if (sorted.length == 7) return l.settingsHomeAwayEveryDay;
  if (sorted.length == 5 &&
      !set.contains(Weekday.sat) &&
      !set.contains(Weekday.sun)) {
    return l.settingsHomeAwayWeekdays;
  }
  if (sorted.length == 2 &&
      set.contains(Weekday.sat) &&
      set.contains(Weekday.sun)) {
    return l.settingsHomeAwayWeekends;
  }
  final run =
      sorted.length >= 3 &&
      sorted.last.index - sorted.first.index == sorted.length - 1;
  if (run) {
    return l.commonRange(
      weekdayShort(sorted.first, locale),
      weekdayShort(sorted.last, locale),
    );
  }
  return sorted.map((d) => weekdayShort(d, locale)).join(', ');
}

/// `HH:MM` as a [TimeOfDay] (midnight when it doesn't parse).
TimeOfDay parseHm(String hm) {
  final parts = hm.split(':');
  return TimeOfDay(
    hour: int.tryParse(parts.first) ?? 0,
    minute: parts.length > 1 ? int.tryParse(parts[1]) ?? 0 : 0,
  );
}

String formatHm(TimeOfDay t) =>
    '${t.hour.toString().padLeft(2, '0')}:${t.minute.toString().padLeft(2, '0')}';

/// "5:30 PM" (or "17:30") in [locale].
String hmLabel(String hm, String locale) {
  final t = parseHm(hm);
  return DateFormat.jm(locale).format(DateTime(2024, 1, 1, t.hour, t.minute));
}

/// Ends at or before it starts: the rule runs past midnight.
bool overnight(ScheduleRule r) => r.end.compareTo(r.start) <= 0;

/// "9:00 AM – 5:30 PM", or "11:00 PM – 7:00 AM next day".
String timeRangeLabel(AppLocalizations l, ScheduleRule r, String locale) {
  final end = hmLabel(r.end, locale);
  return l.settingsHomeAwayRange(
    hmLabel(r.start, locale),
    overnight(r) ? l.settingsHomeAwayNextDay(end) : end,
  );
}
