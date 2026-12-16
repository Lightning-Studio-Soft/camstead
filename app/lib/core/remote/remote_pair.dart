import 'dart:async';
import 'dart:convert';
import 'dart:math';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/remote/remote_session.dart';
import 'package:camstead/core/remote/signed_envelope.dart';
import 'package:clock/clock.dart';
import 'package:crypto/crypto.dart';
import 'package:equatable/equatable.dart';
import 'package:uuid/uuid.dart';

/// What the hub answered a pairing through the rendezvous: paired at once,
/// or an owner or admin must approve (ADR 0107).
sealed class RemotePairOutcome {
  const RemotePairOutcome();
}

/// What the hub answered a pairing through the rendezvous, plus the token
/// this phone chose (it never travels).
class RemotePairResult extends Equatable implements RemotePairOutcome {
  const RemotePairResult({
    required this.deviceId,
    required this.role,
    required this.hub,
    required this.token,
  });

  final String deviceId;
  final HubRole role;
  final HubInfo hub;
  final String token;

  @override
  List<Object?> get props => [deviceId, role, hub, token];
}

/// The hub asks an owner or admin (`requested`, ADR 0107): the phone waits
/// with `pairStatus`, and [token] becomes its device token once approved.
class RemotePairRequested extends Equatable implements RemotePairOutcome {
  const RemotePairRequested({required this.requested, required this.token});

  final PairRequested requested;
  final String token;

  @override
  List<Object?> get props => [requested, token];
}

/// `tokenHash`: lowercase hex SHA-256 of the token string.
String remoteTokenHash(String token) =>
    sha256.convert(utf8.encode(token)).toString();

/// `proof`: HMAC-SHA256 keyed with SHA-256(code), over the session, the
/// phone's key and its token hash, base64url (contracts/signaling.md →
/// Pairing away from home). The rendezvous never sees the code.
String remotePairProof({
  required String code,
  required String sessionId,
  required String publicKey,
  required String tokenHash,
}) {
  final key = sha256.convert(utf8.encode(code)).bytes;
  final mac = Hmac(
    sha256,
    key,
  ).convert(utf8.encode('camstead-pair:$sessionId:$publicKey:$tokenHash'));
  return DeviceIdentity.b64(mac.bytes);
}

/// 32 random bytes, base64url: the same shape as a token the hub makes.
String newDeviceToken([Random? random]) {
  final r = random ?? Random.secure();
  return DeviceIdentity.b64([for (var i = 0; i < 32; i++) r.nextInt(256)]);
}

/// A signed `error` body's code as a failure.
AppFailure _refusal(Json body) {
  final code = body['code'] as String? ?? 'unknown';
  return AppFailure(switch (code) {
    'pairing_code_invalid' => FailureKind.pairingCodeInvalid,
    'rate_limited' => FailureKind.rateLimited,
    'approval_needed' => FailureKind.forbidden,
    _ => FailureKind.unknown,
  }, code: code);
}

/// Pairs through the rendezvous with an invite link's code, when none of the
/// hub's addresses answers (an invite opened away from home). The answer is
/// checked with the hub's key from the link ([hubPublicKey]). An app that
/// can't wait for approval: a console code on a hub that has an owner is
/// refused (`approval_needed`); [remoteAsk] asks instead.
Future<Result<RemotePairResult>> remotePair({
  required String hubId,
  required String hubPublicKey,
  required String code,
  required DeviceIdentity identity,
  required Clock clock,
  required Uri rendezvous,
  SignalConnector? connectSignal,
  String Function()? newSessionId,
  String Function()? newToken,
  Duration timeout = const Duration(seconds: 15),
}) async {
  final r = await _pairRemotely(
    hubId: hubId,
    hubPublicKey: hubPublicKey,
    code: code,
    identity: identity,
    clock: clock,
    rendezvous: rendezvous,
    connectSignal: connectSignal,
    newSessionId: newSessionId,
    newToken: newToken,
    timeout: timeout,
    ask: false,
  );
  return switch (r) {
    Ok(value: final RemotePairResult paired) => Ok(paired),
    Ok() => const Err(AppFailure(FailureKind.unknown, code: 'bad_answer')),
    Err(:final failure) => Err(failure),
  };
}

