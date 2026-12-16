import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/cs_icons.dart';
import 'package:camstead/core/design/cs_toast.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/widgets.dart';
import 'package:intl/intl.dart';

/// The word for a detection kind.
String kindLabel(AppLocalizations l, String kind) => switch (kind) {
  Detection.person => l.kindPerson,
  Detection.pet => l.kindPet,
  Detection.vehicle => l.kindVehicle,
  Detection.visitor => l.kindVisitor,
  Detection.cry => l.kindCry,
  Detection.sound => l.kindSound,
  _ => l.kindMotion,
};

/// The word for what the hub's AI saw ("dog"), or null for one the app
/// doesn't know.
String? aiWordLabel(AppLocalizations l, String word) => switch (word) {
  'person' => l.kindPerson,
  'bicycle' => l.kindBicycle,
  'car' => l.kindCar,
  'motorcycle' => l.kindMotorcycle,
  'bus' => l.kindBus,
  'truck' => l.kindTruck,
  'bird' => l.kindBird,
  'cat' => l.kindCat,
  'dog' => l.kindDog,
  'horse' => l.kindHorse,
  'sheep' => l.kindSheep,
  'cow' => l.kindCow,
  'bear' => l.kindBear,
  _ => null,
};

/// An event's word: what the hub's AI saw if it knows ("Dog"), else its
/// kind ("Pet").
String eventLabel(AppLocalizations l, HubEvent e) {
  final word = e.aiLabel;
  return (word == null ? null : aiWordLabel(l, word)) ?? kindLabel(l, e.kind);
}

/// What an event saw, as a sentence with the camera as its subject (2026-12-05:
/// any camera name reads right): "Front Door saw someone", "Backyard saw a
/// dog", "Nursery heard crying", "Someone rang Front Door"; while it's going
/// on, "Front Door sees someone" (beside a "Now" chip, so the sentence doesn't
/// say it again). The hub's AI word when the app knows it, else the kind. With
/// no camera name, the start alone ("Someone").
String eventSentence(AppLocalizations l, HubEvent e, String? camera) =>
    kindSentence(l, e.aiLabel, e.kind, camera, now: e.ongoing);

/// [eventSentence] for a kind (and the AI's [word], when there is one);
/// [now]: still going on.
String kindSentence(
  AppLocalizations l,
  String? word,
  String kind,
  String? camera, {
  bool now = false,
}) {
  final what = word != null && aiWordLabel(l, word) != null ? word : kind;
  final name = camera?.trim();
  if (name == null || name.isEmpty) return l.eventsWho(what);
  return now ? l.eventsSees(what, name) : l.eventsSaw(what, name);
}

/// The kind a clip with several is named after: the one that matters most.
String leadKind(Iterable<String> kinds) {
  for (final k in kindOrder) {
    if (kinds.contains(k)) return k;
  }
  return kinds.firstOrNull ?? Detection.motion;
}

/// Detection kinds, the most telling first.
const List<String> kindOrder = [
  Detection.person,
  Detection.visitor,
  Detection.vehicle,
  Detection.pet,
  Detection.cry,
  Detection.sound,
  Detection.motion,
];

/// The maker whose cloud carries a camera's video
/// (`capabilities.cloudVideo`, ADR 0061), as its name reads.
String cloudMakerName(String? maker) => switch (maker) {
  'ring' => 'Ring',
  // Google Nest's video goes through Google's servers (ADR 0064).
  'nest' => 'Google',
  'arlo' => 'Arlo',
  'blink' => 'Blink',
  'tuya' => 'Tuya',
  'simplisafe' => 'SimpliSafe',
  'wyze' => 'Wyze',
  'verkada' => 'Verkada',
  // ADR 0101.
  'ivideon' => 'Ivideon',
  null || '' => '',
  final m => '${m[0].toUpperCase()}${m.substring(1)}',
};

