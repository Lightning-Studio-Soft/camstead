import 'package:camstead/core/remote/remote_peer.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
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
