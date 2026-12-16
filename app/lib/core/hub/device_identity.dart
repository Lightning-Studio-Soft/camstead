import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:cryptography/cryptography.dart';
import 'package:device_info_plus/device_info_plus.dart';

/// This device's identity towards hubs: an Ed25519 key pair (the hub checks
/// signed messages from it on remote sessions, contracts/signaling.md), a
/// human name ("Pixel 9", "Alex's MacBook Air") and a platform. The private seed never leaves the
/// secret store.
class DeviceIdentity {
  DeviceIdentity({
    required SecretStore secrets,
    Future<String> Function()? deviceName,
    String? platform,
  }) : _secrets = secrets,
       _deviceName = deviceName ?? _systemDeviceName,
       platform = platform ?? _systemPlatform();

  static const seedKey = 'device.ed25519.seed';

  final SecretStore _secrets;
  final Future<String> Function() _deviceName;

  /// `android` | `ios` | `desktop`.
  final String platform;

  final _algorithm = Ed25519();
  SimpleKeyPair? _keyPair;

  static String b64(List<int> bytes) =>
      base64Url.encode(bytes).replaceAll('=', '');

  static List<int> unb64(String s) {
    final pad = (4 - s.length % 4) % 4;
    return base64Url.decode(s + '=' * pad);
  }

  Future<SimpleKeyPair> _keys() async {
    final cached = _keyPair;
    if (cached != null) return cached;
    final stored = await _secrets.read(seedKey);
    SimpleKeyPair pair;
    if (stored != null) {
      pair = await _algorithm.newKeyPairFromSeed(unb64(stored));
    } else {
      pair = await _algorithm.newKeyPair();
      await _secrets.write(seedKey, b64(await pair.extractPrivateKeyBytes()));
    }
    return _keyPair = pair;
  }

  /// The public key, 32 bytes base64url (`PairRequest.publicKey`).
  Future<String> publicKey() async {
    final pub = await (await _keys()).extractPublicKey();
    return b64(pub.bytes);
  }

  /// Signs [message] for a remote session.
  Future<List<int>> sign(List<int> message) async {
    final sig = await _algorithm.sign(message, keyPair: await _keys());
    return sig.bytes;
  }

  Future<String> name() async {
    try {
      final n = (await _deviceName()).trim();
      return n.isEmpty ? _fallbackName() : n;
    } on Object {
      return _fallbackName();
    }
  }

  String _fallbackName() => switch (platform) {
    'ios' => 'iPhone',
    'android' => 'Android phone',
    _ => 'Computer',
  };

  static String _systemPlatform() => PlatformCaps.current.deviceKind;

  /// The name people gave it: the phone's model or name, the computer's
  /// name (macOS and Windows) or its host name (Linux).
  static Future<String> _systemDeviceName() async {
    final info = DeviceInfoPlugin();
    return switch (PlatformCaps.current.os) {
      AppOs.android => (await info.androidInfo).model,
      AppOs.ios => (await info.iosInfo).name,
      AppOs.macos => (await info.macOsInfo).computerName,
      AppOs.windows => (await info.windowsInfo).computerName,
      AppOs.linux => Platform.localHostname,
    };
  }
}