/// As [remotePair], from an app that can wait (`requests: 1`, ADR 0107):
/// with a console code on a hub that has an owner the hub answers
/// `requested`, and the phone polls with [remotePairStatus].
Future<Result<RemotePairOutcome>> remoteAsk({
  required String hubId,
  required String hubPublicKey,
  required String code,
  required DeviceIdentity identity,
  required Clock clock,
  required Uri rendezvous,
  SignalConnector? connectSignal,
  String Function()? newSessionId,
  String Function()? newToken,
  Duration timeout = const Duration(seconds: 15),
}) => _pairRemotely(
  hubId: hubId,
  hubPublicKey: hubPublicKey,
  code: code,
  identity: identity,
  clock: clock,
  rendezvous: rendezvous,
  connectSignal: connectSignal,
  newSessionId: newSessionId,
  newToken: newToken,
  timeout: timeout,
  ask: true,
);

Future<Result<RemotePairOutcome>> _pairRemotely({
  required String hubId,
  required String hubPublicKey,
  required String code,
  required DeviceIdentity identity,
  required Clock clock,
  required Uri rendezvous,
  required bool ask,
  SignalConnector? connectSignal,
  String Function()? newSessionId,
  String Function()? newToken,
  Duration timeout = const Duration(seconds: 15),
}) async {
  final id = (newSessionId ?? () => const Uuid().v7())();
  final token = (newToken ?? newDeviceToken)();
  final tokenHash = remoteTokenHash(token);
  final Json body;
  try {
    final publicKey = await identity.publicKey();
    body = await _exchange(
      hubId: hubId,
      hubPublicKey: hubPublicKey,
      identity: identity,
      clock: clock,
      rendezvous: rendezvous,
      connectSignal: connectSignal,
      sessionId: id,
      timeout: timeout,
      body: {
        'kind': 'pair',
        'publicKey': publicKey,
        'deviceName': await identity.name(),
        'platform': identity.platform,
        'tokenHash': tokenHash,
        'proof': remotePairProof(
          code: code,
          sessionId: id,
          publicKey: publicKey,
          tokenHash: tokenHash,
        ),
        if (ask) 'requests': 1,
      },
    );
  } on AppFailure catch (e) {
    return Err(e);
  } on Object {
    return const Err(
      AppFailure(FailureKind.offline, code: 'remote_pair_failed'),
    );
  }
  HubInfo hubOf(Json j) => HubInfo.fromJson(asJson(j['hub']));
  try {
    switch (body['kind']) {
      case 'paired':
        final hub = hubOf(body);
        if (hub.id != hubId || hub.publicKey != hubPublicKey) {
          return const Err(AppFailure(FailureKind.hubMismatch));
        }
        return Ok(
          RemotePairResult(
            deviceId: body['deviceId'] as String,
            role: HubRole.fromWire(body['role']),
            hub: hub,
            token: token,
          ),
        );
      case 'requested' when ask:
        final requested = PairRequested.fromJson(body);
        if (requested.hub.id != hubId ||
            requested.hub.publicKey != hubPublicKey) {
          return const Err(AppFailure(FailureKind.hubMismatch));
        }
        return Ok(RemotePairRequested(requested: requested, token: token));
      case 'error':
        return Err(_refusal(body));
      default:
        return const Err(AppFailure(FailureKind.unknown, code: 'bad_answer'));
    }
  } on Object {
    return const Err(AppFailure(FailureKind.unknown, code: 'bad_answer'));
  }
}

