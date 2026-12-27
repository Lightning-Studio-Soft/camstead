import 'package:camstead/core/api/dto/json.dart';
import 'package:equatable/equatable.dart';

/// Camstead cloud's homes API (contracts/homes.md §1–§6): hub links,
/// rejoining, camera claims, join requests, backups, settings sync and
/// alert history. Every type round-trips its fixture in
/// contracts/fixtures/homes/ (test/contracts/homes_fixtures_test.dart).
/// Some are only sent by hubs; the app models them to check the contract.

/// `POST /v1/homes/link-tickets` → a single-use ticket the hub links with.
class LinkTicket extends Equatable {
  const LinkTicket({required this.ticket, required this.expiresAt});

  factory LinkTicket.fromJson(Json j) => LinkTicket(
    ticket: j['ticket'] as String,
    expiresAt: parseTime(j['expiresAt']),
  );

  final String ticket;
  final DateTime expiresAt;

  Json toJson() => {'ticket': ticket, 'expiresAt': formatTime(expiresAt)};

  @override
  String toString() => 'LinkTicket(<redacted>, $expiresAt)';

  @override
  List<Object?> get props => [ticket, expiresAt];
}

/// Hub → cloud `POST /v1/homes/link`.
class LinkRequest extends Equatable {
  const LinkRequest({
    required this.ticket,
    required this.publicKey,
    required this.name,
    required this.certFingerprint,
    required this.lanAddresses,
  });

  factory LinkRequest.fromJson(Json j) => LinkRequest(
    ticket: j['ticket'] as String,
    publicKey: j['publicKey'] as String,
    name: j['name'] as String,
    certFingerprint: j['certFingerprint'] as String,
    lanAddresses: asStrings(j['lanAddresses']),
  );

  final String ticket;
  final String publicKey;
  final String name;
  final String certFingerprint;
  final List<String> lanAddresses;

  Json toJson() => {
    'ticket': ticket,
    'publicKey': publicKey,
    'name': name,
    'certFingerprint': certFingerprint,
    'lanAddresses': lanAddresses,
  };

  @override
  List<Object?> get props => [
    ticket,
    publicKey,
    name,
    certFingerprint,
    lanAddresses,
  ];
}

/// Hub → cloud `PUT /v1/homes/link`.
class LinkUpdate extends Equatable {
  const LinkUpdate({
    required this.name,
    required this.certFingerprint,
    required this.lanAddresses,
    this.members,
  });

  factory LinkUpdate.fromJson(Json j) => LinkUpdate(
    name: j['name'] as String,
    certFingerprint: j['certFingerprint'] as String,
    lanAddresses: asStrings(j['lanAddresses']),
    members: j['members'] == null ? null : asStrings(j['members']),
  );

  final String name;
  final String certFingerprint;
  final List<String> lanAddresses;

  /// The accounts the hub knows (§1a): the cloud forgets any other. Null
  /// from an older hub.
  final List<String>? members;

  Json toJson() => {
    'name': name,
    'certFingerprint': certFingerprint,
    'lanAddresses': lanAddresses,
    'members': ?members,
  };

  @override
  List<Object?> get props => [name, certFingerprint, lanAddresses, members];
}

/// `POST /v1/homes/member-tickets` (ADR 0126): a ticket only [hubId] can
/// use, saying whose phone hands it over.
class MemberTicketRequest extends Equatable {
  const MemberTicketRequest({required this.hubId});

  factory MemberTicketRequest.fromJson(Json j) =>
      MemberTicketRequest(hubId: j['hubId'] as String);

  final String hubId;

  Json toJson() => {'hubId': hubId};

  @override
  List<Object?> get props => [hubId];
}

/// Hub → cloud `POST /v1/homes/members`.
class HomeMemberRequest extends Equatable {
  const HomeMemberRequest({required this.ticket});

  factory HomeMemberRequest.fromJson(Json j) =>
      HomeMemberRequest(ticket: j['ticket'] as String);

  final String ticket;

  Json toJson() => {'ticket': ticket};

  @override
  String toString() => 'HomeMemberRequest(<redacted>)';

  @override
  List<Object?> get props => [ticket];
}

/// The account that became a member of the hub.
class HomeMember extends Equatable {
  const HomeMember({required this.accountId});

