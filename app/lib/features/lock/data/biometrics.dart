import 'package:camstead/core/platform/platform_caps.dart';
import 'package:flutter/foundation.dart';
import 'package:local_auth/local_auth.dart';

/// What the phone unlocks with (for the switch's name and the pad's icon).
enum BiometricKind { faceId, touchId, fingerprint, face, windowsHello, other }

enum BiometricResult {
  success,

  /// Not recognised, cancelled, or the OS stopped it: stay on the pad.
  failed,

  /// Nothing enrolled any more (or no hardware): hide the button.
  unavailable,
}

/// Face ID / Touch ID / fingerprint through the OS. An interface so tests
/// can stand in for the platform.
abstract interface class Biometrics {
  /// What this phone offers right now, or null (no hardware, nothing
  /// enrolled, or the user refused Face ID).
  Future<BiometricKind?> available();

  /// Shows the OS prompt with [reason].
  Future<BiometricResult> authenticate(String reason);
}

/// `local_auth`. Biometrics only: our own PIN or pattern is the fallback,
/// never the phone's passcode.
class LocalAuthBiometrics implements Biometrics {
  LocalAuthBiometrics([LocalAuthentication? auth])
    : _auth = auth ?? LocalAuthentication();

  final LocalAuthentication _auth;

  @override
  Future<BiometricKind?> available() async {
    try {
      if (!await _auth.isDeviceSupported() || !await _auth.canCheckBiometrics) {
        return null;
      }
      return kindOf(
        await _auth.getAvailableBiometrics(),
        PlatformCaps.current.target,
      );
    } on Object {
      // No plugin (tests, desktop) or a platform error: no biometrics.
      return null;
    }
  }

  @override
  Future<BiometricResult> authenticate(String reason) async {
    try {
      final ok = await _auth.authenticate(
        localizedReason: reason,
        // Windows Hello can't be asked for biometrics only (local_auth
        // throws): its PIN is the computer's own unlock.
        biometricOnly: !PlatformCaps.current.isWindows,
        // Unlocking an app isn't a payment: no extra confirm after a face.
        sensitiveTransaction: false,
      );
      return ok ? BiometricResult.success : BiometricResult.failed;
    } on LocalAuthException catch (e) {
      return switch (e.code) {
        LocalAuthExceptionCode.noBiometricsEnrolled ||
        LocalAuthExceptionCode.noBiometricHardware ||
        LocalAuthExceptionCode.noCredentialsSet => BiometricResult.unavailable,
        _ => BiometricResult.failed,
      };
    } on Object {
      return BiometricResult.failed;
    }
  }

  /// The name to show for [types] on [platform].
  static BiometricKind? kindOf(
    List<BiometricType> types,
    TargetPlatform platform,
  ) {
    if (types.isEmpty) return null;
    // Windows Hello: a face, a finger or its PIN, under one name.
    if (platform == TargetPlatform.windows) return BiometricKind.windowsHello;
    // A Mac's Touch ID, as an iPhone's.
    final ios =
        platform == TargetPlatform.iOS || platform == TargetPlatform.macOS;
    final face = types.contains(BiometricType.face);
    final finger = types.contains(BiometricType.fingerprint);
    if (face && !finger) return ios ? BiometricKind.faceId : BiometricKind.face;
    if (finger && !face) {
      return ios ? BiometricKind.touchId : BiometricKind.fingerprint;
    }
    return BiometricKind.other;
  }
}