/// Short, friendly words for a failed call (toasts, inline errors).
String failureText(AppLocalizations l, AppFailure? f) {
  if (f?.code == 'microphone_denied') return l.errorMicrophonePermission;
  if (f?.code == 'microphone_unavailable') return l.errorMicrophoneUnavailable;
  if (f?.code == 'talk_busy') return l.errorTalkBusy;
  if (f?.code == 'talk_expired') return l.errorTalkEnded;
  if (f?.code == 'privacy') return l.errorPrivacy;
  if (f?.code == 'privacy_unchanged') return l.errorPrivacyUnchanged;
  // Adding with a brand preset (ADR 0052).
  if (f?.code == 'no_stream') return l.brandPresetsNoStream;
  // Phone only: the hub is this app's own, so it's "this phone".
  final phone = phoneOnlyActive();
  if (f?.code == 'disk_full') {
    return !phone
        ? l.errorDiskFull
        : onThisComputer()
        ? l.desktopErrorDiskFull
        : l.errorDiskFullPhone;
  }
  // Homes (contracts/homes.md): claims, rejoin, backups.
  if (f?.code == 'claimed') return l.errorClaimed;
  if (f?.code == 'not_reset') return l.errorNotReset;
  if (f?.code == 'not_home') return l.errorNotHome;
  if (f?.code == 'rejoin_refused') return l.errorRejoinRefused;
  if (f?.code == 'plan_required') return l.errorPlanRequired;
  if (f?.code == 'not_linked') return l.errorNotLinked;
  if (f?.code == 'bad_backup') return l.errorBadBackup;
  if (f?.code == 'not_fresh') return l.errorNotFresh;
  if (f?.code == 'cloud_unreachable') return l.errorCloudUnreachable;
  if (f?.code == 'locked') return l.errorLocked;
  if (f?.code == 'needs_key') return l.errorNeedsKey;
  // Share device v2 (ADR 0042): the owner limited this phone.
  if (f?.code == 'live_off') return l.shareDeviceErrorLiveOff;
  if (f?.code == 'history_off') return l.shareDeviceErrorHistoryOff;
  // An H.265 camera and a phone that can't decode it (ADR 0049).
  if (f?.code == 'codec_unsupported') return l.liveCodecUnsupported;
  // An RTSPS camera with a new certificate (ADR 0055).
  if (f?.code == 'certificate_changed') return l.cameraCertificateChanged;
  // Ring through its cloud (ADR 0061).
  if (f?.code == 'maker_code_wrong') return l.cloudVideoCodeWrong;
  if (f?.code == 'cloud_video_off') return l.cloudVideoOff('Ring');
  // A HomeKit camera still in Apple Home (ADR 0062).
  if (f?.code == 'already_paired') return l.homekitInAppleHome;
  // Access requests (ADR 0107).
  if (f?.code == 'pair_denied') return l.pairingDenied;
  if (f?.code == 'pair_expired') return l.pairingExpired;
  if (f?.code == 'approval_needed') return l.pairingApprovalNeeded;
  // A link naming a paired hub with another certificate.
  if (f?.code == 'hub_pinned_elsewhere') return l.pairingPinnedElsewhere;
  if (f?.code == 'request_closed') return l.pairRequestsClosed;
  return switch (f?.kind) {
    FailureKind.offline => phone ? l.errorOfflinePhone : l.errorOffline,
    FailureKind.unauthorized => l.errorUnauthorized,
    FailureKind.forbidden => l.errorForbidden,
    FailureKind.outsideHours => l.errorOutsideHours,
    FailureKind.relayLimit => l.errorRelayLimit,
    FailureKind.notFound => l.errorNotFound,
    FailureKind.invalidRequest => l.errorInvalid,
    FailureKind.pairingCodeInvalid => l.errorPairingCode,
    FailureKind.cameraOffline => l.errorCameraOffline,
    FailureKind.cameraAuthFailed => l.errorCameraAuth,
    FailureKind.unsupported => l.errorUnsupported,
    FailureKind.rateLimited => l.errorRateLimited,
    FailureKind.clipRecording => l.errorClipRecording,
    FailureKind.pinMismatch => l.errorPinMismatch,
    FailureKind.invalidLink => l.errorInvalidLink,
    FailureKind.hubMismatch => l.errorHubMismatch,
    _ => l.errorGeneric,
  };
}