  factory HomeMember.fromJson(Json j) =>
      HomeMember(accountId: j['accountId'] as String);

  final String accountId;

  Json toJson() => {'accountId': accountId};

  @override
  List<Object?> get props => [accountId];
}

/// One of the account service's public keys (a JWK).
class CloudJwk extends Equatable {
  const CloudJwk({
    required this.kid,
    required this.x,
    this.kty = 'OKP',
    this.crv = 'Ed25519',
    this.alg = 'EdDSA',
    this.use = 'sig',
  });

  factory CloudJwk.fromJson(Json j) => CloudJwk(
    kty: j['kty'] as String,
    crv: j['crv'] as String,
    alg: j['alg'] as String,
    use: j['use'] as String,
    kid: j['kid'] as String,
    x: j['x'] as String,
  );

  final String kty;
  final String crv;
  final String alg;
  final String use;
  final String kid;
  final String x;

  Json toJson() => {
    'kty': kty,
    'crv': crv,
    'alg': alg,
    'use': use,
    'kid': kid,
    'x': x,
  };

  @override
  List<Object?> get props => [kty, crv, alg, use, kid, x];
}

/// Cloud → hub: the account and the keys the hub pins.
class LinkResponse extends Equatable {
  const LinkResponse({
    required this.accountId,
    required this.email,
    required this.issuer,
    required this.keys,
    required this.linkedAt,
  });

  factory LinkResponse.fromJson(Json j) => LinkResponse(
    accountId: j['accountId'] as String,
    email: j['email'] as String?,
    issuer: j['issuer'] as String,
    keys: asJsonList(asJson(j['keys'])['keys']).map(CloudJwk.fromJson).toList(),
    linkedAt: parseTime(j['linkedAt']),
  );

  final String accountId;
  final String? email;
  final String issuer;
  final List<CloudJwk> keys;
  final DateTime linkedAt;

  Json toJson() => {
    'accountId': accountId,
    'email': email,
    'issuer': issuer,
    'keys': {
      'keys': [for (final k in keys) k.toJson()],
    },
    'linkedAt': formatTime(linkedAt),
  };

  @override
  List<Object?> get props => [accountId, email, issuer, keys, linkedAt];
}

/// A hub linked to the signed-in account (`GET /v1/me/homes`).
class Home extends Equatable {
  const Home({
    required this.hubId,
    required this.name,
    required this.publicKey,
    required this.certFingerprint,
    required this.lanAddresses,
    required this.linkedAt,
    required this.updatedAt,
    this.owner = true,
  });

  factory Home.fromJson(Json j) => Home(
    hubId: j['hubId'] as String,
    name: j['name'] as String,
    publicKey: j['publicKey'] as String,
    certFingerprint: j['certFingerprint'] as String,
    lanAddresses: asStrings(j['lanAddresses']),
    linkedAt: parseTime(j['linkedAt']),
    updatedAt: parseTime(j['updatedAt']),
    // Left out by an older cloud, which lists the owner's only.
    owner: j['owner'] != false,
  );

  final String hubId;
  final String name;

  /// The hub's Ed25519 identity key.
  final String publicKey;

  /// The certificate to pin when probing [lanAddresses].
  final String certFingerprint;

  /// `host:port` on the home network.
  final List<String> lanAddresses;
  final DateTime linkedAt;
  final DateTime updatedAt;

  /// Linked to this account. False: someone else's home this account is a
  /// member of (ADR 0126).
  final bool owner;

  Json toJson() => {
    'hubId': hubId,
    'name': name,
    'publicKey': publicKey,
    'certFingerprint': certFingerprint,
    'lanAddresses': lanAddresses,
    'linkedAt': formatTime(linkedAt),
    'updatedAt': formatTime(updatedAt),
    'owner': owner,
  };

  @override
  List<Object?> get props => [
    hubId,
    name,
    publicKey,
    certFingerprint,
    lanAddresses,
    linkedAt,
    updatedAt,
    owner,
  ];
}

class HomeList extends Equatable {
  const HomeList(this.homes);

  factory HomeList.fromJson(Json j) =>
      HomeList(asJsonList(j['homes']).map(Home.fromJson).toList());

  final List<Home> homes;

  Json toJson() => {
    'homes': [for (final h in homes) h.toJson()],
  };

