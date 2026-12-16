import 'package:camstead/features/live/data/webrtc_stats.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('reads the video receiver and the selected pair', () {
    final s = liveStatsFrom([
      ('A1', 'inbound-rtp', {'kind': 'audio', 'packetsReceived': 900}),
      (
        'V1',
        'inbound-rtp',
        {
          'kind': 'video',
          'framesDecoded': 610,
          'framesDropped': 2,
          'freezeCount': 1,
          'totalFreezesDuration': 0.8,
          'packetsReceived': 4100,
          'packetsLost': 12,
          'nackCount': 9,
          'pliCount': 1,
          'bytesReceived': 4800000,
          'jitterBufferDelay': 30.5,
          'jitterBufferEmittedCount': 610,
          'framesPerSecond': 10,
          'frameWidth': 896,
          'frameHeight': 512,
        },
      ),
      ('T1', 'transport', {'selectedCandidatePairId': 'P2'}),
      (
        'P1',
        'candidate-pair',
        {'state': 'failed', 'currentRoundTripTime': 0.5},
      ),
      (
        'P2',
        'candidate-pair',
        {'state': 'succeeded', 'currentRoundTripTime': 0.012},
      ),
    ])!;
    expect(s.framesDecoded, 610);
    expect(s.freezes, 1);
    expect(s.freezeSeconds, 0.8);
    expect(s.packetsLost, 12);
    expect(s.nacks, 9);
    expect(
      s.jitterBufferSeconds / s.jitterBufferEmitted * 1000,
      closeTo(50, 0.01),
    );
    expect(s.width, 896);
    expect(s.rttMs, closeTo(12, 0.001));
  });

  test('the codec the video names and its decoder (ADR 0049)', () {
    final s = liveStatsFrom([
      ('C1', 'codec', {'mimeType': 'audio/opus'}),
      ('C2', 'codec', {'mimeType': 'video/H265', 'payloadType': 102}),
      (
        'V1',
        'inbound-rtp',
        {
          'kind': 'video',
          'codecId': 'C2',
          'decoderImplementation': 'c2.android.hevc.decoder',
          'framesDecoded': 20,
        },
      ),
    ])!;
    expect(s.codec, 'h265');
    expect(s.decoder, 'c2.android.hevc.decoder');
    expect(s.toJson()['codec'], 'h265');
    final bare = liveStatsFrom([
      ('V', 'inbound-rtp', {'kind': 'video', 'decoderImplementation': ''}),
    ])!;
    expect((bare.codec, bare.decoder), (null, null));
  });

  test('numbers as strings (some platforms), and no pair yet', () {
    final s = liveStatsFrom([
      ('V', 'inbound-rtp', {'mediaType': 'video', 'framesDecoded': '42'}),
    ])!;
    expect(s.framesDecoded, 42);
    expect(s.rttMs, isNull);
  });

  test('no video receiver yet: no stats', () {
    expect(
      liveStatsFrom([
        ('A', 'inbound-rtp', {'kind': 'audio'}),
      ]),
      isNull,
    );
  });
}
