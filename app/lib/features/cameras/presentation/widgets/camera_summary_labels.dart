import 'package:camstead/core/api/dto/timeline_dto.dart';
import 'package:camstead/features/hub_recording/presentation/widgets/hub_recording_labels.dart';
import 'package:camstead/l10n/app_localizations.dart';

/// The detection kinds that are on, in a few words: "People", "People,
/// pets", "People and 2 more"; "Off" for none.
String kindsValue(AppLocalizations l, List<String> kinds) => switch (kinds) {
  [] => l.camerasOff,
  [final a] => l.camerasKindFirst(a),
  [final a, final b] => l.camerasKindsTwo(
    l.camerasKindFirst(a),
    l.camerasKindRest(b),
  ),
  [final a, ...] => l.camerasKindsMore(l.camerasKindFirst(a), kinds.length - 1),
};

/// "On" or "Off".
String onOffValue(AppLocalizations l, {required bool on}) =>
    on ? l.camerasOn : l.camerasOff;

/// What the hub records of it: "Events", "24/7", "Schedule", "Off".
String recordValue(AppLocalizations l, LocalRecord r) => localRecordLabel(l, r);
