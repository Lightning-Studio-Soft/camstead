import 'package:camstead/core/haptics/haptics.dart';
import 'package:camstead/core/theme/cs_tokens.dart';
import 'package:camstead/core/theme/motion.dart';
import 'package:flutter/material.dart';

enum CsPressHaptic { none, selection, light }

/// Where the keyboard's focus ring goes ([CsPressable.focusRing]).
enum CsFocusRing {
  /// Just outside the shape, with a small gap (buttons, cards).
  outside,

  /// Just inside the bounds (rows in a group that clips its corners).
  inside,
}

/// Springy press feedback: shrinks to [pressedScale] while held and springs
/// back past 1 a touch on release ([CsSprings.press]). Plays a haptic on
/// tap. Reduce motion: no scale.
///
/// With a mouse or a keyboard (tablets, desktops; ADR 0108): a hand cursor,
/// the theme's `hover` tint under the pointer, and a `focusRing` while it
/// has the keyboard's focus (Tab), where Enter or Space taps it. Both follow
/// [borderRadius] (the card's corners by default).
class CsPressable extends StatefulWidget {
  const CsPressable({
    required this.child,
    this.onTap,
    this.onLongPress,
    this.pressedScale = 0.96,
    this.haptic = CsPressHaptic.light,
    this.semanticsLabel,
    this.enabled = true,
    this.button = true,
    this.borderRadius,
    this.focusRing = CsFocusRing.outside,
    this.focusNode,
    this.autofocus = false,
    super.key,
  });

  final Widget child;
  final VoidCallback? onTap;

  /// Also a right-click (a mouse on a computer, ADR 0109): the same menu.
  final VoidCallback? onLongPress;
  final double pressedScale;
  final CsPressHaptic haptic;
  final String? semanticsLabel;
  final bool enabled;

  /// Announce as a button (false for cards that describe themselves).
  final bool button;

  /// The shape the hover tint and the focus ring follow; the theme's card
  /// corners when null. A radius past half the side makes a circle.
  final BorderRadius? borderRadius;

  final CsFocusRing focusRing;
  final FocusNode? focusNode;
  final bool autofocus;

  @override
  State<CsPressable> createState() => _CsPressableState();
}

class _CsPressableState extends State<CsPressable>
    with SingleTickerProviderStateMixin {
  late final AnimationController _scale = AnimationController.unbounded(
    vsync: this,
    value: 1,
  );
  var _hovered = false;
  var _focused = false;

  bool get _active =>
      widget.enabled && (widget.onTap != null || widget.onLongPress != null);

  void _down() {
    if (CsMotion.reduce(context)) return;
    _scale.animateTo(
      widget.pressedScale,
      duration: CsMotion.fast,
      curve: CsMotion.fastCurve,
    );
  }

  void _up() {
    if (CsMotion.reduce(context)) {
      _scale.value = 1;
      return;
    }
    _scale.animateTo(
      1,
      duration: CsSprings.press.duration,
      curve: CsSprings.press,
    );
  }

  void _tap() {
    switch (widget.haptic) {
      case CsPressHaptic.selection:
        CsHaptics.selection();
      case CsPressHaptic.light:
        CsHaptics.light();
      case CsPressHaptic.none:
        break;
    }
    widget.onTap?.call();
  }

  @override
  void dispose() {
    _scale.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final active = _active;
    final t = context.cs;
    final hovered = active && _hovered;
    final focused = active && _focused;
    return Semantics(
      button: widget.button && widget.onTap != null,
      enabled: active,
      label: widget.semanticsLabel,
      child: FocusableActionDetector(
        enabled: active && widget.onTap != null,
        focusNode: widget.focusNode,
        autofocus: widget.autofocus,
        includeFocusSemantics: false,
        mouseCursor: active ? SystemMouseCursors.click : MouseCursor.defer,
        // The ring only after a key press (Flutter's highlight mode), so a
        // tap never leaves one behind.
        onShowFocusHighlight: (v) {
          if (v != _focused) setState(() => _focused = v);
        },
        actions: {
          ActivateIntent: CallbackAction<ActivateIntent>(
            onInvoke: (_) {
              _tap();
              return null;
            },
          ),
        },
        // A pointer over it tints it, whatever the last input was (a
        // trackpad on a tablet that was just touched).
        child: MouseRegion(
          onEnter: (_) => setState(() => _hovered = true),
          onExit: (_) => setState(() => _hovered = false),
          child: _gestures(active, hovered, focused, t),
        ),
      ),
    );
  }

  Widget _gestures(bool active, bool hovered, bool focused, CsTokens t) =>
      GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTapDown: active ? (_) => _down() : null,
        onTapUp: active ? (_) => _up() : null,
        onTapCancel: active ? _up : null,
        onTap: active && widget.onTap != null ? _tap : null,
        onLongPress: active ? widget.onLongPress : null,
        onSecondaryTap: active ? widget.onLongPress : null,
        child: AnimatedBuilder(
          animation: _scale,
          builder: (context, child) =>
              Transform.scale(scale: _scale.value, child: child),
          child: TweenAnimationBuilder<double>(
            tween: Tween(end: hovered ? 1 : 0),
            duration: CsMotion.of(context, CsMotion.fast),
            builder: (context, hover, child) => CustomPaint(
              foregroundPainter: hover == 0 && !focused
                  ? null
                  : CsHighlightPainter(
                      radius: widget.borderRadius ?? t.radii.cardBr,
                      hover: t.colors.hover,
                      hoverAmount: hover,
                      ring: focused ? t.colors.focusRing : null,
                      ringOutside: widget.focusRing == CsFocusRing.outside,
                    ),
              child: child,
            ),
            child: widget.child,
          ),
        ),
      );
}

/// The hover tint over a shape and the focus ring around it.
class CsHighlightPainter extends CustomPainter {
  const CsHighlightPainter({
    required this.radius,
    required this.hover,
    this.hoverAmount = 0,
    this.ring,
    this.ringOutside = true,
  });

  final BorderRadius radius;
  final Color hover;

  /// 0…1: the tint fades in and out.
  final double hoverAmount;

  /// The ring's color, or null for none.
  final Color? ring;
  final bool ringOutside;

  /// The ring's width and its gap from the shape.
  static const double ringWidth = 2.5;
  static const double ringGap = 2;

  @override
  void paint(Canvas canvas, Size size) {
    final rect = Offset.zero & size;
    final shape = radius.toRRect(rect);
    if (hoverAmount > 0) {
      canvas.drawRRect(
        shape,
        Paint()..color = hover.withValues(alpha: hover.a * hoverAmount),
      );
    }
    final ring = this.ring;
    if (ring != null) {
      final d = ringOutside ? ringGap + ringWidth / 2 : -ringWidth / 2;
      canvas.drawRRect(
        shape.inflate(d),
        Paint()
          ..color = ring
          ..style = PaintingStyle.stroke
          ..strokeWidth = ringWidth,
      );
    }
  }

  @override
  bool shouldRepaint(CsHighlightPainter old) =>
      old.radius != radius ||
      old.hover != hover ||
      old.hoverAmount != hoverAmount ||
      old.ring != ring ||
      old.ringOutside != ringOutside;
}