  @override
  List<Object?> get props => [homes];
}

/// `POST /v1/me/homes/{hubId}/rejoin` with this phone's new pairing key.
class RejoinTokenRequest extends Equatable {
  const RejoinTokenRequest({required this.publicKey});

  factory RejoinTokenRequest.fromJson(Json j) =>
      RejoinTokenRequest(publicKey: j['publicKey'] as String);

  final String publicKey;

  Json toJson() => {'publicKey': publicKey};

  @override
  List<Object?> get props => [publicKey];
}

/// A short-lived token the hub accepts from its home network (§2).
class RejoinToken extends Equatable {
  const RejoinToken({required this.token, required this.expiresAt});

  factory RejoinToken.fromJson(Json j) => RejoinToken(
    token: j['token'] as String,
    expiresAt: parseTime(j['expiresAt']),
  );

  final String token;
  final DateTime expiresAt;

  Json toJson() => {'token': token, 'expiresAt': formatTime(expiresAt)};

  @override
  String toString() => 'RejoinToken(<redacted>, $expiresAt)';

  @override
  List<Object?> get props => [token, expiresAt];
}

/// Hub → cloud `POST /v1/homes/claims`.
class ClaimRequest extends Equatable {
  const ClaimRequest({
    required this.camera,
    required this.cameraName,
    this.reset = false,
  });

  factory ClaimRequest.fromJson(Json j) => ClaimRequest(
    camera: j['camera'] as String,
    cameraName: j['cameraName'] as String,
    reset: j['reset'] == true,
  );

  /// The camera's salted hash (never its serial).
  final String camera;
  final String cameraName;
  final bool reset;

  Json toJson() => {'camera': camera, 'cameraName': cameraName, 'reset': reset};

  @override
  List<Object?> get props => [camera, cameraName, reset];
}

/// `claimed` | `unclaimed` | `elsewhere` | `takenOver`.
enum ClaimOutcome {
  claimed,
  unclaimed,
  elsewhere,
  takenOver;

  static ClaimOutcome fromWire(Object? v) =>
      values.firstWhere((s) => s.name == v, orElse: () => unclaimed);
}

class ClaimResult extends Equatable {
  const ClaimResult({required this.state, this.ask});

  factory ClaimResult.fromJson(Json j) => ClaimResult(
    state: ClaimOutcome.fromWire(j['state']),
    ask: j['ask'] as String?,
  );

  final ClaimOutcome state;

  /// With [ClaimOutcome.elsewhere]: the ticket to ask to join with.
  final String? ask;

  Json toJson() => {'state': state.name, 'ask': ?ask};

  @override
  List<Object?> get props => [state, ask];
}

/// `POST /v1/me/join-requests`: about a camera another home claims, or
/// ([JoinRequestCreate.home]) a whole home.
class JoinRequestCreate extends Equatable {
  const JoinRequestCreate({
    required String this.ask,
    required this.publicKey,
    required this.deviceName,
  }) : hubId = null;

  /// §2a: the home whose hub is [hubId].
  const JoinRequestCreate.home({
    required String this.hubId,
    required this.publicKey,
    required this.deviceName,
  }) : ask = null;

  factory JoinRequestCreate.fromJson(Json j) => switch (j['hubId']) {
    final String hubId => JoinRequestCreate.home(
      hubId: hubId,
      publicKey: j['publicKey'] as String,
      deviceName: j['deviceName'] as String,
    ),
    _ => JoinRequestCreate(
      ask: j['ask'] as String,
      publicKey: j['publicKey'] as String,
      deviceName: j['deviceName'] as String,
    ),
  };

  /// From the hub's `409 claimed`.
  final String? ask;
  final String? hubId;

  /// This phone's X25519 push key: the invite is sealed to it.
  final String publicKey;
  final String deviceName;

  Json toJson() => {
    'ask': ?ask,
    'hubId': ?hubId,
    'publicKey': publicKey,
    'deviceName': deviceName,
  };

  @override
  List<Object?> get props => [ask, hubId, publicKey, deviceName];
}

/// `pending` | `approved` | `denied` | `expired`.
enum JoinState {
  pending,
  approved,
  denied,
  expired;

  static JoinState fromWire(Object? v) =>
      values.firstWhere((s) => s.name == v, orElse: () => expired);
}

