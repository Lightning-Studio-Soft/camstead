import 'dart:async';

import 'package:flutter/services.dart';
import 'package:get_it/get_it.dart';

/// Haptic map. Respects Settings → Appearance → Haptics through [enabled].
class Haptics {
  bool enabled = true;

  /// Chips, segmented controls, joystick direction ticks.
  Future<void> selection() async {
    if (enabled) await HapticFeedback.selectionClick();
  }

  /// Button press, toggles.
  Future<void> light() async {
    if (enabled) await HapticFeedback.lightImpact();
  }

  /// Mode switched, paired, errors.
  Future<void> medium() async {
    if (enabled) await HapticFeedback.mediumImpact();
  }

  /// Hold-to-confirm done (siren).
  Future<void> heavy() async {
    if (enabled) await HapticFeedback.heavyImpact();
  }
}

/// Fire-and-forget haptics for widgets (no-op when [Haptics] isn't
/// registered, e.g. in a bare widget test).
abstract final class CsHaptics {
  static Haptics? get _h =>
      GetIt.I.isRegistered<Haptics>() ? GetIt.I<Haptics>() : null;

  static void selection() => unawaited(_h?.selection());
  static void light() => unawaited(_h?.light());
  static void medium() => unawaited(_h?.medium());
  static void heavy() => unawaited(_h?.heavy());
}
