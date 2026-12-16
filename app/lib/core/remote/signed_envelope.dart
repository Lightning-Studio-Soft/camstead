import 'dart:convert';

import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:clock/clock.dart';
import 'package:cryptography/cryptography.dart';

/// The signature binds the session, sequence and SDP (including its DTLS
/// fingerprint). The rendezvous is only a courier, never an authority.
class SignedEnvelope {
  SignedEnvelope({required this.clock});
  final Clock clock;

  static String signingInput(String sessionId, int seq, String body) =>
      'camstead-rv:$sessionId:$seq:$body';

  Future<Json> seal({
    required DeviceIdentity identity,
    required String from,
    required String sessionId,
    required int seq,
    required Json body,
  }) async {
    final encoded = DeviceIdentity.b64(utf8.encode(jsonEncode(body)));
    return {
      'from': from,
      'seq': seq,
      'sentAt': clock.now().toUtc().toIso8601String(),
      'body': encoded,
      'signature': DeviceIdentity.b64(
        await identity.sign(utf8.encode(signingInput(sessionId, seq, encoded))),
      ),
    };
  }

  Future<Json> open({
    required Json envelope,
    required String from,
    required String publicKey,
    required String sessionId,
    required int afterSeq,
  }) async {
    try {
      final seq = envelope['seq'] as int;
      final body = envelope['body'] as String;
      final sent = DateTime.parse(envelope['sentAt'] as String);
      if (envelope['from'] != from ||
          seq <= afterSeq ||
          clock.now().difference(sent).abs() > const Duration(seconds: 60)) {
        throw const FormatException('envelope metadata');
      }
      final valid = await Ed25519().verify(
        utf8.encode(signingInput(sessionId, seq, body)),
        signature: Signature(
          DeviceIdentity.unb64(envelope['signature'] as String),
          publicKey: SimplePublicKey(
            DeviceIdentity.unb64(publicKey),
            type: KeyPairType.ed25519,
          ),
        ),
      );
      if (!valid) throw const FormatException('signature');
      return asJson(jsonDecode(utf8.decode(DeviceIdentity.unb64(body))));
    } on Object {
      // Never include SDP, signatures or untrusted frame contents in logs.
      throw const AppFailure(
        FailureKind.pinMismatch,
        code: 'bad_hub_signature',
      );
    }
  }
}
