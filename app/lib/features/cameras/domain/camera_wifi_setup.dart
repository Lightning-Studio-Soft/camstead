import 'dart:typed_data';

import 'package:camstead/core/hub/hub_library.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead_hub_native/camstead_hub_native.dart';
import 'package:equatable/equatable.dart';

/// A new camera's Wi-Fi QR code: the bytes for the QR's byte mode, and the
/// 4-character camera code they were made with.
class WifiQr extends Equatable {
  const WifiQr({required this.bytes, required this.code});
  final Uint8List bytes;
  final String code;

  @override
  List<Object?> get props => [bytes, code];
}

/// Why no code could be made (the hub library's `wifiQr:<reason>`).
enum WifiQrProblem {
  emptySsid,
  ssidTooLong,
  passwordTooLong,
  notLatin1,
  unsupported,
  badCode,

  /// This build has no hub library (desktop, tests).
  unavailable,
}

class WifiQrException implements Exception {
  const WifiQrException(this.problem);
  final WifiQrProblem problem;

  @override
  String toString() => 'WifiQrException: ${problem.name}';
}

/// Sets up a new camera's Wi-Fi with a QR code it reads through its lens
/// (Reolink, ADR 0030). The format lives in the hub's Reolink crate
/// (`camstead_reolink::setup`), reached through the hub library the app
/// bundles; no hub has to run.
abstract interface class CameraWifiSetup {
  bool get available;

  /// The QR for a Reolink camera. [code] is the sticker's last 4
  /// characters or its whole scanned UID. Throws [WifiQrException].
  WifiQr reolink({
    required String ssid,
    required String password,
    required String code,
  });
}

class NativeCameraWifiSetup implements CameraWifiSetup {
  NativeCameraWifiSetup({HubLibrary? library})
    : _library = library ?? HubLibrary.bundled;

  final HubLibrary _library;

  /// A phone whose hub library loads (asked once). Not on computers yet:
  /// the hub there runs inside the app too (ADR 0109), but a new camera's
  /// Wi-Fi setup isn't checked there.
  @override
  bool get available =>
      PlatformCaps.current.phoneHub &&
      PlatformCaps.current.mobile &&
      _library.loads;

  @override
  WifiQr reolink({
    required String ssid,
    required String password,
    required String code,
  }) {
    if (!available) {
      throw const WifiQrException(WifiQrProblem.unavailable);
    }
    try {
      final qr = PhoneHubNative.reolinkWifiQr(
        ssid: ssid,
        password: password,
        code: code,
      );
      return WifiQr(bytes: qr.bytes, code: qr.code);
    } on PhoneHubException catch (e) {
      throw WifiQrException(problemOf(e.message));
    }
  }
}

/// The library's `wifiQr:<reason>` as a [WifiQrProblem].
WifiQrProblem problemOf(String message) {
  const prefix = 'wifiQr:';
  if (!message.startsWith(prefix)) return WifiQrProblem.unavailable;
  final name = message.substring(prefix.length);
  return WifiQrProblem.values.firstWhere(
    (p) => p.name == name,
    orElse: () => WifiQrProblem.unavailable,
  );
}
