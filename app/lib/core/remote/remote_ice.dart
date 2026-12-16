import 'dart:async';
import 'dart:convert';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/remote/remote_session.dart';
import 'package:camstead/core/remote/signed_envelope.dart';
import 'package:clock/clock.dart';
import 'package:uuid/uuid.dart';

/// Asks the hub for fresh ICE servers through the rendezvous, before a
/// remote session (contracts/signaling.md → "ICE through the rendezvous"):
/// away from home, relay credentials that ran out can't be renewed over
/// HTTPS. One signed `connect`, answered by the hub's signed `ice` body.
Future<Result<IceConfig>> fetchRemoteIce({
  required PairedHub hub,
  required DeviceIdentity identity,
  required Clock clock,
  required Uri rendezvous,
  SignalConnector? connectSignal,
  String Function()? newSessionId,
  Duration timeout = const Duration(seconds: 8),
}) async {
  final id = (newSessionId ?? () => const Uuid().v7())();
  final signatures = SignedEnvelope(clock: clock);
  SignalSocket? socket;
  StreamSubscription<String>? frames;
  final answered = Completer<IceConfig>();
  // A relay error can land while the ask is still being signed, before
  // anyone awaits this: handled here, read below (never the zone's).
  answered.future.ignore();
  try {
    final connected = await (connectSignal ?? openSignalSocket)(rendezvous);
    socket = connected;
    frames = connected.frames.listen(
      (frame) async {
        if (answered.isCompleted || frame.length > 64 * 1024) return;
        try {
          final j = asJson(jsonDecode(frame));
          if (j['sessionId'] != null && j['sessionId'] != id) return;
          if (j['type'] == 'error') {
            // Relay errors are unauthenticated: only "couldn't deliver".
            throw const AppFailure(
              FailureKind.offline,
              code: 'rendezvous_unavailable',
            );
          }
          if (j['type'] != 'signal') return;
          final body = await signatures.open(
            envelope: asJson(j['envelope']),
            from: hub.id,
            publicKey: hub.publicKey,
            sessionId: id,
            afterSeq: 0,
          );
          if (body['kind'] == 'error') {
            // Signed by the hub: a guest outside their hours.
            throw AppFailure(
              body['code'] == 'outside_hours'
                  ? FailureKind.outsideHours
                  : FailureKind.forbidden,
              code: body['code'] as String?,
            );
          }
          if (body['kind'] != 'ice') throw const FormatException('ice');
          if (!answered.isCompleted) {
            answered.complete(IceConfig.fromJson(body));
          }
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
      from: hub.deviceId,
      sessionId: id,
      seq: 1,
      body: const {'kind': 'ice'},
    );
    connected.send(
      jsonEncode({
        'type': 'connect',
        'hubId': hub.id,
        'sessionId': id,
        'envelope': envelope,
      }),
    );
    return Ok(await answered.future.timeout(timeout));
  } on AppFailure catch (e) {
    return Err(e);
  } on Object {
    return const Err(
      AppFailure(FailureKind.offline, code: 'remote_ice_failed'),
    );
  } finally {
    await frames?.cancel();
    await socket?.close();
  }
}

/// [fetchRemoteIce] for one hub through one rendezvous (injected in
/// `RealHubRepository`).
typedef RemoteIceFetcher = Future<Result<IceConfig>> Function(
  PairedHub hub,
  Uri rendezvous,
);
