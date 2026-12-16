import 'package:camstead/core/design/side_strip/side_strip.dart';
import 'package:camstead/core/theme/cs_tokens.dart';
import 'package:camstead/core/theme/motion.dart';
import 'package:flutter/material.dart';

/// A row that scrolls sideways: its end fades out while there's more, so
/// a cut-off chip reads as "keep going", not as broken.
class CsFadeEnd extends StatefulWidget {
  const CsFadeEnd({required this.child, super.key});
  final Widget child;

  @override
  State<CsFadeEnd> createState() => CsFadeEndState();
}

@visibleForTesting
class CsFadeEndState extends State<CsFadeEnd> {
  // Set by the row itself once it knows whether anything is off screen.
  bool _more = false;

  /// Whether the end is fading now (the row has more beyond its edge).
  bool get fading => _more;

  bool _onMetrics(ScrollMetrics m) {
    final more = m.extentAfter > 0;
    if (more != _more) {
      // Notifications can arrive during layout: rebuild on the next frame.
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) setState(() => _more = more);
      });
    }
    return false;
  }

  @override
  Widget build(BuildContext context) {
    final ink = context.cs.colors.ink;
    return NotificationListener<ScrollMetricsNotification>(
      onNotification: (n) => _onMetrics(n.metrics),
      child: NotificationListener<ScrollNotification>(
        onNotification: (n) => _onMetrics(n.metrics),
        child: ShaderMask(
          blendMode: BlendMode.dstIn,
          shaderCallback: (rect) => LinearGradient(
            begin: AlignmentDirectional.centerStart,
            end: AlignmentDirectional.centerEnd,
            colors: _more ? [ink, ink, ink.withValues(alpha: 0)] : [ink, ink],
            stops: _more ? const [0, 0.9, 1] : const [0, 1],
          ).createShader(rect, textDirection: Directionality.of(context)),
          child: widget.child,
        ),
      ),
    );
  }
}

/// A row that scrolls sideways out over the page's margin to the edge of
/// the screen. Beside an iPhone Duo's strip there's no such edge and it
/// would stop dead in the middle: there it ends at the margin, faded.
class CsEdgeRow extends StatefulWidget {
  const CsEdgeRow({required this.child, super.key});
  final Widget child;

  @override
  State<CsEdgeRow> createState() => _CsEdgeRowState();
}

class _CsEdgeRowState extends State<CsEdgeRow> {
  // Opening the phone keeps where the row was scrolled to.
  final GlobalKey _row = GlobalKey();

  @override
  Widget build(BuildContext context) {
    final row = KeyedSubtree(key: _row, child: widget.child);
    if (!SideStripScope.isActive(context)) return row;
    return ClipRect(
      clipper: _AtTheEnd(Directionality.of(context)),
      child: CsFadeEnd(child: row),
    );
  }
}

/// Cut at the row's end only: its cards' shadows stay.
class _AtTheEnd extends CustomClipper<Rect> {
  const _AtTheEnd(this.direction);
  final TextDirection direction;

  @override
  Rect getClip(Size size) {
    const room = CsSpace.s32;
    final ltr = direction == TextDirection.ltr;
    return Rect.fromLTRB(
      ltr ? -room : 0,
      -room,
      size.width + (ltr ? 0 : room),
      size.height + room,
    );
  }

  @override
  bool shouldReclip(_AtTheEnd old) => old.direction != direction;
}
