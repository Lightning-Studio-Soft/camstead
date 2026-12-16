import 'package:camstead/core/theme/motion.dart';
import 'package:flutter/material.dart';

/// Pages on a computer (ADR 0109): a short cross-fade with the new page
/// rising a few pixels, the old one fading under it. A window is wide, so a
/// whole-width slide reads as slow there; reduce motion keeps the fade
/// alone.
class CsDesktopPageTransitionsBuilder extends PageTransitionsBuilder {
  const CsDesktopPageTransitionsBuilder();

  /// How far the new page rises, in logical pixels.
  static const double rise = CsSpace.s12;

  @override
  Duration get transitionDuration => CsMotion.base;

  @override
  Widget buildTransitions<T>(
    PageRoute<T> route,
    BuildContext context,
    Animation<double> animation,
    Animation<double> secondaryAnimation,
    Widget child,
  ) {
    final reduce = CsMotion.reduce(context);
    final enter = CurvedAnimation(
      parent: animation,
      curve: CsMotion.slowCurve,
      reverseCurve: CsMotion.exitCurve,
    );
    final leave = CurvedAnimation(
      parent: secondaryAnimation,
      curve: CsMotion.baseCurve,
    );
    final page = FadeTransition(
      opacity: enter,
      child: FadeTransition(
        opacity: Tween<double>(begin: 1, end: 0.6).animate(leave),
        child: child,
      ),
    );
    if (reduce) return page;
    return AnimatedBuilder(
      animation: enter,
      builder: (context, child) => Transform.translate(
        offset: Offset(0, rise * (1 - enter.value)),
        child: child,
      ),
      child: page,
    );
  }
}
