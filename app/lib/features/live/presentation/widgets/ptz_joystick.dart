import 'dart:math' as math;

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';

/// Which of 8 directions an offset (screen coordinates, y down) points to,
/// or null inside the dead zone. Without [tilt] only left/right; without
/// [pan] only up/down.
PtzDirection? directionFor(
  Offset o,
  double radius, {
  bool pan = true,
  bool tilt = true,
  double deadZone = 0.28,
}) {
  if (o.distance < radius * deadZone) return null;
  var dx = pan ? o.dx : 0.0;
  var dy = tilt ? -o.dy : 0.0;
  if (dx == 0 && dy == 0) return null;
  // Snap to the allowed axes when one is missing.
  if (!tilt) dy = 0;
  if (!pan) dx = 0;
  final angle = (math.atan2(dy, dx) * 180 / math.pi + 360) % 360;
  final sector = (angle + 22.5) % 360 ~/ 45;
  return const [
    PtzDirection.right,
    PtzDirection.rightUp,
    PtzDirection.up,
    PtzDirection.leftUp,
    PtzDirection.left,
    PtzDirection.leftDown,
    PtzDirection.down,
    PtzDirection.rightDown,
  ][sector];
}

/// PTZ pad: drag (or press an edge) to turn the camera; the knob springs
/// back on release ([CsSprings.joystick]) and each new direction ticks a
/// haptic.
class PtzJoystick extends StatefulWidget {
  const PtzJoystick({
    required this.onDirection,
    required this.semanticsLabel,
    this.pan = true,
    this.tilt = true,
    this.size = 176,
    super.key,
  });

  /// A new direction while held; null on release.
  final ValueChanged<PtzDirection?> onDirection;
  final String semanticsLabel;
  final bool pan;
  final bool tilt;
  final double size;

  @override
  State<PtzJoystick> createState() => _PtzJoystickState();
}

