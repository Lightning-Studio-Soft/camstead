import 'dart:convert';
import 'dart:typed_data';

import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:cryptography/cryptography.dart';
import 'package:dio/dio.dart';

/// An alert's picture (`contracts/push.md` → Pictures, ADR 0019): sealed and
/// left with the hub's helper; its id and key came inside the push, which
/// only this phone could read.
class PushPicture {
  const PushPicture({required this.id, required this.key});

  static final _idChars = RegExp(r'^[A-Za-z0-9_-]{22}$');

  /// Null unless it's a well-formed id (16 bytes, URL-safe base64) and key
  /// (32 bytes).
  static PushPicture? fromJson(Object? json) {
    if (json is! Map) return null;
    final j = asJson(json);
    final (id, key) = (j['id'], j['key']);
    if (id is! String || key is! String || !_idChars.hasMatch(id)) return null;
    try {
      if (DeviceIdentity.unb64(id).length != 16 ||
          DeviceIdentity.unb64(key).length != 32) {
        return null;
      }
    } on FormatException {
      return null;
    }
    return PushPicture(id: id, key: key);
  }

  final String id;
  final String key;

  /// `nonce(12) || ChaCha20-Poly1305(jpeg) || tag(16)`, bound to [id]; null
  /// when it doesn't open.
  Future<Uint8List?> open(List<int> sealed) async {
    if (sealed.length < 12 + 16) return null;
    try {
      final plain = await Chacha20.poly1305Aead().decrypt(
        SecretBox(
          sealed.sublist(12, sealed.length - 16),
          nonce: sealed.sublist(0, 12),
          mac: Mac(sealed.sublist(sealed.length - 16)),
        ),
        secretKey: SecretKey(DeviceIdentity.unb64(key)),
        aad: utf8.encode('camstead-picture-v1:$id'),
      );
      return Uint8List.fromList(plain);
    } on Object {
      return null;
    }
  }
}

/// Fetches a picture from the helper this phone knows for the hub (never an
/// address from the push), retrying while the hub hasn't left it yet.
class PictureFetcher {
  PictureFetcher({
    Dio? dio,
    this.waits = defaultWaits,
    Future<void> Function(Duration)? sleep,
  }) : _dio = dio ?? Dio(),
       _sleep = sleep ?? Future<void>.delayed;

  /// About 10 s in all: the camera's snapshot usually takes one or two.
  static const defaultWaits = [
    Duration(milliseconds: 500),
    Duration(milliseconds: 500),
    Duration(seconds: 1),
    Duration(seconds: 1),
    Duration(seconds: 2),
    Duration(seconds: 2),
    Duration(seconds: 3),
  ];

  /// From a tap on the alert: the picture has usually been there for a
  /// while, so the first try is at once; the same ten seconds in all.
  static const List<Duration> tapWaits = [
    Duration.zero,
    Duration(milliseconds: 500),
    Duration(milliseconds: 500),
    Duration(seconds: 1),
    Duration(seconds: 1),
    Duration(seconds: 2),
    Duration(seconds: 2),
    Duration(seconds: 3),
  ];

  final Dio _dio;
  final List<Duration> waits;
  final Future<void> Function(Duration) _sleep;

  /// The picture's bytes (a JPEG), or null when it didn't come or open.
  Future<Uint8List?> fetch(String helperUrl, PushPicture picture) async {
    final base = Uri.tryParse(helperUrl);
    if (base == null || !(base.isScheme('https') || base.isScheme('http'))) {
      return null;
    }
    final url =
        '${helperUrl.replaceAll(RegExp(r'/+$'), '')}'
        '/v1/relay/pictures/${picture.id}';
    for (final wait in waits) {
      if (wait > Duration.zero) await _sleep(wait);
      try {
        final r = await _dio.get<Object?>(
          url,
          options: Options(
            responseType: ResponseType.json,
            validateStatus: (_) => true,
            receiveTimeout: const Duration(seconds: 5),
          ),
        );
        if (r.statusCode == 404) continue;
        final body = r.data;
        if (r.statusCode != 200 || body is! Map || body['picture'] is! String) {
          return null;
        }
        return await picture.open(
          DeviceIdentity.unb64(body['picture'] as String),
        );
      } on DioException {
        continue;
      } on FormatException {
        return null;
      }
    }
    return null;
  }
}
