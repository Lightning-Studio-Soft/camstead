import 'dart:convert';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/hub/hub_address.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:equatable/equatable.dart';

/// An access request this phone made and waits on (ADR 0107): the hub's
/// link, the request, and the token the phone made, which is its device
/// token once an owner or admin approves. Kept whole in the SecretStore
/// (the token is a secret) and picked up again at launch.
class PendingPair extends Equatable {
  const PendingPair({
    required this.link,
    required this.requestId,
    required this.token,
    required this.expiresAt,
    required this.hub,
    this.address,
  });

  factory PendingPair.fromJson(Json j) => PendingPair(
    link: j['link'] as String,
    requestId: j['requestId'] as String,
    token: j['token'] as String,
    expiresAt: parseTime(j['expiresAt']),
    hub: HubInfo.fromJson(asJson(j['hub'])),
    address: HubAddress.tryParse(j['address'] as String? ?? ''),
  );

  static PendingPair? decode(String? raw) {
    if (raw == null || raw.isEmpty) return null;
    try {
      return PendingPair.fromJson(asJson(jsonDecode(raw)));
    } on Object {
      return null;
    }
  }

  /// The `camstead://pair` link the request started from.
  final String link;
  final String requestId;

  /// This phone's own token (never sent; the hub has its hash).
  final String token;

  /// The hub stops waiting then (24 h).
  final DateTime expiresAt;

  /// The hub as it answered.
  final HubInfo hub;

  /// The address that answered, or null when asked away from home.
  final HubAddress? address;

  PairLink get pairLink => PairLink.parse(link);

  bool get away => address == null;

  /// The hub this phone pairs with once approved as [role].
  PairedHub pairedAs({
    required String deviceId,
    required HubRole role,
    required DateTime now,
  }) {
    final l = pairLink;
    return PairedHub(
      id: hub.id,
      name: hub.name,
      addresses: l.addresses,
      vpnAddresses: l.vpnAddresses,
      fingerprint: l.fingerprint,
      publicKey: hub.publicKey,
      deviceId: deviceId,
      role: role,
      pairedAt: now,
      lastAddress: address,
    ).withReach(hub);
  }

  PendingPair at(HubAddress? address) => PendingPair(
    link: link,
    requestId: requestId,
    token: token,
    expiresAt: expiresAt,
    hub: hub,
    address: address,
  );

  Json toJson() => {
    'link': link,
    'requestId': requestId,
    'token': token,
    'expiresAt': formatTime(expiresAt),
    'hub': hub.toJson(),
    if (address != null) 'address': address.toString(),
  };

  String encode() => jsonEncode(toJson());

  @override
  List<Object?> get props => [link, requestId, token, expiresAt, hub, address];

  /// Never the token.
  @override
  String toString() => 'PendingPair($requestId, ${hub.name})';
}
