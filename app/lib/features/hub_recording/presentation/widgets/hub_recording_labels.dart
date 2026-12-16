import 'package:camstead/core/api/dto/timeline_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/l10n/app_localizations.dart';
import 'package:flutter/widgets.dart';

String localRecordLabel(AppLocalizations l, LocalRecord r) => switch (r) {
  LocalRecord.off => l.hubRecordingOff,
  LocalRecord.events => l.hubRecordingEvents,
  LocalRecord.continuous => l.hubRecordingAllDay,
  LocalRecord.schedule => l.hubRecordingSchedule,
};

/// One line under the choice.
String localRecordHint(AppLocalizations l, LocalRecord r) => switch (r) {
  LocalRecord.off => l.hubRecordingOffHint,
  LocalRecord.events => l.hubRecordingEventsHint,
  LocalRecord.continuous => l.hubRecordingAllDayHint,
  LocalRecord.schedule => l.hubRecordingScheduleHint,
};

IconData localRecordIcon(LocalRecord r) => switch (r) {
  LocalRecord.off => CsIconsFill.videoCameraSlash,
  LocalRecord.events => CsIconsFill.lightning,
  LocalRecord.continuous => CsIconsFill.arrowsClockwise,
  LocalRecord.schedule => CsIconsFill.calendarDots,
};

/// Why there's no video now, or why there was none for a while. [phone]:
/// the hub is this app's own, so "the hub" is the app.
String gapReasonLabel(AppLocalizations l, GapReason r, {bool phone = false}) =>
    switch (r) {
      GapReason.noVideo => l.hubRecordingNoVideo,
      GapReason.privacy => l.hubRecordingPrivacy,
      GapReason.diskFull => l.hubRecordingDiskFull,
      GapReason.hubPaused =>
        phone ? l.hubRecordingAppPaused : l.hubRecordingHubPaused,
    };
