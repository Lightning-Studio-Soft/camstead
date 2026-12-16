import 'dart:async';
import 'dart:convert';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:equatable/equatable.dart';
import 'package:unifiedpush/unifiedpush.dart';

/// Where this phone receives pushes: an FCM token, or a UnifiedPush
/// distributor's endpoint and the keys the hub encrypts to.
class PushAddress extends Equatable {
  const PushAddress.fcm(this.token) : provider = 'fcm', webPush = null;

  const PushAddress.unifiedPush(this.token, WebPushKeys this.webPush)
    : provider = 'unifiedpush';

  final String provider;

  /// A capability: never logged.
  final String token;
  final WebPushKeys? webPush;

  @override
  List<Object?> get props => [provider, token, webPush];

  @override
  String toString() => 'PushAddress($provider)';
}

/// UnifiedPush on Android: alerts through a distributor the user installed
/// (ntfy or another, often on their own server), sent by the hub itself as
/// Web Push. Neither Google nor a Camstead server is involved, and the
/// distributor only sees ciphertext.
class UnifiedPushChannel {
  /// One registration for the whole app; it serves every paired hub.
  static const instance = 'camstead';

  /// Starts receiving when a distributor is installed (false otherwise):
  /// [onAddress] with the endpoint (again whenever it changes), [onData]
  /// with each message's `{v, ciphertext}` (contracts/push.md).
  Future<bool> start({
    required void Function(PushAddress address) onAddress,
    required Future<void> Function(Json data) onData,
  }) async {
    if (!PlatformCaps.current.unifiedPush) return false;
    try {
      await listen(onData: onData, onAddress: onAddress);
      if (!await UnifiedPush.tryUseCurrentOrDefaultDistributor()) {
        final installed = await UnifiedPush.getDistributors();
        if (installed.isEmpty) return false;
        await UnifiedPush.saveDistributor(installed.first);
      }
      await UnifiedPush.register(instance: instance);
      return true;
    } on Object {
      Log.w('push', 'UnifiedPush unavailable');
      return false;
    }
  }

  /// Handles events only (the background entry point, `--unifiedpush-bg`).
  static Future<void> listen({
    required Future<void> Function(Json data) onData,
    void Function(PushAddress address)? onAddress,
  }) => UnifiedPush.initialize(
    onNewEndpoint: (endpoint, _) {
      final keys = endpoint.pubKeySet;
      if (keys == null) {
        Log.w('push', 'distributor without Web Push keys');
        return;
      }
      onAddress?.call(
        PushAddress.unifiedPush(
          endpoint.url,
          WebPushKeys(p256dh: keys.pubKey, auth: keys.auth),
        ),
      );
    },
    onMessage: (message, _) {
      final data = dataOf(message);
      if (data != null) unawaited(onData(data));
    },
    onRegistrationFailed: (reason, _) =>
        Log.w('push', 'distributor refused: ${reason.name}'),
    onUnregistered: (_) => Log.i('push', 'distributor unregistered'),
  );

  /// The `{v, ciphertext}` inside a message the hub encrypted to this phone
  /// (RFC 8291); anything else (unencrypted, malformed) is dropped.
  static Json? dataOf(PushMessage message) {
    if (!message.decrypted) return null;
    try {
      return asJson(jsonDecode(utf8.decode(message.content)));
    } on Object {
      return null;
    }
  }
}
