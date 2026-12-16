import 'dart:async';
import 'dart:convert';

import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/remote/remote_session.dart';
import 'package:camstead/core/remote/signed_envelope.dart';
import 'package:clock/clock.dart';
import 'package:uuid/uuid.dart';

/// Tells the hub through the rendezvous whether this phone is home, without
/// a WebRTC session (contracts/signaling.md → Presence without a session):
/// one signed `connect` frame, answered by the hub's signed `ack`. Small
/// enough for a geofence callback in the background.
Future<Result<void>> sendRemotePresence({
  required PairedHub hub,
  required DeviceIdentity identity,
  required Clock clock,
  required Uri rendezvous,
  required bool home,
  SignalConnector? connectSignal,
  String Function()? newSessionId,
  Duration timeout = const Duration(seconds: 10),
}) async {
  final id = (newSessionId ?? () => const Uuid().v7())();
  final signatures = SignedEnvelope(clock: clock);
  SignalSocket? socket;
  StreamSubscription<String>? frames;
  final acked = Completer<void>();
  // A relay error can land while the report is still being signed, before
  // anyone awaits this: handled here, read below (never the zone's).
  acked.future.ignore();
  try {
    final connected = await (connectSignal ?? openSignalSocket)(rendezvous);
    socket = connected;
    frames = connected.frames.listen(
      (frame) async {
        if (acked.isCompleted || frame.length > 64 * 1024) return;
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
          if (body['kind'] != 'ack') throw const FormatException('ack');
          if (!acked.isCompleted) acked.complete();
        } on Object catch (e, st) {
          if (!acked.isCompleted) acked.completeError(e, st);
        }
      },
      onError: (Object _) {
        if (!acked.isCompleted) {
          acked.completeError(const AppFailure(FailureKind.offline));
        }
      },
      onDone: () {
        if (!acked.isCompleted) {
          acked.completeError(const AppFailure(FailureKind.offline));
        }
      },
    );
    final envelope = await signatures.seal(
      identity: identity,
      from: hub.deviceId,
      sessionId: id,
      seq: 1,
      body: {'kind': 'presence', 'home': home},
    );
    connected.send(
      jsonEncode({
        'type': 'connect',
        'hubId': hub.id,
        'sessionId': id,
        'envelope': envelope,
      }),
    );
    await acked.future.timeout(timeout);
    return const Ok(null);
  } on AppFailure catch (e) {
    return Err(e);
  } on Object {
    return const Err(
      AppFailure(FailureKind.offline, code: 'remote_presence_failed'),
    );
  } finally {
    await frames?.cancel();
    await socket?.close();
  }
}
