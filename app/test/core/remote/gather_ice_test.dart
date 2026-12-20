import 'dart:async';

import 'package:camstead/core/remote/remote_peer.dart';
import 'package:clock/clock.dart';
import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:flutter_webrtc/flutter_webrtc.dart';

/// A connection whose offer gains a candidate at each of [comes]; it never
/// says gathering is complete, as on iOS.
class _Gathering extends Fake implements RTCPeerConnection {
  _Gathering(this.comes);
  final Map<int, String> comes;
  final Stopwatch _since = clock.stopwatch()..start();

  @override
  RTCIceGatheringState? get iceGatheringState =>
      RTCIceGatheringState.RTCIceGatheringStateGathering;

  @override
  Future<RTCSessionDescription?> getLocalDescription() async {
    final lines = [
      for (final MapEntry(key: ms, value: type) in comes.entries)
        if (_since.elapsedMilliseconds >= ms)
          'a=candidate:1 1 udp 1 192.0.2.1 9 typ $type\r\n',
    ];
    return RTCSessionDescription('v=0\r\n${lines.join()}', 'offer');
  }
}

void main() {
  const stun = {'urls': 'stun:stun.example'};
  const turn = {'urls': 'turn:turn.example'};

  int gathered(Map<int, String> comes, List<Map<String, dynamic>> servers) =>
      fakeAsync((async) {
        int? ms;
        unawaited(
          gatherIce(
            _Gathering(comes),
            const Duration(seconds: 4),
            iceServers: servers,
          ).then((_) => ms = async.elapsed.inMilliseconds),
        );
        async.elapse(const Duration(seconds: 5));
        return ms!;
      });

  test('done the moment the offer has the relay and the direct path', () {
    expect(
      gathered({0: 'host', 100: 'srflx', 200: 'relay'}, const [stun, turn]),
      200,
    );
  });

  test("a relay before STUN's answer still waits a little for it", () {
    expect(gathered({0: 'host', 100: 'relay'}, const [stun, turn]), 400);
    expect(
      gathered({0: 'host', 100: 'relay', 200: 'srflx'}, const [stun, turn]),
      200,
    );
  });

  test('STUN alone settles for a third; home as before', () {
    expect(gathered({0: 'host', 100: 'srflx'}, const [stun]), 200);
    expect(gathered({0: 'host'}, const []), 300);
  });

  test('the candidate a session waits for follows its ICE servers', () {
    expect(neededCandidate(const []), 'host');
    expect(
      neededCandidate(const [
        {'urls': 'stun:stun.cloudflare.com:3478'},
      ]),
      'srflx',
    );
    expect(
      neededCandidate(const [
        {
          'urls': ['stun:stun.cloudflare.com:3478'],
        },
        {
          'urls': ['turn:turn.example:3478?transport=udp'],
          'username': 'u',
          'credential': 'c',
        },
      ]),
      'relay',
    );
  });

  test('finds candidates of a type in an offer', () {
    const sdp =
        'v=0\r\n'
        'a=candidate:1 1 udp 2122260223 10.0.0.2 51000 typ host generation 0\r\n'
        'a=candidate:2 1 udp 1686052607 203.0.113.9 51000 typ srflx raddr 10.0.0.2 rport 51000\r\n';
    expect(hasCandidate(sdp, 'host'), isTrue);
    expect(hasCandidate(sdp, 'srflx'), isTrue);
    expect(hasCandidate(sdp, 'relay'), isFalse);
    expect(
      hasCandidate('a=candidate:3 1 udp 1 10.0.0.3 9 typ relay', 'relay'),
      isTrue,
    );
  });
}
