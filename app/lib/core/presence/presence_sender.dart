import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/hub_client.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/hub/hub_address.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/presence/home_fence.dart';
import 'package:camstead/core/remote/remote_presence.dart';
import 'package:camstead/core/remote/remote_session.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:clock/clock.dart';

typedef PresenceClientFactory = HubClient Function(
  HubAddress address,
  String pin,
  String token,
);

typedef RemotePresence = Future<Result<void>> Function(
  PairedHub hub, {
  required bool home,
});

/// Sends a presence report from anywhere, a background geofence callback
/// included: the hub's home network and VPN addresses first (pinned HTTPS),
/// then the rendezvous of the hub's helper (or the build's default) when there
/// is one.
class PresenceSender {
  PresenceSender({
    required this.prefs,
    required this.secrets,
    required this.clock,
    required this.rendezvousUrl,
    PresenceClientFactory? clientFor,
    RemotePresence? remote,
  }) : _clientFor =
           clientFor ??
           ((address, pin, token) =>
               HubClient(address: address, pin: pin, token: token)),
       _remote = remote;

  final LocalPrefs prefs;
  final SecretStore secrets;
  final Clock clock;
  final String rendezvousUrl;
  final PresenceClientFactory _clientFor;
  final RemotePresence? _remote;

  static const _path = '/v1/devices/current/presence';

  Future<Result<void>> send(String hubId, {required bool home}) async {
    final fence = HomeFence.read(prefs, hubId);
    if (fence == null) {
      return const Err(AppFailure(FailureKind.notFound, code: 'no_fence'));
    }
    final token = await secrets.read(HubStore.tokenKey(hubId));
    if (token == null) return const Err(AppFailure(FailureKind.unauthorized));
    final hub = fence.hub;
    // Viewers' and guests' presence never counts (the hub answers 403).
    if (!hub.role.controls) {
      return const Err(AppFailure(FailureKind.forbidden, code: 'forbidden'));
    }
    for (final address in hub.orderedAddresses) {
      final client = _clientFor(address, hub.fingerprint, token);
      final r = await client.send(
        'PUT',
        _path,
        body: PresenceRequest(home: home).toJson(),
      );
      client.close();
      if (r is Ok) return r;
      // Only "nothing answered" is worth another route.
      if (r.failureOrNull?.kind != FailureKind.offline) return r;
    }
    if (_remote case final remote?) return await remote(hub, home: home);
    final helper = hub.helperUrl ?? rendezvousUrl;
    if (helper.isEmpty) {
      return const Err(AppFailure(FailureKind.offline));
    }
    return await sendRemotePresence(
      hub: hub,
      identity: DeviceIdentity(secrets: secrets),
      clock: clock,
      rendezvous: await discoverRendezvous(helper),
      home: home,
    );
  }
}
