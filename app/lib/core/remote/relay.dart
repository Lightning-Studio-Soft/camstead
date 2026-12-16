import 'package:flutter_webrtc/flutter_webrtc.dart';

/// Whether a peer connection's selected ICE pair goes through a TURN relay
/// (the phone's own candidate is `relay`). Reads the standard stats: the
/// transport's `selectedCandidatePairId`, else the nominated, succeeded pair.
bool selectedPairIsRelayed(List<StatsReport> stats) {
  final byId = {for (final s in stats) s.id: s};
  String? pairId;
  for (final s in stats) {
    if (s.type == 'transport' &&
        s.values['selectedCandidatePairId'] is String) {
      pairId = s.values['selectedCandidatePairId'] as String;
      break;
    }
  }
  pairId ??= stats
      .where(
        (s) =>
            s.type == 'candidate-pair' &&
            s.values['state'] == 'succeeded' &&
            (s.values['nominated'] == true || s.values['selected'] == true),
      )
      .map((s) => s.id)
      .firstOrNull;
  final pair = pairId == null ? null : byId[pairId];
  final localId = pair?.values['localCandidateId'];
  if (localId is! String) return false;
  final local = byId[localId];
  return local?.values['candidateType'] == 'relay';
}
