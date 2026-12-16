import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/hub_client.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_address.dart';

typedef HubClientFactory = HubClient Function(
  HubAddress address, {
  String? token,
});

/// Tries `GET /v1/hub` on every address at once and keeps the first that
/// answers with the pinned certificate. When none does, the failure says
/// why: a certificate that isn't the pinned one wins over "offline", since
/// it means something answered as an impostor.
///
/// When [preferred] is given and a non-preferred address (the VPN) answers
/// first, the preferred ones (the home network) get [grace] more to answer:
/// at home with the VPN also up, the phone should still use the LAN.
Future<Result<(HubAddress, HubInfo)>> probeHub(
  List<HubAddress> addresses,
  HubClientFactory clientFor, {
  Duration timeout = const Duration(seconds: 5),
  bool Function(HubAddress)? preferred,
  Duration grace = const Duration(seconds: 1),
}) async {
  if (addresses.isEmpty) {
    return const Err(AppFailure(FailureKind.offline, message: 'no address'));
  }
  final done = Completer<Result<(HubAddress, HubInfo)>>();
  final failures = <AppFailure>[];
  final clients = <HubClient>[];
  (HubAddress, HubInfo)? fallback;
  Timer? graceTimer;
  final wanted = addresses.where((a) => preferred?.call(a) ?? true).length;
  var preferredSettled = 0;
  var settled = 0;

  void finish() {
    if (done.isCompleted) return;
    graceTimer?.cancel();
    if (fallback != null) {
      done.complete(Ok(fallback!));
      return;
    }
    final pin = failures.where((f) => f.kind == FailureKind.pinMismatch);
    done.complete(Err(pin.isNotEmpty ? pin.first : failures.first));
  }

  for (final address in addresses) {
    final isPreferred = preferred?.call(address) ?? true;
    final client = clientFor(address);
    clients.add(client);
    unawaited(
      client
          .get('/v1/hub', HubInfo.fromJson)
          .timeout(
            timeout,
            onTimeout: () =>
                const Err(AppFailure(FailureKind.offline, message: 'timeout')),
          )
          .then((r) {
            if (done.isCompleted) return;
            settled++;
            if (isPreferred) preferredSettled++;
            switch (r) {
              case Ok(:final value) when isPreferred:
                done.complete(Ok((address, value)));
                graceTimer?.cancel();
                return;
              case Ok(:final value):
                if (fallback == null) {
                  fallback = (address, value);
                  graceTimer = Timer(grace, finish);
                }
              case Err(:final failure):
                failures.add(failure);
            }
            // Nothing preferred can answer any more: take what we have.
            if (fallback != null && preferredSettled == wanted) finish();
            if (settled == addresses.length) finish();
          }),
    );
  }
  final result = await done.future;
  for (final c in clients) {
    c.close();
  }
  return result;
}
