import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/hub_homes_dto.dart';
import 'package:camstead/core/api/hub_client.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/hub/hub_address.dart';
import 'package:camstead/core/hub/hub_probe.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/features/homes/domain/homes_dto.dart';
import 'package:camstead/features/homes/domain/homes_repository.dart';
import 'package:camstead/features/pairing/data/pairing_repository.dart';
import 'package:clock/clock.dart';

/// Rejoins a home after a reinstall or on a new phone (contracts/homes.md
/// §2), as its owner or as what the person's phone there is (ADR 0126):
///
/// 1. probes the home's `lanAddresses` with its pinned certificate — only
///    the home network counts, so nothing answering is `not_home`;
/// 2. checks it is that hub (id and identity key);
/// 3. asks the cloud for a short-lived token bound to this phone's new
///    pairing key;
/// 4. `POST /v1/rejoin` on the hub, which checks the token with the keys it
///    pinned when linked;
/// 5. stores the pairing exactly as `/v1/pair` does, and shows the hub.
class RejoinRepository {
  RejoinRepository({
    required DeviceIdentity identity,
    required HubSessions sessions,
    required HomesRepository homes,
    required Clock clock,
    PinnedClientFactory? clientFor,
  }) : _identity = identity,
       _sessions = sessions,
       _homes = homes,
       _clock = clock,
       _clientFor = clientFor ?? ((a, pin) => HubClient(address: a, pin: pin));

  final DeviceIdentity _identity;
  final HubSessions _sessions;
  final HomesRepository _homes;
  final Clock _clock;
  final PinnedClientFactory _clientFor;

  /// The failure for "the hub doesn't answer here": away from home.
  static const notHome = AppFailure(FailureKind.offline, code: 'not_home');

  Future<Result<PairedHub>> rejoin(Home home) async {
    final addresses = home.lanAddresses
        .map(HubAddress.tryParse)
        .nonNulls
        .toList();
    final probe = await probeHub(
      addresses,
      (a, {token}) => _clientFor(a, home.certFingerprint),
    );
    final (HubAddress address, HubInfo info) found;
    switch (probe) {
      case Err(:final failure) when failure.kind == FailureKind.offline:
        return const Err(notHome);
      case Err(:final failure):
        return Err(failure);
      case Ok(:final value):
        found = value;
    }
    if (found.$2.id != home.hubId || found.$2.publicKey != home.publicKey) {
      return const Err(AppFailure(FailureKind.hubMismatch));
    }
    final publicKey = await _identity.publicKey();
    final token = await _homes.rejoinToken(home.hubId, publicKey);
    if (token case Err(:final failure)) return Err(failure);
    final client = _clientFor(found.$1, home.certFingerprint);
    try {
      final r = await client.post(
        '/v1/rejoin',
        RejoinRequest(
          token: token.valueOrNull!.token,
          deviceName: await _identity.name(),
          platform: _identity.platform,
          publicKey: publicKey,
        ).toJson(),
        PairResponse.fromJson,
      );
      switch (r) {
        case Err(:final failure):
          return Err(failure);
        case Ok(value: final res):
          final hub = PairedHub(
            id: res.hub.id,
            name: res.hub.name,
            addresses: addresses,
            fingerprint: home.certFingerprint,
            publicKey: res.hub.publicKey,
            deviceId: res.deviceId,
            role: res.role,
            pairedAt: _clock.now(),
            lastAddress: found.$1,
          ).withReach(res.hub);
          // The account vouched for the hub's identity key: a stale entry
          // for it here may be replaced.
          await _sessions.addPaired(hub, res.token, replaceOther: true);
          return Ok(hub);
      }
    } finally {
      client.close();
    }
  }
}
