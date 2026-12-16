import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/lock/domain/lock_secret.dart';
import 'package:camstead/features/lock/domain/lock_settings.dart';
import 'package:camstead/features/lock/presentation/widgets/lock_shake.dart';
import 'package:camstead/features/lock/presentation/widgets/pattern_pad.dart';
import 'package:camstead/features/lock/presentation/widgets/pin_pad.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// A lock icon, a title, one line under it, and the PIN pad or pattern
/// grid: the lock screen, checking the current PIN in settings, and
/// choosing a new one all use it.
class LockEntry extends StatefulWidget {
  const LockEntry({
    required this.method,
    required this.title,
    required this.onSubmit,
    this.message,
    this.error = false,
    this.length,
    this.enabled = true,
    this.errorId = 0,
    this.biometricKey,
    this.top,
    this.footer,
    this.onEdit,
    this.initialPattern = const [],
    super.key,
  });

  final LockMethod method;
  final String title;
  final ValueChanged<String> onSubmit;

  /// The line under the title (a hint, "Wrong PIN", the wait).
  final String? message;

  /// [message] is a problem (red).
  final bool error;

  /// PIN digits to submit at. Null while choosing a PIN: 4 to 6 digits,
  /// then Next (or the sixth digit).
  final int? length;
  final bool enabled;

  /// Changes after a wrong entry: shake and clear.
  final int errorId;

  /// The biometrics key (pad corner, or under the pattern).
  final Widget? biometricKey;

  /// Above everything (the PIN / Pattern choice while setting up).
  final Widget? top;

  /// Under the pad ("Forgot it?").
  final Widget? footer;

  /// The user typed or drew something (clears an old message).
  final VoidCallback? onEdit;

  /// A pattern to show from the start (previews).
  final List<int> initialPattern;

  @override
  State<LockEntry> createState() => _LockEntryState();
}

class _LockEntryState extends State<LockEntry> {
  String _pin = '';

  @override
  void didUpdateWidget(LockEntry old) {
    super.didUpdateWidget(old);
    if (old.errorId != widget.errorId || old.method != widget.method) {
      _pin = '';
    }
  }

  void _digit(String d) {
    if (!widget.enabled) return;
    final max = widget.length ?? LockSecrets.maxPin;
    if (_pin.length >= max) return;
    setState(() => _pin += d);
    widget.onEdit?.call();
    if (_pin.length == max) widget.onSubmit(_pin);
  }

  void _delete() {
    if (!widget.enabled || _pin.isEmpty) return;
    setState(() => _pin = _pin.substring(0, _pin.length - 1));
    widget.onEdit?.call();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final pin = widget.method == LockMethod.pin;
    final choosing = pin && widget.length == null;
    final slots =
        widget.length ??
        (_pin.length + 1).clamp(LockSecrets.minPin, LockSecrets.maxPin);
    final header = Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        Container(
          width: CsSpace.s48 + CsSpace.s8,
          height: CsSpace.s48 + CsSpace.s8,
          decoration: BoxDecoration(
            color: t.colors.primaryContainer,
            shape: BoxShape.circle,
          ),
          child: Icon(
            CsIconsFill.lockKey,
            size: CsSpace.s24 + CsSpace.s4,
            color: t.colors.onPrimaryContainer,
          ),
        ),
        const SizedBox(height: CsSpace.s16),
        Semantics(
          header: true,
          child: Text(
            widget.title,
            key: const Key('lock.title'),
            style: t.text.title,
            textAlign: TextAlign.center,
          ),
        ),
        const SizedBox(height: CsSpace.s8),
        AnimatedSwitcher(
          duration: CsMotion.of(context, CsMotion.fast),
          child: Text(
            widget.message ?? '',
            // A hint turning into a problem fades; a countdown ticking does not.
            key: ValueKey((widget.error, widget.message == null)),
            textAlign: TextAlign.center,
            style: t.text.body.copyWith(
              color: widget.error ? t.colors.danger : t.colors.inkMuted,
            ),
          ),
        ),
        if (pin) ...[
          const SizedBox(height: CsSpace.s24),
          LockShake(
            trigger: widget.errorId,
            child: PinDots(slots: slots, filled: _pin.length),
          ),
        ],
      ],
    );
    final column = Column(
      children: [
        ?widget.top,
        Expanded(
          child: Center(
            child: SingleChildScrollView(
              padding: const EdgeInsets.symmetric(vertical: CsSpace.s16),
              child: header,
            ),
          ),
        ),
        if (pin)
          PinPad(
            enabled: widget.enabled,
            canDelete: _pin.isNotEmpty,
            onDigit: _digit,
            onDelete: _delete,
            leading: widget.biometricKey,
          )
        else ...[
          LockShake(
            trigger: widget.errorId,
            child: PatternPad(
              enabled: widget.enabled,
              errorId: widget.errorId,
              initialPath: widget.initialPattern,
              onCompleted: (p) {
                widget.onEdit?.call();
                widget.onSubmit(p);
              },
            ),
          ),
          if (widget.biometricKey != null)
            Padding(
              padding: const EdgeInsets.only(top: CsSpace.s8),
              child: SizedBox.square(
                dimension: pinKeySize,
                child: widget.biometricKey,
              ),
            ),
        ],
        if (choosing)
          Padding(
            padding: const EdgeInsets.only(top: CsSpace.s4),
            child: CsButton(
              key: const Key('lock.next'),
              label: l.lockNext,
              onPressed: widget.enabled && _pin.length >= LockSecrets.minPin
                  ? () => widget.onSubmit(_pin)
                  : null,
            ),
          ),
        ?widget.footer,
      ],
    );
    // Too short for the pad (a phone held sideways after full-screen
    // video): the whole thing shrinks to fit rather than overflow.
    // Larger text needs more room for the title and the line under it.
    final need =
        lockEntryMinHeight +
        MediaQuery.textScalerOf(context).scale(CsSpace.s48) -
        CsSpace.s48;
    return LayoutBuilder(
      builder: (context, box) => box.maxHeight >= need
          ? column
          : FittedBox(
              fit: BoxFit.scaleDown,
              child: SizedBox(width: box.maxWidth, height: need, child: column),
            ),
    );
  }
}

/// The height the header, pad and buttons need one above the other (at
/// the default text size).
const double lockEntryMinHeight = 600;
