import 'package:camstead/core/design/design.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// Size of a key on the PIN pad (a thumb's width, like the phone's own).
const double pinKeySize = 72;

/// One dot per digit: filled as they're typed, red after a wrong PIN.
class PinDots extends StatelessWidget {
  const PinDots({
    required this.slots,
    required this.filled,
    this.error = false,
    super.key,
  });

  final int slots;
  final int filled;
  final bool error;

  @override
  Widget build(BuildContext context) {
    final c = context.cs.colors;
    final on = error ? c.danger : c.primary;
    return Semantics(
      label: '$filled / $slots',
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          for (var i = 0; i < slots; i++)
            Padding(
              padding: const EdgeInsets.symmetric(horizontal: CsSpace.s8),
              child: AnimatedContainer(
                duration: CsMotion.of(context, CsMotion.fast),
                curve: CsMotion.fastCurve,
                width: CsSpace.s16,
                height: CsSpace.s16,
                decoration: BoxDecoration(
                  shape: BoxShape.circle,
                  color: i < filled ? on : Colors.transparent,
                  border: Border.all(
                    color: i < filled ? on : c.inkMuted,
                    width: CsSpace.s2,
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

/// 1–9, 0 and delete, with an optional key bottom left (biometrics).
class PinPad extends StatelessWidget {
  const PinPad({
    required this.onDigit,
    required this.onDelete,
    this.leading,
    this.enabled = true,
    this.canDelete = true,
    super.key,
  });

  final ValueChanged<String> onDigit;
  final VoidCallback onDelete;

  /// Bottom-left key (the biometrics button), or empty.
  final Widget? leading;
  final bool enabled;
  final bool canDelete;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    Widget digit(String d) => _PinKey(
      key: Key('lock.key.$d'),
      enabled: enabled,
      onTap: () => onDigit(d),
      semanticsLabel: d,
      child: Text(d, style: context.cs.text.title),
    );
    Widget row(List<Widget> keys) => Padding(
      padding: const EdgeInsets.only(bottom: CsSpace.s12),
      child: Row(
        mainAxisAlignment: MainAxisAlignment.center,
        children: [
          for (final (i, k) in keys.indexed) ...[
            if (i > 0) const SizedBox(width: CsSpace.s24),
            SizedBox.square(dimension: pinKeySize, child: k),
          ],
        ],
      ),
    );
    return Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        row([digit('1'), digit('2'), digit('3')]),
        row([digit('4'), digit('5'), digit('6')]),
        row([digit('7'), digit('8'), digit('9')]),
        row([
          leading ?? const SizedBox.shrink(),
          digit('0'),
          _PinKey(
            key: const Key('lock.delete'),
            enabled: enabled && canDelete,
            plain: true,
            onTap: onDelete,
            semanticsLabel: l.lockDelete,
            child: Icon(
              CsIcons.backspace,
              size: CsSpace.s32 - CsSpace.s4,
              color: context.cs.colors.ink,
            ),
          ),
        ]),
      ],
    );
  }
}

/// A round key. [plain] keys (delete, biometrics) have no fill.
class _PinKey extends StatelessWidget {
  const _PinKey({
    required this.onTap,
    required this.child,
    required this.semanticsLabel,
    this.enabled = true,
    this.plain = false,
    super.key,
  });

  final VoidCallback onTap;
  final Widget child;
  final String semanticsLabel;
  final bool enabled;
  final bool plain;

  @override
  Widget build(BuildContext context) {
    final c = context.cs.colors;
    return CsPressable(
      onTap: enabled ? onTap : null,
      enabled: enabled,
      pressedScale: 0.9,
      haptic: CsPressHaptic.selection,
      semanticsLabel: semanticsLabel,
      child: ExcludeSemantics(
        child: AnimatedOpacity(
          duration: CsMotion.of(context, CsMotion.fast),
          opacity: enabled ? 1 : 0.4,
          child: DecoratedBox(
            decoration: BoxDecoration(
              shape: BoxShape.circle,
              color: plain ? Colors.transparent : c.surface,
            ),
            child: Center(
              child: MediaQuery.withClampedTextScaling(
                // Digits stay inside their circle at large text sizes.
                maxScaleFactor: 1.4,
                child: child,
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// The biometrics key for the pad's corner (or under the pattern).
class BiometricKey extends StatelessWidget {
  const BiometricKey({
    required this.icon,
    required this.label,
    required this.onTap,
    this.enabled = true,
    super.key,
  });

  final IconData icon;
  final String label;
  final VoidCallback onTap;
  final bool enabled;

  @override
  Widget build(BuildContext context) => _PinKey(
    key: const Key('lock.biometrics'),
    plain: true,
    enabled: enabled,
    onTap: onTap,
    semanticsLabel: label,
    child: Icon(
      icon,
      size: CsSpace.s32 + CsSpace.s4,
      color: context.cs.colors.primary,
    ),
  );
}
