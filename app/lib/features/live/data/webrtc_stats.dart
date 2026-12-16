import 'package:camstead/features/live/domain/live_engine.dart';

/// [LiveStats] from a peer connection's standard stats (as
/// `RTCPeerConnection.getStats` returns them: one map per report): the
/// video `inbound-rtp` report, and the selected ICE pair's round trip.
/// Null when there's no video report yet.
LiveStats? liveStatsFrom(
  Iterable<(String id, String type, Map<Object?, Object?> values)> reports,
) {
  Map<Object?, Object?>? video;
  String? pairId;
  final byId = <String, Map<Object?, Object?>>{};
  for (final (id, type, values) in reports) {
    byId[id] = values;
    // With several video receivers (an old SSRC), the busiest one is live.
    if (type == 'inbound-rtp' &&
        (values['kind'] == 'video' || values['mediaType'] == 'video') &&
        (video == null ||
            _int(values['packetsReceived']) > _int(video['packetsReceived']))) {
      video = values;
    }
    if (type == 'transport' && values['selectedCandidatePairId'] is String) {
      pairId = values['selectedCandidatePairId']! as String;
    }
  }
  if (video == null) return null;
  pairId ??= reports
      .where(
        (r) =>
            r.$2 == 'candidate-pair' &&
            r.$3['state'] == 'succeeded' &&
            (r.$3['nominated'] == true || r.$3['selected'] == true),
      )
      .map((r) => r.$1)
      .firstOrNull;
  final rtt = _num(byId[pairId]?['currentRoundTripTime']);
  // The codec report the video names: `video/H265` → `h265` (ADR 0049).
  final mime = byId[video['codecId']]?['mimeType'];
  final codec = mime is String ? mime.split('/').last.toLowerCase() : null;
  final decoder = video['decoderImplementation'];
  return LiveStats(
    codec: codec == null || codec.isEmpty ? null : codec,
    decoder: decoder is String && decoder.isNotEmpty ? decoder : null,
    framesDecoded: _int(video['framesDecoded']),
    framesReceived: _int(video['framesReceived']),
    framesDropped: _int(video['framesDropped']),
    freezes: _int(video['freezeCount']),
    freezeSeconds: _num(video['totalFreezesDuration']) ?? 0,
    packetsReceived: _int(video['packetsReceived']),
    packetsLost: _int(video['packetsLost']),
    nacks: _int(video['nackCount']),
    plis: _int(video['pliCount']),
    bytesReceived: _int(video['bytesReceived']),
    jitterBufferSeconds: _num(video['jitterBufferDelay']) ?? 0,
    jitterBufferEmitted: _int(video['jitterBufferEmittedCount']),
    fps: _num(video['framesPerSecond']),
    width: _num(video['frameWidth'])?.toInt(),
    height: _num(video['frameHeight'])?.toInt(),
    rttMs: rtt == null ? null : rtt * 1000,
  );
}

/// Native stats arrive as numbers or, on some platforms, strings.
double? _num(Object? v) => switch (v) {
  final num n => n.toDouble(),
  final String s => double.tryParse(s),
  _ => null,
};

int _int(Object? v) => _num(v)?.toInt() ?? 0;
