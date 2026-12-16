import 'dart:convert';

import 'package:camstead/core/api/api_errors.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/real_hub_repository.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter/services.dart';

/// Add camera → Matter on iOS (ADR 0102): App Store guideline 2.5.17 asks
/// apps that support Matter to pair through Apple's framework, so the
/// iPhone app starts Apple's MatterSupport sheet (`ios/Runner/
/// MatterPairing.swift`) instead of taking a typed or scanned code. Apple's
/// sheet finds or scans the camera; Camstead's Matter extension
/// (`ios/Matter`) hands the window's code to the hub, which joins it to
/// Camstead's fabric as ever (ADR 0063). Android keeps the code field.

/// Whether this iPhone pairs Matter through Apple's sheet.
enum AppleMatterSupport {
  supported,

  /// Below iOS 16.1: MatterSupport isn't there.
  oldIos,

  /// The framework says it can't run here.
  unavailable,

  /// The hub inside the iPhone app has no Matter until rs-matter is
  /// CSA-certified (App Store guideline 2.5.17's second sentence;
  /// ADR 0102): Matter needs a hub.
  needsHub,
}

/// The hub the extension hands the camera to
/// (`contracts/fixtures/matter/ios_target.json`; `MatterHandoff.swift`
/// reads it). The app writes it to a keychain group only Camstead's app
/// and its Matter extension share, for the sheet's lifetime.
class MatterHandoffTarget extends Equatable {
  const MatterHandoffTarget({
    required this.hubId,
    required this.home,
    required this.urls,
    required this.pin,
    required this.token,
    required this.phoneOnly,
  });

  final String hubId;

  /// The hub's name: the one home Apple's sheet shows.
  final String home;

  /// `https://host:port` of each address, home network first (Phone only:
  /// loopback alone).
  final List<String> urls;

  /// The certificate fingerprint pinned at pairing.
  final String pin;

  /// This phone's device token on the hub.
  final String token;
  final bool phoneOnly;

  Map<String, dynamic> toJson() => {
    'v': 1,
    'hubId': hubId,
    'home': home,
    'urls': urls,
    'pin': pin,
    'token': token,
    'phoneOnly': phoneOnly,
  };

  @override
  List<Object?> get props => [hubId, home, urls, pin, token, phoneOnly];

  /// Never the token.
  @override
  String toString() =>
      'MatterHandoffTarget($hubId, ${urls.length} addresses, '
      'phoneOnly: $phoneOnly)';
}

/// What Apple's sheet and the extension ended with
/// (`contracts/fixtures/matter/ios_results.json`).
sealed class ApplePairing extends Equatable {
  const ApplePairing();

  /// The channel's answer; anything it can't read is a failure.
  static ApplePairing parse(String? text) {
    try {
      final j = (jsonDecode(text ?? '') as Map).cast<String, dynamic>();
      if (j['v'] != 1) return _unreadable;
      final name = (j['name'] as String?)?.trim();
      final named = name == null || name.isEmpty ? null : name;
      switch (j['outcome']) {
        case 'added':
          return ApplePaired(
            Camera.fromJson((j['camera'] as Map).cast<String, dynamic>()),
            name: named,
          );
        case 'pending':
          return ApplePending(j['code'] as String, name: named);
        case 'failed':
          final e = (j['error'] as Map?)?.cast<String, dynamic>() ?? const {};
          final code = e['code'] as String? ?? 'internal';
          final status = j['status'] as int?;
          return AppleFailed(
            AppFailure(
              kindForCode(code, status),
              code: code,
              message: e['message'] as String?,
              status: status == 0 ? null : status,
            ),
          );
        case 'unknown':
          return const AppleUnknown();
        case 'cancelled':
          return const AppleCancelled();
        case 'unsupported':
          return AppleMatter.unsupported;
      }
    } on Object catch (e) {
      Log.w('matter', "Apple's pairing answered something unreadable: $e");
    }
    return _unreadable;
  }

  static const _unreadable = AppleFailed(
    AppFailure(FailureKind.unknown, code: 'apple_failed'),
  );
}

/// The hub took the camera while the sheet was up; [name] is the one
/// chosen in the sheet.
final class ApplePaired extends ApplePairing {
  const ApplePaired(this.camera, {this.name});
  final Camera camera;
  final String? name;

