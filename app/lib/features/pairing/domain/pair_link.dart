import 'dart:convert';

import 'package:camstead/core/hub/hub_address.dart';
import 'package:equatable/equatable.dart';

/// Why a scanned or pasted text isn't a usable pairing link.
enum PairLinkError {
  notCamstead,
  unsupportedVersion,
  missingHub,
  noAddress,
  badFingerprint,
  badCode,
}

class PairLinkException implements Exception {
  const PairLinkException(this.error);
  final PairLinkError error;

  @override
  String toString() => 'PairLinkException(${error.name})';
}

/// A hub's pairing link (contracts/hub-api.md → Pairing):
///
/// `camstead://pair?v=1&h=<hubId>&n=<name>&a=<host:port>[,…][&x=<host:port>[,…]]&fp=<sha256>&c=<code>[&k=<hub key>][&r=<helper>]`
///
/// `a` lists the hub's home network addresses, `x` the ones on the owner's
/// VPN (Tailscale, WireGuard) that also work away from home.
class PairLink extends Equatable {
  const PairLink({
    required this.hubId,
    required this.hubName,
    required this.addresses,
    required this.fingerprint,
    required this.code,
    this.vpnAddresses = const [],
    this.hubPublicKey,
    this.helperUrl,
    this.version = 1,
  });

  /// Parses [raw] (surrounding whitespace is fine). Throws
  /// [PairLinkException].
  factory PairLink.parse(String raw) {
    final text = raw.trim();
    final uri = Uri.tryParse(text);
    if (uri == null || uri.scheme != 'camstead' || uri.host != 'pair') {
      throw const PairLinkException(PairLinkError.notCamstead);
    }
    final q = uri.queryParameters;
    final version = int.tryParse(q['v'] ?? '');
    if (version != 1) {
      throw const PairLinkException(PairLinkError.unsupportedVersion);
    }
    final hubId = (q['h'] ?? '').trim();
    if (hubId.isEmpty) throw const PairLinkException(PairLinkError.missingHub);
    List<HubAddress> parse(String? list) {
      final out = <HubAddress>[];
      for (final part in (list ?? '').split(',')) {
        final a = HubAddress.tryParse(part);
        if (a != null && !out.contains(a)) out.add(a);
      }
      return out;
    }

    final addresses = parse(q['a']);
    final vpn = parse(q['x']).where((a) => !addresses.contains(a)).toList();
    if (addresses.isEmpty && vpn.isEmpty) {
      throw const PairLinkException(PairLinkError.noAddress);
    }
    final fp = (q['fp'] ?? '').trim();
    if (!_is32Bytes(fp)) {
      throw const PairLinkException(PairLinkError.badFingerprint);
    }
    final code = (q['c'] ?? '').trim();
    if (!_is32Bytes(code)) throw const PairLinkException(PairLinkError.badCode);
    final name = (q['n'] ?? '').trim();
    final key = (q['k'] ?? '').trim();
    return PairLink(
      version: version!,
      hubId: hubId,
      hubName: name.isEmpty ? 'Hub' : name,
      addresses: addresses,
      vpnAddresses: vpn,
      fingerprint: fp.replaceAll('=', ''),
      code: code.replaceAll('=', ''),
      hubPublicKey: _is32Bytes(key) ? key.replaceAll('=', '') : null,
      helperUrl: _helper(q['r']),
    );
  }

  /// The link written back (`parse(raw) == this`): what a waiting access
  /// request keeps (ADR 0107).
  String get raw {
    String list(List<HubAddress> a) => a.map((x) => x.toString()).join(',');
    final query = [
      'v=$version',
      'h=${Uri.encodeQueryComponent(hubId)}',
      'n=${Uri.encodeQueryComponent(hubName)}',
      if (addresses.isNotEmpty)
        'a=${Uri.encodeQueryComponent(list(addresses))}',
      if (vpnAddresses.isNotEmpty)
        'x=${Uri.encodeQueryComponent(list(vpnAddresses))}',
      'fp=$fingerprint',
      'c=$code',
      if (hubPublicKey != null) 'k=$hubPublicKey',
      if (helperUrl != null) 'r=${Uri.encodeQueryComponent(helperUrl!)}',
    ];
    return 'camstead://pair?${query.join('&')}';
  }

  static PairLink? tryParse(String raw) {
    try {
      return PairLink.parse(raw);
    } on PairLinkException {
      return null;
    }
  }

  /// An `http(s)` helper URL, or null.
  static String? _helper(String? raw) {
    final u = Uri.tryParse((raw ?? '').trim());
    if (u == null || !['http', 'https'].contains(u.scheme) || u.host.isEmpty) {
      return null;
    }
    return u.toString();
  }

  /// base64url of exactly 32 bytes (43 chars unpadded).
  static bool _is32Bytes(String s) {
    final t = s.replaceAll('=', '');
    if (!RegExp(r'^[A-Za-z0-9_-]+$').hasMatch(t)) return false;
    try {
      final pad = (4 - t.length % 4) % 4;
      return base64Url.decode(t + '=' * pad).length == 32;
    } on FormatException {
      return false;
    }
  }

  final int version;
  final String hubId;
  final String hubName;

  /// On the home network.
  final List<HubAddress> addresses;

  /// On the owner's VPN.
  final List<HubAddress> vpnAddresses;

  /// Home network first.
  List<HubAddress> get allAddresses => [...addresses, ...vpnAddresses];

  /// SHA-256 of the hub's certificate, base64url: the pin.
  final String fingerprint;

  /// Single-use pairing code.
  final String code;

  /// The hub's Ed25519 key (`k`): checks an answer through the rendezvous.
  final String? hubPublicKey;

  /// The hub's helper (`r`): pairing away from home goes through it.
  final String? helperUrl;

  /// Whether the link allows pairing through the rendezvous.
  bool get canPairRemotely => hubPublicKey != null && helperUrl != null;

  @override
  List<Object?> get props => [
    version,
    hubId,
    hubName,
    addresses,
    vpnAddresses,
    fingerprint,
    code,
    hubPublicKey,
    helperUrl,
  ];
}
