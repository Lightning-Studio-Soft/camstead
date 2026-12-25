import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:equatable/equatable.dart';

/// The hub's side of phase 4a (contracts/homes.md §7): its link to the
/// owner's account, rejoining, join approvals, backups and alert history.
/// Every type round-trips its fixture in contracts/fixtures/hub/.

/// `GET /v1/hub/account`: whether the hub is linked to its owner's account.
class AccountLink extends Equatable {
  const AccountLink({
    required this.linked,
    this.email,
    this.linkedAt,
    this.available = true,
  });

  factory AccountLink.fromJson(Json j) => AccountLink(
    linked: j['linked'] == true,
    email: j['email'] as String?,
    linkedAt: parseTimeOrNull(j['linkedAt']),
    available: j['available'] != false,
  );

  final bool linked;

  /// The account's masked email (`s***@example.com`).
  final String? email;
  final DateTime? linkedAt;

  /// False with `--no-cloud`: the hub can't reach Camstead cloud.
  final bool available;

  Json toJson() => {
    'linked': linked,
    'email': email,
    'linkedAt': formatTimeOrNull(linkedAt),
    'available': available,
  };

  @override
  List<Object?> get props => [linked, email, linkedAt, available];
}

/// `PUT /v1/hub/account` and `PUT /v1/me/account`: a ticket from the cloud.
class LinkAccountRequest extends Equatable {
  const LinkAccountRequest({required this.ticket});

  factory LinkAccountRequest.fromJson(Json j) =>
      LinkAccountRequest(ticket: j['ticket'] as String);

  final String ticket;

  Json toJson() => {'ticket': ticket};

  @override
  String toString() => 'LinkAccountRequest(<redacted>)';

  @override
  List<Object?> get props => [ticket];
}

/// `GET /v1/me/account` (contracts/homes.md §1a, ADR 0126): whose phone
/// this is, so the person can come back on a new one.
class MyAccount extends Equatable {
  const MyAccount({required this.linked, this.accountId});

  factory MyAccount.fromJson(Json j) => MyAccount(
    linked: j['linked'] == true,
    accountId: j['accountId'] as String?,
  );

  /// The hub has an owner account; without one it takes nobody's.
  final bool linked;

  /// The account this phone gave the hub.
  final String? accountId;

  Json toJson() => {'linked': linked, 'accountId': ?accountId};

  @override
  List<Object?> get props => [linked, accountId];
}

/// `POST /v1/rejoin` (no auth, from the home network).
class RejoinRequest extends Equatable {
  const RejoinRequest({
    required this.token,
    required this.deviceName,
    required this.platform,
    required this.publicKey,
  });

  factory RejoinRequest.fromJson(Json j) => RejoinRequest(
    token: j['token'] as String,
    deviceName: j['deviceName'] as String,
    platform: j['platform'] as String,
    publicKey: j['publicKey'] as String,
  );

  /// The cloud's short-lived rejoin token (homes.md §2).
  final String token;
  final String deviceName;
  final String platform;

  /// This phone's Ed25519 pairing key (the token's `dpk`).
  final String publicKey;

  Json toJson() => {
    'token': token,
    'deviceName': deviceName,
    'platform': platform,
    'publicKey': publicKey,
  };

  @override
  String toString() => 'RejoinRequest($deviceName, $platform, <redacted>)';

  @override
  List<Object?> get props => [token, deviceName, platform, publicKey];
}

/// `POST /v1/join-requests/{id}/approve`: the role the asker gets.
class JoinApproval extends Equatable {
  const JoinApproval({this.role = HubRole.viewer});

  factory JoinApproval.fromJson(Json j) =>
      JoinApproval(role: HubRole.fromWire(j['role']));

  /// [HubRole.viewer] or [HubRole.member].
  final HubRole role;

  Json toJson() => {'role': role.name};

  @override
  List<Object?> get props => [role];
}

/// Why the last backup didn't go up (`BackupSettings.lastError`).
abstract final class BackupError {
  static const planRequired = 'plan_required';
  static const notLinked = 'not_linked';
  static const tooLarge = 'too_large';
  static const cloudUnreachable = 'cloud_unreachable';
}

/// `GET /v1/hub/backup`.
class BackupSettings extends Equatable {
  const BackupSettings({
    required this.enabled,
    this.keyId,
    this.lastAt,
    this.lastError,
    this.available = true,
  });

