import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/features/lock/data/biometrics.dart';
import 'package:camstead/features/lock/domain/lock_settings.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/widgets.dart';

/// "Use Face ID", "Use fingerprint"…
String biometricLabel(AppLocalizations l, BiometricKind kind) => switch (kind) {
  BiometricKind.faceId => l.lockUseFaceId,
  BiometricKind.touchId => l.lockUseTouchId,
  BiometricKind.fingerprint => l.lockUseFingerprint,
  BiometricKind.face => l.lockUseFace,
  BiometricKind.windowsHello => l.lockUseWindowsHello,
  BiometricKind.other => l.lockUseBiometrics,
};

IconData biometricIcon(BiometricKind kind) => switch (kind) {
  BiometricKind.faceId || BiometricKind.face => CsIcons.scanSmiley,
  _ => CsIcons.fingerprint,
};

String lockAfterLabel(AppLocalizations l, LockAfter a) => switch (a) {
  LockAfter.immediately => l.lockAfterImmediately,
  LockAfter.oneHour => l.lockAfterHour,
  _ => l.lockAfterMinutes(a.duration.inMinutes),
};

String lockMethodLabel(AppLocalizations l, LockMethod m) => switch (m) {
  LockMethod.pin => l.lockMethodPin,
  LockMethod.pattern => l.lockMethodPattern,
};

/// Patterns are an Android thing (ADR 0009).
bool get patternAvailable => PlatformCaps.current.patternLock;

/// "0:30", "2:00": the wait after too many wrong attempts, rounded up.
String formatWait(Duration d) {
  final s = (d.inMilliseconds + 999) ~/ 1000;
  return '${s ~/ 60}:${(s % 60).toString().padLeft(2, '0')}';
}
