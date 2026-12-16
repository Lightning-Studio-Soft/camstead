import 'package:equatable/equatable.dart';

/// One LAN address a hub listens on (`host:port` in the pairing link).
class HubAddress extends Equatable {
  const HubAddress(this.host, [this.port = defaultPort]);

  /// Parses `192.168.1.76:8443`, `hub.local`, `[fe80::1]:8443`. The port
  /// defaults to [defaultPort].
  static HubAddress? tryParse(String raw) {
    final s = raw.trim();
    if (s.isEmpty) return null;
    String host;
    String? portText;
    if (s.startsWith('[')) {
      final end = s.indexOf(']');
      if (end < 0) return null;
      host = s.substring(1, end);
      final rest = s.substring(end + 1);
      if (rest.isNotEmpty) {
        if (!rest.startsWith(':')) return null;
        portText = rest.substring(1);
      }
    } else {
      final colons = ':'.allMatches(s).length;
      if (colons > 1) {
        // Bare IPv6 without a port.
        host = s;
      } else if (colons == 1) {
        final i = s.indexOf(':');
        host = s.substring(0, i);
        portText = s.substring(i + 1);
      } else {
        host = s;
      }
    }
    if (host.isEmpty || host.contains(RegExp(r'[\s/?#@]'))) return null;
    var port = defaultPort;
    if (portText != null) {
      final p = int.tryParse(portText);
      if (p == null || p < 1 || p > 65535) return null;
      port = p;
    }
    return HubAddress(host, port);
  }

  static const defaultPort = 8443;

  final String host;
  final int port;

  /// `https://host:port` (IPv6 hosts get brackets).
  Uri get baseUri => Uri(scheme: 'https', host: host, port: port);

  /// `wss://host:port/v1/ws`.
  Uri get socketUri =>
      Uri(scheme: 'wss', host: host, port: port, path: '/v1/ws');

  @override
  String toString() => host.contains(':') ? '[$host]:$port' : '$host:$port';

  /// This device itself (the hub inside the app listens here).
  bool get isLoopback =>
      host == 'localhost' || host == '::1' || host.startsWith('127.');

  @override
  List<Object?> get props => [host, port];
}