  factory BackupSettings.fromJson(Json j) => BackupSettings(
    enabled: j['enabled'] == true,
    keyId: j['keyId'] as String?,
    lastAt: parseTimeOrNull(j['lastAt']),
    lastError: j['lastError'] as String?,
    available: j['available'] != false,
  );

  final bool enabled;

  /// Which recovery code the hub's key comes from (homes.md §4).
  final String? keyId;
  final DateTime? lastAt;

  /// [BackupError]: `plan_required`, `not_linked`, `too_large`,
  /// `cloud_unreachable`; null after a good upload.
  final String? lastError;
  final bool available;

  Json toJson() => {
    'enabled': enabled,
    'keyId': keyId,
    'lastAt': formatTimeOrNull(lastAt),
    'lastError': lastError,
    'available': available,
  };

  @override
  List<Object?> get props => [enabled, keyId, lastAt, lastError, available];
}

/// `PUT /v1/hub/backup`. [key] (base64url, 32 bytes) turns it on the first
/// time; never logged.
class BackupRequest extends Equatable {
  const BackupRequest({required this.enabled, this.key});

  factory BackupRequest.fromJson(Json j) =>
      BackupRequest(enabled: j['enabled'] == true, key: j['key'] as String?);

  final bool enabled;
  final String? key;

  Json toJson() => {'enabled': enabled, 'key': ?key};

  @override
  String toString() => 'BackupRequest($enabled, key: ${key != null})';

  @override
  List<Object?> get props => [enabled, key];
}

/// `POST /v1/hub/restore`: a sealed backup and its key, onto a fresh hub.
class RestoreRequest extends Equatable {
  const RestoreRequest({
    required this.hubId,
    required this.sealed,
    required this.key,
  });

  factory RestoreRequest.fromJson(Json j) => RestoreRequest(
    hubId: j['hubId'] as String,
    sealed: j['sealed'] as String,
    key: j['key'] as String,
  );

  /// The backed-up hub's id (the key and the seal are bound to it).
  final String hubId;
  final String sealed;
  final String key;

  Json toJson() => {'hubId': hubId, 'sealed': sealed, 'key': key};

  @override
  String toString() => 'RestoreRequest($hubId, <redacted>)';

  @override
  List<Object?> get props => [hubId, sealed, key];
}

/// The calling phone's pairing with the restored hub, which restarts with
/// the old identity.
class RestoreResponse extends Equatable {
  const RestoreResponse({
    required this.deviceId,
    required this.token,
    required this.role,
    required this.hub,
    required this.certFingerprint,
  });

  factory RestoreResponse.fromJson(Json j) => RestoreResponse(
    deviceId: j['deviceId'] as String,
    token: j['token'] as String,
    role: HubRole.fromWire(j['role']),
    hub: HubInfo.fromJson(asJson(j['hub'])),
    certFingerprint: j['certFingerprint'] as String,
  );

  final String deviceId;
  final String token;
  final HubRole role;

  /// The restored hub: the old id, name and key, this hub's addresses.
  final HubInfo hub;

  /// The restored certificate's fingerprint: the new pin.
  final String certFingerprint;

  Json toJson() => {
    'deviceId': deviceId,
    'token': token,
    'role': role.name,
    'hub': hub.toJson(),
    'certFingerprint': certFingerprint,
  };

  @override
  String toString() => 'RestoreResponse(${hub.id}, $deviceId, <redacted>)';

  @override
  List<Object?> get props => [deviceId, token, role, hub, certFingerprint];
}

/// `GET /v1/hub/history` (owners and admins): the key the hub seals alert
/// history with, and where the cloud keeps it (homes.md §6).
class HistoryAccess extends Equatable {
  const HistoryAccess({
    required this.key,
    required this.stream,
    this.days = 30,
    this.enabled = false,
  });

  factory HistoryAccess.fromJson(Json j) => HistoryAccess(
    key: j['key'] as String,
    stream: j['stream'] as String,
    days: asInt(j['days'], 30),
    enabled: j['enabled'] == true,
  );

  /// `H`, base64url (32 bytes). A secret: kept in the phone's secret store.
  final String key;
  final String stream;
  final int days;

  /// The hub is linked and uploads.
  final bool enabled;

  Json toJson() => {
    'key': key,
    'stream': stream,
    'days': days,
    'enabled': enabled,
  };

  @override
  String toString() => 'HistoryAccess($stream, $days, $enabled)';

  @override
  List<Object?> get props => [key, stream, days, enabled];
}