/// A toast for a failed call: offline is a warning, the rest errors.
void showFailure(
  BuildContext context,
  AppFailure? failure, {
  VoidCallback? onRetry,
}) {
  final l = context.l10n;
  final offline = failure?.kind == FailureKind.offline;
  CsToast.show(
    context,
    failureText(l, failure),
    kind: offline ? CsToastKind.warning : CsToastKind.error,
    icon: offline ? CsIconsFill.wifiSlash : null,
    actionLabel: onRetry == null ? null : l.commonRetry,
    onAction: onRetry,
    actionKey: onRetry == null ? null : const Key('toast.retry'),
  );
}

/// "Just now", "4 min ago", "2 h ago", then the time ("8:15 PM") today, or
/// the date.
String timeAgo(AppLocalizations l, DateTime t, DateTime now, String locale) {
  final d = now.difference(t);
  if (d.inSeconds < 45) return l.timeJustNow;
  if (d.inMinutes < 60) return l.timeMinutesAgo(d.inMinutes.clamp(1, 59));
  if (d.inHours < 6) return l.timeHoursAgo(d.inHours);
  final local = t.toLocal();
  if (sameDay(local, now.toLocal())) return DateFormat.jm(locale).format(local);
  return DateFormat.MMMd(locale).format(local);
}

/// "8:15 PM".
String clockTime(DateTime t, String locale) =>
    DateFormat.jm(locale).format(t.toLocal());

/// "Today", "Yesterday", or "Thursday, October 2".
String dayLabel(AppLocalizations l, DateTime day, DateTime now, String locale) {
  final local = day.toLocal();
  final today = now.toLocal();
  if (sameDay(local, today)) return l.timeToday;
  if (sameDay(local, today.subtract(const Duration(days: 1)))) {
    return l.timeYesterday;
  }
  return DateFormat.MMMMEEEEd(locale).format(local);
}

/// "14 s", "2 min 5 s", or "Ongoing".
String durationLabel(AppLocalizations l, Duration? d) {
  if (d == null) return l.timeOngoing;
  if (d.inSeconds < 60) return l.timeSeconds(d.inSeconds);
  return l.timeMinutes(d.inMinutes, d.inSeconds % 60);
}

bool sameDay(DateTime a, DateTime b) =>
    a.year == b.year && a.month == b.month && a.day == b.day;

/// "Owner · 3 h ago": short facts joined by a middle dot. Empty parts and
/// a camera's placeholders for nothing ("-", "N/A") are left out.
String joinDot(List<String> parts) =>
    parts.where((p) => !isBlankValue(p)).join(_dot);

const _dot = ' · ';

/// A value the hub or a camera sent that says nothing: empty, or a
/// placeholder such as "-", "—" or "N/A". Shown as "Not set" or left out.
bool isBlankValue(String? value) {
  final v = value?.trim() ?? '';
  return v.isEmpty || _placeholders.contains(v.toLowerCase());
}

const _placeholders = {'-', '--', '---', '—', '–', 'n/a', 'null'};

/// "358 KB", "15 MB", "230 GB" (decimal units, like disk makers).
String formatBytes(int bytes) {
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  var v = bytes.toDouble();
  var u = 0;
  while (v >= 1000 && u < units.length - 1) {
    v /= 1000;
    u++;
  }
  final digits = v >= 100 || u == 0 ? 0 : 1;
  return '${v.toStringAsFixed(digits)} ${units[u]}';
}
