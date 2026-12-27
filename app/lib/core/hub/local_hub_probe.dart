import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:equatable/equatable.dart';

/// A Camstead hub that already runs on this computer (ADR 0109): the
/// standalone download, most likely. One computer runs one hub (its port
/// and `hub.lock`), so the app offers to pair with it instead.
class LocalHub extends Equatable {
  const LocalHub({required this.id, required this.name});

  /// A Camstead hub's answer to `GET /v1/hub` (contracts/hub-api.md, `Hub`):
  /// its id and identity key. Null for anything else on the port.
  static LocalHub? fromAnswer(Object? body) {
    if (body case {'id': final String id, 'publicKey': final String _}) {
      final name = switch (body['name']) {
        final String n when n.trim().isNotEmpty => n.trim(),
        _ => 'Home',
      };
      return LocalHub(id: id, name: name);
    }
    return null;
  }

  final String id;
  final String name;

  @override
  List<Object?> get props => [id, name];
}

/// `GET /v1/hub` on this computer: its JSON, or null when nothing answers.
typedef LocalHubFetch = Future<Object?> Function(Uri uri);

/// Asks this computer's hub port whether a Camstead hub answers there.
///
/// Only `GET /v1/hub`, which needs no token, over loopback: nothing secret
/// is sent, so its self-signed certificate isn't pinned here. Pairing with
/// it later pins it from its link (`camstead-hub pair`), as always.
class LocalHubProbe {
  LocalHubProbe({this.port = 8443, LocalHubFetch? fetch})
    : _fetch = fetch ?? _get;

  final int port;
  final LocalHubFetch _fetch;

  Uri get uri =>
      Uri(scheme: 'https', host: '127.0.0.1', port: port, path: '/v1/hub');

  /// The hub there, unless it's [except] (this app's own) or none answers.
  Future<LocalHub?> find({String? except}) async {
    final Object? body;
    try {
      body = await _fetch(uri);
    } on Object {
      return null;
    }
    final hub = LocalHub.fromAnswer(body);
    return hub?.id == except ? null : hub;
  }

  static Future<Object?> _get(Uri uri) async {
    final client = HttpClient()
      ..connectionTimeout = const Duration(milliseconds: 800)
      // Loopback only (above): its certificate is the hub's own.
      ..badCertificateCallback = (_, host, _) => host == '127.0.0.1';
    try {
      final request = await client
          .getUrl(uri)
          .timeout(const Duration(seconds: 2));
      final response = await request.close().timeout(
        const Duration(seconds: 2),
      );
      if (response.statusCode != 200) return null;
      final text = await response
          .transform(utf8.decoder)
          .join()
          .timeout(const Duration(seconds: 2));
      return jsonDecode(text);
    } finally {
      client.close(force: true);
    }
  }
}