/// Someone asked to join one of this account's homes.
class IncomingJoinRequest extends Equatable {
  const IncomingJoinRequest({
    required this.id,
    required this.state,
    required this.hubId,
    required this.cameraName,
    required this.from,
    required this.deviceName,
    required this.createdAt,
    required this.expiresAt,
    this.home = false,
    this.publicKey,
  });

  factory IncomingJoinRequest.fromJson(Json j) => IncomingJoinRequest(
    id: j['id'] as String,
    state: JoinState.fromWire(j['state']),
    hubId: j['hubId'] as String,
    cameraName: j['cameraName'] as String,
    from: j['from'] as String,
    deviceName: j['deviceName'] as String,
    createdAt: parseTime(j['createdAt']),
    expiresAt: parseTime(j['expiresAt']),
    home: j['home'] == true,
    publicKey: j['publicKey'] as String?,
  );

  final String id;
  final JoinState state;

  /// The owner's hub with the camera.
  final String hubId;

  /// With [home], the home's name.
  final String cameraName;

  /// The asker's masked email.
  final String from;
  final String deviceName;
  final DateTime createdAt;
  final DateTime expiresAt;

  /// They ask to join the whole home (§2a): this app answers with an invite
  /// from the hub, sealed to [publicKey].
  final bool home;
  final String? publicKey;

  IncomingJoinRequest withState(JoinState next) => IncomingJoinRequest(
    id: id,
    state: next,
    hubId: hubId,
    cameraName: cameraName,
    from: from,
    deviceName: deviceName,
    createdAt: createdAt,
    expiresAt: expiresAt,
    home: home,
    publicKey: publicKey,
  );

  Json toJson() => {
    'id': id,
    'state': state.name,
    'hubId': hubId,
    'cameraName': cameraName,
    'from': from,
    'deviceName': deviceName,
    if (home) 'home': true,
    'publicKey': ?publicKey,
    'createdAt': formatTime(createdAt),
    'expiresAt': formatTime(expiresAt),
  };

  @override
  List<Object?> get props => [
    id,
    state,
    hubId,
    cameraName,
    from,
    deviceName,
    createdAt,
    expiresAt,
    home,
    publicKey,
  ];
}

/// This account asked to join another home.
class OutgoingJoinRequest extends Equatable {
  const OutgoingJoinRequest({
    required this.id,
    required this.state,
    required this.cameraName,
    required this.createdAt,
    required this.expiresAt,
    this.home = false,
    this.invite,
  });

  factory OutgoingJoinRequest.fromJson(Json j) => OutgoingJoinRequest(
    id: j['id'] as String,
    state: JoinState.fromWire(j['state']),
    cameraName: j['cameraName'] as String,
    createdAt: parseTime(j['createdAt']),
    expiresAt: parseTime(j['expiresAt']),
    home: j['home'] == true,
    invite: j['invite'] as String?,
  );

  final String id;
  final JoinState state;

  /// With [home], the home's name.
  final String cameraName;
  final DateTime createdAt;
  final DateTime expiresAt;

  /// The whole home, not one camera (§2a).
  final bool home;

  /// Once approved: the `camstead://pair` invite, sealed to this phone's
  /// push key (`info = camstead-join:<id>`).
  final String? invite;

  Json toJson() => {
    'id': id,
    'state': state.name,
    'cameraName': cameraName,
    if (home) 'home': true,
    'createdAt': formatTime(createdAt),
    'expiresAt': formatTime(expiresAt),
    'invite': invite,
  };

  @override
  String toString() => 'OutgoingJoinRequest($id, ${state.name})';

  @override
  List<Object?> get props => [
    id,
    state,
    cameraName,
    createdAt,
    expiresAt,
    home,
    invite,
  ];
}

/// `GET /v1/me/join-requests`.
class JoinRequests extends Equatable {
  const JoinRequests({this.incoming = const [], this.outgoing = const []});

  factory JoinRequests.fromJson(Json j) => JoinRequests(
    incoming: asJsonList(j['incoming'])
        .map(IncomingJoinRequest.fromJson)
        .toList(),
    outgoing: asJsonList(j['outgoing'])
        .map(OutgoingJoinRequest.fromJson)
        .toList(),
  );

