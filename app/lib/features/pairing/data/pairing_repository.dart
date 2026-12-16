import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/hub_client.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/hub/hub_address.dart';
import 'package:camstead/core/hub/hub_probe.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/remote/remote_pair.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:camstead/features/pairing/domain/pending_pair.dart';
import 'package:clock/clock.dart';

typedef PinnedClientFactory = HubClient Function(
  HubAddress address,
  String pin,
);

/// A pinned client that sends [token] (the asking phone's own, ADR 0107).
typedef TokenClientFactory = HubClient Function(
  HubAddress address,
  String pin,
  String token,
);

/// Pairs through the rendezvous of the link's helper (an invite opened away
/// from home).
typedef RemotePairer = Future<Result<RemotePairResult>> Function(PairLink link);

/// Asks through the rendezvous (`requests: 1`, ADR 0107): paired at once
/// with an invite, else a request to wait on.
typedef RemoteAsker = Future<Result<RemotePairOutcome>> Function(PairLink link);

/// Where a request stands, asked through the rendezvous.
typedef RemoteStatus = Future<Result<PairRequestStatus>> Function(
  PendingPair pending,
);

/// This phone has the link's hub id pinned to another certificate
/// ([HubSessions.pinnedElsewhere]): a link or a scan never replaces a paired
/// hub. Nothing is sent to the hub that answers.
const hubPinnedElsewhere = AppFailure(
  FailureKind.forbidden,
  code: 'hub_pinned_elsewhere',
);

/// What starting to pair did: paired at once (an invite, the first phone on
/// a hub), or an owner or admin must approve (ADR 0107).
sealed class PairStep {
  const PairStep();
}

final class PairedNow extends PairStep {
  const PairedNow(this.hub);
  final PairedHub hub;
}

final class Waiting extends PairStep {
  const Waiting(this.pending);
  final PendingPair pending;
}

/// What the pair screen needs to pair, ask and wait (ADR 0107).
abstract interface class PairFlow {
  /// Whether this phone has [link]'s hub id pinned to another certificate:
  /// pairing with it is refused ([hubPinnedElsewhere]).
  bool pinnedElsewhere(PairLink link);

  /// Pairs, or asks for approval when the hub has an owner.
  Future<Result<PairStep>> start(PairLink link);

  /// The request this phone waits on, if any (kept across launches).
  Future<PendingPair?> pending();

  /// Where [pending] stands: at home a long poll held up to [wait]; away
  /// from home, through the rendezvous, at once.
  Future<Result<PairRequestStatus>> status(
    PendingPair pending, {
    Duration wait = Duration.zero,
  });

  /// Approved: pairs with the token this phone made, and forgets the
  /// request.
  Future<Result<PairedHub>> complete(
    PendingPair pending,
    PairRequestStatus status,
  );

  /// This phone gives up: the hub forgets the request (at home), and so
  /// does the phone.
  Future<void> cancel(PendingPair pending);

  /// Denied or expired: forgets the request on this phone.
  Future<void> forget();
}

/// Pairs this phone with the hub a [PairLink] names:
///
/// 1. tries every address at once with the pinned certificate
///    (`GET /v1/hub`), the home network preferred over the VPN, and keeps
///    the first that answers;
/// 2. checks it is the hub the link names;
/// 3. `POST /v1/pair` with the code, this phone's name and Ed25519 key;
/// 4. stores the hub (token in the secret store) and makes it active.
///
/// When nothing answers and the link names the hub's key and helper, it
/// pairs through the rendezvous instead ([RemotePairer]).
///
/// [start] also says it can wait for approval (ADR 0107): with a console
/// code on a hub that has an owner, the hub keeps an access request, and
/// the phone keeps it too ([PendingPair], in the secret store) until an
/// owner or admin answers.
class PairingRepository implements PairFlow {
  PairingRepository({
    required DeviceIdentity identity,
    required HubSessions sessions,
    required Clock clock,
    SecretStore? secrets,
    PinnedClientFactory? clientFor,
    TokenClientFactory? tokenClientFor,
    RemotePairer? pairRemotely,
    RemoteAsker? askRemotely,
    RemoteStatus? statusRemotely,
    String Function()? newToken,
  }) : _identity = identity,
       _sessions = sessions,
       _clock = clock,
       _secrets = secrets,
       _pairRemotely = pairRemotely,
       _askRemotely = askRemotely,
       _statusRemotely = statusRemotely,
       _newToken = newToken ?? newDeviceToken,
       _clientFor = clientFor ?? ((a, pin) => HubClient(address: a, pin: pin)),
       _tokenClientFor =
           tokenClientFor ??
           ((a, pin, token) => HubClient(address: a, pin: pin, token: token));

