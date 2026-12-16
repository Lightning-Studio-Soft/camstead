import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/features/settings/presentation/widgets/schedule_labels.dart';
import 'package:camstead/l10n/app_localizations.dart';
import 'package:intl/intl.dart';

/// "$3.16" (store prices are US dollars).
String priceLabel(int cents, String locale) => NumberFormat.simpleCurrency(
  locale: locale,
  name: 'USD',
).format(cents / 100);

/// "3.2 Mbps", "512 kbps".
String rateLabel(int bps) {
  if (bps >= 1000000) {
    final mbps = bps / 1000000;
    return '${mbps.toStringAsFixed(mbps >= 10 ? 0 : 1)} Mbps';
  }
  return '${(bps / 1000).round()} kbps';
}

String streamLabel(AppLocalizations l, StreamKind k) => switch (k) {
  StreamKind.main => l.cloudRecordingStreamMain,
  StreamKind.sub => l.cloudRecordingStreamSub,
};

String recordLabel(AppLocalizations l, RecordWhat w) => switch (w) {
  RecordWhat.events => l.cloudRecordingEvents,
  RecordWhat.continuous => l.cloudRecordingContinuous,
  RecordWhat.schedule => l.cloudRecordingSchedule,
};

/// "Every day · 10:00 PM – 6:00 AM next day", "Weekends · All day", "While
/// Away".
String scheduleLabel(AppLocalizations l, RecordSchedule? s, String locale) {
  switch (s) {
    case ModeSchedule(:final mode):
      return mode == HubMode.away
          ? l.cloudRecordingWhileAway
          : l.cloudRecordingWhileHome;
    case HoursSchedule(:final rules) when rules.isNotEmpty:
      final w = rules.first;
      final range = w.allDay
          ? l.cloudRecordingAllDay
          : timeRangeLabel(
              l,
              ScheduleRule(
                days: w.days,
                start: w.start,
                end: w.end,
                mode: HubMode.away,
              ),
              locale,
            );
      return '${daysLabel(l, w.days, locale)} · $range';
    default:
      return l.cloudRecordingSchedule;
  }
}

/// "Nov 4".
String shortDate(DateTime t, String locale) =>
    DateFormat.MMMd(locale).format(t.toLocal());
