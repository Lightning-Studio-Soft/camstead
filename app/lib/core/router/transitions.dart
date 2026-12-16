import 'package:camstead/core/theme/motion.dart';
import 'package:flutter/material.dart';
import 'package:go_router/go_router.dart';

/// True while the app starts on an alert's page (`openFromLaunch`): pages are
/// there at once, with no motion in. Going back moves as always.
bool pagesOpenAtOnce = false;

Duration get _pageIn => pagesOpenAtOnce ? Duration.zero : CsMotion.slow;

/// Shared-axis (horizontal) page: the new page slides in 30 points while it
/// fades in, the old one slides back and fades out. Reduce motion: fade.
Page<T> csPage<T>({
  required LocalKey key,
  required Widget child,
  bool fullscreenDialog = false,
}) => CustomTransitionPage<T>(
  key: key,
  child: child,
  fullscreenDialog: fullscreenDialog,
  transitionDuration: _pageIn,
  reverseTransitionDuration: CsMotion.base,
  transitionsBuilder: (context, animation, secondary, child) {
    if (CsMotion.reduce(context)) {
      return FadeTransition(opacity: animation, child: child);
    }
    return SharedAxisTransition(
      animation: animation,
      secondaryAnimation: secondary,
      child: child,
    );
  },
);

/// [csPage]'s motion for a page pushed on a [Navigator] by hand (one that
/// shares its parent's cubit).
Route<T> csRoute<T>(Widget child) => PageRouteBuilder<T>(
  transitionDuration: CsMotion.slow,
  reverseTransitionDuration: CsMotion.base,
  pageBuilder: (context, _, _) => child,
  transitionsBuilder: (context, animation, secondary, child) {
    if (CsMotion.reduce(context)) {
      return FadeTransition(opacity: animation, child: child);
    }
    return SharedAxisTransition(
      animation: animation,
      secondaryAnimation: secondary,
      child: child,
    );
  },
);

/// Fade-through page with a slight zoom (the camera view, so the hero
/// picture's flight is the star). Reduce motion: fade.
Page<T> csZoomPage<T>({required LocalKey key, required Widget child}) =>
    CustomTransitionPage<T>(
      key: key,
      child: child,
      transitionDuration: _pageIn,
      reverseTransitionDuration: CsMotion.base,
      transitionsBuilder: (context, animation, secondary, child) {
        final fade = CurvedAnimation(
          parent: animation,
          curve: const Interval(0.2, 1, curve: Curves.easeOut),
        );
        if (CsMotion.reduce(context)) {
          return FadeTransition(opacity: animation, child: child);
        }
        return FadeTransition(
          opacity: fade,
          child: ScaleTransition(
            scale: Tween<double>(begin: 0.94, end: 1).animate(
              CurvedAnimation(parent: animation, curve: CsMotion.slowCurve),
            ),
            child: child,
          ),
        );
      },
    );

/// Material's shared-axis X transition, drawn by hand (no `animations`
/// package): incoming slides from +30 and fades in after the outgoing one
/// has mostly faded out.
class SharedAxisTransition extends StatelessWidget {
  const SharedAxisTransition({
    required this.animation,
    required this.secondaryAnimation,
    required this.child,
    super.key,
  });

  final Animation<double> animation;
  final Animation<double> secondaryAnimation;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final inFade = CurvedAnimation(
      parent: animation,
      curve: const Interval(0.3, 1, curve: Curves.easeOut),
      reverseCurve: const Interval(0.3, 1, curve: Curves.easeIn),
    );
    final inSlide = Tween<Offset>(
      begin: const Offset(30, 0),
      end: Offset.zero,
    ).animate(CurvedAnimation(parent: animation, curve: CsMotion.slowCurve));
    final outFade = Tween<double>(begin: 1, end: 0).animate(
      CurvedAnimation(
        parent: secondaryAnimation,
        curve: const Interval(0, 0.3, curve: Curves.easeIn),
      ),
    );
    final outSlide =
        Tween<Offset>(begin: Offset.zero, end: const Offset(-30, 0)).animate(
          CurvedAnimation(
            parent: secondaryAnimation,
            curve: CsMotion.slowCurve,
          ),
        );
    return AnimatedBuilder(
      animation: Listenable.merge([animation, secondaryAnimation]),
      builder: (context, child) => Transform.translate(
        offset: inSlide.value + outSlide.value,
        child: Opacity(
          opacity: (inFade.value * outFade.value).clamp(0, 1),
          child: child,
        ),
      ),
      child: ColoredBox(
        color: Theme.of(context).scaffoldBackgroundColor,
        child: child,
      ),
    );
  }
}