  /// Where the waiting request is kept (the token in it is a secret).
  static const pendingKey = 'pairing.pending';

  final DeviceIdentity _identity;
  final HubSessions _sessions;
  final Clock _clock;
  final SecretStore? _secrets;
  final PinnedClientFactory _clientFor;
  final TokenClientFactory _tokenClientFor;
  final RemotePairer? _pairRemotely;
  final RemoteAsker? _askRemotely;
  final RemoteStatus? _statusRemotely;
  final String Function() _newToken;

  @override
  bool pinnedElsewhere(PairLink link) =>
      _sessions.pinnedElsewhere(link.hubId, link.fingerprint);

  /// The hub at one of the link's addresses: `(address, info)`.
  Future<Result<(HubAddress, HubInfo)>> _find(PairLink link) => probeHub(
    link.allAddresses,
    (a, {token}) => _clientFor(a, link.fingerprint),
    preferred: (a) => !link.vpnAddresses.contains(a),
  );

  /// Pairs at once: the first phone on a hub, an invite, an owner code.
  /// A console code on a hub that has an owner is refused
  /// (`approval_needed`): [start] asks instead.
  Future<Result<PairedHub>> pair(PairLink link) async {
    if (pinnedElsewhere(link)) return const Err(hubPinnedElsewhere);
    final probe = await _find(link);
    final (HubAddress, HubInfo) found;
    final remote = _pairRemotely;
    switch (probe) {
      case Err(:final failure)
          when failure.kind == FailureKind.offline &&
              link.canPairRemotely &&
              remote != null:
        return switch (await remote(link)) {
          Err(:final failure) => Err(failure),
          Ok(:final value) => await _paired(link, value),
        };
      case Err(:final failure):
        return Err(failure);
      case Ok(:final value):
        found = value;
    }
    if (found.$2.id != link.hubId) {
      return const Err(AppFailure(FailureKind.hubMismatch));
    }
    final client = _clientFor(found.$1, link.fingerprint);
    try {
      final r = await client.post(
        '/v1/pair',
        (await _request(link)).toJson(),
        PairResponse.fromJson,
      );
      return switch (r) {
        Err(:final failure) => Err(failure),
        Ok(value: final res) => await _pairedHere(link, found.$1, res),
      };
    } finally {
      client.close();
    }
  }

  @override
  Future<Result<PairStep>> start(PairLink link) async {
    // Before anything reaches the hub.
    if (pinnedElsewhere(link)) return const Err(hubPinnedElsewhere);
    final probe = await _find(link);
    final (HubAddress, HubInfo) found;
    final ask = _askRemotely;
    switch (probe) {
      case Err(:final failure)
          when failure.kind == FailureKind.offline &&
              link.canPairRemotely &&
              ask != null:
        switch (await ask(link)) {
          case Err(:final failure):
            return Err(failure);
          case Ok(value: final RemotePairResult paired):
            return (await _paired(link, paired)).map(PairedNow.new);
          case Ok(value: final RemotePairRequested asked):
            final pending = PendingPair(
              link: link.raw,
              requestId: asked.requested.requestId,
              token: asked.token,
              expiresAt: asked.requested.expiresAt,
              hub: asked.requested.hub,
            );
            return Ok(Waiting(await _keep(pending)));
        }
      case Err(:final failure):
        return Err(failure);
      case Ok(:final value):
        found = value;
    }
    if (found.$2.id != link.hubId) {
      return const Err(AppFailure(FailureKind.hubMismatch));
    }
    final client = _clientFor(found.$1, link.fingerprint);
    final token = _newToken();
    try {
      final request = await _request(link, tokenHash: remoteTokenHash(token));
      final r = await client.post(
        '/v1/pair',
        request.toJson(),
        PairOutcome.fromJson,
      );
      switch (r) {
        case Err(:final failure):
          return Err(failure);
        case Ok(value: final PairResponse res):
          return (await _pairedHere(
            link,
            found.$1,
            res,
          )).map<PairStep>(PairedNow.new);
        case Ok(value: final PairRequested asked):
          if (asked.hub.id != link.hubId) {
            return const Err(AppFailure(FailureKind.hubMismatch));
          }
          final pending = PendingPair(
            link: link.raw,
            requestId: asked.requestId,
            token: token,
            expiresAt: asked.expiresAt,
            hub: asked.hub,
            address: found.$1,
          );
          return Ok(Waiting(await _keep(pending)));
      }
    } finally {
      client.close();
    }
  }

  @override
  Future<PendingPair?> pending() async =>
      PendingPair.decode(await _secrets?.read(pendingKey));

