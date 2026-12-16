import 'dart:math' as math;

import 'package:camstead/core/design/design.dart';
import 'package:flutter/widgets.dart';

/// Shakes [child] side to side, dying away, each time [trigger] changes
/// (a wrong PIN). Reduce motion: no shake (the message says it).
class LockShake extends StatefulWidget {
  const LockShake({required this.trigger, required this.child, super.key});

  final int trigger;
  final Widget child;

  @override
  State<LockShake> createState() => _LockShakeState();
}

class _LockShakeState extends State<LockShake>
    with SingleTickerProviderStateMixin {
  late final AnimationController _c = AnimationController(
    vsync: this,
    duration: CsMotion.slow,
  );

  @override
  void didUpdateWidget(LockShake old) {
    super.didUpdateWidget(old);
    if (old.trigger != widget.trigger && !CsMotion.reduce(context)) {
      _c.forward(from: 0);
    }
  }

  @override
  void dispose() {
    _c.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => AnimatedBuilder(
    animation: _c,
    builder: (context, child) {
      final t = _c.value;
      // Four swings, shrinking to nothing.
      final dx = math.sin(t * math.pi * 8) * (1 - t) * CsSpace.s12;
      return Transform.translate(offset: Offset(dx, 0), child: child);
    },
    child: widget.child,
  );
}
