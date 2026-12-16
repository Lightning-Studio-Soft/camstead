import 'package:camstead/core/haptics/haptics.dart';
import 'package:camstead/core/theme/cs_tokens.dart';
import 'package:camstead/core/theme/motion.dart';
import 'package:flutter/material.dart';

/// Hold-to-confirm for actions that must never fire on one tap (the siren).
/// A fill sweeps across while held; letting go early rewinds it. When it
/// completes: a heavy haptic and [onConfirmed].
class CsHoldButton extends StatefulWidget {
  const CsHoldButton({
    required this.label,
    required this.hint,
    required this.icon,
    required this.onConfirmed,
    this.holdFor = const Duration(milliseconds: 1400),
    this.busy = false,
    super.key,
  });

  final String label;

  /// Helper under the label ("Hold to sound").
  final String hint;
  final IconData icon;
  final VoidCallback? onConfirmed;
  final Duration holdFor;
  final bool busy;

  @override
  State<CsHoldButton> createState() => _CsHoldButtonState();
}

class _CsHoldButtonState extends State<CsHoldButton>
    with SingleTickerProviderStateMixin {
  late final AnimationController _hold = AnimationController(
    vsync: this,
    duration: widget.holdFor,
  )..addStatusListener(_onStatus);

  bool get _enabled => widget.onConfirmed != null && !widget.busy;

  void _onStatus(AnimationStatus s) {
    if (s == AnimationStatus.completed) {
      CsHaptics.heavy();
      widget.onConfirmed?.call();
      _hold.animateBack(0, duration: CsMotion.slow, curve: CsMotion.exitCurve);
    }
  }

  void _start() {
    if (!_enabled) return;
    CsHaptics.selection();
    _hold.forward();
  }

  void _cancel() {
    if (_hold.status == AnimationStatus.forward) {
      _hold.animateBack(0, duration: CsMotion.base, curve: Curves.easeOut);
    }
  }

  @override
  void dispose() {
    _hold.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    return Semantics(
      button: true,
      enabled: _enabled,
      label: '${widget.label}. ${widget.hint}',
      onLongPress: _enabled ? widget.onConfirmed : null,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTapDown: (_) => _start(),
        onTapUp: (_) => _cancel(),
        onTapCancel: _cancel,
        child: ExcludeSemantics(
          child: AnimatedBuilder(
            animation: _hold,
            builder: (context, _) {
              final v = _hold.value;
              return Transform.scale(
                scale: 1 - 0.03 * v,
                child: Container(
                  constraints: const BoxConstraints(minHeight: 56),
                  clipBehavior: Clip.antiAlias,
                  decoration: BoxDecoration(
                    color: c.danger.withValues(alpha: _enabled ? 0.1 : 0.05),
                    borderRadius: t.radii.buttonBr,
                    border: Border.all(
                      color: c.danger.withValues(alpha: 0.35 + 0.65 * v),
                      width: 1.5,
                    ),
                  ),
                  child: Stack(
                    children: [
                      Positioned.fill(
                        child: FractionallySizedBox(
                          alignment: AlignmentDirectional.centerStart,
                          widthFactor: v,
                          child: ColoredBox(color: c.danger),
                        ),
                      ),
                      Padding(
                        padding: const EdgeInsets.symmetric(
                          horizontal: CsSpace.s16,
                          vertical: CsSpace.s8,
                        ),
                        child: Row(
                          mainAxisAlignment: MainAxisAlignment.center,
                          children: [
                            Icon(
                              widget.icon,
                              size: 22,
                              color: Color.lerp(c.danger, c.onDanger, v),
                            ),
                            const SizedBox(width: CsSpace.s12),
                            Flexible(
                              child: Column(
                                mainAxisSize: MainAxisSize.min,
                                crossAxisAlignment: CrossAxisAlignment.start,
                                children: [
                                  Text(
                                    widget.label,
                                    style: t.text.label.copyWith(
                                      color: Color.lerp(
                                        c.danger,
                                        c.onDanger,
                                        v,
                                      ),
                                      fontSize: 16,
                                    ),
                                  ),
                                  Text(
                                    widget.hint,
                                    style: t.text.caption.copyWith(
                                      color: Color.lerp(
                                        c.inkMuted,
                                        c.onDanger,
                                        v,
                                      ),
                                    ),
                                  ),
                                ],
                              ),
                            ),
                          ],
                        ),
                      ),
                    ],
                  ),
                ),
              );
            },
          ),
        ),
      ),
    );
  }
}
