import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_address.dart';
import 'package:equatable/equatable.dart';

/// A hub this phone paired with. The device token is not here: it lives in
/// the secret store (`HubStore.tokenKey`).
class PairedHub extends Equatable {
  const PairedHub({
    required this.id,
    required this.name,
    required this.addresses,
    required this.fingerprint,
    required this.publicKey,
    required this.deviceId,
    required this.role,
    required this.pairedAt,
    this.vpnAddresses = const [],
    this.helperUrl,
    this.lastAddress,
  });

  /// Keep at most this many addresses of each kind (newest first).
  static const maxAddresses = 6;

  final String id;
  final String name;

  /// Home network addresses: the pairing link's, then what the hub reports.
  final List<HubAddress> addresses;

  /// Addresses on the owner's VPN, which also work away from home.
  final List<HubAddress> vpnAddresses;

  /// The helper (rendezvous + push relay) the hub uses, learned from it;
  /// null means the build's default.
  final String? helperUrl;

  /// Pinned certificate fingerprint (base64url SHA-256).
  final String fingerprint;

  /// The hub's Ed25519 identity key, checked on remote sessions.
  final String publicKey;

  /// This phone's id on the hub.
  final String deviceId;
  final HubRole role;
  final DateTime pairedAt;

  /// The address that answered last.
  final HubAddress? lastAddress;

  /// The home network first (the last one that answered at its head), then
  /// the VPN: at home the LAN wins even when the VPN is up too.
  List<HubAddress> get orderedAddresses {
    final last = lastAddress;
    final lan = [
      if (last != null && !isVpn(last)) last,
      ...addresses.where((a) => a != last),
    ];
    return [
      ...lan,
      ...vpnAddresses.where((a) => !lan.contains(a)),
      if (last != null && isVpn(last) && !vpnAddresses.contains(last)) last,
    ];
  }

  /// Whether [a] is one of the hub's VPN addresses.
  bool isVpn(HubAddress a) =>
      vpnAddresses.contains(a) && !addresses.contains(a);

  /// Takes the addresses and helper the hub reports. Addresses it no longer
  /// lists are kept behind the new ones (the app may reach it through NAT
  /// under a name the hub doesn't know), up to [maxAddresses] of each kind.
  PairedHub withReach(HubInfo info) {
    List<HubAddress> merge(List<String> reported, List<HubAddress> known) {
      final out = <HubAddress>[];
      for (final a in [
        ...reported.map(HubAddress.tryParse).nonNulls,
        ...known,
      ]) {
        if (!out.contains(a)) out.add(a);
      }
      return out.take(maxAddresses).toList();
    }

    final lan = merge(info.lanAddresses, addresses);
    return PairedHub(
      id: id,
      name: name,
      addresses: lan,
      vpnAddresses: merge(
        info.vpnAddresses,
        vpnAddresses,
      ).where((a) => !lan.contains(a)).toList(),
      helperUrl: info.helperUrl,
      fingerprint: fingerprint,
      publicKey: publicKey,
      deviceId: deviceId,
      role: role,
      pairedAt: pairedAt,
      lastAddress: lastAddress,
    );
  }

  /// Whether [withReach] or [withRole] would change anything.
  bool reachDiffers(PairedHub other) =>
      other.role != role ||
      other.helperUrl != helperUrl ||
      !_sameList(other.addresses, addresses) ||
      !_sameList(other.vpnAddresses, vpnAddresses);

  static bool _sameList(List<HubAddress> a, List<HubAddress> b) =>
      a.length == b.length &&
      [for (var i = 0; i < a.length; i++) a[i] == b[i]].every((x) => x);

  /// The role the hub gave this phone now (an owner or admin changed it).
  PairedHub withRole(HubRole next) => PairedHub(
    id: id,
    name: name,
    addresses: addresses,
    vpnAddresses: vpnAddresses,
    helperUrl: helperUrl,
    fingerprint: fingerprint,
    publicKey: publicKey,
    deviceId: deviceId,
    role: next,
    pairedAt: pairedAt,
    lastAddress: lastAddress,
  );

  PairedHub copyWith({String? name, HubAddress? lastAddress}) => PairedHub(
    id: id,
    name: name ?? this.name,
    addresses: addresses,
    vpnAddresses: vpnAddresses,
    helperUrl: helperUrl,
    fingerprint: fingerprint,
    publicKey: publicKey,
    deviceId: deviceId,
    role: role,
    pairedAt: pairedAt,
    lastAddress: lastAddress ?? this.lastAddress,
  );

  @override
  List<Object?> get props => [
    id,
    name,
    addresses,
    vpnAddresses,
    helperUrl,
    fingerprint,
    publicKey,
    deviceId,
    role,
    pairedAt,
    lastAddress,
  ];
}