class _PtzJoystickState extends State<PtzJoystick>
    with SingleTickerProviderStateMixin {
  late final AnimationController _back = AnimationController(vsync: this)
    ..addListener(() {
      setState(
        () => _knob = Offset.lerp(_releasedAt, Offset.zero, _back.value)!,
      );
    });
  Offset _knob = Offset.zero;
  Offset _releasedAt = Offset.zero;
  PtzDirection? _dir;

  double get _radius => widget.size / 2;
  double get _travel => _radius * 0.58;

  void _move(Offset local) {
    _back.stop();
    final center = Offset(_radius, _radius);
    var o = local - center;
    if (o.distance > _travel) o = o / o.distance * _travel;
    if (!widget.tilt) o = Offset(o.dx, 0);
    if (!widget.pan) o = Offset(0, o.dy);
    final d = directionFor(o, _travel, pan: widget.pan, tilt: widget.tilt);
    setState(() => _knob = o);
    if (d != _dir) {
      _dir = d;
      if (d != null) CsHaptics.selection();
      widget.onDirection(d);
    }
  }

  void _release() {
    if (_dir != null) {
      _dir = null;
      widget.onDirection(null);
    }
    _releasedAt = _knob;
    if (CsMotion.reduce(context)) {
      setState(() => _knob = Offset.zero);
      return;
    }
    _back
      ..duration = CsSprings.joystick.duration
      ..value = 0
      ..animateTo(1, curve: CsSprings.joystick);
  }

  @override
  void dispose() {
    // Gone while held (rotation, fullscreen, the controls scrolled away):
    // that's a release, or the camera would keep turning.
    if (_dir != null) {
      _dir = null;
      widget.onDirection(null);
    }
    _back.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final active = _dir;
    Widget arrow(
      IconData icon,
      Alignment a,
      List<PtzDirection> dirs, {
      required bool on,
    }) {
      if (!on) return const SizedBox.shrink();
      final lit = active != null && dirs.contains(active);
      return Align(
        alignment: a,
        child: Padding(
          padding: const EdgeInsets.all(CsSpace.s12),
          child: AnimatedScale(
            scale: lit ? 1.25 : 1,
            duration: CsMotion.of(context, CsMotion.fast),
            child: Icon(icon, size: 22, color: lit ? c.primary : c.inkMuted),
          ),
        ),
      );
    }

    const up = [PtzDirection.up, PtzDirection.leftUp, PtzDirection.rightUp];
    const down = [
      PtzDirection.down,
      PtzDirection.leftDown,
      PtzDirection.rightDown,
    ];
    const left = [
      PtzDirection.left,
      PtzDirection.leftUp,
      PtzDirection.leftDown,
    ];
    const right = [
      PtzDirection.right,
      PtzDirection.rightUp,
      PtzDirection.rightDown,
    ];
    return Semantics(
      label: widget.semanticsLabel,
      // The joystick claims the finger as soon as it touches: a tilt is a
      // vertical drag, and the page's scroll view (18 px slop) used to win
      // it over a plain pan (36 px), scrolling the page instead.
      child: RawGestureDetector(
        gestures: {
          _EagerPan: GestureRecognizerFactoryWithHandlers<_EagerPan>(
            _EagerPan.new,
            (r) => r
              ..onDown = ((d) => _move(d.localPosition))
              // Kept from the scroll-view days: a start can carry the
              // first real move.
              ..onStart = ((d) => _move(d.localPosition))
              ..onUpdate = ((d) => _move(d.localPosition))
              ..onEnd = ((_) => _release())
              ..onCancel = _release,
          ),
        },
        child: SizedBox.square(
          dimension: widget.size,
          child: DecoratedBox(
            decoration: BoxDecoration(
              color: c.surfaceRaised,
              shape: BoxShape.circle,
              boxShadow: t.shadowFloat,
              border: Border.all(color: c.line),
            ),
            child: Stack(
              children: [
                Center(
                  child: Container(
                    width: _travel * 2,
                    height: _travel * 2,
                    decoration: BoxDecoration(
                      shape: BoxShape.circle,
                      color: c.surface,
                    ),
                  ),
                ),
                arrow(
                  CsIconsBold.caretUp,
                  Alignment.topCenter,
                  up,
                  on: widget.tilt,
                ),
                arrow(
                  CsIconsBold.caretDown,
                  Alignment.bottomCenter,
                  down,
                  on: widget.tilt,
                ),
                arrow(
                  CsIconsBold.caretLeft,
                  Alignment.centerLeft,
                  left,
                  on: widget.pan,
                ),
                arrow(
                  CsIconsBold.caretRight,
                  Alignment.centerRight,
                  right,
                  on: widget.pan,
                ),
                Center(
                  child: Transform.translate(
                    offset: _knob,
                    child: AnimatedScale(
                      scale: active == null ? 1 : 0.92,
                      duration: CsMotion.of(context, CsMotion.fast),
                      child: Container(
                        width: widget.size * 0.36,
                        height: widget.size * 0.36,
                        decoration: BoxDecoration(
                          color: c.primary,
                          shape: BoxShape.circle,
                          boxShadow: [
                            BoxShadow(
                              color: c.primary.withValues(alpha: 0.4),
                              blurRadius: 16,
                              offset: const Offset(0, 6),
                            ),
                          ],
                        ),
                        child: Icon(
                          CsIconsFill.arrowsOutCardinal,
                          color: c.onPrimary,
                          size: 24,
                        ),
                      ),
                    ),
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// A pan that wins the gesture arena on touch-down, so no scroll view
/// around the joystick ever moves while it's held.
class _EagerPan extends PanGestureRecognizer {
  @override
  void addAllowedPointer(PointerDownEvent event) {
    super.addAllowedPointer(event);
    resolve(GestureDisposition.accepted);
  }

  @override
  String get debugDescription => 'joystick pan';
}
