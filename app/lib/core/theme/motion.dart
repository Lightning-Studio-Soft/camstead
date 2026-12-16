import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:flutter/physics.dart';

/// Motion tokens. Every animation in the app takes its duration and curve
/// from here; with reduce motion on (system setting or Settings → Motion)
/// each one becomes a short cross-fade ([CsMotion.reduced], linear).
abstract final class CsMotion {
  /// Presses, toggles, checkmarks.
  static const fast = Duration(milliseconds: 140);

  /// Cards, fades, tab content.
  static const base = Duration(milliseconds: 240);

  /// Sheets, hero flights, page transitions, theme cross-fade.
  static const slow = Duration(milliseconds: 380);

  /// Everything, when reduce motion is on.
  static const reduced = Duration(milliseconds: 150);

  /// Delay between items of a staggered entrance (grid, lists).
  static const stagger = Duration(milliseconds: 45);

  static const Curve fastCurve = Curves.easeOut;
  static const Curve baseCurve = Curves.easeInOutCubic;
  static const Curve slowCurve = Easing.emphasizedDecelerate;
  static const Curve exitCurve = Easing.emphasizedAccelerate;

  /// Whether animations should collapse to cross-fades here.
  static bool reduce(BuildContext context) =>
      MediaQuery.maybeDisableAnimationsOf(context) ?? false;

  /// [d], or [reduced] when reduce motion is on.
  static Duration of(BuildContext context, Duration d) =>
      reduce(context) ? reduced : d;

  /// [c], or linear when reduce motion is on.
  static Curve curveOf(BuildContext context, Curve c) =>
      reduce(context) ? Curves.linear : c;
}

/// A damped spring from 0 to 1 as a [Curve] over its own settling time
/// (chat-app motion). It arrives a touch fast, carries a percent or two past
/// its mark and settles, where an ease-out stops dead.
///
/// [duration] is how long the spring takes to come within `tolerance` of 1
/// and stay there, so an animation driven by it ends on exactly 1 without a
/// visible snap.
class SpringCurve extends Curve {
  SpringCurve({
    required this.stiffness,
    required this.dampingRatio,
    double tolerance = 0.002,
  }) : _spring = SpringDescription.withDampingRatio(
         mass: 1,
         stiffness: stiffness,
         ratio: dampingRatio,
       ),
       duration = _settlingTime(stiffness, dampingRatio, tolerance);

  final double stiffness;
  final double dampingRatio;
  final SpringDescription _spring;

  /// How long the spring takes to settle.
  final Duration duration;

  /// The spring itself, for physics-driven controllers (joystick return).
  SpringDescription get description => _spring;

  @override
  double transformInternal(double t) {
    final seconds =
        t * duration.inMicroseconds / Duration.microsecondsPerSecond;
    return SpringSimulation(_spring, 0, 1, 0).x(seconds);
  }

  // The envelope of the oscillation is e^(-ζωt): solve for the time it falls
  // under the tolerance, then add a frame so the last one drawn is at rest.
  static Duration _settlingTime(double k, double ratio, double tolerance) {
    final omega = math.sqrt(k);
    final seconds =
        -math.log(tolerance) / (math.min(ratio, 1) * omega) + 1 / 60;
    return Duration(microseconds: (seconds * 1e6).round());
  }
}

/// The springs the app uses. Tuned by eye on a phone.
abstract final class CsSprings {
  /// A pressed control coming back to size: quick, a little bounce.
  static final press = SpringCurve(stiffness: 420, dampingRatio: 0.55);

  /// Sliding thumbs (segmented control, Home/Away switch).
  static final thumb = SpringCurve(stiffness: 320, dampingRatio: 0.78);

  /// Things arriving (badges, toasts, new events).
  static final pop = SpringCurve(stiffness: 300, dampingRatio: 0.62);

  /// Calm settle for larger surfaces (cards entering, sheets).
  static final settle = SpringCurve(stiffness: 180, dampingRatio: 0.86);

  /// The PTZ joystick knob returning to center.
  static final joystick = SpringCurve(stiffness: 520, dampingRatio: 0.5);
}

/// Spacing on a 4-pt grid.
abstract final class CsSpace {
  static const double s2 = 2;
  static const double s4 = 4;
  static const double s6 = 6;
  static const double s8 = 8;
  static const double s12 = 12;
  static const double s16 = 16;
  static const double s20 = 20;
  static const double s24 = 24;
  static const double s32 = 32;
  static const double s40 = 40;
  static const double s48 = 48;

  /// Screen side padding.
  static const double screen = 20;

  /// Card inner padding.
  static const double card = 16;
}

/// Sizes that several screens agree on, and how they grow with text.
abstract final class CsSize {
  /// A theme card in the appearance row, at normal text.
  static const double themeCardHeight = 168;
  static const double themeCardWidth = 124;

  /// The strip of recent events under a camera: the picture and one
  /// caption line, at normal text.
  static const double eventStripHeight = 132;

  /// How much a size gets for each step of extra text: 1x text adds
  /// nothing, 2x adds this much ([textGrowMax] steps at most).
  static const double perTextStep = 40;
  static const double textGrowMax = 2;

  /// The text size above 1x, in steps (0 at 1x, 1 at 2x), capped.
  static double textSteps(BuildContext context) =>
      (MediaQuery.textScalerOf(context).scale(16) / 16 - 1).clamp(
        0,
        textGrowMax,
      );

  /// What one line of 16-point text gains from the text size, in pixels.
  static double lineGrowth(BuildContext context) =>
      MediaQuery.textScalerOf(context).scale(16) - 16;

  /// [base] grown by the text size.
  static double grown(BuildContext context, double base) =>
      base + textSteps(context) * perTextStep;
}

/// Opacities.
abstract final class CsOpacity {
  /// Something that is there but can't be used now, or a scrim that
  /// leaves the picture showing through.
  static const double dimmed = 0.55;
}