  @override
  Future<Result<PairRequestStatus>> status(
    PendingPair pending, {
    Duration wait = Duration.zero,
  }) async {
    final link = pending.pairLink;
    // At home: the address that answered, else any of the link's.
    var address = pending.address;
    if (address == null) {
      final probe = await _find(link);
      if (probe case Ok(:final value) when value.$2.id == link.hubId) {
        address = value.$1;
      }
    }
    if (address != null) {
      final r = await _statusAt(address, pending, wait);
      if (r case Err(:final failure) when failure.kind == FailureKind.offline) {
        // It moved, or this phone left home: look again.
        if (pending.address != null) {
          return await status(pending.at(null), wait: wait);
        }
      } else {
        return r;
      }
    }
    final remote = _statusRemotely;
    if (link.canPairRemotely && remote != null) return await remote(pending);
    return const Err(AppFailure(FailureKind.offline));
  }

  Future<Result<PairRequestStatus>> _statusAt(
    HubAddress address,
    PendingPair pending,
    Duration wait,
  ) async {
    final client = _tokenClientFor(
      address,
      pending.pairLink.fingerprint,
      pending.token,
    );
    try {
      return await client.get(
        '/v1/pair/requests/${Uri.encodeComponent(pending.requestId)}',
        PairRequestStatus.fromJson,
        query: {if (wait > Duration.zero) 'wait': wait.inSeconds},
        receiveTimeout: wait + const Duration(seconds: 15),
      );
    } finally {
      client.close();
    }
  }

  @override
  Future<Result<PairedHub>> complete(
    PendingPair pending,
    PairRequestStatus status,
  ) async {
    final deviceId = status.deviceId;
    final role = status.role;
    if (status.state != PairRequestState.approved ||
        deviceId == null ||
        role == null) {
      return const Err(AppFailure(FailureKind.unknown, code: 'bad_answer'));
    }
    final hub = pending.pairedAs(
      deviceId: deviceId,
      role: role,
      now: _clock.now(),
    );
    if (!await _sessions.addPaired(hub, pending.token)) {
      await forget();
      return const Err(hubPinnedElsewhere);
    }
    await forget();
    Log.i('pairing', 'approved as ${role.name}');
    return Ok(hub);
  }

  @override
  Future<void> cancel(PendingPair pending) async {
    await forget();
    final address = pending.address;
    // Away from home the hub can't be told: the request expires by itself.
    if (address == null) return;
    final client = _tokenClientFor(
      address,
      pending.pairLink.fingerprint,
      pending.token,
    );
    try {
      await client.send(
        'DELETE',
        '/v1/pair/requests/${Uri.encodeComponent(pending.requestId)}',
      );
    } finally {
      client.close();
    }
  }

  @override
  Future<void> forget() async => await _secrets?.delete(pendingKey);

  Future<PendingPair> _keep(PendingPair pending) async {
    await _secrets?.write(pendingKey, pending.encode());
    return pending;
  }

  Future<PairRequest> _request(PairLink link, {String? tokenHash}) async =>
      PairRequest(
        code: link.code,
        deviceName: await _identity.name(),
        platform: _identity.platform,
        publicKey: await _identity.publicKey(),
        requests: tokenHash == null ? null : 1,
        tokenHash: tokenHash,
      );

  Future<Result<PairedHub>> _pairedHere(
    PairLink link,
    HubAddress address,
    PairResponse res,
  ) => _add(
    link,
    hub: res.hub,
    deviceId: res.deviceId,
    role: res.role,
    token: res.token,
    address: address,
  );

  Future<Result<PairedHub>> _paired(PairLink link, RemotePairResult res) =>
      _add(
        link,
        hub: res.hub,
        deviceId: res.deviceId,
        role: res.role,
        token: res.token,
      );

  /// Saves the pairing; refused when the hub's id is pinned elsewhere here
  /// (paired meanwhile, as [start] checked first).
  Future<Result<PairedHub>> _add(
    PairLink link, {
    required HubInfo hub,
    required String deviceId,
    required HubRole role,
    required String token,
    HubAddress? address,
  }) async {
    final paired = PairedHub(
      id: hub.id,
      name: hub.name,
      addresses: link.addresses,
      vpnAddresses: link.vpnAddresses,
      fingerprint: link.fingerprint,
      publicKey: hub.publicKey,
      deviceId: deviceId,
      role: role,
      pairedAt: _clock.now(),
      lastAddress: address,
    ).withReach(hub);
    if (!await _sessions.addPaired(paired, token)) {
      return const Err(hubPinnedElsewhere);
    }
    return Ok(paired);
  }
}