  final List<IncomingJoinRequest> incoming;
  final List<OutgoingJoinRequest> outgoing;

  /// Requests waiting for this account's answer.
  int get pendingIncoming =>
      incoming.where((r) => r.state == JoinState.pending).length;

  Json toJson() => {
    'incoming': [for (final r in incoming) r.toJson()],
    'outgoing': [for (final r in outgoing) r.toJson()],
  };

  @override
  List<Object?> get props => [incoming, outgoing];
}

/// What the owner's hub reads before approving (`GET
/// /v1/homes/join-requests/{id}`, hub-signed).
class HubJoinRequest extends Equatable {
  const HubJoinRequest({
    required this.id,
    required this.camera,
    required this.publicKey,
    required this.deviceName,
    required this.state,
  });

  factory HubJoinRequest.fromJson(Json j) => HubJoinRequest(
    id: j['id'] as String,
    camera: j['camera'] as String,
    publicKey: j['publicKey'] as String,
    deviceName: j['deviceName'] as String,
    state: JoinState.fromWire(j['state']),
  );

  final String id;
  final String camera;
  final String publicKey;
  final String deviceName;
  final JoinState state;

  Json toJson() => {
    'id': id,
    'camera': camera,
    'publicKey': publicKey,
    'deviceName': deviceName,
    'state': state.name,
  };

  @override
  List<Object?> get props => [id, camera, publicKey, deviceName, state];
}

/// Hub → cloud: the sealed invite for an approved request.
class JoinInviteUpload extends Equatable {
  const JoinInviteUpload({required this.invite});

  factory JoinInviteUpload.fromJson(Json j) =>
      JoinInviteUpload(invite: j['invite'] as String);

  final String invite;

  Json toJson() => {'invite': invite};

  @override
  List<Object?> get props => [invite];
}

/// Hub → cloud `PUT /v1/homes/backup`.
class BackupUpload extends Equatable {
  const BackupUpload({
    required this.keyId,
    required this.hubName,
    required this.cameras,
    required this.sealed,
  });

  factory BackupUpload.fromJson(Json j) => BackupUpload(
    keyId: j['keyId'] as String,
    hubName: j['hubName'] as String,
    cameras: asInt(j['cameras']),
    sealed: j['sealed'] as String,
  );

  final String keyId;
  final String hubName;
  final int cameras;
  final String sealed;

  Json toJson() => {
    'keyId': keyId,
    'hubName': hubName,
    'cameras': cameras,
    'sealed': sealed,
  };

  @override
  List<Object?> get props => [keyId, hubName, cameras, sealed];
}

/// One hub's backup, as the account lists it (and with [sealed] when
/// fetched: `GET /v1/me/backups/{hubId}`).
class BackupMeta extends Equatable {
  const BackupMeta({
    required this.hubId,
    required this.hubName,
    required this.keyId,
    required this.cameras,
    required this.bytes,
    required this.uploadedAt,
    this.restorableUntil,
    this.sealed,
  });

  factory BackupMeta.fromJson(Json j) => BackupMeta(
    hubId: j['hubId'] as String,
    hubName: j['hubName'] as String,
    keyId: j['keyId'] as String,
    cameras: asInt(j['cameras']),
    bytes: asInt(j['bytes']),
    uploadedAt: parseTime(j['uploadedAt']),
    restorableUntil: parseTimeOrNull(j['restorableUntil']),
    sealed: j['sealed'] as String?,
  );

  final String hubId;
  final String hubName;

  /// Which recovery code it opens with (§4).
  final String keyId;
  final int cameras;
  final int bytes;
  final DateTime uploadedAt;

  /// Null while the plan lasts; after it ends, 90 days.
  final DateTime? restorableUntil;

  /// Only from `GET /v1/me/backups/{hubId}`.
  final String? sealed;

  Json toJson() => {
    'hubId': hubId,
    'hubName': hubName,
    'keyId': keyId,
    'cameras': cameras,
    'bytes': bytes,
    'uploadedAt': formatTime(uploadedAt),
    'restorableUntil': formatTimeOrNull(restorableUntil),
    'sealed': ?sealed,
  };

  @override
  String toString() => 'BackupMeta($hubId, $hubName, $uploadedAt)';

