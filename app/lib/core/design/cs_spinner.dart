import 'package:camstead/core/theme/cs_tokens.dart';
import 'package:camstead/core/theme/motion.dart';
import 'package:flutter/material.dart';

/// A spinner that says "waiting" where a page has nothing to show yet.
///
/// Its colors come from the theme: the primary arc on the surface, or, with
/// [onMedia], light on a dark disc so it reads over any picture or video.
/// It grows with the text size (up to double) and, with reduce motion, stands
/// still as an open ring instead of turning. [label] is what a screen reader
/// says; leave it out when words beside the spinner say the same.
///
/// A page that waits shows it only while it waits, and ends in a short state
/// of its own (offline, nothing) rather than turning for ever (root
/// `AGENTS.md` rule 1).
class CsSpinner extends StatelessWidget {
  const CsSpinner({
    this.size = CsSpace.s24,
    this.onMedia = false,
    this.label,
    super.key,
  });

  /// Its width at normal text.
  final double size;

  /// Over a picture or video: on a dark disc, in the on-scrim color.
  final bool onMedia;

  /// What a screen reader says, when nothing beside it does.
  final String? label;

  @override
  Widget build(BuildContext context) {
    final c = context.cs.colors;
    final scale = MediaQuery.textScalerOf(context).scale(size) / size;
    final side = size * scale.clamp(1.0, 2.0);
    final reduce = CsMotion.reduce(context);
    final arc = onMedia ? c.onScrim : c.primary;
    final disc = onMedia ? side * 0.4 : 0.0;
    final spinner = SizedBox.square(
      dimension: side,
      child: CircularProgressIndicator(
        value: reduce ? 0.75 : null,
        strokeWidth: (side / 10).clamp(2.0, 6.0),
        color: arc,
        backgroundColor: onMedia ? c.onScrim.withValues(alpha: 0.24) : c.line,
      ),
    );
    final child = onMedia
        ? DecoratedBox(
            decoration: BoxDecoration(
              color: c.scrim.withValues(alpha: 0.55),
              shape: BoxShape.circle,
            ),
            child: Padding(padding: EdgeInsets.all(disc / 2), child: spinner),
          )
        : spinner;
    return Semantics(
      label: label,
      container: label != null,
      child: ExcludeSemantics(child: child),
    );
  }
}
