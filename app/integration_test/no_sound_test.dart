import 'package:camstead/core/platform/linux_sound.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:flutter_webrtc/flutter_webrtc.dart';
import 'package:integration_test/integration_test.dart';

/// A Linux with no sound server (docs/qa/2026-12-05-v1-final/linux-audio):
/// the app's sound check, then two WebRTC peers in this process connect,
/// video only (live view without sound) and with a camera's sound too.
/// `NO_SOUND=1 test.sh` there runs it with no server (SOUND=false), plain
/// `test.sh` with one. CHECK=false skips the check: libwebrtc stops the
/// process at the first peer connection (the bug).
const _check = bool.fromEnvironment('CHECK', defaultValue: true);
const _sound = bool.fromEnvironment('SOUND', defaultValue: true);

void _step(String s) {
  // The QA log reads these lines.
  // ignore: avoid_print
  print('CAMSTEAD_STEP $s');
}

Future<void> _connect({required bool audio}) async {
  final a = await createPeerConnection({});
  final b = await createPeerConnection({});
  _step('peer connections made (audio $audio)');
  await a.addTransceiver(
    kind: RTCRtpMediaType.RTCRtpMediaTypeVideo,
    init: RTCRtpTransceiverInit(direction: TransceiverDirection.RecvOnly),
  );
  if (audio) {
    await a.addTransceiver(
      kind: RTCRtpMediaType.RTCRtpMediaTypeAudio,
      init: RTCRtpTransceiverInit(direction: TransceiverDirection.SendRecv),
    );
  }
  // As live view asks (webrtc_live_engine.dart).
  final offer = await a.createOffer({
    'mandatory': {'OfferToReceiveAudio': audio, 'OfferToReceiveVideo': true},
    'optional': <Object>[],
  });
  await a.setLocalDescription(offer);
  await b.setRemoteDescription(offer);
  final answer = await b.createAnswer();
  await b.setLocalDescription(answer);
  await a.setRemoteDescription(answer);
  expect(offer.sdp, contains('m=video'));
  expect(offer.sdp!.contains('m=audio'), audio);
  _step('offer and answer done (audio $audio)');
  await a.close();
  await b.close();
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('WebRTC with or without a sound server', (tester) async {
    if (_check) {
      final sound = await LinuxSound.system().prepare();
      _step('sound available: ${sound.available}');
      expect(sound.available, _sound);
    }
    _step('creating a peer connection');
    await _connect(audio: false);
    await _connect(audio: true);
  });
}