  @override
  List<Object?> get props => [
    hubId,
    hubName,
    keyId,
    cameras,
    bytes,
    uploadedAt,
    restorableUntil,
    sealed,
  ];
}

class BackupList extends Equatable {
  const BackupList(this.backups);

  factory BackupList.fromJson(Json j) =>
      BackupList(asJsonList(j['backups']).map(BackupMeta.fromJson).toList());

  final List<BackupMeta> backups;

  Json toJson() => {
    'backups': [for (final b in backups) b.toJson()],
  };

  @override
  List<Object?> get props => [backups];
}

/// `GET /v1/me/settings`: the app's own settings, shared by the account's
/// phones (§5).
class SyncedSettings extends Equatable {
  const SyncedSettings({this.settings, this.revision = 0, this.updatedAt});

  factory SyncedSettings.fromJson(Json j) => SyncedSettings(
    settings: j['settings'] == null ? null : asJson(j['settings']),
    revision: asInt(j['revision']),
    updatedAt: parseTimeOrNull(j['updatedAt']),
  );

  final Json? settings;
  final int revision;
  final DateTime? updatedAt;

  Json toJson() => {
    'settings': settings,
    'revision': revision,
    'updatedAt': formatTimeOrNull(updatedAt),
  };

  @override
  List<Object?> get props => [settings, revision, updatedAt];
}

/// `PUT /v1/me/settings`: [revision] is the one last read (0 the first
/// time).
class SettingsPut extends Equatable {
  const SettingsPut({required this.settings, required this.revision});

  factory SettingsPut.fromJson(Json j) => SettingsPut(
    settings: asJson(j['settings']),
    revision: asInt(j['revision']),
  );

  final Json settings;
  final int revision;

  Json toJson() => {'settings': settings, 'revision': revision};

  @override
  List<Object?> get props => [settings, revision];
}

/// One sealed alert in the cloud's history (§6).
class HistoryEntry extends Equatable {
  const HistoryEntry({
    required this.id,
    required this.at,
    required this.sealed,
  });

  factory HistoryEntry.fromJson(Json j) => HistoryEntry(
    id: j['id'] as String,
    at: parseTime(j['at']),
    sealed: j['sealed'] as String,
  );

  /// The event's id.
  final String id;
  final DateTime at;
  final String sealed;

  Json toJson() => {'id': id, 'at': formatTime(at), 'sealed': sealed};

  @override
  List<Object?> get props => [id, at, sealed];
}

/// Hub → cloud `POST /v1/homes/history`.
class HistoryUpload extends Equatable {
  const HistoryUpload({required this.stream, required this.entries});

  factory HistoryUpload.fromJson(Json j) => HistoryUpload(
    stream: j['stream'] as String,
    entries: asJsonList(j['entries']).map(HistoryEntry.fromJson).toList(),
  );

  final String stream;
  final List<HistoryEntry> entries;

  Json toJson() => {
    'stream': stream,
    'entries': [for (final e in entries) e.toJson()],
  };

  @override
  List<Object?> get props => [stream, entries];
}

/// Cloud → hub, the `200` of `POST /v1/homes/history`: how many days the
/// owner's plan keeps alerts (1 free, 30 with Plus; ADR 0016 amendment
/// 2026-12-04). The hub passes it on in `GET /v1/hub/history`.
class HistoryUploaded extends Equatable {
  const HistoryUploaded({required this.days});

  factory HistoryUploaded.fromJson(Json j) =>
      HistoryUploaded(days: (j['days'] as num).toInt());

  final int days;

  Json toJson() => {'days': days};

  @override
  List<Object?> get props => [days];
}

/// `GET /v1/history/{stream}`: newest first.
class HistoryPage extends Equatable {
  const HistoryPage({required this.entries, this.nextBefore});

  factory HistoryPage.fromJson(Json j) => HistoryPage(
    entries: asJsonList(j['entries']).map(HistoryEntry.fromJson).toList(),
    nextBefore: j['nextBefore'] as String?,
  );

  final List<HistoryEntry> entries;

  /// Pass as `before` for the next page; null at the end.
  final String? nextBefore;

  Json toJson() => {
    'entries': [for (final e in entries) e.toJson()],
    'nextBefore': nextBefore,
  };

  @override
  List<Object?> get props => [entries, nextBefore];
}
