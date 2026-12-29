import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/hub/local_hub_probe.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:equatable/equatable.dart';

/// A Camstead hub that answered on this network.
class NearbyHub extends Equatable {
  const NearbyHub({required this.id, required this.name});

  final String id;
  final String name;

  @override
  List<Object?> get props => [id, name];
}

/// This device's addresses, by network interface name.
typedef DeviceAddresses = Future<List<(String, String)>> Function();

/// Finds the hubs on this device's own network, for someone whose account no
/// hub knows yet (contracts/homes.md §2a): each address of the /24 is asked
/// for `GET /v1/hub`, which needs no token, on the [ports] of a home's hub.
/// A look `wider` asks the rest of the /22 around it: eero and Deco routers
/// give a home that much, and the phone can't read its network's size.
///
/// Only the hub's public identity is read and nothing secret is sent, so the
/// self-signed certificate isn't pinned here (as [LocalHubProbe]). What is
/// found is only a name to pick: joining goes through the hub's owner, and
/// pairing pins the certificate from the invite.
class NearbyHubFinder {
  NearbyHubFinder({
    List<int>? ports,
    this.parallel = 48,
    this.connectTimeout = const Duration(milliseconds: 800),
    this.widerTimeout = const Duration(milliseconds: 500),
    DeviceAddresses? addresses,
    Future<List<String>> Function()? hosts,
  }) : ports = ports ?? homePorts,
       _addresses = addresses ?? deviceAddresses,
       _hosts = hosts;

  /// A hub's (standalone, or a computer's), then an old phone's that is the
  /// hub of the home. A phone that is only its own hub answers nobody else.
  static final List<int> homePorts = [
    PhoneHubPorts.computer.api,
    PhoneHubPorts.phone.api,
  ];

  final List<int> ports;

  /// Addresses asked at once, on every port.
  final int parallel;
  final Duration connectTimeout;

  /// Shorter: three times the addresses, nearly all of them empty.
  final Duration widerTimeout;
  final DeviceAddresses _addresses;

  /// Asks these instead of the network's (tests).
  final Future<List<String>> Function()? _hosts;

  static const _answerTimeout = Duration(seconds: 3);
  static const int _maxAnswer = 64 * 1024;

  /// The hubs there but those in [except], by name: on this device's /24, or
  /// on what is [wider] around it.
  Future<List<NearbyHub>> find({
    Set<String> except = const {},
    bool wider = false,
  }) async {
    final List<String> hosts;
    try {
      hosts = await (_hosts?.call() ?? _networkHosts(wider: wider));
    } on Object {
      return const [];
    }
    final found = <String, NearbyHub>{};
    final left = hosts.iterator;
    Future<void> worker() async {
      while (left.moveNext()) {
        final host = left.current;
        final hubs = await [
          for (final port in ports)
            _ask(host, port, wider ? widerTimeout : connectTimeout),
        ].wait;
        for (final hub in hubs.nonNulls) {
          if (!except.contains(hub.id)) found[hub.id] = hub;
        }
      }
    }

    await [for (var i = 0; i < parallel; i++) worker()].wait;
    return found.values.toList()..sort((a, b) => a.name.compareTo(b.name));
  }

  Future<List<String>> _networkHosts({required bool wider}) async =>
      hostsAround([
        for (final (name, address) in await _addresses())
          if (isHomeInterface(name) && isPrivateV4(address)) address,
      ], wider: wider);

  /// Every host of the /24s of [addresses]; [wider], every host of the rest
  /// of the /22s they are in (192.168.4.0 to 192.168.7.255 for 192.168.5.9).
  static List<String> hostsAround(
    Iterable<String> addresses, {
    required bool wider,
  }) {
    final near = {
      for (final a in addresses) a.substring(0, a.lastIndexOf('.')),
      // A phone is on one network; a computer may be on a cable and Wi-Fi.
    }.take(3).toSet();
    final nets = !wider
        ? near
        : {
            for (final net in near)
              for (var i = 0; i < 4; i++) _inBlock(net, i),
          }.difference(near);
    return [
      for (final net in nets)
        for (var i = 1; i < 255; i++) '$net.$i',
    ];
  }

  /// The [i]th /24 of the /22 that [net], a /24 as `a.b.c`, is in.
  static String _inBlock(String net, int i) {
    final dot = net.lastIndexOf('.');
    final first = int.parse(net.substring(dot + 1)) & ~3;
    return '${net.substring(0, dot)}.${first + i}';
  }

  Future<NearbyHub?> _ask(String host, int port, Duration timeout) async {
    // A plain connection first: nearly every address has nothing there.
    try {
      (await Socket.connect(host, port, timeout: timeout)).destroy();
    } on Object {
      return null;
    }
    final client = HttpClient()
      ..connectionTimeout = _answerTimeout
      // The hub's own certificate; see the class for why it isn't pinned.
      ..badCertificateCallback = (_, h, _) => h == host;
    try {
      final hub = await _read(client, host, port).timeout(_answerTimeout);
      return hub == null ? null : NearbyHub(id: hub.id, name: hub.name);
    } on Object {
      return null;
    } finally {
      client.close(force: true);
    }
  }

  Future<LocalHub?> _read(HttpClient client, String host, int port) async {
    final request = await client.getUrl(
      Uri(scheme: 'https', host: host, port: port, path: '/v1/hub'),
    );
    request.followRedirects = false;
    final response = await request.close();
    if (response.statusCode != HttpStatus.ok) return null;
    final bytes = <int>[];
    await for (final chunk in response) {
      bytes.addAll(chunk);
      // Something else on the port, talking on: not a hub.
      if (bytes.length > _maxAnswer) return null;
    }
    return LocalHub.fromAnswer(jsonDecode(utf8.decode(bytes)));
  }

  /// The home's Wi-Fi or cable, not the phone's mobile data, a VPN or a
  /// container's bridge.
  static bool isHomeInterface(String name) => !_notHome.hasMatch(name);
  static final _notHome = RegExp(
    '^(lo|utun|tun|tap|ppp|ipsec|wg|tailscale|ts|zt|pdp_ip|rmnet|ccmni|clat|'
    'v4-|seth|docker|br-|veth|virbr|vmnet|awdl|llw)',
    caseSensitive: false,
  );

  /// 10/8, 172.16/12 and 192.168/16.
  static bool isPrivateV4(String address) {
    final p = address.split('.').map(int.tryParse).toList();
    if (p.length != 4 || p.any((n) => n == null || n < 0 || n > 255)) {
      return false;
    }
    return p[0] == 10 ||
        (p[0] == 172 && p[1]! >= 16 && p[1]! < 32) ||
        (p[0] == 192 && p[1] == 168);
  }

  static Future<List<(String, String)>> deviceAddresses() async => [
    for (final i in await NetworkInterface.list(type: InternetAddressType.IPv4))
      for (final a in i.addresses) (i.name, a.address),
  ];
}