/// Where this phone's access request stands, away from home
/// (contracts/signaling.md → Waiting for approval away from home): a
/// `pairStatus` signed with this phone's key (the one it asked with). The
/// hub doesn't answer an unknown request: that's a timeout here.
Future<Result<PairRequestStatus>> remotePairStatus({
  required String hubId,
  required String hubPublicKey,
  required String requestId,
  required DeviceIdentity identity,
  required Clock clock,
  required Uri rendezvous,
  SignalConnector? connectSignal,
  String Function()? newSessionId,
  Duration timeout = const Duration(seconds: 15),
}) async {
  try {
    final body = await _exchange(
      hubId: hubId,
      hubPublicKey: hubPublicKey,
      identity: identity,
      clock: clock,
      rendezvous: rendezvous,
      connectSignal: connectSignal,
      sessionId: (newSessionId ?? () => const Uuid().v7())(),
      timeout: timeout,
      body: {'kind': 'pairStatus', 'requestId': requestId},
    );
    return switch (body['kind']) {
      'pairStatus' => Ok(PairRequestStatus.fromJson(body)),
      'error' => Err(_refusal(body)),
      _ => const Err(AppFailure(FailureKind.unknown, code: 'bad_answer')),
    };
  } on AppFailure catch (e) {
    return Err(e);
  } on Object {
    return const Err(
      AppFailure(FailureKind.offline, code: 'remote_pair_failed'),
    );
  }
}

/// One `connect` from `"pair"` signed with this phone's key, and the hub's
/// signed answer's body (checked with [hubPublicKey]). Throws an
/// [AppFailure] when the rendezvous can't deliver, or on a timeout.
Future<Json> _exchange({
  required String hubId,
  required String hubPublicKey,
  required DeviceIdentity identity,
  required Clock clock,
  required Uri rendezvous,
  required String sessionId,
  required Json body,
  required Duration timeout,
  SignalConnector? connectSignal,
}) async {
  final signatures = SignedEnvelope(clock: clock);
  SignalSocket? socket;
  StreamSubscription<String>? frames;
  final answered = Completer<Json>();
  // A relay error can land while the request is still being signed,
  // before anyone awaits this: handled here, read below.
  answered.future.ignore();
  try {
    final connected = await (connectSignal ?? openSignalSocket)(rendezvous);
    socket = connected;
    frames = connected.frames.listen(
      (frame) async {
        if (answered.isCompleted || frame.length > 64 * 1024) return;
        try {
          final j = asJson(jsonDecode(frame));
          if (j['sessionId'] != null && j['sessionId'] != sessionId) return;
          if (j['type'] == 'error') {
            // Relay errors are unauthenticated: only "couldn't deliver".
            throw const AppFailure(
              FailureKind.offline,
              code: 'rendezvous_unavailable',
            );
          }
          if (j['type'] != 'signal') return;
          final opened = await signatures.open(
            envelope: asJson(j['envelope']),
            from: hubId,
            publicKey: hubPublicKey,
            sessionId: sessionId,
            afterSeq: 0,
          );
          if (!answered.isCompleted) answered.complete(opened);
        } on Object catch (e, st) {
          if (!answered.isCompleted) answered.completeError(e, st);
        }
      },
      onError: (Object _) {
        if (!answered.isCompleted) {
          answered.completeError(const AppFailure(FailureKind.offline));
        }
      },
      onDone: () {
        if (!answered.isCompleted) {
          answered.completeError(const AppFailure(FailureKind.offline));
        }
      },
    );
    final envelope = await signatures.seal(
      identity: identity,
      from: 'pair',
      sessionId: sessionId,
      seq: 1,
      body: body,
    );
    connected.send(
      jsonEncode({
        'type': 'connect',
        'hubId': hubId,
        'sessionId': sessionId,
        'envelope': envelope,
      }),
    );
    return await answered.future.timeout(timeout);
  } finally {
    await frames?.cancel();
    await socket?.close();
  }
}
