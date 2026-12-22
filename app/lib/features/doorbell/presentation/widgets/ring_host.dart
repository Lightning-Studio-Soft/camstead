import 'dart:async';
import 'dart:math' as math;

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/doorbell/presentation/cubit/ring_cubit.dart';
import 'package:camstead/features/doorbell/presentation/widgets/ring_banner.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// Puts the ring sheet above every route (ADR 0023): the app wraps its
/// navigator in one, under App lock and the toasts. A ring rises from the
/// bottom on the theme's spring (within the thumb's reach, and clear of
/// Android's heads-up alert at the top, which carries the ringtone), its
/// bell swings and the phone buzzes (not in quiet hours); Answer opens the
/// camera talking, Dismiss sends it back down. Reduce motion: a cross-fade
/// and a still bell.
class RingHost extends StatefulWidget {
  const RingHost({required this.child, this.cubit, this.onAnswer, super.key});

  final Widget child;

  /// The app's ([RingCubit] in GetIt) unless given (tests).
  final RingCubit? cubit;

  /// Opens the ring's camera to answer it (the router's, unless given).
  final void Function(DoorbellRing ring)? onAnswer;

  @override
  State<RingHost> createState() => _RingHostState();
}

class _RingHostState extends State<RingHost> with TickerProviderStateMixin {
  late final RingCubit _cubit = widget.cubit ?? GetIt.I<RingCubit>();
  late final AnimationController _show = AnimationController(vsync: this);
  late final AnimationController _swing = AnimationController(
    vsync: this,
    duration: const Duration(milliseconds: 1400),
  );

  /// The ring drawn: kept while the sheet leaves.
  RingState? _shown;

  @override
  void initState() {
    super.initState();
    _show.addStatusListener((s) {
      if (s == AnimationStatus.dismissed &&
          mounted &&
          _cubit.state.ring == null) {
        setState(() => _shown = null);
      }
    });
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _onState(_cubit.state, first: true);
    });
  }

  @override
  void dispose() {
    _show.dispose();
    _swing.dispose();
    super.dispose();
  }

  bool get _reduced => MediaQuery.maybeDisableAnimationsOf(context) ?? false;

  void _onState(RingState s, {bool first = false}) {
    final ring = s.ring;
    if (ring == null) {
      _swing.stop();
      if (_shown != null) {
        _show
          ..duration = _reduced ? CsMotion.reduced : CsMotion.base
          ..reverseDuration = _reduced ? CsMotion.reduced : CsMotion.base;
        _show.reverse();
      }
      return;
    }
    final fresh = _shown?.ring != ring;
    setState(() => _shown = s);
    if (!fresh && !first) return;
    _show
      ..duration = _reduced ? CsMotion.reduced : CsSprings.settle.duration
      ..forward(from: 0);
    if (!ring.quiet) {
      CsHaptics.heavy();
      if (!_reduced) _swing.repeat();
    } else {
      _swing.stop();
    }
  }

  void _answered(RingState s) {
    final ring = s.answered;
    if (s.effect != RingEffect.answer || ring == null) return;
    final open = widget.onAnswer;
    if (open != null) {
      open(ring);
    } else {
      unawaited(
        GetIt.I<GoRouter>().push<void>(
          AppRoutes.camera(ring.cameraId, answer: true),
        ),
      );
    }
  }

  @override
  Widget build(BuildContext context) => BlocListener<RingCubit, RingState>(
    bloc: _cubit,
    listener: (context, s) {
      _onState(s);
      _answered(s);
    },
    listenWhen: (a, b) =>
        a.ring != b.ring || a.picture != b.picture || a.effectId != b.effectId,
    child: Stack(
      children: [
        widget.child,
        if (_shown?.ring != null)
          Positioned(
            bottom: 0,
            left: 0,
            right: 0,
            child: _Sheet(
              state: _shown!,
              show: _show,
              swing: _swing,
              reduced: _reduced,
              onAnswer: _cubit.answer,
              onDismiss: _cubit.dismiss,
            ),
          ),
      ],
    ),
  );
}

class _Sheet extends StatelessWidget {
  const _Sheet({
    required this.state,
    required this.show,
    required this.swing,
    required this.reduced,
    required this.onAnswer,
    required this.onDismiss,
  });

  final RingState state;
  final AnimationController show;
  final AnimationController swing;
  final bool reduced;
  final VoidCallback onAnswer;
  final VoidCallback onDismiss;

  /// The bell: two quick swings, then a rest.
  static final _swingCurve = TweenSequence<double>([
    TweenSequenceItem(tween: Tween(begin: 0, end: 1), weight: 1),
    TweenSequenceItem(tween: Tween(begin: 1, end: -1), weight: 2),
    TweenSequenceItem(tween: Tween(begin: -1, end: 0.6), weight: 2),
    TweenSequenceItem(tween: Tween(begin: 0.6, end: 0), weight: 1),
    TweenSequenceItem(tween: ConstantTween(0), weight: 6),
  ]);

  @override
  Widget build(BuildContext context) {
    final ring = state.ring!;
    final enter = CurvedAnimation(
      parent: show,
      curve: reduced ? Curves.linear : CsSprings.settle,
      reverseCurve: CsMotion.exitCurve,
    );
    return SafeArea(
      top: false,
      child: Padding(
        padding: EdgeInsets.fromLTRB(
          SideStripScope.leftMargin(context, CsSpace.s12),
          0,
          CsSpace.s12,
          CsSpace.s12,
        ),
        child: Align(
          alignment: Alignment.bottomCenter,
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 480),
            child: AnimatedBuilder(
              animation: enter,
              builder: (context, child) {
                final v = enter.value;
                return Transform.translate(
                  offset: Offset(0, reduced ? 0 : 200 * (1 - v)),
                  child: Opacity(
                    opacity: math.min(1, math.max(0, v)),
                    child: child,
                  ),
                );
              },
              child: RingBanner(
                cameraName: ring.cameraName,
                picture: state.picture,
                quiet: ring.quiet,
                swing: ring.quiet || reduced
                    ? null
                    : _swingCurve.animate(swing),
                onAnswer: onAnswer,
                onDismiss: onDismiss,
              ),
            ),
          ),
        ),
      ),
    );
  }
}
