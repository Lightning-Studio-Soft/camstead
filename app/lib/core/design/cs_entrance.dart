import 'dart:async';
import 'dart:math' as math;

import 'package:camstead/core/theme/motion.dart';
import 'package:flutter/material.dart';

/// Staggered entrance: fades [child] in while it rises a few points, after
/// `index × CsMotion.stagger` (capped so long lists don't wait). Plays once,
/// when first built. Reduce motion: a short fade, no delay.
///
/// The delay is the start of one controller's run (an [Interval]), not a
/// timer, so tests settle like any other animation.
class CsEntrance extends StatefulWidget {
  const CsEntrance({
    required this.child,
    this.index = 0,
    this.offset = 18,
    this.fromTop = false,
    this.onDone,
    super.key,
  });

  final Widget child;
  final int index;

  /// How far it rises (points).
  final double offset;

  /// Slides down from above (new events arriving) instead of rising.
  final bool fromTop;
  final VoidCallback? onDone;

  static const maxStaggered = 10;

  @override
  State<CsEntrance> createState() => _CsEntranceState();
}

class _CsEntranceState extends State<CsEntrance>
    with SingleTickerProviderStateMixin {
  late final AnimationController _c = AnimationController(vsync: this);
  var _delayShare = 0.0;
  var _started = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_started) return;
    _started = true;
    final reduce = CsMotion.reduce(context);
    final run = reduce ? CsMotion.reduced : CsSprings.settle.duration;
    final wait = reduce
        ? Duration.zero
        : CsMotion.stagger * math.min(widget.index, CsEntrance.maxStaggered);
    final total = run + wait;
    _delayShare = wait.inMicroseconds / total.inMicroseconds;
    _c.duration = total;
    unawaited(
      _c.forward().whenComplete(() {
        if (mounted) widget.onDone?.call();
      }),
    );
  }

  @override
  void dispose() {
    _c.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final d = _delayShare;
    final fade = CurvedAnimation(
      parent: _c,
      curve: Interval(d, d + (1 - d) * 0.5, curve: Curves.easeOut),
    );
    if (CsMotion.reduce(context)) {
      return FadeTransition(opacity: fade, child: widget.child);
    }
    final move = CurvedAnimation(
      parent: _c,
      curve: Interval(d, 1, curve: CsSprings.settle),
    );
    return AnimatedBuilder(
      animation: move,
      builder: (context, child) => Transform.translate(
        offset: Offset(
          0,
          (widget.fromTop ? -1 : 1) * widget.offset * (1 - move.value),
        ),
        child: child,
      ),
      child: FadeTransition(opacity: fade, child: widget.child),
    );
  }
}