  @override
  List<Object?> get props => [camera, name];
}

/// The extension couldn't reach the hub (nothing was sent): the app adds
/// the camera with the window's [code] through its own link.
final class ApplePending extends ApplePairing {
  const ApplePending(this.code, {this.name});

  /// A one-time setup code: in the add request only, never in a state or
  /// a log.
  final String code;
  final String? name;

  @override
  List<Object?> get props => [code, name];

  @override
  String toString() => 'ApplePending(name: $name)';
}

final class AppleFailed extends ApplePairing {
  const AppleFailed(this.failure);
  final AppFailure failure;

  @override
  List<Object?> get props => [failure];
}

/// The owner closed Apple's sheet.
final class AppleCancelled extends ApplePairing {
  const AppleCancelled();

  @override
  List<Object?> get props => [];
}

/// The add went out and no answer came: it may have run, so it isn't
/// sent again.
final class AppleUnknown extends ApplePairing {
  const AppleUnknown();

  @override
  List<Object?> get props => [];
}

abstract interface class AppleMatter {
  Future<AppleMatterSupport> support();

  /// Apple's sheet for [hub], until it closes.
  Future<ApplePairing> pair(HubRepository hub);

  /// This iPhone has no MatterSupport after all (no channel, or the
  /// framework said so when asked to pair).
  static const unsupported = AppleFailed(
    AppFailure(FailureKind.unsupported, code: 'apple_unsupported'),
  );
}

/// The hub a repository reaches, for the extension: its addresses, pin and
/// this phone's token. Null for a hub the extension can't call (the demo).
typedef MatterTargetFor = Future<MatterHandoffTarget?> Function(HubRepository);

/// A paired hub's home-network and VPN addresses, or the hub inside this
/// app on loopback, with the token from the secret store.
Future<MatterHandoffTarget?> matterTargetFor(
  HubRepository hub,
  Future<String?> Function(String hubId) tokenFor,
) async {
  if (hub is! RealHubRepository) return null;
  final token = await tokenFor(hub.hubId);
  if (token == null) return null;
  final p = hub.pairedHub;
  final addresses = p.orderedAddresses
      .where((a) => a.isLoopback == hub.onDevice)
      .toList();
  if (addresses.isEmpty) return null;
  return MatterHandoffTarget(
    hubId: p.id,
    home: p.name,
    urls: [for (final a in addresses) a.baseUri.toString()],
    pin: p.fingerprint,
    token: token,
    phoneOnly: hub.onDevice,
  );
}

/// `camstead/matter` (`MatterPairingPlugin` in Runner).
class PlatformAppleMatter implements AppleMatter {
  PlatformAppleMatter({required this.targetFor, MethodChannel? channel})
    : _channel = channel ?? const MethodChannel(channelName);

  static const channelName = 'camstead/matter';

  final MatterTargetFor targetFor;
  final MethodChannel _channel;

  @override
  Future<AppleMatterSupport> support() async {
    try {
      return switch (await _channel.invokeMethod<String>('support')) {
        'supported' => AppleMatterSupport.supported,
        'old' => AppleMatterSupport.oldIos,
        _ => AppleMatterSupport.unavailable,
      };
    } on Object catch (e) {
      Log.w('matter', 'no Matter channel: $e');
      return AppleMatterSupport.unavailable;
    }
  }

  @override
  Future<ApplePairing> pair(HubRepository hub) async {
    // The demo has no hub to reach: its sheet stands in, handing over the
    // spec's test code, which the demo hub takes.
    if (hub.isDemo) return const ApplePending(DemoHub.matterCode);
    final target = await targetFor(hub);
    if (target == null) {
      return const AppleFailed(
        AppFailure(FailureKind.unknown, code: 'apple_no_hub'),
      );
    }
    try {
      final answer = await _channel.invokeMethod<String>('pair', {
        'target': jsonEncode(target.toJson()),
      });
      return ApplePairing.parse(answer);
    } on PlatformException catch (e) {
      Log.w('matter', "Apple's pairing didn't start: ${e.code}");
      return const AppleFailed(
        AppFailure(FailureKind.unknown, code: 'apple_failed'),
      );
    } on MissingPluginException {
      return AppleMatter.unsupported;
    }
  }
}
